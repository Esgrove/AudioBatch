//! Particles of the Lissajous and Polar sample displays, as dots or as a connected trace.

use serde::{Deserialize, Serialize};

use super::ScopeDisplay;
use super::colors::{ColoredSample, SCOPE_BAND_COUNT, ScopeColoring, ScopeColors};
use super::projection::{SCOPE_PLOT_RADIUS, ScopeViewport, fit_scope_display, project_lissajous, project_polar_sample};

/// Largest number of particles that one block of one display draws.
pub const MAX_SCOPE_PARTICLES: usize = 16_384;
/// Sum of the weights of the particles of one second of audio in a sample display, before the color.
///
/// Pink noise spreads it over the whole plot, and speech gathers it on one line,
/// so the value is a balance that shows both, chosen by eye with the solid layers of the renderer.
pub const SCOPE_PARTICLE_WEIGHT_PER_SECOND: f64 = 450.0;

/// Largest number of particles that the connected trace adds along one segment.
const MAX_ADDED_PARTICLES: f64 = 8.0;
/// Length of a segment after the gain for each particle that the connected trace adds.
const SEGMENT_SPACING: f64 = 0.01 * SCOPE_PLOT_RADIUS as f64;

/// One point of light of the picture, which a renderer adds to the ones before it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScopeParticle {
    /// Center across and down the plot, from 0 at the left and top edges to 1 at the right and bottom edges.
    pub position: [f32; 2],
    /// Red, green, and blue in linear light, multiplied by the particle's weight, so they may exceed 1.
    pub color: [f32; 3],
}

/// How and where the samples are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeDrawing {
    /// The rectangle that receives the particles.
    pub viewport: ScopeViewport,
    /// Polar sample, or otherwise Lissajous.
    pub display: ScopeDisplay,
    /// Whether successive samples are connected.
    pub trace: ScopeTrace,
    /// Linear gain of the points, such as from [`super::ScopeGain`].
    pub gain: f32,
    /// Factor of the particle weights, 1 for the default persistence.
    pub weight: f64,
}

/// Builds the particles of one sample display from successive blocks of one stereo signal.
/// The colors and the trace continue from one block to the next.
pub struct ScopeParticleBuilder {
    /// Colors of the samples.
    coloring: ScopeColoring,
    /// The last sample of each band, where the next segment starts, or nothing where a new trace starts.
    previous: Option<[[f32; 2]; SCOPE_BAND_COUNT]>,
    /// Segments of the current block, one for each band of each finite sample.
    segments: Vec<TraceSegment>,
    /// Number of bands of each sample.
    band_count: usize,
    /// Summed weight of the particles of one sample.
    sample_weight: f64,
}

/// One sample of one band with the one before it, where its segment of the trace starts.
#[derive(Clone, Copy)]
struct TraceSegment {
    /// The sample to draw.
    sample: ColoredSample,
    /// Left and right samples at the start of the segment.
    from: [f32; 2],
    /// Number of particles that the segment draws.
    particle_count: u16,
}

/// Whether the sample displays draw separate dots or connect successive samples.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ScopeTrace {
    /// One dot for each sample.
    Dots,
    /// Dots along the line from each sample to the next.
    #[default]
    Connected,
}

impl Default for ScopeDrawing {
    /// Draws a Lissajous figure over the whole of a square plot at 0 dB.
    fn default() -> Self {
        Self {
            viewport: ScopeViewport::default(),
            display: ScopeDisplay::Lissajous,
            trace: ScopeTrace::default(),
            gain: 1.0,
            weight: 1.0,
        }
    }
}

impl ScopeParticleBuilder {
    /// Starts with a color scheme and no signal, at a positive sample rate in hertz.
    #[must_use]
    pub fn new(sample_rate: f64, colors: ScopeColors) -> Self {
        Self {
            coloring: ScopeColoring::new(sample_rate, colors),
            previous: None,
            segments: Vec::new(),
            band_count: colors.band_count(),
            sample_weight: SCOPE_PARTICLE_WEIGHT_PER_SECOND / sample_rate,
        }
    }

    /// Sets the color of the loudest samples in linear light, which an editor takes from its theme.
    pub const fn set_alert_color(&mut self, color: [f32; 3]) {
        self.coloring.set_alert_color(color);
    }

    /// Appends the particles of the next block of the signal.
    ///
    /// Each sample's weight is the audio time it covers, which its particles share,
    /// so brightness does not depend on the sample rate or on how often the display takes a block.
    /// It also grows with the area of the display, so brightness does not depend on the size of the pane.
    /// A block that would draw more than [`MAX_SCOPE_PARTICLES`] draws evenly spaced samples of it,
    /// with their weight raised to stand for the others.
    /// Samples that are not finite draw nothing and break the trace.
    pub fn append(&mut self, frames: &[[f32; 2]], drawing: &ScopeDrawing, particles: &mut Vec<ScopeParticle>) {
        self.collect_segments(frames, drawing);
        let samples = self.segments.chunks_exact(self.band_count);
        let sample_count = samples.len();
        let mut total = 0;
        let mut largest_sample = 1;
        for sample in samples {
            let count = sample.iter().map(|segment| usize::from(segment.particle_count)).sum();
            total += count;
            largest_sample = largest_sample.max(count);
        }
        // Assuming that every kept sample is the largest one keeps the total within the limit.
        let kept_count = if total > MAX_SCOPE_PARTICLES {
            MAX_SCOPE_PARTICLES / largest_sample
        } else {
            sample_count
        };
        let scale = drawing.weight * drawing.viewport.size_ratio(drawing.display).powi(2);
        let weight = self.sample_weight * scale * sample_count as f64 / kept_count.max(1) as f64;
        for kept in 0..kept_count {
            let first = kept * sample_count / kept_count * self.band_count;
            for segment in self.segments.iter().skip(first).take(self.band_count) {
                append_segment(segment, drawing, weight, particles);
            }
        }
    }

    /// Colors every sample of the block, so the colors and the trace also follow the samples that the limit drops.
    fn collect_segments(&mut self, frames: &[[f32; 2]], drawing: &ScopeDrawing) {
        self.segments.clear();
        for &frame in frames {
            let samples = self.coloring.process(frame);
            if samples.is_empty() {
                self.previous = None;
                continue;
            }
            let mut current = [[0.0; 2]; SCOPE_BAND_COUNT];
            for (slot, sample) in current.iter_mut().zip(samples) {
                *slot = sample.sample;
            }
            for (&sample, from) in samples.iter().zip(self.previous.unwrap_or(current)) {
                self.segments.push(TraceSegment {
                    sample,
                    from,
                    particle_count: match drawing.trace {
                        ScopeTrace::Dots => 1,
                        ScopeTrace::Connected => connected_count(from, sample.sample, drawing.gain),
                    },
                });
            }
            self.previous = Some(current);
        }
    }
}

impl ScopeTrace {
    /// Every trace in the order in which an editor offers them.
    pub const ALL: [Self; 2] = [Self::Dots, Self::Connected];
}

/// Returns how many particles draw the segment from one sample to the next in the connected trace.
/// The projections rotate the plane, so the length of a segment is that of the channel differences.
fn connected_count(from: [f32; 2], next: [f32; 2], gain: f32) -> u16 {
    let [from_left, from_right] = from.map(f64::from);
    let [next_left, next_right] = next.map(f64::from);
    let length = (next_left - from_left).hypot(next_right - from_right);
    let added = (length * f64::from(gain) / SEGMENT_SPACING).floor();
    1 + added.clamp(0.0, MAX_ADDED_PARTICLES) as u16
}

/// Appends the particles of one segment, which share the weight of its sample.
///
/// Each particle projects its own place between the two samples,
/// so the Polar sample trace folds at the bottom edge instead of crossing the half disc.
/// Particles whose center lies outside the viewport are dropped.
fn append_segment(segment: &TraceSegment, drawing: &ScopeDrawing, weight: f64, particles: &mut Vec<ScopeParticle>) {
    let viewport = &drawing.viewport;
    let fit = fit_scope_display(viewport, drawing.display);
    let project = if drawing.display == ScopeDisplay::PolarSample {
        project_polar_sample
    } else {
        project_lissajous
    };
    let scale = fit.radius / f64::from(SCOPE_PLOT_RADIUS) * f64::from(drawing.gain);
    let particle_weight = (weight / f64::from(segment.particle_count)) as f32;
    let color = segment.sample.color.map(|channel| channel * particle_weight);
    let [from_left, from_right] = segment.from;
    let [left, right] = segment.sample.sample;
    for step in 1..=segment.particle_count {
        let share = f32::from(step) / f32::from(segment.particle_count);
        let between = |from: f32, towards: f32| share.mul_add(towards, (1.0 - share) * from);
        let Some(point) = project([between(from_left, left), between(from_right, right)]) else {
            continue;
        };
        // Adding in single precision keeps a sample that reaches the edge of the display on the edge
        // instead of just outside it.
        let across = f64::from(point.x) * scale / f64::from(viewport.plot_aspect);
        let up = f64::from(point.y) * scale;
        let position = [fit.origin_x + across as f32, fit.origin_y - up as f32];
        if viewport.contains(position) {
            particles.push(ScopeParticle { position, color });
        }
    }
}
