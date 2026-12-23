//! Handoff of worker observations and display preferences to the shared renderer, up to its native GPU passes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced_baseview::futures::executor::block_on;
use iced_baseview::widget::shader::{Pipeline as _, Primitive as _, Program, Viewport};
use iced_baseview::{Rectangle, Size, mouse, wgpu};
use image_control_dsp::{
    AnalysisTap, ColorMode, DisplayConfiguration, DisplayPreferences, DisplaySettings, FrequencyScale, Imager,
    ParticleBuilder, SpatialParticle, SpectralFrameInfo, SpectralPoint,
};
use plugin_shared_ui::particles::{ParticlePipeline, ParticleProgram, ParticleSource, ParticleUpload};

use super::{Spectrogram, SpectrogramSource};

/// Pixels of the output attachment.
const OUTPUT_SIZE: [u32; 2] = [512, 256];

#[test]
fn preference_publication_before_source_increment_discards_waiting_particles() {
    let imager = Imager::new();
    let spectrogram = Spectrogram::new(imager.shared()).expect("analysis owner");
    let source = &spectrogram.source;
    let generation = source.generation();
    let original = source.configuration();
    let replacement = Arc::new(
        DisplayConfiguration::new(DisplayPreferences {
            mel_scale: !original.mel_scale,
            ..**original
        })
        .expect("valid replacement"),
    );
    assert!(!SpectrogramSource::is_compatible(&original, &replacement));
    let points = independent_particles();
    let mut upload = ParticleUpload::new();
    source.pending().points.extend_from_slice(&points);
    source.take_particles(generation, &original, &mut upload);
    assert_eq!(upload.len(), 3);
    assert!(source.pending().points.is_empty(), "observations are taken once");

    // Publication swaps the immutable record first and increments the source afterwards.
    let mut upload = ParticleUpload::new();
    source.pending().points.extend_from_slice(&points);
    source.take_particles(generation, &replacement, &mut upload);
    assert!(
        upload.is_empty(),
        "old waiting projection must clear with unchanged source"
    );
    {
        let pending = source.pending();
        assert_eq!(pending.points, []);
        assert_eq!(pending.generation, generation);
        assert!(Arc::ptr_eq(&pending.preferences, &replacement));
        drop(pending);
    }
    // A-to-B-to-A has equal values but a fresh epoch, including before any audio-source increment.
    let returned = DisplayConfiguration::new(**original).expect("valid returned projection");
    assert!(!SpectrogramSource::is_compatible(&returned, &original));
}

#[test]
fn compatible_live_edits_keep_waiting_energy_and_only_change_the_appearance() {
    let imager = Imager::new();
    let spectrogram = Spectrogram::new(imager.shared()).expect("analysis owner");
    let source = &spectrogram.source;
    let generation = source.generation();
    let original = source.configuration();
    let points = independent_particles();
    for index in 0..8 {
        let persistence_seconds = if index % 2 == 0 { 0.1 } else { 1.2 };
        let solid_rendering = index % 2 == 0;
        source.pending().points.extend_from_slice(&points);
        assert!(source.shared.set_display_preferences(DisplayPreferences {
            persistence_seconds,
            contrast: index as f32 * 0.1,
            pan_midpoint_db: 6.0,
            pan_edge_db: 18.0,
            solid_rendering,
            smooth_correlation: index % 2 == 0,
            show_fps: index % 2 != 0,
            ..source.shared.display_preferences()
        }));
        let current = source.configuration();
        assert_eq!(source.generation(), generation);
        assert!(SpectrogramSource::is_compatible(&current, &original));
        let appearance = SpectrogramSource::appearance(&current);
        assert_eq!(appearance.persistence_seconds.to_bits(), persistence_seconds.to_bits());
        assert_eq!(appearance.solid_rendering, solid_rendering);
        source.pending().synchronize(generation, &current);
        assert_eq!(
            source.pending().points,
            points,
            "compatible settings do not reweight queued energy"
        );
        let mut upload = ParticleUpload::new();
        source.take_particles(generation, &current, &mut upload);
        assert_eq!(upload.len(), 3);
    }
}

#[test]
fn another_analysis_tap_discards_waiting_particles() {
    let imager = Imager::new();
    let spectrogram = Spectrogram::new(imager.shared()).expect("analysis owner");
    let source = &spectrogram.source;
    let previous_generation = source.generation();
    source.pending().points.extend_from_slice(&independent_particles());
    source.shared.set_analysis_tap(AnalysisTap::Pre);
    assert_ne!(source.generation(), previous_generation);
    let mut upload = ParticleUpload::new();
    source.take_particles(source.generation(), &source.configuration(), &mut upload);
    assert!(upload.is_empty(), "stale batch is discarded before upload");
    assert_eq!(source.pending().generation, source.generation());
}

/// Executes the production widget with real worker observations, without pixel readback.
#[test]
fn native_gpu_draws_worker_observations_and_counts_encoded_frames() {
    let (device, queue) = native_device();
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut imager = Imager::new();
    assert!(imager.prepare(48_000.0));
    let spectrogram = Spectrogram::new(imager.shared()).expect("analysis worker");
    imager.begin_block();
    for index in 0..8192 {
        let sine = (std::f32::consts::TAU * 750.0 * index as f32 / 48_000.0).sin() * 0.5;
        let _ = imager.process_frame([sine, sine]);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while spectrogram.source.pending().points.is_empty() && Instant::now() < deadline {
        spectrogram.tick();
        std::thread::yield_now();
    }
    assert!(!spectrogram.source.pending().points.is_empty(), "worker observations");

    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let mut pipeline = ParticlePipeline::new(&device, &queue, format);
    let output = output_target(&device, format);
    let program = ParticleProgram::new(spectrogram.source.clone());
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
    let [width, height] = OUTPUT_SIZE;
    let viewport = Viewport::with_physical_size(Size::new(width, height), 1.0);
    for frame in 1..=3 {
        let primitive = Program::<()>::draw(&program, &(), mouse::Cursor::Unavailable, bounds);
        primitive.prepare(&mut pipeline, &device, &queue, &bounds, &viewport);
        assert_eq!(spectrogram.source.pending().points, []);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        primitive.render(&pipeline, &mut encoder, &output, &clip);
        let submission = queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .expect("bounded GPU completion");
        assert_eq!(spectrogram.rendered_frame_count(), frame);
    }
    assert!(block_on(device.pop_error_scope()).is_none(), "wgpu validation");
}

/// Supplies independent bass, midrange, and treble observations without the asynchronous analyzer.
fn independent_particles() -> Vec<SpatialParticle> {
    let mut builder = ParticleBuilder::new();
    builder.set_settings(
        DisplaySettings::new(ColorMode::Frequency, FrequencyScale::Logarithmic, 0.3, 0.6).expect("display settings"),
    );
    let points = [
        SpectralPoint::new(20.0, 20.0, 40.0, 0.0, 1.0, 1.0).expect("wide bass"),
        SpectralPoint::new(1000.0, 1000.0, 23.4375, 0.5, 0.1, -1.0).expect("mono midrange"),
        SpectralPoint::new(20_000.0, 20_000.0, 1.0, 1.0, 0.05, 0.0).expect("treble edge"),
    ];
    builder.add_frame(
        &points,
        SpectralFrameInfo {
            tier_index: 0,
            frame_seconds: 0.04,
            end_seconds: 0.04,
            last_at_time: true,
        },
    );
    assert_eq!(builder.particles().len(), 3);
    builder.particles().to_vec()
}

/// Requests the backend that the embedded renderer uses, without a presentation surface.
fn native_device() -> (wgpu::Device, wgpu::Queue) {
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
    block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("native GPU device")
}

/// Creates a presentation attachment without a host window or an installed plugin.
fn output_target(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::TextureView {
    let [width, height] = OUTPUT_SIZE;
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("independent spectrogram presentation target"),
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
