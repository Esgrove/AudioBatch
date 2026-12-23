//! Native GPU passes of the production widget with independent particles, without screenshots or raster readback.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced_baseview::futures::executor::block_on;
use iced_baseview::{Event, Rectangle, Size, mouse, wgpu, window};
use iced_widget::shader::{Pipeline as _, Primitive as _, Program, Viewport};

use super::history::{ParticleHistory, StreamState};
use super::particle::Particle;
use super::passes::energy_target;
use super::source::{ParticleAppearance, ParticleSource, ParticleStyle};
use super::test_source::{TestConfiguration, TestSource};
use super::{ParticlePipeline, ParticlePrimitive, ParticleProgram};

/// Wide bass, anti-phase midrange, and a hazy treble edge, which cover both ends of every attribute's domain.
const PARTICLES: [Particle; 3] = [
    Particle {
        position: [0.0, 1.0],
        spread: 0.02,
        color: [1.8, 0.2, 0.1],
        size: 1.0,
        emphasis: 1.0,
        haze: 0.0,
    },
    Particle {
        position: [0.55, 0.5],
        spread: 0.002,
        color: [0.1, 0.4, 0.2],
        size: 0.7,
        emphasis: 0.4,
        haze: 0.0,
    },
    Particle {
        position: [1.0, 0.0],
        spread: 0.0,
        color: [0.05, 0.02, 0.09],
        size: 0.5,
        emphasis: 0.0,
        haze: 0.8,
    },
];
/// Pixels of the presentation attachment.
const OUTPUT_SIZE: [u32; 2] = [1024, 512];

/// One native device with the production pipelines and an output attachment, without a window.
struct TestRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: ParticlePipeline<TestSource>,
    output: wgpu::TextureView,
}

/// Physical viewport scale and fractional logical placement of one frame.
#[derive(Clone, Copy)]
struct RenderCase {
    /// Logical plot bounds.
    bounds: Rectangle,
    /// Physical pixels per logical unit.
    scale: f32,
    /// Changes the look between preparing and rendering the frame.
    edit_after_prepare: bool,
}

impl TestRenderer {
    /// Creates the pipelines for an output format, and collects validation errors from here on.
    fn new(format: wgpu::TextureFormat) -> Self {
        Self::with_limits(format, wgpu::Limits::default())
    }

    /// Creates the pipelines on a device with the given limits, which wgpu enforces for every resource.
    fn with_limits(format: wgpu::TextureFormat, limits: wgpu::Limits) -> Self {
        let (device, queue) = native_device(limits);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = ParticlePipeline::new(&device, &queue, format);
        let output = output_target(&device, format);
        Self {
            device,
            queue,
            pipeline,
            output,
        }
    }

    /// Prepares the next frame of a source.
    fn prepare(&mut self, source: &TestSource, bounds: Rectangle, scale: f32) {
        let [width, height] = OUTPUT_SIZE;
        let viewport = Viewport::with_physical_size(Size::new(width, height), scale);
        primitive(source).prepare(&mut self.pipeline, &self.device, &self.queue, &bounds, &viewport);
    }

    /// Renders the prepared frame for the stream that the source has now.
    fn render(&self, source: &TestSource, clip: Rectangle<u32>) {
        self.render_stream(source, clip, &StreamState::sample(source));
    }

    /// Renders the prepared frame for an explicit stream, and waits only inside the test for its completion.
    fn render_stream(&self, source: &TestSource, clip: Rectangle<u32>, stream: &StreamState<TestSource>) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        primitive(source).render_stream(&self.pipeline, &mut encoder, &self.output, &clip, stream);
        let submission = self.queue.submit([encoder.finish()]);
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .expect("bounded GPU completion");
    }

    /// Returns the picture of a source, if there is one.
    fn history(&self, source: &TestSource) -> Option<&ParticleHistory<TestSource>> {
        self.pipeline.histories.get(&source.identity().key())
    }

    /// Fails on any validation error since the renderer was created.
    fn expect_valid(self) {
        assert!(
            block_on(self.device.pop_error_scope()).is_none(),
            "native GPU validation"
        );
    }
}

#[test]
fn particles_draw_once_survive_a_resize_and_leave_with_their_source() {
    let mut renderer = TestRenderer::new(wgpu::TextureFormat::Rgba16Float);
    let source = TestSource::new();
    source.queue(&PARTICLES);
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
            // An intermediate size that is never drawn must hand the older picture on.
            renderer.prepare(&source, Rectangle { width: 390.0, ..bounds }, 1.0);
            Rectangle { width: 380.0, ..bounds }
        } else {
            bounds
        };
        renderer.prepare(&source, bounds, 1.0);
        let targets = &renderer.history(&source).expect("history").targets;
        assert_eq!(
            targets.particle_count(),
            if frame == 0 { 3 } else { 0 },
            "particles must not be added twice"
        );
        assert_eq!(targets.retains_picture(), frame == 2);
        assert_eq!(targets.has_resize(), frame == 2, "resize resamples before the fade");
        renderer.render(&source, clip);
    }
    assert_eq!(source.encoded_sizes(), [[400, 200], [400, 200], [380, 200]]);

    let other = TestSource::new();
    let small = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 50.0,
    };
    renderer.prepare(&other, small, 1.0);
    renderer.render(&other, clip);
    assert_eq!(renderer.pipeline.histories.len(), 2);
    let cached = other.clone();
    drop(other);
    renderer.pipeline.trim();
    assert_eq!(renderer.pipeline.histories.len(), 2, "a cached clone keeps its picture");
    drop(cached);
    renderer.pipeline.trim();
    assert_eq!(
        renderer.pipeline.histories.len(),
        1,
        "a closed widget releases only its own picture"
    );
    assert!(renderer.history(&source).is_some());
    renderer.expect_valid();
}

#[test]
fn another_generation_discards_waiting_and_prepared_particles_and_clears_the_picture() {
    let mut renderer = TestRenderer::new(wgpu::TextureFormat::Rgba16Float);
    let source = TestSource::new();
    source.queue(&PARTICLES);
    source.advance_generation();
    renderer.prepare(&source, continuity_bounds(), 1.0);
    let history = renderer.history(&source).expect("history");
    assert_eq!(
        history.targets.particle_count(),
        0,
        "stale batch is discarded before upload"
    );
    assert!(!history.shows(&StreamState::sample(&source)));
    renderer.render(&source, continuity_clip());
    assert!(
        renderer
            .history(&source)
            .expect("history")
            .shows(&StreamState::sample(&source)),
        "empty generation clears the picture"
    );

    source.queue(&PARTICLES);
    renderer.prepare(&source, continuity_bounds(), 1.0);
    assert_eq!(renderer.history(&source).expect("history").targets.particle_count(), 3);
    source.advance_generation();
    renderer.render(&source, continuity_clip());
    let history = renderer.history(&source).expect("history");
    assert!(!history.prepared_for(&StreamState::sample(&source)));
    assert_eq!(history.targets.current(), 0, "the stale frame is not drawn");
    renderer.expect_valid();
}

#[test]
fn an_incompatible_configuration_clears_prepared_work_before_the_generation_changes() {
    let mut renderer = TestRenderer::new(wgpu::TextureFormat::Rgba16Float);
    let source = TestSource::new();
    let original = StreamState::sample(&source);
    source.queue(&PARTICLES);
    renderer.prepare(&source, continuity_bounds(), 1.0);
    renderer.render(&source, continuity_clip());
    let history = renderer.history(&source).expect("rendered history");
    assert_eq!(history.targets.current(), 1);
    assert!(history.shows(&original));

    source.queue(&PARTICLES);
    renderer.prepare(&source, continuity_bounds(), 1.0);
    let history = renderer.history(&source).expect("prepared history");
    assert_eq!(history.targets.particle_count(), 3);
    assert!(history.prepared_for(&original));

    // The stream is sampled between the new configuration and the generation that follows it.
    for projection in 1..3 {
        let replacement = StreamState {
            generation: original.generation,
            configuration: Arc::new(TestConfiguration {
                projection,
                ..*original.configuration
            }),
        };
        assert!(!history.shows(&replacement));
        assert!(!history.prepared_for(&replacement));
        renderer.render_stream(&source, continuity_clip(), &replacement);
        assert!(history.shows(&replacement));
        assert_eq!(
            history.targets.current(),
            0,
            "clearing cannot run the stale prepared pass or advance the picture"
        );
        assert!(!history.targets.has_update());
        assert!(!history.targets.has_resize());
    }
    renderer.expect_valid();
}

#[test]
fn compatible_edits_preserve_the_picture_and_the_prepared_particles() {
    let mut renderer = TestRenderer::new(wgpu::TextureFormat::Rgba16Float);
    let source = TestSource::new();
    source.queue(&PARTICLES);
    renderer.prepare(&source, continuity_bounds(), 1.0);
    renderer.render(&source, continuity_clip());
    assert_eq!(renderer.history(&source).expect("history").targets.current(), 1);

    for index in 0..8 {
        source.queue(&PARTICLES);
        source.set_appearance(ParticleAppearance {
            persistence_seconds: if index % 2 == 0 { 0.1 } else { 1.2 },
            solid_rendering: index % 2 == 0,
        });
        renderer.prepare(&source, continuity_bounds(), 1.0);
        let targets = &renderer.history(&source).expect("prepared history").targets;
        let previous = targets.current();
        let upload = targets.upload.bytes().to_vec();
        assert_eq!(targets.particle_count(), 3);
        source.set_appearance(ParticleAppearance {
            persistence_seconds: 2.0,
            solid_rendering: index % 2 != 0,
        });
        let latest = StreamState::sample(&source);
        let history = renderer.history(&source).expect("prepared history");
        assert!(history.shows(&latest));
        assert!(history.prepared_for(&latest));
        renderer.render(&source, continuity_clip());
        let targets = &renderer.history(&source).expect("rendered history").targets;
        assert_eq!(
            targets.current(),
            1 - previous,
            "compatible edits must draw the frame without clearing the picture"
        );
        assert_eq!(
            targets.upload.bytes(),
            upload,
            "retained energy is never retroactively rescaled"
        );
    }
    let resized = Rectangle {
        width: 199.0,
        ..continuity_bounds()
    };
    renderer.prepare(&source, resized, 1.0);
    let targets = &renderer.history(&source).expect("resized history").targets;
    assert!(targets.retains_picture(), "compatible settings preserve resize energy");
    assert!(targets.has_resize());
    renderer.render(&source, continuity_clip());
    renderer.expect_valid();
}

#[test]
fn passes_run_at_dpi_odd_and_tiny_sizes_in_both_encodings_and_renderings() {
    let cases = [
        RenderCase {
            bounds: Rectangle {
                x: 10.25,
                y: 20.75,
                width: 401.0,
                height: 203.0,
            },
            scale: 2.0,
            edit_after_prepare: false,
        },
        RenderCase {
            bounds: Rectangle {
                x: 10.0,
                y: 20.0,
                width: 399.0,
                height: 201.0,
            },
            scale: 1.0,
            edit_after_prepare: false,
        },
        RenderCase {
            bounds: Rectangle {
                x: 10.0,
                y: 20.0,
                width: 3.0,
                height: 1.0,
            },
            scale: 1.0,
            edit_after_prepare: true,
        },
    ];
    for format in [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Bgra8UnormSrgb] {
        let mut renderer = TestRenderer::new(format);
        assert_eq!(renderer.pipeline.passes.encode_output, !format.is_srgb());
        let source = TestSource::new();
        for solid_rendering in [false, true] {
            for (case, projection) in cases.into_iter().zip(0..) {
                source.set_configuration(TestConfiguration {
                    projection,
                    appearance: ParticleAppearance {
                        persistence_seconds: 0.3,
                        solid_rendering,
                    },
                });
                source.queue(&PARTICLES);
                submit_case(&mut renderer, &source, case);
                let history = renderer.history(&source).expect("history");
                assert_eq!(history.targets.draws_solid(), solid_rendering);
                assert_eq!(history.targets.particle_count(), 3);
                assert!(history.shows(&StreamState::sample(&source)));
                assert!(!history.targets.has_resize());
                if !case.edit_after_prepare {
                    let resized = RenderCase {
                        bounds: Rectangle {
                            width: case.bounds.width - 1.0,
                            ..case.bounds
                        },
                        ..case
                    };
                    submit_case(&mut renderer, &source, resized);
                    let targets = &renderer.history(&source).expect("resized history").targets;
                    assert!(targets.retains_picture(), "same-generation resize retains GPU energy");
                    assert_eq!(targets.particle_count(), 0, "resize must not replay particles");
                    assert_eq!(targets.draws_solid(), solid_rendering);
                }
            }
        }
        // Invalidation plus resize must discard the retained source even when the next frame has no input.
        source.advance_generation();
        let [first_case, ..] = cases;
        submit_case(&mut renderer, &source, first_case);
        let targets = &renderer.history(&source).expect("empty history").targets;
        assert_eq!(targets.particle_count(), 0);
        assert!(
            !targets.retains_picture(),
            "a stale generation cannot survive a resize binding"
        );
        renderer.expect_valid();
    }
}

#[test]
fn a_refused_size_leaves_the_editor_running_and_another_size_retries() {
    let bounds = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 200.0,
    };
    let clip = Rectangle {
        x: 0,
        y: 0,
        width: 400,
        height: 200,
    };
    let source = TestSource::new();
    // The particle buffer of a history exceeds this limit, so its allocation fails inside wgpu.
    let mut limited = TestRenderer::with_limits(
        wgpu::TextureFormat::Rgba16Float,
        wgpu::Limits {
            max_buffer_size: 1 << 20,
            ..wgpu::Limits::default()
        },
    );
    limited.prepare(&source, bounds, 1.0);
    assert!(limited.pipeline.histories.is_empty(), "a refused history is not kept");
    limited.render(&source, clip);
    assert_eq!(source.encoded_sizes(), [[0_u32; 2]; 0]);

    // A device with room for the history stands in for memory that became available.
    let mut renderer = TestRenderer::new(wgpu::TextureFormat::Rgba16Float);
    renderer.pipeline.refused = std::mem::take(&mut limited.pipeline.refused);
    renderer.prepare(&source, bounds, 1.0);
    assert!(
        renderer.pipeline.histories.is_empty(),
        "the refused size is not retried every frame"
    );
    renderer.prepare(&source, Rectangle { width: 380.0, ..bounds }, 1.0);
    assert_eq!(renderer.pipeline.histories.len(), 1, "another size allocates again");
    renderer.prepare(&source, bounds, 1.0);
    assert_eq!(
        renderer.history(&source).map(|history| history.targets.size()),
        Some([400, 200]),
        "a successful allocation forgets the refused size"
    );
    limited.expect_valid();
    renderer.expect_valid();
}

#[test]
fn only_a_running_source_requests_the_next_redraw() {
    let source = TestSource::new();
    let program = ParticleProgram::new(source.clone());
    let update = |event: &Event| {
        Program::<()>::update(
            &program,
            &mut (),
            event,
            continuity_bounds(),
            mouse::Cursor::Unavailable,
        )
        .is_some()
    };
    let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
    assert!(update(&redraw));
    assert!(!update(&Event::Mouse(mouse::Event::CursorLeft)));
    assert_eq!(source.redraw_count(), 1);
    source.set_running(false);
    assert!(!update(&redraw));
    assert_eq!(source.redraw_count(), 2);
}

#[test]
fn every_style_value_reaches_an_override_of_the_shader() {
    let shader = include_str!("particles.wgsl");
    let constants = ParticleStyle::DEFAULT.shader_constants();
    for (name, _) in constants {
        assert!(shader.contains(&format!("override {name}: f32;")), "{name}");
    }
    assert_eq!(shader.matches("override ").count(), constants.len());
    assert!(shader.contains("corner_radius_pixels * parameters.display_scale"));
}

/// Returns the production primitive that Iced draws for a source.
fn primitive(source: &TestSource) -> ParticlePrimitive<TestSource> {
    Program::<()>::draw(
        &ParticleProgram::new(source.clone()),
        &(),
        mouse::Cursor::Unavailable,
        Rectangle::default(),
    )
}

/// Draws one frame through a clip that cuts the plot, which must keep its own viewport and rounded corners.
fn submit_case(renderer: &mut TestRenderer, source: &TestSource, case: RenderCase) {
    renderer.prepare(source, case.bounds, case.scale);
    if case.edit_after_prepare {
        let appearance = source.configuration().appearance;
        source.set_appearance(ParticleAppearance {
            solid_rendering: !appearance.solid_rendering,
            ..appearance
        });
    }
    let clip = Rectangle {
        x: 25,
        y: 30,
        width: 700,
        height: 380,
    };
    renderer.render(source, clip);
}

/// Bounds of the frames that check the continuity of the picture.
const fn continuity_bounds() -> Rectangle {
    Rectangle {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 100.0,
    }
}

/// Clip of the frames that check the continuity of the picture.
const fn continuity_clip() -> Rectangle<u32> {
    Rectangle {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    }
}

/// Requests the backend that the embedded renderer uses, without a presentation surface.
fn native_device(required_limits: wgpu::Limits) -> (wgpu::Device, wgpu::Queue) {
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

/// Creates a presentation attachment without a window.
fn output_target(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::TextureView {
    if format == wgpu::TextureFormat::Rgba16Float {
        return energy_target(device, OUTPUT_SIZE);
    }
    let [width, height] = OUTPUT_SIZE;
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("particle presentation target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}
