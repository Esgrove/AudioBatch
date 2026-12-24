//! What a plugin implements to draw its particles: the source, its identity, and the look it chooses.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use iced_baseview::Color;

use super::particle::ParticleUpload;

/// Number of translucent layers that the solid rendering stacks.
const SOLID_LAYER_COUNT: usize = 4;
/// Key of the next identity. Keys are never reused within the process.
static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

/// Look that a plugin chooses once for all its pictures, compiled into the pipelines as constants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleStyle {
    /// Tone-mapped density from 0 to 1 at which each solid layer starts, from the outermost to the innermost.
    pub solid_layer_levels: [f32; SOLID_LAYER_COUNT],
    /// Bound of the solid layers' density at each place, as a multiple of the energy right around it, or 0 for none.
    ///
    /// The blur of the density field spreads a line more widely the more energy it holds.
    /// The bound keeps it as thin as its particles, and leaves content that covers an area as it is.
    pub solid_reach_gain: f32,
    /// Scale from the accumulated energy of the particles to the tone curve.
    pub exposure: f32,
    /// Strength of the glow around dense content relative to the sharp particles.
    pub glow_strength: f32,
    /// Brightness of the halo of the most emphasized particles relative to their cores.
    pub halo_weight: f32,
    /// Share of white that is mixed into the brightest colors.
    pub highlight_mix: f32,
    /// Corner radius of the plot in logical units.
    pub corner_radius: f32,
    /// Opaque plot background behind the particles, whose alpha is ignored.
    pub background: Color,
}

/// Live look of a picture, which changes without clearing what is already drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleAppearance {
    /// Time constant of the fade in seconds, which the renderer limits to 0.05 to 3 seconds.
    pub persistence_seconds: f32,
    /// Draws stacked translucent layers with outlines, and only the strongest particles as sharp traces.
    pub solid_rendering: bool,
}

/// One successfully encoded frame, which is neither a finished GPU frame nor a presented one.
#[derive(Clone, Copy, Debug)]
pub struct EncodedFrame {
    /// When the renderer started to encode the frame's passes.
    pub encoding_started: Instant,
    /// Physical pixels of the accumulated picture.
    pub physical_size: [u32; 2],
}

/// Process-unique identity of a source, whose clones all share one GPU history.
/// The history is released after the last clone goes away, even while the host keeps the Iced renderer alive.
#[derive(Clone, Debug)]
pub struct ParticleSourceIdentity(Arc<u64>);

/// Observes an identity from the renderer without keeping its source alive.
#[derive(Debug)]
pub(super) struct ParticleSourceOwner(Weak<u64>);

/// Produces the particles of one picture and describes how to draw them.
///
/// Every method runs on the editor's GUI or render thread, never on the audio thread.
/// Clones share the same picture, because Iced clones the source into its widget tree and into every frame.
/// Each implementing type gets its own GPU pipelines.
pub trait ParticleSource: Clone + Send + Sync + 'static {
    /// Immutable settings that the particles were projected with, published as a whole.
    type Configuration: Send + Sync + 'static;

    /// Look of every picture of this source type.
    const STYLE: ParticleStyle = ParticleStyle::DEFAULT;

    /// Returns whether particles projected with either configuration may share one picture.
    /// The renderer clears the picture when a new configuration is not compatible with the drawn one.
    fn is_compatible(first: &Self::Configuration, second: &Self::Configuration) -> bool;

    /// Returns the look that a configuration asks for.
    fn appearance(configuration: &Self::Configuration) -> ParticleAppearance;

    /// Returns the identity that selects the GPU history, the same one for every clone.
    fn identity(&self) -> &ParticleSourceIdentity;

    /// Returns the generation of the particle stream. The renderer clears the picture when it changes.
    fn generation(&self) -> u64;

    /// Returns the current configuration.
    fn configuration(&self) -> Arc<Self::Configuration>;

    /// Moves the waiting particles into the frame that is prepared for a generation and configuration.
    /// Particles that belong to another generation or to an incompatible configuration must be dropped instead.
    fn take_particles(&self, generation: u64, configuration: &Arc<Self::Configuration>, upload: &mut ParticleUpload);

    /// Returns whether the picture moves.
    /// A paused picture keeps its energy without fading, and its widget requests no further frames,
    /// so the application must request a redraw, such as by handling a message, to show later changes.
    fn is_running(&self) -> bool {
        true
    }

    /// Runs on every native redraw before the frame is prepared, such as to collect new particles.
    fn redraw_requested(&self) {}

    /// Runs after the passes of a frame were encoded, such as to count frames.
    fn frame_encoded(&self, _frame: EncodedFrame) {}
}

impl ParticleStyle {
    /// Look that suits a sparse picture in a plot with the default corners.
    pub const DEFAULT: Self = Self {
        solid_layer_levels: [0.06, 0.18, 0.38, 0.62],
        solid_reach_gain: 0.0,
        exposure: 1.2,
        glow_strength: 0.8,
        halo_weight: 0.2,
        highlight_mix: 0.6,
        corner_radius: 6.0,
        background: Color {
            r: 5.0 / 255.0,
            g: 6.0 / 255.0,
            b: 8.0 / 255.0,
            a: 1.0,
        },
    };

    /// Returns the values of the shader's overridable constants. Every `f32` converts exactly.
    pub(super) fn shader_constants(&self) -> [(&'static str, f64); 13] {
        let [first, second, third, fourth] = self.solid_layer_levels;
        [
            ("solid_layer_level_0", first),
            ("solid_layer_level_1", second),
            ("solid_layer_level_2", third),
            ("solid_layer_level_3", fourth),
            ("solid_reach_gain", self.solid_reach_gain),
            ("exposure", self.exposure),
            ("glow_strength", self.glow_strength),
            ("halo_weight", self.halo_weight),
            ("highlight_mix", self.highlight_mix),
            ("corner_radius_pixels", self.corner_radius),
            ("background_red", self.background.r),
            ("background_green", self.background.g),
            ("background_blue", self.background.b),
        ]
        .map(|(name, value)| (name, f64::from(value)))
    }
}

impl Default for ParticleStyle {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl ParticleSourceIdentity {
    /// Creates an identity that no other source of this process has.
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(NEXT_KEY.fetch_add(1, Ordering::Relaxed)))
    }

    /// Returns the key of this source's GPU history.
    pub(super) fn key(&self) -> u64 {
        *self.0
    }

    /// Returns a handle that tells when the last clone of this identity is gone.
    pub(super) fn owner(&self) -> ParticleSourceOwner {
        ParticleSourceOwner(Arc::downgrade(&self.0))
    }
}

impl Default for ParticleSourceIdentity {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticleSourceOwner {
    /// Returns whether any clone of the source still exists.
    pub(super) fn is_alive(&self) -> bool {
        self.0.strong_count() > 0
    }
}
