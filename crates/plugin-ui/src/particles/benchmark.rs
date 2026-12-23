//! Access to the production passes for benchmarks that render without a window, a source, or a wall clock.

use iced_baseview::{Rectangle, wgpu};

use super::history::MAX_TEXTURE_DIMENSION;
use super::particle::Particle;
use super::passes::ParticlePasses;
use super::source::{ParticleAppearance, ParticleStyle};
use super::targets::{
    BLOOM_LEVEL_COUNT, FrameParameters, ParticleTargets, bloom_sizes, persistence_fade, solid_field_size,
};

/// The production pipelines and one picture, driven frame by frame with explicit elapsed times.
pub struct BenchmarkRenderer {
    /// Production pipelines.
    passes: ParticlePasses,
    /// Production targets at one physical size.
    targets: ParticleTargets,
    /// Display scale of the sprites and the corners.
    display_scale: f32,
    /// Look of every frame.
    appearance: ParticleAppearance,
}

/// Physical sizes of the intermediate targets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParticleTargetSizes {
    /// Size of both accumulation targets.
    pub accumulation: [u32; 2],
    /// Sizes of the glow chain, from the largest to the smallest.
    pub bloom: [[u32; 2]; BLOOM_LEVEL_COUNT],
    /// Size of the density field of the solid layers.
    pub solid_field: [u32; 2],
}

impl BenchmarkRenderer {
    /// Allocates the widget's resources within the same limits on the physical size as production.
    #[must_use]
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        physical_size: [u32; 2],
        display_scale: f32,
        style: &ParticleStyle,
        appearance: ParticleAppearance,
    ) -> Self {
        let passes = ParticlePasses::new(device, format, style);
        let size = physical_size.map(|dimension| {
            dimension
                .min(device.limits().max_texture_dimension_2d)
                .min(MAX_TEXTURE_DIMENSION)
        });
        let mut targets = ParticleTargets::new(device, &passes, size);
        let [width, height] = physical_size;
        targets.bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        Self {
            passes,
            targets,
            display_scale,
            appearance,
        }
    }

    /// Packs at most [`MAX_PARTICLES`](super::MAX_PARTICLES) already validated particles for the next upload.
    pub fn prepare(&mut self, particles: &[Particle]) {
        self.targets.upload.replace_validated(particles);
    }

    /// Hands the packed particles and the fade of an elapsed time to the GPU queue.
    pub fn upload(&mut self, queue: &wgpu::Queue, elapsed_seconds: f32) {
        let frame = FrameParameters {
            fade: persistence_fade(elapsed_seconds, self.appearance.persistence_seconds),
            display_scale: self.display_scale,
            appearance: self.appearance,
        };
        self.targets.submit_frame(queue, &self.passes, frame);
    }

    /// Encodes the production passes of one frame.
    /// The query set receives the start of the fade at index 0 and the end of the composite at index 1.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        output_size: [u32; 2],
        timestamps: Option<&wgpu::QuerySet>,
    ) {
        if self.targets.take_update() {
            self.targets.encode_update(&self.passes, encoder, timestamps);
        }
        let [width, height] = output_size;
        let clip_bounds = Rectangle {
            x: 0,
            y: 0,
            width,
            height,
        };
        self.targets
            .encode_composite(&self.passes, encoder, target, &clip_bounds, timestamps);
    }

    /// Returns the sizes of the allocated targets rather than of the requested output.
    #[must_use]
    pub fn target_sizes(&self) -> ParticleTargetSizes {
        let size = self.targets.size();
        ParticleTargetSizes {
            accumulation: size,
            bloom: bloom_sizes(size),
            solid_field: solid_field_size(size),
        }
    }
}
