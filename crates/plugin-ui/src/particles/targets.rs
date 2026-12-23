//! GPU textures and buffers of one picture, and the passes that update and composite them.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use iced_baseview::{Rectangle, wgpu};

use super::particle::{MAX_PARTICLES, PARTICLE_STRIDE, ParticleUpload};
use super::passes::{ParticlePasses, UNIFORM_BYTES, begin_pass, energy_target};
use super::source::ParticleAppearance;

/// Number of blurred copies in the glow chain, which share the glow strength of the shader.
pub(super) const BLOOM_LEVEL_COUNT: usize = 5;
/// Glow level that the solid layers are drawn from, a quarter of the picture's size.
const SOLID_FIELD_LEVEL: usize = 1;
/// Longest elapsed time that one frame fades, so a hidden or stalled view does not lose its whole picture.
const MAX_FADE_SECONDS: f32 = 0.1;
/// Shortest accepted time constant of the fade.
const MIN_PERSISTENCE_SECONDS: f32 = 0.05;
/// Longest accepted time constant of the fade.
const MAX_PERSISTENCE_SECONDS: f32 = 3.0;

/// Persistent targets and upload storage of one picture at a fixed physical size.
///
/// Iced renders through shared references, so the state that rendering advances is atomic.
pub(super) struct ParticleTargets {
    /// Particles of the frame being prepared.
    pub(super) upload: ParticleUpload,
    /// Plot rectangle in physical pixels of the output.
    pub(super) bounds: Rectangle,
    /// The accumulated picture, which every update moves to the other target.
    accumulation: [wgpu::TextureView; 2],
    /// The glow chain, from half the picture's size down.
    bloom: [BloomLevel; BLOOM_LEVEL_COUNT],
    /// Density field of the solid layers.
    solid_field: wgpu::TextureView,
    /// Whether the prepared frame draws solid layers.
    solid_rendering: bool,
    /// Each accumulation target as the source of a pass.
    accumulation_inputs: [wgpu::BindGroup; 2],
    /// Each accumulation target with the glow and the solid field.
    composite_inputs: [wgpu::BindGroup; 2],
    /// Parameter block of the prepared frame.
    uniform_buffer: wgpu::Buffer,
    /// The parameter block as a binding.
    uniform_group: wgpu::BindGroup,
    /// Instances of the prepared frame.
    particle_buffer: wgpu::Buffer,
    /// Number of instances in the prepared frame.
    particle_count: u32,
    /// Physical size of the accumulated picture.
    size: [u32; 2],
    /// Index of the accumulation target that holds the picture.
    current: AtomicUsize,
    /// Whether a prepared frame waits to be drawn into the picture.
    update_pending: AtomicBool,
    /// The picture of the targets that these replaced, until it was drawn into them.
    resize_source: Option<wgpu::BindGroup>,
    /// Whether the replaced picture still has to be drawn into these targets.
    resize_pending: AtomicBool,
}

/// What a prepared frame needs besides its particles.
#[derive(Clone, Copy)]
pub(super) struct FrameParameters {
    /// Factor of the retained picture.
    pub(super) fade: f32,
    /// Physical pixels per logical unit.
    pub(super) display_scale: f32,
    /// Look of the frame.
    pub(super) appearance: ParticleAppearance,
}

/// One target of the glow chain. No pass samples the level it draws into.
struct BloomLevel {
    /// The level as a target.
    target: wgpu::TextureView,
    /// The level as the source of a pass.
    input: wgpu::BindGroup,
}

impl ParticleTargets {
    /// Allocates empty targets and reusable upload buffers for one physical size.
    pub(super) fn new(device: &wgpu::Device, passes: &ParticlePasses, size: [u32; 2]) -> Self {
        let accumulation = [energy_target(device, size), energy_target(device, size)];
        let bloom = bloom_sizes(size).map(|size| {
            let target = energy_target(device, size);
            let input = passes.source_group(device, &target);
            BloomLevel { target, input }
        });
        let solid_field = energy_target(device, solid_field_size(size));
        let accumulation_inputs = accumulation
            .each_ref()
            .map(|target| passes.source_group(device, target));
        let [first_bloom, ..] = &bloom;
        let composite_inputs = accumulation
            .each_ref()
            .map(|target| passes.composite_group(device, target, &first_bloom.target, &solid_field));
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particle parameters"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_group = passes.uniform_group(device, &uniform_buffer);
        let particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particle instances"),
            size: MAX_PARTICLES as u64 * PARTICLE_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            upload: ParticleUpload::new(),
            bounds: Rectangle::default(),
            accumulation,
            bloom,
            solid_field,
            solid_rendering: false,
            accumulation_inputs,
            composite_inputs,
            uniform_buffer,
            uniform_group,
            particle_buffer,
            particle_count: 0,
            size,
            current: AtomicUsize::new(0),
            update_pending: AtomicBool::new(false),
            resize_source: None,
            resize_pending: AtomicBool::new(false),
        }
    }

    /// Returns the physical size of the accumulated picture.
    pub(super) const fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Keeps the picture of the targets that these replace, to be drawn into them by the next update.
    pub(super) fn retain_picture(&mut self, device: &wgpu::Device, passes: &ParticlePasses, previous: &Self) {
        let Some(picture) = previous.accumulation.get(previous.current.load(Ordering::Acquire)) else {
            return;
        };
        self.resize_source = if previous.resize_pending.load(Ordering::Acquire) {
            previous.resize_source.clone()
        } else {
            Some(passes.source_group(device, picture))
        };
        self.resize_pending.store(true, Ordering::Release);
    }

    /// Starts an empty frame and releases a replaced picture that was already drawn.
    pub(super) fn begin_frame(&mut self) {
        self.upload.clear();
        if !self.resize_pending.load(Ordering::Acquire) {
            self.resize_source = None;
        }
    }

    /// Hands the frame's particles and parameters to the GPU queue.
    pub(super) fn submit_frame(&mut self, queue: &wgpu::Queue, passes: &ParticlePasses, frame: FrameParameters) {
        self.particle_count = self.upload.len() as u32;
        self.solid_rendering = frame.appearance.solid_rendering;
        if !self.upload.is_empty() {
            queue.write_buffer(&self.particle_buffer, 0, self.upload.bytes());
        }
        let [width, height] = self.size;
        let parameters = [
            width as f32,
            height as f32,
            frame.fade,
            f32::from(passes.encode_output),
            frame.display_scale,
            f32::from(frame.appearance.solid_rendering),
            0.0,
            0.0,
        ];
        let mut bytes = [0_u8; UNIFORM_BYTES as usize];
        for (destination, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(parameters) {
            destination.copy_from_slice(&value.to_ne_bytes());
        }
        queue.write_buffer(&self.uniform_buffer, 0, &bytes);
        self.update_pending.store(true, Ordering::Release);
    }

    /// Takes the prepared frame, which is drawn into the picture at most once.
    pub(super) fn take_update(&self) -> bool {
        self.update_pending.swap(false, Ordering::AcqRel)
    }

    /// Fades the picture, adds the prepared particles, and rebuilds the glow.
    /// The benchmark's first timestamp is written where the fade starts.
    pub(super) fn encode_update(
        &self,
        passes: &ParticlePasses,
        encoder: &mut wgpu::CommandEncoder,
        timestamps: Option<&wgpu::QuerySet>,
    ) {
        let source = self.current.load(Ordering::Acquire);
        if self.resize_pending.swap(false, Ordering::AcqRel)
            && let (Some(input), Some(output)) = (&self.resize_source, self.accumulation.get(source))
        {
            self.encode_screen(
                &passes.resample,
                encoder,
                input,
                output,
                "particle resize resample",
                true,
            );
        }
        let destination = 1 - source;
        let (Some(input), Some(output)) = (self.accumulation_inputs.get(source), self.accumulation.get(destination))
        else {
            return;
        };
        {
            let timestamp_writes = timestamps.map(|query_set| wgpu::RenderPassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: None,
            });
            let mut pass = begin_pass(encoder, output, "particle fade and sprites", true, timestamp_writes);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_bind_group(1, input, &[]);
            pass.set_pipeline(&passes.fade);
            pass.draw(0..3, 0..1);
            if self.particle_count > 0 {
                pass.set_pipeline(&passes.particles);
                pass.set_vertex_buffer(0, self.particle_buffer.slice(..));
                pass.draw(0..6, 0..self.particle_count);
            }
        }
        if let Some(input) = self.accumulation_inputs.get(destination) {
            self.encode_bloom(passes, encoder, input);
        }
        self.current.store(destination, Ordering::Release);
    }

    /// Composites the picture over the output's pixels and returns whether anything was drawn.
    /// The benchmark's second timestamp is written where the composite ends.
    pub(super) fn encode_composite(
        &self,
        passes: &ParticlePasses,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        timestamps: Option<&wgpu::QuerySet>,
    ) -> bool {
        let Some(input) = self.composite_inputs.get(self.current.load(Ordering::Acquire)) else {
            return false;
        };
        if clip_bounds.width == 0 || clip_bounds.height == 0 {
            return false;
        }
        let timestamp_writes = timestamps.map(|query_set| wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: None,
            end_of_pass_write_index: Some(1),
        });
        let mut pass = begin_pass(encoder, output, "particle composite", false, timestamp_writes);
        pass.set_pipeline(&passes.composite);
        pass.set_bind_group(0, &self.uniform_group, &[]);
        pass.set_bind_group(1, input, &[]);
        pass.set_viewport(
            self.bounds.x,
            self.bounds.y,
            self.bounds.width,
            self.bounds.height,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(clip_bounds.x, clip_bounds.y, clip_bounds.width, clip_bounds.height);
        pass.draw(0..3, 0..1);
        true
    }

    /// Clears the picture, its glow, and its solid field, and drops a replaced picture that was not drawn yet.
    /// It runs even when the invalidating frame contains no particles.
    pub(super) fn clear(&self, encoder: &mut wgpu::CommandEncoder) {
        for target in &self.accumulation {
            drop(begin_pass(encoder, target, "particle picture clear", true, None));
        }
        for level in &self.bloom {
            drop(begin_pass(encoder, &level.target, "particle bloom clear", true, None));
        }
        drop(begin_pass(
            encoder,
            &self.solid_field,
            "particle solid density clear",
            true,
            None,
        ));
        self.current.store(0, Ordering::Release);
        self.resize_pending.store(false, Ordering::Release);
    }

    /// Rebuilds every glow level before adding the smaller levels back into their larger neighbors.
    fn encode_bloom(&self, passes: &ParticlePasses, encoder: &mut wgpu::CommandEncoder, picture: &wgpu::BindGroup) {
        let mut source = picture;
        for level in &self.bloom {
            let label = "particle bloom downsample";
            self.encode_screen(&passes.downsample, encoder, source, &level.target, label, true);
            source = &level.input;
        }
        // The solid field keeps only its level's own blur, which the additive upsampling would widen.
        if self.solid_rendering
            && let Some(level) = self.bloom.get(SOLID_FIELD_LEVEL)
        {
            let label = "particle solid density copy";
            self.encode_screen(&passes.resample, encoder, &level.input, &self.solid_field, label, true);
        }
        for pair in self.bloom.windows(2).rev() {
            let [larger, smaller] = pair else {
                continue;
            };
            let label = "particle bloom additive upsample";
            self.encode_screen(&passes.upsample, encoder, &smaller.input, &larger.target, label, false);
        }
    }

    /// Draws one full-screen triangle from a source into a different target.
    fn encode_screen(
        &self,
        pipeline: &wgpu::RenderPipeline,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::BindGroup,
        target: &wgpu::TextureView,
        label: &str,
        clear: bool,
    ) {
        let mut pass = begin_pass(encoder, target, label, clear, None);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.uniform_group, &[]);
        pass.set_bind_group(1, source, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
impl ParticleTargets {
    /// Returns the number of instances that the prepared frame draws.
    pub(super) const fn particle_count(&self) -> u32 {
        self.particle_count
    }

    /// Returns the index of the accumulation target that holds the picture.
    pub(super) fn current(&self) -> usize {
        self.current.load(Ordering::Acquire)
    }

    /// Returns whether a prepared frame waits to be drawn.
    pub(super) fn has_update(&self) -> bool {
        self.update_pending.load(Ordering::Acquire)
    }

    /// Returns whether the picture of replaced targets is still bound.
    pub(super) const fn retains_picture(&self) -> bool {
        self.resize_source.is_some()
    }

    /// Returns whether the picture of replaced targets still has to be drawn.
    pub(super) fn has_resize(&self) -> bool {
        self.resize_pending.load(Ordering::Acquire)
    }

    /// Returns whether the prepared frame draws solid layers.
    pub(super) const fn draws_solid(&self) -> bool {
        self.solid_rendering
    }
}

/// Returns the sizes of the glow chain, each half of the one before, rounded down to at least one pixel.
pub(super) fn bloom_sizes(mut size: [u32; 2]) -> [[u32; 2]; BLOOM_LEVEL_COUNT] {
    std::array::from_fn(|_| {
        size = size.map(|dimension| (dimension / 2).max(1));
        size
    })
}

/// Returns the size of the solid field, which matches the glow level that it copies.
pub(super) fn solid_field_size(size: [u32; 2]) -> [u32; 2] {
    bloom_sizes(size).get(SOLID_FIELD_LEVEL).copied().unwrap_or([1; 2])
}

/// Returns the exponential fade of an elapsed time, which does not depend on the refresh rate.
pub(super) fn persistence_fade(elapsed_seconds: f32, persistence_seconds: f32) -> f32 {
    (-elapsed_seconds.clamp(0.0, MAX_FADE_SECONDS)
        / persistence_seconds.clamp(MIN_PERSISTENCE_SECONDS, MAX_PERSISTENCE_SECONDS))
    .exp()
}

#[cfg(test)]
mod tests {
    use super::{BLOOM_LEVEL_COUNT, SOLID_FIELD_LEVEL, bloom_sizes, persistence_fade, solid_field_size};

    #[test]
    fn glow_chain_uses_five_floor_halvings_with_one_pixel_minimum() {
        assert_eq!(BLOOM_LEVEL_COUNT, 5);
        assert_eq!(
            bloom_sizes([401, 203]),
            [[200, 101], [100, 50], [50, 25], [25, 12], [12, 6]]
        );
        assert_eq!(bloom_sizes([3, 1]), [[1, 1]; 5]);
        assert_eq!(SOLID_FIELD_LEVEL, 1);
        assert_eq!(solid_field_size([401, 203]), [100, 50]);
        assert_eq!(solid_field_size([3, 1]), [1, 1]);
    }

    #[test]
    fn persistence_is_independent_of_display_refresh_rate() {
        let persistence = 0.3;
        let elapsed = 0.08;
        let whole = persistence_fade(elapsed, persistence);
        let quarters = persistence_fade(elapsed * 0.25, persistence).powi(4);
        assert!((whole - (-elapsed / persistence).exp()).abs() < 1.0e-6);
        assert!((whole - quarters).abs() < 1.0e-6);
        assert_eq!(persistence_fade(60.0, persistence), persistence_fade(0.1, persistence));
        assert_eq!(
            persistence_fade(0.0, persistence),
            1.0,
            "a paused picture keeps its energy"
        );
    }
}
