//! Helpers shared by the tests of the minimum-phase mode and the band responses.

mod noise;

use realfft::num_complex::Complex64;

pub use noise::noise;

/// Returns the discrete-time Fourier transform of a response at a frequency in hertz.
pub fn transform(response: impl Iterator<Item = f32>, frequency: f64, sample_rate: f64) -> Complex64 {
    let step = std::f64::consts::TAU * frequency / sample_rate;
    response
        .enumerate()
        .map(|(sample, value)| Complex64::from_polar(f64::from(value), -step * sample as f64))
        .sum()
}
