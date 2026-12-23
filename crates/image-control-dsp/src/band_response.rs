//! Magnitudes that the four bands really have, so the editor draws what the crossovers do.
//!
//! A linear-phase kernel is modelled as its target smoothed by the main lobe of the window's spectrum.
//! That matters below about 100 Hz, where the kernel cannot resolve a transition of one octave.
//! The minimum-phase crossovers are Linkwitz-Riley filters in a tree, whose magnitudes are analytical.
//! Everything here runs in the editor or in tests, never on the audio thread.

use std::f64::consts::PI;

use plugin_shared_dsp::{
    BLACKMAN_HARRIS, CrossoverSlope, MAX_DESIGN_FREQUENCY_RATIO, PhaseMode, PhaseSelection, TRANSITION_OCTAVES,
    crossover_lowpass_magnitude, half_length, order_crossovers,
};

/// Samples across the main lobe of the window, which keep the model's error well below a display pixel.
const LOBE_SAMPLES: usize = 129;
/// Half width of the main lobe of the window, in bins of a transform over twice the kernel's half length.
const LOBE_HALF_WIDTH_BINS: f64 = 4.0;
/// Below this magnitude the sine in the denominator of the Dirichlet kernel counts as zero, where the kernel peaks.
const DIRICHLET_SINGULARITY: f64 = 1.0e-15;
/// Sample rate that replaces an unsupported one, in hertz.
const REFERENCE_SAMPLE_RATE: f32 = 48_000.0;

/// Everything that the band magnitudes depend on, so equal keys draw equal curves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BandResponseKey {
    /// Bits of the sample rate in hertz.
    sample_rate: u32,
    /// Phase mode and slope, with the default slope in linear phase, which does not use it.
    phase: PhaseSelection,
    /// Bits of the ordered crossover frequencies in hertz.
    crossovers: [u32; 3],
}

/// Evaluates the magnitudes of the four bands for one key.
#[derive(Clone, Debug)]
pub struct BandResponseModel {
    /// Sample rate, phase mode, and crossovers that the magnitudes are for.
    key: BandResponseKey,
    /// Main lobe of the kernel window at the sample rate of the key.
    lobe: WindowLobe,
}

/// Main lobe of the spectrum of the kernel window, sampled over frequency.
#[derive(Clone, Debug)]
struct WindowLobe {
    /// Samples from the lowest to the highest frequency, with weights that sum to one.
    samples: [LobeSample; LOBE_SAMPLES],
    /// Half width of the lobe, in hertz.
    half_width: f64,
}

/// One sample of the main lobe.
#[derive(Clone, Copy, Debug, Default)]
struct LobeSample {
    /// Frequency offset from the center of the lobe, in hertz.
    offset: f64,
    /// Share of the lobe that the sample stands for.
    weight: f64,
}

/// Magnitudes of one Linkwitz-Riley crossover at one frequency.
#[derive(Clone, Copy)]
struct CrossoverMagnitudes {
    /// Magnitude of the lowpass.
    lowpass: f64,
    /// Magnitude of the highpass.
    highpass: f64,
}

impl BandResponseKey {
    /// Describes the bands of a sample rate in hertz, a phase selection, and requested crossovers in hertz.
    ///
    /// The crossovers are ordered as the processing orders them.
    /// An unsupported rate counts as 48 kHz, and a request with a non-finite crossover as crossovers at 20 Hz.
    #[must_use]
    pub fn new(sample_rate: f32, phase: PhaseSelection, crossovers: [f32; 3]) -> Self {
        let sample_rate = if half_length(sample_rate).is_ok() {
            sample_rate
        } else {
            REFERENCE_SAMPLE_RATE
        };
        Self {
            sample_rate: sample_rate.to_bits(),
            phase: match phase.mode {
                PhaseMode::Linear => PhaseSelection::default(),
                PhaseMode::Minimum => phase,
            },
            crossovers: order_crossovers(crossovers).unwrap_or([20.0; 3]).map(f32::to_bits),
        }
    }

    /// Returns the sample rate in hertz.
    #[must_use]
    pub const fn sample_rate(&self) -> f32 {
        f32::from_bits(self.sample_rate)
    }

    /// Returns the crossover frequencies in hertz, in ascending order.
    #[must_use]
    pub fn crossovers(&self) -> [f32; 3] {
        self.crossovers.map(f32::from_bits)
    }
}

impl BandResponseModel {
    /// Prepares the model for a key.
    #[must_use]
    pub fn new(key: BandResponseKey) -> Self {
        Self {
            key,
            lobe: WindowLobe::new(key.sample_rate()),
        }
    }

    /// Returns the key that the magnitudes are for.
    #[must_use]
    pub const fn key(&self) -> BandResponseKey {
        self.key
    }

    /// Changes the key and returns whether that changes the magnitudes, so the caller can keep curves it has drawn.
    pub fn update(&mut self, key: BandResponseKey) -> bool {
        if key == self.key {
            return false;
        }
        if key.sample_rate != self.key.sample_rate {
            self.lobe = WindowLobe::new(key.sample_rate());
        }
        self.key = key;
        true
    }

    /// Returns the linear magnitude of each band at a frequency in hertz, from the lowest band to the highest.
    ///
    /// The linear-phase bands are differences of zero-phase lowpasses,
    /// so their magnitudes are the differences of the lowpass magnitudes.
    /// A minimum-phase band passes the highpass of every crossover below it and the lowpass of the one above it.
    /// The allpasses that align the lower bands have a unit magnitude.
    #[must_use]
    pub fn magnitudes(&self, frequency: f64) -> [f64; 4] {
        let crossovers = self.key.crossovers().map(f64::from);
        match self.key.phase.mode {
            PhaseMode::Linear => {
                let [low, low_mid, high_mid] =
                    crossovers.map(|crossover| self.lobe.lowpass_magnitude(frequency, crossover));
                [low, low_mid - low, high_mid - low_mid, 1.0 - high_mid].map(|magnitude| magnitude.max(0.0))
            }
            PhaseMode::Minimum => {
                let sample_rate = f64::from(self.key.sample_rate());
                let mut highpassed = 1.0;
                let [low, low_mid, high_mid] = crossovers.map(|crossover| {
                    let filters = CrossoverMagnitudes::new(frequency, crossover, sample_rate, self.key.phase.slope);
                    let band = highpassed * filters.lowpass;
                    highpassed *= filters.highpass;
                    band
                });
                [low, low_mid, high_mid, highpassed]
            }
        }
    }
}

impl WindowLobe {
    /// Samples the lobe for the kernels of a supported sample rate in hertz.
    /// The kernels have a unit sum, which makes the smoothed target one at zero hertz, so the weights sum to one.
    fn new(sample_rate: f32) -> Self {
        let half_length = half_length(sample_rate).unwrap_or(4096) as f64;
        let half_angle = LOBE_HALF_WIDTH_BINS * PI / half_length;
        let half_width = half_angle * f64::from(sample_rate) / (2.0 * PI);
        let last = LOBE_SAMPLES - 1;
        let mut samples = std::array::from_fn(|index| {
            let position = (index as f64 / last as f64).mul_add(2.0, -1.0);
            // Trapezoidal integration halves the two end samples.
            let edge = if index == 0 || index == last { 0.5 } else { 1.0 };
            LobeSample {
                offset: position * half_width,
                weight: window_spectrum(position * half_angle, half_length) * edge,
            }
        });
        let sum: f64 = samples.iter().map(|sample| sample.weight).sum();
        for LobeSample { weight, .. } in &mut samples {
            *weight /= sum;
        }
        Self { samples, half_width }
    }

    /// Returns the magnitude of the linear-phase lowpass of a crossover at a frequency, both in hertz.
    /// A frequency whose whole lobe lies in the passband or the stopband returns the target exactly.
    fn lowpass_magnitude(&self, frequency: f64, crossover: f64) -> f64 {
        let half_transition = (TRANSITION_OCTAVES * 0.5).exp2();
        if frequency + self.half_width <= crossover / half_transition {
            return 1.0;
        }
        if frequency - self.half_width >= crossover * half_transition {
            return 0.0;
        }
        // The target of a real filter is even in frequency, so negative frequencies fold back.
        self.samples
            .iter()
            .map(|sample| sample.weight * crossover_lowpass_magnitude((frequency - sample.offset).abs(), crossover))
            .sum()
    }
}

impl CrossoverMagnitudes {
    /// Evaluates a crossover at a frequency, both in hertz.
    ///
    /// The filters are designed with the bilinear transform at the prewarped crossover.
    /// With `w = tan(pi f / rate) / tan(pi crossover / rate)`,
    /// the lowpass is `1 / (1 + w^n)` and the highpass `w^n / (1 + w^n)`,
    /// where `n` is 4 for 24 dB per octave and 8 for 48 dB per octave.
    /// The crossover has the same upper limit as in the filters.
    /// At and above the Nyquist frequency only the highpass passes.
    fn new(frequency: f64, crossover: f64, sample_rate: f64, slope: CrossoverSlope) -> Self {
        if frequency >= sample_rate * 0.5 {
            return Self {
                lowpass: 0.0,
                highpass: 1.0,
            };
        }
        let designed = crossover.min(MAX_DESIGN_FREQUENCY_RATIO * sample_rate);
        let warped = (PI * frequency / sample_rate).tan() / (PI * designed / sample_rate).tan();
        let power = warped.powi(match slope {
            CrossoverSlope::Decibels24 => 4,
            CrossoverSlope::Decibels48 => 8,
        });
        let lowpass = 1.0 / (1.0 + power);
        Self {
            lowpass,
            highpass: 1.0 - lowpass,
        }
    }
}

/// Returns the spectrum of the centered kernel window at an angular frequency in radians per sample.
/// Around its center every cosine term of the window is positive,
/// so the spectrum is a sum of Dirichlet kernels shifted by multiples of pi over the half length.
fn window_spectrum(angle: f64, half_length: f64) -> f64 {
    BLACKMAN_HARRIS
        .into_iter()
        .enumerate()
        .map(|(term, coefficient)| {
            let shift = PI * term as f64 / half_length;
            coefficient * 0.5 * (dirichlet(angle - shift, half_length) + dirichlet(angle + shift, half_length))
        })
        .sum()
}

/// Returns the spectrum of a rectangular window over the half length on both sides of its center.
fn dirichlet(angle: f64, half_length: f64) -> f64 {
    let denominator = (angle * 0.5).sin();
    if denominator.abs() < DIRICHLET_SINGULARITY {
        2.0_f64.mul_add(half_length, 1.0)
    } else {
        ((half_length + 0.5) * angle).sin() / denominator
    }
}
