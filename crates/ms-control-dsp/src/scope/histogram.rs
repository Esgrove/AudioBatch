//! The averaged level of the output over its stereo position, which the position histogram shows as a filled line.

use std::sync::LazyLock;

use plugin_shared_dsp::SpectralPoint;

/// Number of places of the histogram, from full left to full right. An odd number has one in the center.
pub const HISTOGRAM_BIN_COUNT: usize = 129;

/// Time constant of the average of a new histogram in seconds.
const DEFAULT_PERSISTENCE_SECONDS: f64 = 0.3;
/// Summed power of the transform bins of a sine whose highest bin reads 1:
/// the noise bandwidth of the Hann window, 1.5 bins, times the twofold zero padding of the analyzer.
const TONE_BIN_SUM: f64 = 3.0;
/// Reach of the smoothing to each side in places.
const SMOOTHING_REACH: usize = 6;
/// Standard deviation of the smoothing in places.
const SMOOTHING_DEVIATION: f64 = 1.5;

/// Smoothing weights by distance.
/// The weight at the place itself is one, so content at a single position keeps its level.
static SMOOTHING_WEIGHTS: LazyLock<[f64; SMOOTHING_REACH + 1]> = LazyLock::new(|| {
    std::array::from_fn(|distance| {
        let deviations = distance as f64 / SMOOTHING_DEVIATION;
        (-0.5 * deviations * deviations).exp()
    })
});

/// The content at one stereo position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HistogramBin {
    /// Power around the position, normalized so a full-scale sine in one channel reads 1.
    pub power: f32,
    /// Power-weighted center frequency on the logarithmic axis in hertz, or zero without content.
    pub frequency: f32,
    /// Power-weighted phase coherence, from 1 for in-phase to -1 for anti-phase content.
    pub coherence: f32,
}

/// Sums the power of the analyzed bins by stereo position and averages it over the persistence of the scope.
#[derive(Clone, Debug)]
pub struct ScopeHistogram {
    /// Averaged power at every place.
    sums: [HistogramSum; HISTOGRAM_BIN_COUNT],
    /// Time constant of the average in seconds.
    persistence_seconds: f64,
}

/// Power at one place before the smoothing over its neighbors.
#[derive(Clone, Copy, Debug, Default)]
struct HistogramSum {
    /// Averaged power.
    power: f64,
    /// Averaged power times the logarithm of its frequency in hertz.
    log_frequency: f64,
    /// Averaged power times its coherence.
    coherence: f64,
}

impl Default for ScopeHistogram {
    /// Starts empty.
    fn default() -> Self {
        Self {
            sums: [HistogramSum::default(); HISTOGRAM_BIN_COUNT],
            persistence_seconds: DEFAULT_PERSISTENCE_SECONDS,
        }
    }
}

impl ScopeHistogram {
    /// Returns the averaged content at every place from full left to full right,
    /// smoothed over its neighbors into one continuous line.
    #[must_use]
    pub fn bins(&self) -> [HistogramBin; HISTOGRAM_BIN_COUNT] {
        std::array::from_fn(|place| {
            let first = place.saturating_sub(SMOOTHING_REACH);
            let mut sum = HistogramSum::default();
            for (other, content) in self.sums.iter().enumerate().skip(first) {
                let Some(weight) = SMOOTHING_WEIGHTS.get(other.abs_diff(place)) else {
                    break;
                };
                sum.add(*content, *weight);
            }
            if sum.power > 0.0 {
                HistogramBin {
                    power: (sum.power / TONE_BIN_SUM) as f32,
                    frequency: (sum.log_frequency / sum.power).exp() as f32,
                    coherence: (sum.coherence / sum.power) as f32,
                }
            } else {
                HistogramBin::default()
            }
        })
    }

    /// Adds one analyzed frame, whose hop is `frame_seconds` of audio. A silent frame has no points and only fades.
    /// Each point is shared between the two places around its position, so a slow pan moves without steps.
    pub fn add_frame(&mut self, points: &[SpectralPoint], frame_seconds: f64) {
        self.decay(frame_seconds);
        let share = -(-frame_seconds / self.persistence_seconds).exp_m1();
        for point in points {
            let place = f64::from(point.position()) * (HISTOGRAM_BIN_COUNT - 1) as f64;
            let lower = (place as usize).min(HISTOGRAM_BIN_COUNT - 2);
            let upper_share = place - lower as f64;
            let power = f64::from(point.power()) * share;
            let content = HistogramSum {
                power,
                log_frequency: power * f64::from(point.frequency()).ln(),
                coherence: power * f64::from(point.coherence()),
            };
            let shares = [1.0 - upper_share, upper_share];
            for (sum, weight) in self.sums.iter_mut().skip(lower).zip(shares) {
                sum.add(content, weight);
            }
        }
    }

    /// Fades the average over a time without content.
    pub fn decay(&mut self, seconds: f64) {
        let kept = (-seconds / self.persistence_seconds).exp();
        for sum in &mut self.sums {
            sum.power *= kept;
            sum.log_frequency *= kept;
            sum.coherence *= kept;
        }
    }

    /// Forgets all content.
    pub fn clear(&mut self) {
        self.sums = [HistogramSum::default(); HISTOGRAM_BIN_COUNT];
    }

    /// Sets the time constant of the average, which must be positive, and keeps the content.
    pub const fn set_persistence(&mut self, seconds: f64) {
        self.persistence_seconds = seconds;
    }
}

impl HistogramSum {
    /// Adds a weighted part of other content.
    const fn add(&mut self, content: Self, weight: f64) {
        self.power = content.power.mul_add(weight, self.power);
        self.log_frequency = content.log_frequency.mul_add(weight, self.log_frequency);
        self.coherence = content.coherence.mul_add(weight, self.coherence);
    }
}
