//! Iced shader widget for bounded worker observations and GPU-only persistent spatial energy.
//!
//! Only the editor owns the analysis worker. The audio callback never touches a widget, GPU object, or display mutex.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use arc_swap::ArcSwap;
use iced_baseview::futures::executor::block_on;
#[cfg(feature = "render-benchmark")]
use iced_baseview::widget::shader::Pipeline as _;
use iced_baseview::widget::{Shader, shader};
use iced_baseview::{Element, Length, Rectangle, mouse, wgpu};
#[cfg(feature = "render-benchmark")]
use image_control_dsp::DisplayPreferences;
use image_control_dsp::{
    AnalysisShutdown, AnalysisStatus, AnalysisWorker, DisplayConfiguration, SharedState, SpatialParticle,
};

#[cfg(test)]
#[path = "spectrogram_rendering_tests.rs"]
mod rendering_tests;

const MAX_PARTICLES: usize = 65_536;
/// Number of `f32` instance attributes of a particle: position, spread, colour, size, emphasis, and haze share.
pub const PARTICLE_ATTRIBUTES: usize = 9;
const PARTICLE_STRIDE: u64 = PARTICLE_ATTRIBUTES as u64 * 4;
const MAX_TEXTURE_DIMENSION: u32 = 4096;
/// Each level contributes one blurred copy, shared by the reference's total 0.8 glow strength.
const BLOOM_LEVEL_COUNT: usize = 5;
/// Quarter-size downsample copied before additive upsampling broadens the glow chain.
const SOLID_FIELD_LEVEL: usize = 1;
const UNIFORM_BYTES: u64 = 32;
/// The reference caps an individual editor refresh so a hidden or stalled view does not erase its whole history.
const MAX_REFRESH_STEP_SECONDS: f32 = 0.1;
const ENERGY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Owns exactly one analysis consumer for an open editor and publishes only bounded GPU instance work.
/// Construct, tick, and destroy this on the editor thread, never in a processing callback.
pub struct Spectrogram {
    worker: Arc<AnalysisWorker>,
    program: SpectrogramProgram,
}

/// Benchmark-only ownership of the production pipelines and one history, without an analyzer or audio processor.
#[cfg(feature = "render-benchmark")]
pub struct BenchmarkRenderer {
    pipeline: SpectrogramPipeline,
    history: GpuHistory,
    scale: f32,
}

/// Shares pending observations between immutable Iced views and renderer preparation, never with the audio callback.
#[derive(Debug)]
struct PendingParticles {
    points: Vec<SpatialParticle>,
    generation: u64,
    preferences: Arc<DisplayConfiguration>,
}

/// A stable identity keeps cached GPU history separate for every spectrogram using the same Iced renderer.
#[derive(Clone)]
struct SpectrogramProgram {
    /// Process-unique key of this spectrogram's GPU history in the shared pipeline.
    id: u64,
    /// Particles drained from analysis and waiting for the next GPU upload.
    pending: Arc<Mutex<PendingParticles>>,
    /// Plugin state that provides the analysis generation, status, and display preferences.
    shared: Arc<SharedState>,
    /// A cached widget never retains the analysis owner after the editor closes.
    worker: Weak<AnalysisWorker>,
    /// Reusable drain buffer that keeps the redraw path free of new allocations.
    scratch: Arc<Mutex<Vec<SpatialParticle>>>,
    /// Successfully encoded spectrum composites, not GPU completion or physical presentation.
    rendered_frames: Arc<AtomicU64>,
    /// The editor alone retains bounded native encoding observations. Cached primitives cannot extend that lifetime.
    frame_telemetry: Option<Weak<Mutex<crate::editor::editor_render_telemetry::FrameSamples>>>,
}

/// Lightweight per-frame command description. Its pipeline retains all expensive GPU allocations.
#[derive(Debug)]
struct SpectrogramPrimitive {
    program: SpectrogramProgram,
}

/// Shared immutable pipelines and per-widget GPU histories, owned and destroyed by Iced's renderer.
struct SpectrogramPipeline {
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    fade: wgpu::RenderPipeline,
    resample: wgpu::RenderPipeline,
    particles: wgpu::RenderPipeline,
    downsample: wgpu::RenderPipeline,
    upsample: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    encode_output: bool,
    widgets: HashMap<u64, GpuHistory>,
    /// Widgets without a history because the device refused its size.
    failed_targets: HashMap<u64, FailedTargets>,
}

/// Remembers a refused size, so a widget retries only after its physical size changes.
struct FailedTargets {
    /// Widget state whose release also ends this record.
    owner: Weak<Mutex<PendingParticles>>,
    /// Physical pixels of the refused accumulation targets.
    size: [u32; 2],
}

/// Persistent ping-pong targets and upload storage for one widget. Reallocated only on physical size changes.
struct GpuHistory {
    owner: Weak<Mutex<PendingParticles>>,
    accumulation: [wgpu::TextureView; 2],
    bloom: [BloomLevel; BLOOM_LEVEL_COUNT],
    solid_field: wgpu::TextureView,
    solid_rendering: bool,
    accumulation_inputs: [wgpu::BindGroup; 2],
    composite_inputs: [wgpu::BindGroup; 2],
    uniform_buffer: wgpu::Buffer,
    uniform_group: wgpu::BindGroup,
    particle_buffer: wgpu::Buffer,
    upload: Vec<u8>,
    particle_count: u32,
    size: [u32; 2],
    bounds: Rectangle,
    current: AtomicUsize,
    update_pending: AtomicBool,
    last_frame: Instant,
    generation: AtomicU64,
    preferences: ArcSwap<DisplayConfiguration>,
    prepared_generation: u64,
    prepared_preferences: Arc<DisplayConfiguration>,
    resize_source: Option<wgpu::BindGroup>,
    resize_pending: AtomicBool,
}

/// One immutable source identity and optional benchmark-only native pass timestamps.
#[derive(Clone, Copy)]
struct RenderConfiguration<'a> {
    generation: u64,
    preferences: &'a Arc<DisplayConfiguration>,
    #[cfg(feature = "render-benchmark")]
    timestamps: Option<&'a wgpu::QuerySet>,
}

/// One independently sampled glow target. Additive upsampling never samples the active attachment.
struct BloomLevel {
    target: wgpu::TextureView,
    input: wgpu::BindGroup,
}

impl Spectrogram {
    /// Starts the bounded worker and leaves all GPU allocation to Iced's active renderer.
    ///
    /// # Errors
    /// Returns the worker creation error, including an already-owned analysis consumer.
    pub fn new(shared: Arc<SharedState>) -> Result<Self, std::io::Error> {
        let worker = Arc::new(AnalysisWorker::new(Arc::clone(&shared))?);
        let scratch = Arc::new(Mutex::new(Vec::with_capacity(MAX_PARTICLES)));
        Ok(Self {
            worker: Arc::clone(&worker),
            program: SpectrogramProgram {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                pending: Arc::new(Mutex::new(PendingParticles {
                    points: Vec::with_capacity(MAX_PARTICLES),
                    generation: shared.analysis_generation(),
                    preferences: shared.display_preferences_snapshot(),
                })),
                shared,
                worker: Arc::downgrade(&worker),
                scratch,
                rendered_frames: Arc::new(AtomicU64::new(0)),
                frame_telemetry: None,
            },
        })
    }

    /// Returns a GUI-bridge shutdown handle that does not borrow this spectrogram or its editor state.
    ///
    /// Retain it outside the Iced program so editor removal can join analysis during an active GUI poll.
    /// Call its shutdown only off the audio thread. Dropping this spectrogram also joins the worker.
    #[must_use]
    pub fn shutdown_handle(&self) -> AnalysisShutdown {
        self.worker.shutdown_handle()
    }

    /// Exercises the same frame-local drain without a native window in analysis handoff tests.
    #[cfg(test)]
    pub fn tick(&self) -> bool {
        self.program.drain_particles();
        true
    }

    /// Attaches opt-in native encoding telemetry before creating any cached shader view.
    /// Only the editor owns its storage, and neither analysis nor audio receives this weak reference.
    pub(crate) fn set_frame_telemetry(
        &mut self,
        samples: Weak<Mutex<crate::editor::editor_render_telemetry::FrameSamples>>,
    ) {
        self.program.frame_telemetry = Some(samples);
    }

    /// Reads the shared worker status without treating missing observations as a processing failure.
    #[must_use]
    pub fn status(&self) -> AnalysisStatus {
        self.program.shared.analysis_status()
    }

    /// Counts completed command encoding, without claiming GPU completion or display presentation.
    #[must_use]
    pub fn rendered_frame_count(&self) -> u64 {
        self.program.rendered_frames.load(Ordering::Relaxed)
    }

    /// Returns a real Iced shader widget. The surrounding editor owns axes, labels, and refresh scheduling.
    pub fn view<'a, Message: 'a>(&'a self) -> Element<'a, Message> {
        Shader::new(self.program.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

impl Drop for Spectrogram {
    /// Releases bounded particle storage even if the upstream window shell retains its final widget cache.
    /// This owner is destroyed on the editor thread.
    /// Audio never accesses this mutex or vector.
    fn drop(&mut self) {
        let mut pending = self
            .program
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.points = Vec::new();
        drop(pending);
        *self
            .program
            .scratch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Vec::new();
    }
}

#[cfg(feature = "render-benchmark")]
impl BenchmarkRenderer {
    /// Allocates the actual widget resources at the same bounded physical dimensions as production.
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        physical_size: [u32; 2],
        scale: f32,
        preferences: DisplayPreferences,
    ) -> Self {
        let pipeline = SpectrogramPipeline::new(device, queue, format);
        let size = physical_size.map(|dimension| {
            dimension
                .min(device.limits().max_texture_dimension_2d)
                .min(MAX_TEXTURE_DIMENSION)
        });
        let configuration = DisplayConfiguration::new(preferences)
            .expect("benchmark preferences are validated before GPU initialization");
        let mut history =
            GpuHistory::new_configuration(device, &pipeline, Weak::new(), 0, Arc::new(configuration), size);
        history.bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: physical_size[0] as f32,
            height: physical_size[1] as f32,
        };
        Self {
            pipeline,
            history,
            scale,
        }
    }

    /// Serializes already validated normalized attributes without widening the DSP particle API.
    pub(crate) fn prepare(&mut self, particles: &[[f32; PARTICLE_ATTRIBUTES]]) {
        self.history.upload.clear();
        for attributes in particles {
            for value in attributes {
                self.history.upload.extend_from_slice(&value.to_ne_bytes());
            }
        }
        self.history.particle_count = particles.len() as u32;
    }

    /// Uploads instances and production uniform arithmetic with a benchmark-only explicit elapsed step.
    pub(crate) fn upload(&mut self, queue: &wgpu::Queue, elapsed_seconds: f32) {
        let history = &mut self.history;
        let preferences = &history.prepared_preferences;
        history.solid_rendering = preferences.solid_rendering;
        if !history.upload.is_empty() {
            queue.write_buffer(&history.particle_buffer, 0, &history.upload);
        }
        let [width, height] = history.size;
        let parameters = [
            width as f32,
            height as f32,
            persistence_fade(elapsed_seconds, preferences.persistence_seconds),
            f32::from(self.pipeline.encode_output),
            self.scale,
            f32::from(preferences.solid_rendering),
            0.0,
            0.0,
        ];
        let mut bytes = [0_u8; UNIFORM_BYTES as usize];
        for (destination, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(parameters) {
            destination.copy_from_slice(&value.to_ne_bytes());
        }
        queue.write_buffer(&history.uniform_buffer, 0, &bytes);
        history.update_pending.store(true, Ordering::Release);
    }

    /// Encodes the production fade, particle, bloom, solid-field, and composite passes without pixel readback.
    pub(crate) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        output_size: [u32; 2],
        timestamps: Option<&wgpu::QuerySet>,
    ) {
        self.history.render_configuration(
            &self.pipeline,
            encoder,
            target,
            &Rectangle {
                x: 0,
                y: 0,
                width: output_size[0],
                height: output_size[1],
            },
            RenderConfiguration {
                generation: 0,
                preferences: &self.history.prepared_preferences,
                timestamps,
            },
        );
    }

    /// Reports actual production target sizes rather than inferring them from requested logical dimensions.
    pub(crate) fn target_sizes(&self) -> crate::render_benchmark::TargetSizes {
        crate::render_benchmark::TargetSizes {
            accumulation: self.history.size,
            bloom: bloom_sizes(self.history.size),
            solid_field: solid_field_size(self.history.size),
        }
    }
}

impl PendingParticles {
    /// Retains compatible particles at their original energy and discards only discontinuous projection epochs.
    fn synchronize(&mut self, generation: u64, preferences: &Arc<DisplayConfiguration>) {
        if self.generation != generation || !self.preferences.analysis_matches(preferences) {
            self.points.clear();
        }
        self.generation = generation;
        self.preferences = Arc::clone(preferences);
    }
}

impl std::fmt::Debug for SpectrogramProgram {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SpectrogramProgram")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl SpectrogramProgram {
    /// Consumes completed analysis directly on the UI redraw path without rebuilding the application view.
    fn drain_particles(&self) {
        let Some(worker) = self.worker.upgrade() else { return };
        worker.wake();
        let mut scratch = self.scratch.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let update = worker.drain_batch(&mut scratch);
        let generation = self.shared.analysis_generation();
        let preferences = self.shared.display_preferences_snapshot();
        let mut pending = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.synchronize(generation, &preferences);
        if update.matches(generation, &preferences) {
            if pending.points.len() + scratch.len() > MAX_PARTICLES {
                pending.points.clear();
            }
            pending.points.extend(scratch.iter().take(MAX_PARTICLES).copied());
        }
    }
}

impl<Message> shader::Program<Message> for SpectrogramProgram {
    type State = ();
    type Primitive = SpectrogramPrimitive;

    /// Drains current analysis on a native redraw without publishing an application message or relaying layout.
    fn update(
        &self,
        _state: &mut Self::State,
        event: &iced_baseview::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        if matches!(
            event,
            iced_baseview::Event::Window(iced_baseview::window::Event::RedrawRequested(_))
        ) {
            if let Some(samples) = self.frame_telemetry.as_ref().and_then(Weak::upgrade) {
                samples
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .sweep(&self.shared);
            }
            self.drain_particles();
            return Some(shader::Action::request_redraw());
        }
        None
    }

    /// Publishes the stable GPU input identity without copying particle batches into the widget tree.
    fn draw(&self, _state: &Self::State, _cursor: mouse::Cursor, _bounds: Rectangle) -> Self::Primitive {
        SpectrogramPrimitive { program: self.clone() }
    }
}

impl shader::Primitive for SpectrogramPrimitive {
    type Pipeline = SpectrogramPipeline;

    /// Uploads bounded instance attributes and uniforms. No pixels are generated or transferred by the CPU.
    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        let scale = viewport.scale_factor();
        let physical_bounds = physical_plot_bounds(*bounds, scale);
        let Some(size) = target_size(physical_bounds, device.limits().max_texture_dimension_2d) else {
            pipeline.widgets.remove(&self.program.id);
            pipeline.failed_targets.remove(&self.program.id);
            return;
        };
        let encode_output = pipeline.encode_output;
        let Some(history) = self.sized_history(pipeline, device, size) else {
            return;
        };
        history.bounds = physical_bounds;
        let prepared_generation = self.program.shared.analysis_generation();
        let preferences = self.program.shared.display_preferences_snapshot();
        if prepared_generation != self.program.shared.analysis_generation()
            || !preferences.analysis_matches(&self.program.shared.display_preferences_snapshot())
        {
            return;
        }
        history.prepared_generation = prepared_generation;
        history.prepared_preferences = Arc::clone(&preferences);
        history.solid_rendering = preferences.solid_rendering;
        history.upload.clear();
        if !history.resize_pending.load(Ordering::Acquire) {
            history.resize_source = None;
        }
        {
            let mut pending = self
                .program
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.synchronize(history.prepared_generation, &history.prepared_preferences);
            for point in pending.points.drain(..).take(MAX_PARTICLES) {
                if let Some(attributes) = particle_attributes(point) {
                    for value in attributes {
                        history.upload.extend_from_slice(&value.to_ne_bytes());
                    }
                }
            }
        }
        history.particle_count = (history.upload.len() as u64 / PARTICLE_STRIDE) as u32;
        if !history.upload.is_empty() {
            queue.write_buffer(&history.particle_buffer, 0, &history.upload);
        }
        let now = Instant::now();
        let fade = persistence_fade(
            now.saturating_duration_since(history.last_frame).as_secs_f32(),
            preferences.persistence_seconds,
        );
        history.last_frame = now;
        let [width, height] = size;
        let parameters = [
            width as f32,
            height as f32,
            fade,
            f32::from(encode_output),
            scale,
            f32::from(preferences.solid_rendering),
            0.0,
            0.0,
        ];
        let mut bytes = [0_u8; UNIFORM_BYTES as usize];
        for (destination, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(parameters) {
            destination.copy_from_slice(&value.to_ne_bytes());
        }
        queue.write_buffer(&history.uniform_buffer, 0, &bytes);
        history.update_pending.store(true, Ordering::Release);
    }

    /// Encodes fade, additive Gaussian instances, bloom, and clipped composition into Iced's command encoder.
    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        self.render_configuration(
            pipeline,
            encoder,
            target,
            clip_bounds,
            (
                self.program.shared.analysis_generation(),
                self.program.shared.display_preferences_snapshot(),
            ),
        );
    }
}

impl SpectrogramPrimitive {
    /// Returns this widget's history at the given physical size, carrying its energy over from another size.
    /// Returns nothing while the device refuses that size, and does not ask it again until the size changes.
    fn sized_history<'a>(
        &self,
        pipeline: &'a mut SpectrogramPipeline,
        device: &wgpu::Device,
        size: [u32; 2],
    ) -> Option<&'a mut GpuHistory> {
        if pipeline
            .failed_targets
            .get(&self.program.id)
            .is_some_and(|failed| failed.size == size)
        {
            return None;
        }
        let replace = pipeline
            .widgets
            .get(&self.program.id)
            .is_none_or(|history| history.size != size);
        if replace {
            pipeline.failed_targets.remove(&self.program.id);
            let Some(mut history) = GpuHistory::new(device, pipeline, &self.program, size) else {
                // The old targets have the wrong size, and releasing them leaves more memory for the next attempt.
                pipeline.widgets.remove(&self.program.id);
                pipeline.failed_targets.insert(
                    self.program.id,
                    FailedTargets {
                        owner: Arc::downgrade(&self.program.pending),
                        size,
                    },
                );
                return None;
            };
            if let Some(previous) = pipeline.widgets.remove(&self.program.id)
                && previous.configuration_matches(
                    self.program.shared.analysis_generation(),
                    &self.program.shared.display_preferences_snapshot(),
                )
            {
                let current = previous.current.load(Ordering::Acquire);
                if let Some(source) = previous.accumulation.get(current) {
                    history.resize_source = if previous.resize_pending.load(Ordering::Acquire) {
                        previous.resize_source.clone()
                    } else {
                        Some(texture_group(device, pipeline, source, source, source))
                    };
                    history.resize_pending.store(true, Ordering::Release);
                    history
                        .generation
                        .store(previous.generation.load(Ordering::Acquire), Ordering::Release);
                    history.preferences.store(previous.preferences.load_full());
                    history.last_frame = previous.last_frame;
                }
            }
            pipeline.widgets.insert(self.program.id, history);
        }
        pipeline.widgets.get_mut(&self.program.id)
    }

    /// Encodes only work matching the render-time source and immutable projection identity.
    /// Keeping the sampled pair explicit permits deterministic tests of publication before source invalidation.
    fn render_configuration(
        &self,
        pipeline: &SpectrogramPipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        (generation, preferences): (u64, Arc<DisplayConfiguration>),
    ) {
        let Some(history) = pipeline.widgets.get(&self.program.id) else {
            return;
        };
        let telemetry_started = self.program.frame_telemetry.as_ref().map(|_| Instant::now());
        if history.render_configuration(
            pipeline,
            encoder,
            target,
            clip_bounds,
            RenderConfiguration {
                generation,
                preferences: &preferences,
                #[cfg(feature = "render-benchmark")]
                timestamps: None,
            },
        ) {
            let successful_frames = self.program.rendered_frames.fetch_add(1, Ordering::Relaxed) + 1;
            if let (Some(samples), Some(started)) = (
                self.program.frame_telemetry.as_ref().and_then(Weak::upgrade),
                telemetry_started,
            ) {
                samples
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .observe(started, successful_frames, history.size);
            }
        }
    }
}

impl shader::Pipeline for SpectrogramPipeline {
    /// Creates portable wgpu pipelines on Iced's existing device, including its native Metal device on macOS.
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ImageControl parameters layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
                },
                count: None,
            }],
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ImageControl textures layout"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                texture_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ImageControl spectrogram layout"),
            bind_group_layouts: &[&uniform_layout, &texture_layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ImageControl spatial spectrogram"),
            source: wgpu::ShaderSource::Wgsl(include_str!("spectrogram.wgsl").into()),
        });
        let fade = render_pipeline(device, &layout, &module, "fade_fragment", ENERGY_FORMAT, false);
        let resample = render_pipeline(device, &layout, &module, "resample_fragment", ENERGY_FORMAT, false);
        let particles = render_pipeline(device, &layout, &module, "particle_fragment", ENERGY_FORMAT, true);
        let downsample = render_pipeline(device, &layout, &module, "downsample_fragment", ENERGY_FORMAT, false);
        let upsample = render_pipeline(device, &layout, &module, "upsample_fragment", ENERGY_FORMAT, false);
        let composite = render_pipeline(device, &layout, &module, "composite_fragment", format, false);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ImageControl linear clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        Self {
            uniform_layout,
            texture_layout,
            sampler,
            fade,
            resample,
            particles,
            downsample,
            upsample,
            composite,
            encode_output: !format.is_srgb(),
            widgets: HashMap::new(),
            failed_targets: HashMap::new(),
        }
    }

    /// Releases closed widgets' histories even when the host keeps its Iced renderer alive.
    fn trim(&mut self) {
        self.widgets.retain(|_, history| history.owner.strong_count() > 0);
        self.failed_targets.retain(|_, failed| failed.owner.strong_count() > 0);
    }
}

impl GpuHistory {
    /// Encodes the production pass sequence against an explicit immutable configuration.
    fn render_configuration(
        &self,
        pipeline: &SpectrogramPipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        configuration: RenderConfiguration<'_>,
    ) -> bool {
        let RenderConfiguration {
            generation,
            preferences,
            #[cfg(feature = "render-benchmark")]
            timestamps,
        } = configuration;
        let history = self;
        if !history.configuration_matches(generation, preferences) {
            history.clear(encoder);
            history.generation.store(generation, Ordering::Release);
            history.preferences.store(Arc::clone(preferences));
            history.resize_pending.store(false, Ordering::Release);
        }
        if history.update_pending.swap(false, Ordering::AcqRel) && history.prepared_matches(generation, preferences) {
            let source = history.current.load(Ordering::Acquire);
            if history.resize_pending.swap(false, Ordering::AcqRel)
                && let (Some(input), Some(output)) = (&history.resize_source, history.accumulation.get(source))
            {
                let mut pass = begin_pass(encoder, output, "ImageControl resize resample", true);
                pass.set_pipeline(&pipeline.resample);
                pass.set_bind_group(0, &history.uniform_group, &[]);
                pass.set_bind_group(1, input, &[]);
                pass.draw(0..3, 0..1);
            }
            let destination = 1 - source;
            if let (Some(input), Some(output)) = (
                history.accumulation_inputs.get(source),
                history.accumulation.get(destination),
            ) {
                {
                    #[cfg(feature = "render-benchmark")]
                    let timestamp_writes = timestamps.map(|query_set| wgpu::RenderPassTimestampWrites {
                        query_set,
                        beginning_of_pass_write_index: Some(0),
                        end_of_pass_write_index: None,
                    });
                    #[cfg(not(feature = "render-benchmark"))]
                    let timestamp_writes = None;
                    let mut pass = begin_pass_with_timestamps(
                        encoder,
                        output,
                        "ImageControl fade and particles",
                        true,
                        timestamp_writes,
                    );
                    pass.set_bind_group(0, &history.uniform_group, &[]);
                    pass.set_bind_group(1, input, &[]);
                    pass.set_pipeline(&pipeline.fade);
                    pass.draw(0..3, 0..1);
                    if history.particle_count > 0 {
                        pass.set_pipeline(&pipeline.particles);
                        pass.set_vertex_buffer(0, history.particle_buffer.slice(..));
                        pass.draw(0..6, 0..history.particle_count);
                    }
                }
                if let Some(input) = history.accumulation_inputs.get(destination) {
                    history.draw_bloom(pipeline, encoder, input);
                }
                history.current.store(destination, Ordering::Release);
            }
        }
        let Some(input) = history.composite_inputs.get(history.current.load(Ordering::Acquire)) else {
            return false;
        };
        if clip_bounds.width == 0 || clip_bounds.height == 0 {
            return false;
        }
        #[cfg(feature = "render-benchmark")]
        let timestamp_writes = timestamps.map(|query_set| wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: None,
            end_of_pass_write_index: Some(1),
        });
        #[cfg(not(feature = "render-benchmark"))]
        let timestamp_writes = None;
        let mut pass = begin_pass_with_timestamps(encoder, target, "ImageControl composite", false, timestamp_writes);
        pass.set_pipeline(&pipeline.composite);
        pass.set_bind_group(0, &history.uniform_group, &[]);
        pass.set_bind_group(1, input, &[]);
        pass.set_viewport(
            history.bounds.x,
            history.bounds.y,
            history.bounds.width,
            history.bounds.height,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(clip_bounds.x, clip_bounds.y, clip_bounds.width, clip_bounds.height);
        pass.draw(0..3, 0..1);
        drop(pass);
        true
    }
}

impl GpuHistory {
    /// Allocates bounded persistent float targets and reusable upload buffers off the audio thread.
    /// Returns nothing when the device refuses any of them, such as when it is out of memory.
    fn new(
        device: &wgpu::Device,
        pipeline: &SpectrogramPipeline,
        program: &SpectrogramProgram,
        size: [u32; 2],
    ) -> Option<Self> {
        without_device_errors(device, || {
            Self::new_configuration(
                device,
                pipeline,
                Arc::downgrade(&program.pending),
                program.shared.analysis_generation(),
                program.shared.display_preferences_snapshot(),
                size,
            )
        })
    }

    /// Allocates the same history for an explicit owner and configuration without constructing audio DSP.
    fn new_configuration(
        device: &wgpu::Device,
        pipeline: &SpectrogramPipeline,
        owner: Weak<Mutex<PendingParticles>>,
        generation: u64,
        preferences: Arc<DisplayConfiguration>,
        size: [u32; 2],
    ) -> Self {
        let accumulation = [energy_target(device, size), energy_target(device, size)];
        let bloom = bloom_sizes(size).map(|size| {
            let target = energy_target(device, size);
            let input = texture_group(device, pipeline, &target, &target, &target);
            BloomLevel { target, input }
        });
        let solid_field = energy_target(device, solid_field_size(size));
        // Every texture in an intermediate group is its source, never the active attachment.
        // Binding unused textures to an output still creates a wgpu feedback hazard.
        let accumulation_inputs = accumulation
            .each_ref()
            .map(|view| texture_group(device, pipeline, view, view, view));
        let [first_bloom, ..] = &bloom;
        let composite_inputs = accumulation
            .each_ref()
            .map(|view| texture_group(device, pipeline, view, &first_bloom.target, &solid_field));
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ImageControl parameters"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ImageControl parameters"),
            layout: &pipeline.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        let particle_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ImageControl bounded particle instances"),
            size: MAX_PARTICLES as u64 * PARTICLE_STRIDE,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            owner,
            accumulation,
            bloom,
            solid_field,
            solid_rendering: false,
            accumulation_inputs,
            composite_inputs,
            uniform_buffer,
            uniform_group,
            particle_buffer,
            upload: Vec::with_capacity(MAX_PARTICLES * PARTICLE_STRIDE as usize),
            particle_count: 0,
            size,
            bounds: Rectangle::default(),
            current: AtomicUsize::new(0),
            update_pending: AtomicBool::new(false),
            last_frame: Instant::now(),
            generation: AtomicU64::new(u64::MAX),
            preferences: ArcSwap::from(Arc::clone(&preferences)),
            prepared_generation: generation,
            prepared_preferences: preferences,
            resize_source: None,
            resize_pending: AtomicBool::new(false),
        }
    }

    /// Checks stream and projection epochs, allowing compatible edits to preserve accumulated linear energy.
    fn configuration_matches(&self, generation: u64, preferences: &Arc<DisplayConfiguration>) -> bool {
        self.generation.load(Ordering::Acquire) == generation && self.preferences.load().analysis_matches(preferences)
    }

    /// Rejects incompatible uploads even before source invalidation, without discarding compatible in-flight energy.
    fn prepared_matches(&self, generation: u64, preferences: &Arc<DisplayConfiguration>) -> bool {
        self.prepared_generation == generation && self.prepared_preferences.analysis_matches(preferences)
    }

    /// Rebuilds every glow level before adding the smaller levels back into their larger neighbors.
    /// Each pass samples a different texture from its attachment, including at one-pixel sizes.
    fn draw_bloom(
        &self,
        pipeline: &SpectrogramPipeline,
        encoder: &mut wgpu::CommandEncoder,
        accumulation: &wgpu::BindGroup,
    ) {
        let mut source = accumulation;
        for level in &self.bloom {
            let mut pass = begin_pass(encoder, &level.target, "ImageControl bloom downsample", true);
            pass.set_pipeline(&pipeline.downsample);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_bind_group(1, source, &[]);
            pass.draw(0..3, 0..1);
            source = &level.input;
        }
        // Preserve only the quarter-size level's own blur. Additive upsampling must not alter density.
        if self.solid_rendering
            && let Some(field_level) = self.bloom.get(SOLID_FIELD_LEVEL)
        {
            let mut pass = begin_pass(encoder, &self.solid_field, "ImageControl solid density copy", true);
            pass.set_pipeline(&pipeline.resample);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_bind_group(1, &field_level.input, &[]);
            pass.draw(0..3, 0..1);
        }
        for pair in self.bloom.windows(2).rev() {
            let [larger, smaller] = pair else {
                continue;
            };
            let mut pass = begin_pass(encoder, &larger.target, "ImageControl bloom additive upsample", false);
            pass.set_pipeline(&pipeline.upsample);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_bind_group(1, &smaller.input, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Clears both ping-pong images and every bloom level even when the invalidating frame contains no particles.
    fn clear(&self, encoder: &mut wgpu::CommandEncoder) {
        for target in &self.accumulation {
            drop(begin_pass(encoder, target, "ImageControl generation clear", true));
        }
        for level in &self.bloom {
            drop(begin_pass(encoder, &level.target, "ImageControl bloom clear", true));
        }
        drop(begin_pass(
            encoder,
            &self.solid_field,
            "ImageControl solid density clear",
            true,
        ));
        self.current.store(0, Ordering::Release);
    }
}

/// Validates only instance attributes, never rasterizes observations on the CPU.
fn particle_attributes(point: SpatialParticle) -> Option<[f32; PARTICLE_ATTRIBUTES]> {
    let [x, y] = point.position();
    let [red, green, blue] = point.color();
    let spread = point.spread();
    let size = point.size();
    let emphasis = point.emphasis();
    let haze = point.haze();
    let values = [x, y, spread, red, green, blue, size, emphasis, haze];
    (values.iter().all(|value| value.is_finite())
        && [x, y, emphasis, haze].iter().all(|value| (0.0..=1.0).contains(value))
        && [spread, red, green, blue, size].iter().all(|value| *value >= 0.0))
    .then_some(values)
}

/// Encloses the logical plot in physical pixels exactly as the reference's smallest integer container.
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

/// Rejects empty or non-finite layout and bounds GPU allocation independently of window dimensions.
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

/// Matches the reference's five successively halved targets, using floor division even for odd plot sizes.
fn bloom_sizes(mut size: [u32; 2]) -> [[u32; 2]; BLOOM_LEVEL_COUNT] {
    std::array::from_fn(|_| {
        size = size.map(|dimension| (dimension / 2).max(1));
        size
    })
}

/// Retains the quarter-size field even when floor-halving reaches the one-pixel minimum.
fn solid_field_size(size: [u32; 2]) -> [u32; 2] {
    bloom_sizes(size).get(SOLID_FIELD_LEVEL).copied().unwrap_or([1; 2])
}

/// Uses the reference's capped wall-clock step and exponential persistence, independent of ordinary refresh frequency.
fn persistence_fade(elapsed: f32, persistence_seconds: f32) -> f32 {
    (-elapsed.clamp(0.0, MAX_REFRESH_STEP_SECONDS) / persistence_seconds.clamp(0.05, 3.0)).exp()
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

/// Makes one float texture view. wgpu retains its texture through the view and clears first use safely.
fn energy_target(device: &wgpu::Device, size: [u32; 2]) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("ImageControl persistent energy"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ENERGY_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Binds sampled targets independently of the output attachment to avoid texture feedback hazards.
fn texture_group(
    device: &wgpu::Device,
    pipeline: &SpectrogramPipeline,
    source: &wgpu::TextureView,
    bloom: &wgpu::TextureView,
    field: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ImageControl sampled energy"),
        layout: &pipeline.texture_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(bloom),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(field),
            },
        ],
    })
}

/// Creates one pass pipeline with a shared resource layout and optional additive instance blending.
fn render_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    fragment: &str,
    format: wgpu::TextureFormat,
    particles: bool,
) -> wgpu::RenderPipeline {
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32,
        2 => Float32x3,
        3 => Float32,
        4 => Float32,
        5 => Float32
    ];
    let buffers = [wgpu::VertexBufferLayout {
        array_stride: PARTICLE_STRIDE,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &attributes,
    }];
    let additive = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(if particles { "particle_vertex" } else { "screen_vertex" }),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: if particles { &buffers } else { &[] },
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: if particles || fragment == "upsample_fragment" {
                    Some(wgpu::BlendState {
                        color: additive,
                        alpha: additive,
                    })
                } else if fragment == "composite_fragment" {
                    Some(wgpu::BlendState::ALPHA_BLENDING)
                } else {
                    None
                },
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview: None,
        cache: None,
    })
}

/// Starts a private GPU pass while preserving Iced's existing target pixels for final composition.
fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &'a wgpu::TextureView,
    label: &'a str,
    clear: bool,
) -> wgpu::RenderPass<'a> {
    begin_pass_with_timestamps(encoder, target, label, clear, None)
}

/// Creates the same production pass with optional benchmark-only timestamps at native render-stage boundaries.
fn begin_pass_with_timestamps<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &'a wgpu::TextureView,
    label: &'a str,
    clear: bool,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'a>>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if clear {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        timestamp_writes,
        ..wgpu::RenderPassDescriptor::default()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use iced_baseview::futures::executor::block_on;
    use iced_baseview::widget::shader::{Pipeline, Primitive, Viewport};
    use iced_baseview::{Rectangle, Size, wgpu};
    use image_control_dsp::{
        ColorMode, DisplaySettings, FrequencyScale, Imager, ParticleBuilder, SpectralFrameInfo, SpectralPoint,
    };

    use super::{Spectrogram, SpectrogramPipeline, SpectrogramPrimitive, energy_target, persistence_fade, target_size};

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
    fn closing_owner_releases_particles_even_if_a_widget_cache_survives() {
        let imager = image_control_dsp::Imager::new();
        let spectrogram = super::Spectrogram::new(imager.shared()).expect("analysis worker");
        let cached = spectrogram.program.clone();
        assert!(cached.pending.lock().expect("pending").points.capacity() >= super::MAX_PARTICLES);
        drop(spectrogram);
        assert_eq!(cached.pending.lock().expect("pending").points.capacity(), 0);
        let reopened = super::Spectrogram::new(imager.shared()).expect("previous worker released ownership");
        drop(reopened);
    }

    #[test]
    fn external_shutdown_allows_reopening_before_retained_spectrogram_is_dropped() {
        let imager = image_control_dsp::Imager::new();
        let spectrogram = super::Spectrogram::new(imager.shared()).expect("analysis worker");
        let shutdown = spectrogram.shutdown_handle();
        shutdown.shutdown();
        let reopened = super::Spectrogram::new(imager.shared()).expect("external shutdown joined worker");
        drop(spectrogram);
        shutdown.shutdown();
        assert!(
            super::Spectrogram::new(imager.shared()).is_err(),
            "replacement retains ownership"
        );
        drop(reopened);
        assert!(super::Spectrogram::new(imager.shared()).is_ok());
    }

    /// Requests the real platform backend used by the embedded renderer, without a presentation surface.
    pub(super) fn native_device() -> (iced_baseview::wgpu::Device, iced_baseview::wgpu::Queue) {
        native_device_with_limits(wgpu::Limits::default())
    }

    /// Requests the real platform backend with the given limits, which wgpu enforces for every resource.
    fn native_device_with_limits(
        required_limits: wgpu::Limits,
    ) -> (iced_baseview::wgpu::Device, iced_baseview::wgpu::Queue) {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: if cfg!(target_os = "macos") {
                wgpu::Backends::METAL
            } else {
                wgpu::Backends::DX12
            },
            ..wgpu::InstanceDescriptor::default()
        });
        let adapter =
            block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("native GPU adapter");
        block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits,
            ..wgpu::DeviceDescriptor::default()
        }))
        .expect("native GPU device")
    }

    /// Exercises invalidation after upload and empty-batch clears using the production render path.
    fn check_gpu_generations(
        device: &iced_baseview::wgpu::Device,
        queue: &iced_baseview::wgpu::Queue,
        pipeline: &mut super::SpectrogramPipeline,
        spectrogram: &super::Spectrogram,
        point: image_control_dsp::SpatialParticle,
    ) {
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 380.0,
            height: 200.0,
        };
        let clip = Rectangle {
            x: 0,
            y: 0,
            width: 380,
            height: 200,
        };
        let viewport = Viewport::with_physical_size(Size::new(512, 256), 1.0);
        let target = super::energy_target(device, [512, 256]);
        let primitive = super::SpectrogramPrimitive {
            program: spectrogram.program.clone(),
        };
        let shared = &spectrogram.program.shared;
        let previous_generation = shared.analysis_generation();
        shared.set_analysis_tap(image_control_dsp::AnalysisTap::Pre);
        assert_ne!(previous_generation, shared.analysis_generation());
        {
            let mut pending = spectrogram.program.pending.lock().expect("pending");
            pending.generation = previous_generation;
            pending.points.push(point);
        }
        primitive.prepare(pipeline, device, queue, &bounds, &viewport);
        let history = pipeline.widgets.get(&spectrogram.program.id).expect("history");
        assert_eq!(history.particle_count, 0, "stale batch is discarded before upload");
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        primitive.render(pipeline, &mut encoder, &target, &clip);
        assert_eq!(
            history.generation.load(super::Ordering::Acquire),
            shared.analysis_generation(),
            "empty generation clears GPU targets"
        );
        let submission = queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .expect("generation clear passes");
        {
            let mut pending = spectrogram.program.pending.lock().expect("pending");
            pending.generation = shared.analysis_generation();
            pending.preferences = shared.display_preferences_snapshot();
            pending.points.push(point);
        }
        primitive.prepare(pipeline, device, queue, &bounds, &viewport);
        assert!(
            pipeline
                .widgets
                .get(&spectrogram.program.id)
                .expect("history")
                .particle_count
                > 0
        );
        shared.set_analysis_tap(image_control_dsp::AnalysisTap::Post);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        primitive.render(pipeline, &mut encoder, &target, &clip);
        let submission = queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .expect("generation change between prepare and render");
        assert_ne!(
            pipeline
                .widgets
                .get(&spectrogram.program.id)
                .expect("history")
                .prepared_generation,
            shared.analysis_generation()
        );
    }

    /// Executes a second widget's complete pass sequence and releases only its independent cached resources.
    fn check_independent_gpu_history(
        device: &iced_baseview::wgpu::Device,
        queue: &iced_baseview::wgpu::Queue,
        pipeline: &mut super::SpectrogramPipeline,
    ) {
        let imager = image_control_dsp::Imager::new();
        let spectrogram = super::Spectrogram::new(imager.shared()).expect("independent analysis worker");
        let primitive = super::SpectrogramPrimitive {
            program: spectrogram.program.clone(),
        };
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let clip = Rectangle {
            x: 0,
            y: 0,
            width: 100,
            height: 50,
        };
        let viewport = Viewport::with_physical_size(Size::new(100, 50), 1.0);
        primitive.prepare(pipeline, device, queue, &bounds, &viewport);
        assert_eq!(pipeline.widgets.len(), 2);
        let target = super::energy_target(device, [100, 50]);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        primitive.render(pipeline, &mut encoder, &target, &clip);
        let submission = queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .expect("independent GPU view completion");
        drop(primitive);
        drop(spectrogram);
        pipeline.trim();
        assert_eq!(
            pipeline.widgets.len(),
            1,
            "closed widgets release only their own cached targets"
        );
    }

    #[test]
    fn failed_target_allocation_leaves_the_editor_running_and_retries_at_another_size() {
        // The particle buffer of a history exceeds this limit, so its allocation fails inside wgpu.
        let (device, queue) = native_device_with_limits(wgpu::Limits {
            max_buffer_size: 1 << 20,
            ..wgpu::Limits::default()
        });
        let mut pipeline = SpectrogramPipeline::new(&device, &queue, wgpu::TextureFormat::Rgba16Float);
        let spectrogram = Spectrogram::new(Imager::new().shared()).expect("analysis worker");
        let primitive = SpectrogramPrimitive {
            program: spectrogram.program.clone(),
        };
        let viewport = Viewport::with_physical_size(Size::new(512, 256), 1.0);
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 200.0,
        };
        primitive.prepare(&mut pipeline, &device, &queue, &bounds, &viewport);
        assert!(pipeline.widgets.is_empty(), "a refused history is not kept");
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let target = energy_target(&device, [512, 256]);
        let clip = Rectangle {
            x: 0,
            y: 0,
            width: 400,
            height: 200,
        };
        primitive.render(&pipeline, &mut encoder, &target, &clip);
        queue.submit([encoder.finish()]);

        // A device with room for the history stands in for memory that became available.
        let (device, queue) = native_device();
        let failed_targets = pipeline.failed_targets;
        let mut pipeline = SpectrogramPipeline::new(&device, &queue, wgpu::TextureFormat::Rgba16Float);
        pipeline.failed_targets = failed_targets;
        primitive.prepare(&mut pipeline, &device, &queue, &bounds, &viewport);
        assert!(
            pipeline.widgets.is_empty(),
            "the refused size is not retried every frame"
        );
        let resized = Rectangle { width: 380.0, ..bounds };
        primitive.prepare(&mut pipeline, &device, &queue, &resized, &viewport);
        assert_eq!(pipeline.widgets.len(), 1, "another size allocates again");
        primitive.prepare(&mut pipeline, &device, &queue, &bounds, &viewport);
        assert_eq!(
            pipeline
                .widgets
                .get(&spectrogram.program.id)
                .map(|history| history.size),
            Some([400, 200]),
            "a successful allocation forgets the refused size"
        );
    }

    /// Exercises the actual wgpu shader and passes with real worker observations, without pixel readback.
    #[test]
    fn native_gpu_executes_particles_fade_bloom_resize_and_separate_histories() {
        let (device, queue) = native_device();
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut pipeline = SpectrogramPipeline::new(&device, &queue, wgpu::TextureFormat::Rgba16Float);
        let mut imager = Imager::new();
        assert!(imager.prepare(48_000.0));
        let spectrogram = Spectrogram::new(imager.shared()).expect("analysis worker");
        imager.begin_block();
        for index in 0..8192 {
            let sine = (std::f32::consts::TAU * 750.0 * index as f32 / 48_000.0).sin() * 0.5;
            let _ = imager.process_frame([sine, sine]);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while spectrogram.program.pending.lock().expect("pending").points.is_empty() && Instant::now() < deadline {
            spectrogram.tick();
            std::thread::yield_now();
        }
        assert!(
            !spectrogram.program.pending.lock().expect("pending").points.is_empty(),
            "worker observations"
        );
        let point = *spectrogram
            .program
            .pending
            .lock()
            .expect("pending")
            .points
            .first()
            .expect("observation");
        let primitive = SpectrogramPrimitive {
            program: spectrogram.program.clone(),
        };
        let target = energy_target(&device, [512, 256]);
        let viewport = Viewport::with_physical_size(Size::new(512, 256), 1.0);
        let bounds = Rectangle {
            x: 10.0,
            y: 20.0,
            width: 400.0,
            height: 200.0,
        };
        let clip = Rectangle {
            x: 10,
            y: 20,
            width: 400,
            height: 200,
        };
        for frame in 0..3 {
            let bounds = if frame == 2 {
                Rectangle { width: 380.0, ..bounds }
            } else {
                bounds
            };
            if frame == 2 {
                primitive.prepare(
                    &mut pipeline,
                    &device,
                    &queue,
                    &Rectangle { width: 390.0, ..bounds },
                    &viewport,
                );
            }
            primitive.prepare(&mut pipeline, &device, &queue, &bounds, &viewport);
            let history = pipeline.widgets.get(&spectrogram.program.id).expect("history");
            if frame == 0 {
                assert!(history.particle_count > 0);
            } else {
                assert_eq!(history.particle_count, 0, "observations must not be added twice");
            }
            if frame == 2 {
                assert!(
                    history.resize_source.is_some(),
                    "resize retains old GPU texture through a sampled binding"
                );
                assert!(
                    history.resize_pending.load(super::Ordering::Acquire),
                    "resize resamples on GPU before fade"
                );
            }
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            primitive.render(&pipeline, &mut encoder, &target, &clip);
            let submission = queue.submit([encoder.finish()]);
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(submission),
                    timeout: Some(Duration::from_secs(10)),
                })
                .expect("bounded GPU completion");
        }
        check_gpu_generations(&device, &queue, &mut pipeline, &spectrogram, point);

        check_independent_gpu_history(&device, &queue, &mut pipeline);
        assert!(Arc::strong_count(&spectrogram.program.pending) >= 2);
        assert!(block_on(device.pop_error_scope()).is_none(), "wgpu validation");
    }

    #[test]
    fn eight_gpu_attributes_preserve_spacing_size_and_energy_above_one() {
        let mut builder = ParticleBuilder::new();
        builder.set_settings(
            DisplaySettings::new(ColorMode::Phase, FrequencyScale::Logarithmic, 0.05, 0.6).expect("display"),
        );
        let point = SpectralPoint::new(1000.0, 1000.0, 10.0, 0.5, 1.0, 1.0).expect("point");
        builder.add_frame(
            &[point],
            SpectralFrameInfo {
                tier_index: 0,
                frame_seconds: 1.0,
                end_seconds: 1.0,
                last_at_time: true,
            },
        );
        let particle = *builder.particles().first().expect("particle");
        let attributes = super::particle_attributes(particle).expect("weighted energy is valid GPU input");
        let [x, y] = particle.position();
        let [red, green, blue] = particle.color();
        assert_eq!(
            attributes.map(f32::to_bits),
            [
                x,
                y,
                particle.spread(),
                red,
                green,
                blue,
                particle.size(),
                particle.emphasis(),
                particle.haze()
            ]
            .map(f32::to_bits)
        );
        assert!(particle.color().into_iter().any(|energy| energy > 1.0));
        assert_eq!(super::PARTICLE_STRIDE, 36);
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
    }
}
