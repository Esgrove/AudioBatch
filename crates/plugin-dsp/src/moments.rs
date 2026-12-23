//! Audio-thread-owned, centered exponential stereo correlation with fixed storage and partition-rate readings.
//!
//! Observation and publication never allocate or lock. The processing owner copies readings into shared atomics.

/// Integration time of the channel moments, independent of sample rate and host block geometry.
const CORRELATION_SECONDS: f64 = 0.15;
/// Minimum centered power in each channel, equivalent to -100 dBFS RMS.
const MIN_CORRELATION_POWER: f64 = 1.0e-10;

/// Fixed correlation and width state of a plugin's meters, accessed exclusively by the processing thread.
///
/// A NaN correlation denotes insufficient power in either channel, not zero correlation.
/// A NaN width denotes insufficient Mid and Side power, and infinity a meter with Side power alone.
pub struct StereoMoments<const METERS: usize> {
    moments: [CorrelationMoments; METERS],
    readings: [f32; METERS],
    widths: [f32; METERS],
    sample_weight: f64,
    revision: u64,
}

/// Double-precision exponentially weighted means, second moments, and cross moment for one meter.
#[derive(Clone, Copy, Default)]
struct CorrelationMoments {
    left_mean: f64,
    right_mean: f64,
    left_power: f64,
    right_power: f64,
    cross_power: f64,
}

impl<const METERS: usize> StereoMoments<METERS> {
    /// Precomputes one sample's weight from a validated preparation rate and starts every meter unavailable.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        Self {
            moments: [CorrelationMoments::default(); METERS],
            readings: [f32::NAN; METERS],
            widths: [f32::NAN; METERS],
            sample_weight: -(-1.0 / (f64::from(sample_rate) * CORRELATION_SECONDS)).exp_m1(),
            revision: 0,
        }
    }

    /// Clears moments and invalidates the cached readings without changing the prepared time constant.
    pub fn reset(&mut self) {
        self.moments.fill(CorrelationMoments::default());
        self.readings.fill(f32::NAN);
        self.widths.fill(f32::NAN);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Accumulates one processed stereo frame of a meter. An index past the last meter is ignored.
    /// A non-finite sample clears only its own meter's history, permitting recovery on subsequent finite samples.
    pub fn push(&mut self, meter: usize, left: f32, right: f32) {
        let Some(state) = self.moments.get_mut(meter) else {
            return;
        };
        if !left.is_finite() || !right.is_finite() {
            *state = CorrelationMoments::default();
            if let Some(reading) = self.readings.get_mut(meter) {
                *reading = f32::NAN;
            }
            if let Some(width) = self.widths.get_mut(meter) {
                *width = f32::NAN;
            }
            return;
        }
        let left = f64::from(left);
        let right = f64::from(right);
        state.left_mean = self.sample_weight.mul_add(left - state.left_mean, state.left_mean);
        state.right_mean = self.sample_weight.mul_add(right - state.right_mean, state.right_mean);
        state.left_power = self
            .sample_weight
            .mul_add(left.mul_add(left, -state.left_power), state.left_power);
        state.right_power = self
            .sample_weight
            .mul_add(right.mul_add(right, -state.right_power), state.right_power);
        state.cross_power = self
            .sample_weight
            .mul_add(left.mul_add(right, -state.cross_power), state.cross_power);
    }

    /// Computes bounded centered covariance and the Side to Mid RMS ratio once per completed partition,
    /// without touching audio controls.
    /// Correlation needs power in both channels, while width needs power in Mid or Side,
    /// so a one-sided signal has width 1 and no correlation.
    pub fn publish(&mut self) {
        for ((state, reading), width) in self.moments.iter().zip(&mut self.readings).zip(&mut self.widths) {
            let left_variance = state.left_mean.mul_add(-state.left_mean, state.left_power);
            let right_variance = state.right_mean.mul_add(-state.right_mean, state.right_power);
            let covariance = state.left_mean.mul_add(-state.right_mean, state.cross_power);
            *width = measured_width(left_variance.max(0.0), right_variance.max(0.0), covariance);
            *reading = if left_variance.is_finite()
                && right_variance.is_finite()
                && left_variance > MIN_CORRELATION_POWER
                && right_variance > MIN_CORRELATION_POWER
                && covariance.is_finite()
            {
                let correlation = covariance / (left_variance * right_variance).sqrt();
                if correlation.is_finite() {
                    correlation.clamp(-1.0, 1.0) as f32
                } else {
                    f32::NAN
                }
            } else {
                f32::NAN
            };
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// Returns the latest independent correlation of every meter from processing-thread-owned storage.
    #[must_use]
    pub const fn correlations(&self) -> [f32; METERS] {
        self.readings
    }

    /// Returns the latest Side to Mid RMS ratio of every meter, published with the correlations.
    #[must_use]
    pub const fn widths(&self) -> [f32; METERS] {
        self.widths
    }

    /// Identifies partition publications and invalidations so a caller need not republish every output frame.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
}

/// Returns the Side to Mid RMS ratio from centered channel variances and their covariance.
/// Mid and Side are the half sum and half difference of the channels, so their variances are quarter sums.
/// Returns positive infinity when only Side has power, and NaN when neither Mid nor Side has it.
fn measured_width(left_variance: f64, right_variance: f64, covariance: f64) -> f32 {
    let channel_power = left_variance + right_variance;
    let mid_variance = (2.0_f64.mul_add(covariance, channel_power) * 0.25).max(0.0);
    let side_variance = ((-2.0_f64).mul_add(covariance, channel_power) * 0.25).max(0.0);
    if mid_variance > MIN_CORRELATION_POWER {
        let width = (side_variance / mid_variance).sqrt();
        if width.is_finite() { width as f32 } else { f32::NAN }
    } else if side_variance > MIN_CORRELATION_POWER {
        f32::INFINITY
    } else {
        f32::NAN
    }
}
