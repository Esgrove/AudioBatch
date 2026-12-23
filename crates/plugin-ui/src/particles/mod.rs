//! GPU renderer of fading, glowing particles in an Iced widget, shared by every plugin that draws a particle picture.
//!
//! A plugin implements [`ParticleSource`] for whatever produces its particles,
//! and [`particle_view`] draws that source.
//! The renderer keeps the accumulated picture on the GPU,
//! fades it by the elapsed time, adds the new particles, builds the glow, and composites the result.
//! No pixel is ever generated on or read back by the CPU, and no audio thread reaches this module.

#[cfg(feature = "render-benchmark")]
mod benchmark;
mod history;
mod particle;
mod passes;
#[cfg(test)]
mod rendering_tests;
mod source;
mod targets;
#[cfg(test)]
mod test_source;
mod widget;

#[cfg(feature = "render-benchmark")]
pub use benchmark::{BenchmarkRenderer, ParticleTargetSizes};
pub use history::ParticlePipeline;
pub use particle::{MAX_PARTICLES, PARTICLE_ATTRIBUTES, Particle, ParticleUpload};
pub use source::{EncodedFrame, ParticleAppearance, ParticleSource, ParticleSourceIdentity, ParticleStyle};
pub use widget::{ParticlePrimitive, ParticleProgram, particle_view};
