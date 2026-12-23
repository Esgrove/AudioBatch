//! Weighted moments of two channels for readings with a time constant of their own.

/// Smallest variance of a channel that has a correlation, a level of -100 dBFS.
const MIN_VARIANCE: f64 = 1.0e-10;

/// Weighted means, squares, and product of two channels.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChannelMoments {
    /// Mean of the left channel.
    left_mean: f64,
    /// Mean of the right channel.
    right_mean: f64,
    /// Mean square of the left channel.
    left_square: f64,
    /// Mean square of the right channel.
    right_square: f64,
    /// Mean product of the channels.
    product: f64,
}

impl ChannelMoments {
    /// Moves every mean towards a finite sample by a weight from 0 to 1.
    pub fn accumulate(&mut self, sample: [f32; 2], weight: f64) {
        let [left, right] = sample.map(f64::from);
        for (mean, value) in [
            (&mut self.left_mean, left),
            (&mut self.right_mean, right),
            (&mut self.left_square, left * left),
            (&mut self.right_square, right * right),
            (&mut self.product, left * right),
        ] {
            *mean = weight.mul_add(value - *mean, *mean);
        }
    }

    /// Returns the correlation of the channels without their offsets from minus one to one,
    /// or nothing while a channel is silent.
    pub fn correlation(&self) -> Option<f32> {
        let left_variance = self.left_mean.mul_add(-self.left_mean, self.left_square);
        let right_variance = self.right_mean.mul_add(-self.right_mean, self.right_square);
        let covariance = self.left_mean.mul_add(-self.right_mean, self.product);
        let correlation = covariance / (left_variance * right_variance).sqrt();
        (left_variance > MIN_VARIANCE && right_variance > MIN_VARIANCE && correlation.is_finite())
            .then_some(correlation.clamp(-1.0, 1.0) as f32)
    }
}
