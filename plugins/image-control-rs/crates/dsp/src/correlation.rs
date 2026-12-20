//! Audio-thread-owned, centered exponential stereo correlation with fixed storage and partition-rate readings.
//!
//! Observation and publication never allocate or lock. The processing owner copies readings into shared atomics.

/// Integration time of the channel moments, independent of sample rate and host block geometry.
const CORRELATION_SECONDS: f64 = 0.15;
/// Minimum centered power in each channel, equivalent to -100 dBFS RMS.
const MIN_CORRELATION_POWER: f64 = 1.0e-10;
/// Number of processed bands, each with its own meter.
const BAND_COUNT: usize = 4;
/// Index of the full-band meter, after the band meters.
pub const FULL_BAND_METER: usize = BAND_COUNT;
/// Number of independent meters: one per band and one for the full-band sum.
const METER_COUNT: usize = BAND_COUNT + 1;

/// Fixed correlation and width state of the four bands and the full-band sum,
/// accessed exclusively by the processing thread.
/// A NaN correlation denotes insufficient power in either channel, not zero correlation.
/// A NaN width denotes insufficient Mid and Side power, and infinity a band with Side power alone.
pub struct BandCorrelation {
    moments: [CorrelationMoments; METER_COUNT],
    readings: [f32; METER_COUNT],
    widths: [f32; METER_COUNT],
    sample_weight: f64,
    revision: u64,
}

/// Double-precision exponentially weighted means, second moments, and cross moment for one band.
#[derive(Clone, Copy, Default)]
struct CorrelationMoments {
    left_mean: f64,
    right_mean: f64,
    left_power: f64,
    right_power: f64,
    cross_power: f64,
}

impl BandCorrelation {
    /// Precomputes one sample's weight from a validated preparation rate and starts every band unavailable.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            moments: [CorrelationMoments::default(); METER_COUNT],
            readings: [f32::NAN; METER_COUNT],
            widths: [f32::NAN; METER_COUNT],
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

    /// Accumulates one processed stereo band, or the full-band sum at [`FULL_BAND_METER`],
    /// before output gain, Delta, and Mono.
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
    /// so a one-sided band has width 1 and no correlation.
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

    /// Returns the latest independent per-band readings from processing-thread-owned storage.
    #[must_use]
    pub const fn readings(&self) -> [f32; BAND_COUNT] {
        let [low, low_mid, high_mid, high, _] = self.readings;
        [low, low_mid, high_mid, high]
    }

    /// Returns the latest full-band correlation after the full-band stage, published with the band readings.
    #[must_use]
    pub const fn full_band_correlation(&self) -> f32 {
        let [.., full_band] = self.readings;
        full_band
    }

    /// Returns the latest full-band Side to Mid RMS ratio after the full-band stage.
    #[must_use]
    pub const fn full_band_width(&self) -> f32 {
        let [.., full_band] = self.widths;
        full_band
    }

    /// Returns the latest per-band Side to Mid RMS ratios, published with the correlations.
    #[must_use]
    pub const fn widths(&self) -> [f32; BAND_COUNT] {
        let [low, low_mid, high_mid, high, _] = self.widths;
        [low, low_mid, high_mid, high]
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
