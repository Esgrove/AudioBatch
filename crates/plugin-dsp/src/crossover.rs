//! Frequency-sampled complementary lowpasses and finite quadrature FIRs with a common linear-phase delay.

use realfft::RealFftPlanner;
use realfft::num_complex::Complex32;
use thiserror::Error;

/// Shared overlap-save partition and crossover handoff length.
pub const PARTITION_SIZE: usize = 256;
/// Minimum separation between crossovers, one third of an octave.
const MIN_CROSSOVER_RATIO: f32 = 1.259_921_1;
/// Magnitudes of the four Blackman-Harris window terms, whose signs alternate from the first sample of the window.
pub const BLACKMAN_HARRIS: [f64; 4] = [0.358_75, 0.488_29, 0.141_28, 0.011_68];
/// Width of the transition of a linear-phase crossover, centred on its frequency, in octaves.
pub const TRANSITION_OCTAVES: f64 = 1.0;

/// Preparation and worker-design errors, formatted only outside real-time processing.
#[derive(Debug, Error)]
pub enum CrossoverError {
    /// Rates outside the supported bounded kernel geometry are rejected before allocating.
    #[error("unsupported crossover sample rate")]
    InvalidRate,
    /// The operating system could not start the kernel designer.
    #[error("could not start crossover kernel designer: {0}")]
    Worker(#[from] std::io::Error),
    /// A transform violated its fixed preparation-time buffer contract.
    #[error("crossover FFT failed: {0}")]
    Transform(#[from] realfft::FftError),
}

/// Returns the kernel half-length, doubling above each 48 kHz rate boundary.
///
/// # Errors
///
/// Rejects non-finite rates and rates outside 1 Hz through 2.8224 MHz.
pub fn half_length(sample_rate: f32) -> Result<usize, CrossoverError> {
    if !sample_rate.is_finite() || !(1.0..=2_822_400.0).contains(&sample_rate) {
        return Err(CrossoverError::InvalidRate);
    }
    let mut reference_rate = 48_000.0;
    let mut length = 4096;
    for _ in 0..6 {
        if sample_rate <= reference_rate {
            break;
        }
        reference_rate *= 2.0;
        length *= 2;
    }
    Ok(length)
}

/// Rejects non-finite requests and orders finite controls using the shared one-third-octave rule.
#[must_use]
#[expect(clippy::cast_possible_wrap, reason = "a plugin splits at a handful of crossovers")]
pub fn order_crossovers<const COUNT: usize>(requested: [f32; COUNT]) -> Option<[f32; COUNT]> {
    if !requested.iter().all(|frequency| frequency.is_finite()) {
        return None;
    }
    let mut ordered = [0.0; COUNT];
    let mut lower = 20.0;
    for ((frequency, destination), above) in requested.into_iter().zip(&mut ordered).zip((0..COUNT as i32).rev()) {
        let upper = 20_000.0 / MIN_CROSSOVER_RATIO.powi(above);
        *destination = frequency.clamp(lower, upper);
        lower = *destination * MIN_CROSSOVER_RATIO;
    }
    Some(ordered)
}

/// Tests exact request identity without discarding small host automation changes.
#[must_use]
pub fn same_crossovers<const COUNT: usize>(first: [f32; COUNT], second: [f32; COUNT]) -> bool {
    first.map(f32::to_bits) == second.map(f32::to_bits)
}

/// Designs all ordinary and quadrature kernels together, allocating only in preparation or a designer.
///
/// The ordinary lowpass of every crossover comes first, then their quadrature partners, then the fullband quadrature.
///
/// # Errors
///
/// Returns a transform error when an inverse FFT of a kernel target rejects its buffers.
pub fn design_kernels<const COUNT: usize>(
    crossovers: [f32; COUNT],
    sample_rate: f32,
    half_length: usize,
) -> Result<Vec<Vec<f32>>, CrossoverError> {
    let mut kernels = Vec::with_capacity(COUNT * 2 + 1);
    for crossover in crossovers {
        kernels.push(design_kernel(sample_rate, half_length, Some(crossover), false)?);
    }
    for crossover in crossovers {
        kernels.push(design_kernel(sample_rate, half_length, Some(crossover), true)?);
    }
    kernels.push(design_kernel(sample_rate, half_length, None, true)?);
    Ok(kernels)
}

/// Returns the magnitude that a linear-phase lowpass is designed for at a frequency, both in hertz.
///
/// It is a raised cosine over one octave on a logarithmic frequency axis.
/// The finite kernel smooths this target by the spectrum of its window.
#[must_use]
pub fn crossover_lowpass_magnitude(frequency: f64, crossover: f64) -> f64 {
    if frequency <= 0.0 {
        return 1.0;
    }
    let position = (frequency / crossover).log2();
    if position <= -TRANSITION_OCTAVES * 0.5 {
        1.0
    } else if position >= TRANSITION_OCTAVES * 0.5 {
        0.0
    } else {
        0.5 * (1.0 - (std::f64::consts::PI * position / TRANSITION_OCTAVES).sin())
    }
}

/// Samples a real-even lowpass or imaginary-odd quadrature target, then windows its centered inverse FFT.
fn design_kernel(
    sample_rate: f32,
    half_length: usize,
    crossover: Option<f32>,
    quadrature: bool,
) -> Result<Vec<f32>, CrossoverError> {
    let fft_size = half_length * 4;
    let inverse = RealFftPlanner::<f32>::new().plan_fft_inverse(fft_size);
    let mut spectrum = inverse.make_input_vec();
    for (bin, value) in spectrum.iter_mut().enumerate() {
        let frequency = bin as f64 * f64::from(sample_rate) / fft_size as f64;
        let magnitude =
            crossover.map_or(1.0, |cutoff| crossover_lowpass_magnitude(frequency, f64::from(cutoff))) as f32;
        *value = if quadrature {
            Complex32::new(
                0.0,
                if bin == 0 || bin == fft_size / 2 {
                    0.0
                } else {
                    -magnitude
                },
            )
        } else {
            Complex32::new(magnitude, 0.0)
        };
    }
    let mut impulse = inverse.make_output_vec();
    let mut scratch = inverse.make_scratch_vec();
    inverse.process_with_scratch(&mut spectrum, &mut impulse, &mut scratch)?;
    let normalization = 1.0 / fft_size as f64;
    let length = half_length * 2 + 1;
    let mut kernel = vec![0.0; length];
    if quadrature {
        for offset in 1..=half_length {
            let positive = impulse.get(offset).copied().unwrap_or_default();
            let negative = impulse.get(fft_size - offset).copied().unwrap_or_default();
            let value = ((f64::from(positive) - f64::from(negative))
                * 0.5
                * normalization
                * blackman_harris(half_length + offset, length)) as f32;
            if let Some(tap) = kernel.get_mut(half_length + offset) {
                *tap = value;
            }
            if let Some(tap) = kernel.get_mut(half_length - offset) {
                *tap = -value;
            }
        }
    } else {
        let mut taps = Vec::with_capacity(length);
        let mut sum = 0.0;
        for tap in 0..length {
            let circular = (tap + fft_size - half_length) % fft_size;
            let value = f64::from(impulse.get(circular).copied().unwrap_or_default())
                * normalization
                * blackman_harris(tap, length);
            taps.push(value);
            sum += value;
        }
        for (destination, value) in kernel.iter_mut().zip(taps) {
            *destination = (value / sum) as f32;
        }
    }
    Ok(kernel)
}

/// Evaluates the shared symmetric four-term window in double precision before rounding taps.
fn blackman_harris(index: usize, length: usize) -> f64 {
    let phase = std::f64::consts::TAU * index as f64 / (length - 1) as f64;
    let mut sign = 1.0;
    let mut result = 0.0;
    for (term, coefficient) in BLACKMAN_HARRIS.into_iter().enumerate() {
        result = (sign * coefficient).mul_add((term as f64 * phase).cos(), result);
        sign = -sign;
    }
    result
}
