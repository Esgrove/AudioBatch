//! Textbook Linkwitz-Riley bands in direct form, an independent reference for the band filters of the strip.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use crate::support::SAMPLE_RATE;

/// Quality factors of the Butterworth sections whose square is a slope of 24 dB per octave.
pub const SLOPE_24: &[f64] = &[FRAC_1_SQRT_2];
/// Quality factors of the Butterworth sections whose square is a slope of 48 dB per octave.
pub const SLOPE_48: &[f64] = &[0.541_196_100_146_197, 1.306_562_964_876_376_5];

/// Second-order filter with its coefficients divided by the first denominator coefficient.
struct Biquad {
    /// Coefficients of the current and the two previous inputs.
    numerator: [f64; 3],
    /// Coefficients of the two previous outputs.
    denominator: [f64; 2],
}

/// Response of a [`Biquad`].
#[derive(Clone, Copy)]
enum Shape {
    /// Passes frequencies below the crossover.
    Lowpass,
    /// Passes frequencies above the crossover.
    Highpass,
    /// Passes every frequency with a phase shift.
    Allpass,
}

impl Biquad {
    /// Designs the filter with the bilinear transform and a prewarped frequency in hertz.
    fn new(shape: Shape, frequency: f64, quality: f64) -> Self {
        let (sine, cosine) = (TAU * frequency / SAMPLE_RATE).sin_cos();
        let alpha = sine / (2.0 * quality);
        let scale = 1.0 / (1.0 + alpha);
        let denominator = [-2.0 * cosine * scale, (1.0 - alpha) * scale];
        let [first, second] = denominator;
        let numerator = match shape {
            Shape::Lowpass => [
                (1.0 - cosine) * 0.5 * scale,
                (1.0 - cosine) * scale,
                (1.0 - cosine) * 0.5 * scale,
            ],
            Shape::Highpass => [
                1.0_f64.midpoint(cosine) * scale,
                -(1.0 + cosine) * scale,
                1.0_f64.midpoint(cosine) * scale,
            ],
            Shape::Allpass => [second, first, 1.0],
        };
        Self { numerator, denominator }
    }

    /// Filters a whole signal from silence.
    fn filter(&self, signal: &[f64]) -> Vec<f64> {
        let mut inputs = [0.0; 2];
        let mut outputs = [0.0; 2];
        signal
            .iter()
            .map(|&input| {
                let [current, previous, oldest] = self.numerator;
                let forward = current.mul_add(input, previous.mul_add(inputs[0], oldest * inputs[1]));
                let feedback = self.denominator[0].mul_add(outputs[0], self.denominator[1] * outputs[1]);
                let output = forward - feedback;
                inputs = [input, inputs[0]];
                outputs = [output, outputs[0]];
                output
            })
            .collect()
    }
}

/// Splits a signal into bands at ascending crossovers in hertz, with the Butterworth sections of a slope.
/// Each band also passes the allpasses of the crossovers above it, so the bands sum in phase.
pub fn split(signal: &[f64], crossovers: &[f64], qualities: &[f64]) -> Vec<Vec<f64>> {
    let mut bands = Vec::new();
    let mut above = signal.to_vec();
    for (index, &crossover) in crossovers.iter().enumerate() {
        let lowpassed = cascade(&above, Shape::Lowpass, crossover, qualities, 2);
        above = cascade(&above, Shape::Highpass, crossover, qualities, 2);
        bands.push(crossovers.iter().skip(index + 1).fold(lowpassed, |band, &higher| {
            cascade(&band, Shape::Allpass, higher, qualities, 1)
        }));
    }
    bands.push(above);
    bands
}

/// Applies a Butterworth filter a number of times, or the allpass that its Linkwitz-Riley pair sums to.
fn cascade(signal: &[f64], shape: Shape, frequency: f64, qualities: &[f64], passes: usize) -> Vec<f64> {
    let mut filtered = signal.to_vec();
    for _ in 0..passes {
        for &quality in qualities {
            filtered = Biquad::new(shape, frequency, quality).filter(&filtered);
        }
    }
    filtered
}
