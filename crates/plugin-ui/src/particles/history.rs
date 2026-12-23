//! GPU histories of every open widget, kept by Iced's renderer from frame to frame and released with their sources.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use iced_baseview::futures::executor::block_on;
use iced_baseview::{Rectangle, wgpu};
use iced_widget::shader;

use super::passes::ParticlePasses;
use super::source::{ParticleSource, ParticleSourceIdentity, ParticleSourceOwner};
use super::targets::{FrameParameters, ParticleTargets, persistence_fade};

/// Largest width and height of an accumulated picture in physical pixels.
pub(super) const MAX_TEXTURE_DIMENSION: u32 = 4096;

/// GPU pipelines and pictures of all widgets that draw one type of source, owned by Iced's renderer.
pub struct ParticlePipeline<Source: ParticleSource> {
    /// Pipelines that all pictures share.
    pub(super) passes: ParticlePasses,
    /// Pictures by the key of their source.
    pub(super) histories: HashMap<u64, ParticleHistory<Source>>,
    /// Sources without a picture because the device refused its size.
    pub(super) refused: HashMap<u64, RefusedSize>,
}

/// The picture of one source and the stream that it shows.
pub(super) struct ParticleHistory<Source: ParticleSource> {
    /// Textures and buffers at the current physical size.
    pub(super) targets: ParticleTargets,
    /// Source whose release also ends this history.
    owner: ParticleSourceOwner,
    /// When the previous frame was prepared.
    last_frame: Instant,
    /// Generation of the drawn picture, which no source uses before the first frame.
    drawn_generation: AtomicU64,
    /// Configuration of the drawn picture.
    drawn_configuration: ArcSwap<Source::Configuration>,
    /// Generation of the prepared frame.
    prepared_generation: u64,
    /// Configuration of the prepared frame.
    prepared_configuration: Arc<Source::Configuration>,
}

/// A size that the device refused, so a widget retries only after its physical size changes.
#[derive(Debug)]
pub(super) struct RefusedSize {
    /// Source whose release also ends this record.
    owner: ParticleSourceOwner,
    /// Physical size of the refused picture.
    size: [u32; 2],
}

/// The stream that a frame belongs to, sampled once from its source.
pub(super) struct StreamState<Source: ParticleSource> {
    /// Generation of the particle stream.
    pub(super) generation: u64,
    /// Settings that the particles were projected with.
    pub(super) configuration: Arc<Source::Configuration>,
}

impl<Source: ParticleSource> ParticlePipeline<Source> {
    /// Uploads the waiting particles of a source for a widget at the given bounds and display scale.
    pub(super) fn prepare(
        &mut self,
        source: &Source,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: Rectangle,
        display_scale: f32,
    ) {
        let bounds = physical_plot_bounds(bounds, display_scale);
        let Some(size) = target_size(bounds, device.limits().max_texture_dimension_2d) else {
            self.release(source.identity());
            return;
        };
        if !self.ensure_history(source, device, size) {
            return;
        }
        if let Some(history) = self.histories.get_mut(&source.identity().key()) {
            history.targets.bounds = bounds;
            history.prepare(source, queue, &self.passes, display_scale);
        }
    }

    /// Releases the picture and the refused size of a source.
    fn release(&mut self, identity: &ParticleSourceIdentity) {
        self.histories.remove(&identity.key());
        self.refused.remove(&identity.key());
    }

    /// Returns whether the source has a picture of the given physical size,
    /// and carries its energy over from another size.
    /// A size that the device refuses is not asked for again until the size changes.
    fn ensure_history(&mut self, source: &Source, device: &wgpu::Device, size: [u32; 2]) -> bool {
        let identity = source.identity();
        let key = identity.key();
        if self.refused.get(&key).is_some_and(|refused| refused.size == size) {
            return false;
        }
        if self
            .histories
            .get(&key)
            .is_some_and(|history| history.targets.size() == size)
        {
            return true;
        }
        self.refused.remove(&key);
        let stream = StreamState::sample(source);
        let created = without_device_errors(device, || {
            ParticleHistory::new(device, &self.passes, identity, &stream, size)
        });
        // A refused size also releases the old targets, which leaves more memory for the attempt at the next size.
        let previous = self.histories.remove(&key);
        let Some(mut history) = created else {
            self.refused.insert(
                key,
                RefusedSize {
                    owner: identity.owner(),
                    size,
                },
            );
            return false;
        };
        if let Some(previous) = previous
            && previous.shows(&stream)
        {
            history.continue_from(&previous, device, &self.passes);
        }
        self.histories.insert(key, history);
        true
    }
}

impl<Source: ParticleSource> shader::Pipeline for ParticlePipeline<Source> {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self {
            passes: ParticlePasses::new(device, format, &Source::STYLE),
            histories: HashMap::new(),
            refused: HashMap::new(),
        }
    }

    /// Releases the pictures of closed widgets even when the host keeps its Iced renderer alive.
    fn trim(&mut self) {
        self.histories.retain(|_, history| history.owner.is_alive());
        self.refused.retain(|_, refused| refused.owner.is_alive());
    }
}

impl<Source: ParticleSource> ParticleHistory<Source> {
    /// Allocates an empty picture, whose first frame clears it because it shows no stream yet.
    fn new(
        device: &wgpu::Device,
        passes: &ParticlePasses,
        identity: &ParticleSourceIdentity,
        stream: &StreamState<Source>,
        size: [u32; 2],
    ) -> Self {
        Self {
            targets: ParticleTargets::new(device, passes, size),
            owner: identity.owner(),
            last_frame: Instant::now(),
            drawn_generation: AtomicU64::new(u64::MAX),
            drawn_configuration: ArcSwap::from(Arc::clone(&stream.configuration)),
            prepared_generation: stream.generation,
            prepared_configuration: Arc::clone(&stream.configuration),
        }
    }

    /// Encodes the passes of one frame for the stream that its source has now, and returns whether it was drawn.
    /// The stream is an explicit argument, so a change between preparing and rendering a frame can be tested.
    pub(super) fn render(
        &self,
        passes: &ParticlePasses,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        stream: &StreamState<Source>,
    ) -> bool {
        if !self.shows(stream) {
            self.targets.clear(encoder);
            self.drawn_generation.store(stream.generation, Ordering::Release);
            self.drawn_configuration.store(Arc::clone(&stream.configuration));
        }
        if self.targets.take_update() && self.prepared_for(stream) {
            self.targets.encode_update(passes, encoder, None);
        }
        self.targets
            .encode_composite(passes, encoder, output, clip_bounds, None)
    }

    /// Returns whether the drawn picture belongs to a stream.
    /// Compatible configurations share it, so their edits preserve the accumulated energy.
    pub(super) fn shows(&self, stream: &StreamState<Source>) -> bool {
        self.drawn_generation.load(Ordering::Acquire) == stream.generation
            && Source::is_compatible(&self.drawn_configuration.load(), &stream.configuration)
    }

    /// Returns whether the prepared frame belongs to a stream.
    /// It rejects an incompatible upload even before the generation changes.
    pub(super) fn prepared_for(&self, stream: &StreamState<Source>) -> bool {
        self.prepared_generation == stream.generation
            && Source::is_compatible(&self.prepared_configuration, &stream.configuration)
    }

    /// Takes over the picture and the fade clock of a history with another physical size.
    fn continue_from(&mut self, previous: &Self, device: &wgpu::Device, passes: &ParticlePasses) {
        self.targets.retain_picture(device, passes, &previous.targets);
        self.drawn_generation
            .store(previous.drawn_generation.load(Ordering::Acquire), Ordering::Release);
        self.drawn_configuration.store(previous.drawn_configuration.load_full());
        self.last_frame = previous.last_frame;
    }

    /// Uploads the source's waiting particles with the fade since the previous frame.
    /// A stream that changes meanwhile leaves the frame to the next redraw.
    fn prepare(&mut self, source: &Source, queue: &wgpu::Queue, passes: &ParticlePasses, display_scale: f32) {
        let stream = StreamState::sample(source);
        if stream.generation != source.generation()
            || !Source::is_compatible(&stream.configuration, &source.configuration())
        {
            return;
        }
        let StreamState {
            generation,
            configuration,
        } = stream;
        self.targets.begin_frame();
        source.take_particles(generation, &configuration, &mut self.targets.upload);
        let appearance = Source::appearance(&configuration);
        self.prepared_generation = generation;
        self.prepared_configuration = configuration;
        let now = Instant::now();
        let elapsed = if source.is_running() {
            now.saturating_duration_since(self.last_frame)
        } else {
            Duration::ZERO
        };
        self.last_frame = now;
        self.targets.submit_frame(
            queue,
            passes,
            FrameParameters {
                fade: persistence_fade(elapsed.as_secs_f32(), appearance.persistence_seconds),
                display_scale,
                appearance,
            },
        );
    }
}

impl<Source: ParticleSource> StreamState<Source> {
    /// Reads the current stream of a source.
    pub(super) fn sample(source: &Source) -> Self {
        Self {
            generation: source.generation(),
            configuration: source.configuration(),
        }
    }
}

/// Encloses the logical plot in whole physical pixels, or returns an empty rectangle for an invalid layout.
fn physical_plot_bounds(bounds: Rectangle, scale: f32) -> Rectangle {
    if !scale.is_finite() || scale <= 0.0 || target_size(bounds, MAX_TEXTURE_DIMENSION).is_none() {
        return Rectangle::default();
    }
    let left = (bounds.x * scale).floor();
    let top = (bounds.y * scale).floor();
    Rectangle {
        x: left,
        y: top,
        width: ((bounds.x + bounds.width) * scale).ceil() - left,
        height: ((bounds.y + bounds.height) * scale).ceil() - top,
    }
}

/// Returns the size of the accumulated picture within the device's limit, or nothing for an empty or invalid layout.
fn target_size(bounds: Rectangle, device_limit: u32) -> Option<[u32; 2]> {
    if ![bounds.x, bounds.y, bounds.width, bounds.height]
        .iter()
        .all(|value| value.is_finite())
        || bounds.width <= 0.0
        || bounds.height <= 0.0
    {
        return None;
    }
    let limit = device_limit.clamp(1, MAX_TEXTURE_DIMENSION);
    Some([
        bounds.width.ceil().clamp(1.0, limit as f32) as u32,
        bounds.height.ceil().clamp(1.0, limit as f32) as u32,
    ])
}

/// Creates resources and returns them only when the device accepted all of them.
/// An error outside an error scope panics in wgpu, and a full device must not panic inside the host.
/// Native scopes hold their error when they close, so collecting it does not wait for the GPU.
fn without_device_errors<T>(device: &wgpu::Device, create: impl FnOnce() -> T) -> Option<T> {
    let filters = [
        wgpu::ErrorFilter::Validation,
        wgpu::ErrorFilter::OutOfMemory,
        wgpu::ErrorFilter::Internal,
    ];
    for filter in filters {
        device.push_error_scope(filter);
    }
    let resources = create();
    // Every scope must close, so collect all errors before judging them.
    let failures = filters.map(|_| block_on(device.pop_error_scope()));
    failures.iter().all(Option::is_none).then_some(resources)
}

#[cfg(test)]
mod tests {
    use iced_baseview::Rectangle;

    use super::{physical_plot_bounds, target_size};

    #[test]
    fn gpu_dimensions_are_bounded_and_empty_layout_is_rejected() {
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 100_000.0,
            height: 500.1,
        };
        assert_eq!(target_size(bounds, 2048), Some([2048, 501]));
        assert!(
            target_size(
                Rectangle {
                    width: f32::NAN,
                    ..bounds
                },
                4096
            )
            .is_none()
        );
        assert!(target_size(Rectangle { height: 0.0, ..bounds }, 4096).is_none());
    }

    #[test]
    fn physical_plot_enclosure_covers_whole_pixels_and_rejects_empty_layout() {
        let logical = Rectangle {
            x: 10.25,
            y: 20.75,
            width: 400.5,
            height: 200.5,
        };
        assert_eq!(
            physical_plot_bounds(logical, 2.0),
            Rectangle {
                x: 20.0,
                y: 41.0,
                width: 802.0,
                height: 402.0,
            }
        );
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(physical_plot_bounds(logical, scale), Rectangle::default());
        }
        assert_eq!(
            physical_plot_bounds(Rectangle { width: 0.0, ..logical }, 2.0),
            Rectangle::default()
        );
    }
}
