//! Zero-latency quadrature allpass pair: two parallel IIR paths whose outputs differ in phase by 90 degrees.
//!
//! The reference path carries Mid and the ordinary Side, and the quadrature path the Side that recovery adds to Mid,
//! so all three share one phase response and keep their magnitudes.
//! The coefficients come from the elliptic polyphase halfband design,
//! evaluated with a quarter-rate frequency shift so the two paths differ by 90 degrees instead of 180.
//! Designing belongs to preparation. Processing is in double precision and neither allocates nor locks.

use std::f64::consts::{FRAC_PI_4, PI, TAU};

use realfft::num_complex::Complex64;

/// Lowest frequency the quadrature phase bound covers, in hertz.
pub const QUADRATURE_LOWEST_FREQUENCY: f64 = 20.0;
/// Highest frequency the quadrature phase bound covers, in hertz, unless the sample rate limits it.
pub const QUADRATURE_HIGHEST_FREQUENCY: f64 = 20_000.0;
/// Share of the sample rate that caps the covered band at high frequencies.
pub const QUADRATURE_HIGHEST_SHARE: f64 = 0.45;
/// Largest deviation from 90 degrees that a design accepts within the covered band, in degrees.
pub const QUADRATURE_PHASE_TOLERANCE_DEGREES: f64 = 1.0;

/// Most second-order allpass sections of one path.
const MAX_SECTIONS: usize = 16;
/// Fewest and most coefficients the design search tries, split evenly between the two paths.
const COEFFICIENT_COUNTS: std::ops::RangeInclusive<usize> = 4..=MAX_SECTIONS * 2;
/// Share of the lowest covered frequency where the transition band of the design ends,
/// so the phase bound already holds at [`QUADRATURE_LOWEST_FREQUENCY`].
const TRANSITION_SHARE: f64 = 0.9;
/// Widest transition band of a design, as a share of the sample rate below the halfband edge at one half.
/// Only sample rates that leave nothing of the covered band reach it, and their pair is still a stable allpass.
const MAX_TRANSITION: f64 = 0.45;
/// Number of logarithmically spaced frequencies the design search checks.
const PHASE_CHECK_POINTS: usize = 512;
/// Series terms smaller than this do not change the elliptic sums.
const SERIES_TERM_LIMIT: f64 = 1.0e-100;
/// Most terms an elliptic sum takes, far more than any design needs.
const MAX_SERIES_TERMS: i32 = 256;
/// Phase difference that the two paths aim for, in degrees.
const QUADRATURE_DEGREES: f64 = 90.0;

/// Coefficients of the two allpass paths for one sample rate.
///
/// Relative to the reference path, the quadrature path lags by 90 degrees,
/// so a cosine on the reference path appears as a sine on the quadrature path.
#[derive(Clone, Debug, PartialEq)]
pub struct QuadratureDesign {
    /// Path of Mid and the ordinary Side.
    pub reference: AllpassCoefficients,
    /// Path of the Side that recovery adds to Mid.
    pub quadrature: AllpassCoefficients,
    /// Largest deviation from 90 degrees within the covered band, in degrees, as measured by the design search.
    pub phase_error_degrees: f64,
}

/// Coefficients of one allpass path.
///
/// Each coefficient `c` forms the section `(c - z^-2) / (1 - c z^-2)`.
#[derive(Clone, Debug, PartialEq)]
pub struct AllpassCoefficients {
    /// Section coefficients, of which the first `section_count` are used.
    sections: [f64; MAX_SECTIONS],
    /// Number of used sections.
    section_count: usize,
    /// Whether the path also delays its input by one sample, as the quadrature path does.
    delayed: bool,
}

/// One allpass path, which processes one signal sample by sample.
#[derive(Clone, Debug)]
pub struct AllpassPath {
    /// Coefficients of the path.
    coefficients: AllpassCoefficients,
    /// Section states, of which only those of used sections change.
    states: [AllpassSectionState; MAX_SECTIONS],
    /// Previous input, for the one-sample delay of the quadrature path.
    delayed_input: f64,
}

/// Elliptic parameters of a halfband design with a given transition band.
#[derive(Clone, Copy)]
struct TransitionParameters {
    /// Squared selectivity factor.
    modulus: f64,
    /// Nome of the elliptic functions.
    nome: f64,
}

/// State of one second-order allpass section in `z^-2`.
#[derive(Clone, Copy, Debug, Default)]
struct AllpassSectionState {
    /// The last two inputs, the newest first.
    inputs: [f64; 2],
    /// The last two outputs, the newest first.
    outputs: [f64; 2],
}

impl QuadratureDesign {
    /// Designs the smallest pair whose phase difference stays within [`QUADRATURE_PHASE_TOLERANCE_DEGREES`]
    /// of 90 degrees over the covered band, for a positive sample rate in hertz.
    ///
    /// Returns the largest design when no smaller one meets the bound.
    /// That happens above about 768 kHz, where the truncated series of the nome limits the precision,
    /// and the deviation stays below five degrees up to 2,822,400 Hz.
    /// Runs during preparation, because the search takes far longer than a processing callback allows.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = f64::from(sample_rate);
        let mut design = Self::with_coefficients(sample_rate, *COEFFICIENT_COUNTS.start());
        for count in COEFFICIENT_COUNTS.step_by(2).skip(1) {
            if design.phase_error_degrees <= QUADRATURE_PHASE_TOLERANCE_DEGREES {
                break;
            }
            design = Self::with_coefficients(sample_rate, count);
        }
        design
    }

    /// Designs a pair with a total number of coefficients, which alternate between the paths.
    fn with_coefficients(sample_rate: f64, count: usize) -> Self {
        let transition = (QUADRATURE_LOWEST_FREQUENCY * TRANSITION_SHARE / sample_rate).min(MAX_TRANSITION);
        let parameters = TransitionParameters::new(transition);
        let every_second = |first: usize| {
            (first..count)
                .step_by(2)
                .map(move |index| parameters.coefficient(count, index))
        };
        let mut design = Self {
            reference: AllpassCoefficients::new(every_second(0), false),
            quadrature: AllpassCoefficients::new(every_second(1), true),
            phase_error_degrees: 0.0,
        };
        design.phase_error_degrees = design.measure_phase_error(sample_rate);
        design
    }

    /// Returns the largest deviation from 90 degrees between the paths within the covered band.
    /// A sample rate that leaves nothing of the band has no deviation.
    fn measure_phase_error(&self, sample_rate: f64) -> f64 {
        let highest = QUADRATURE_HIGHEST_FREQUENCY.min(sample_rate * QUADRATURE_HIGHEST_SHARE);
        if highest <= QUADRATURE_LOWEST_FREQUENCY {
            return 0.0;
        }
        let ratio = (highest / QUADRATURE_LOWEST_FREQUENCY).ln();
        (0..PHASE_CHECK_POINTS)
            .map(|point| {
                let position = point as f64 / (PHASE_CHECK_POINTS - 1) as f64;
                let frequency = QUADRATURE_LOWEST_FREQUENCY * (ratio * position).exp();
                let angular_frequency = TAU * frequency / sample_rate;
                let difference =
                    self.reference.response(angular_frequency) / self.quadrature.response(angular_frequency);
                (difference.arg().to_degrees() - QUADRATURE_DEGREES).abs()
            })
            .fold(0.0, f64::max)
    }
}

impl AllpassCoefficients {
    /// Collects the section coefficients of one path.
    fn new(coefficients: impl Iterator<Item = f64>, delayed: bool) -> Self {
        let mut sections = [0.0; MAX_SECTIONS];
        let mut section_count = 0;
        for (section, coefficient) in sections.iter_mut().zip(coefficients) {
            *section = coefficient;
            section_count += 1;
        }
        Self {
            sections,
            section_count,
            delayed,
        }
    }

    /// Returns the coefficient of each used section.
    pub fn sections(&self) -> impl Iterator<Item = f64> {
        self.sections.iter().copied().take(self.section_count)
    }

    /// Returns whether the path also delays its input by one sample.
    #[must_use]
    pub const fn is_delayed(&self) -> bool {
        self.delayed
    }

    /// Evaluates the frequency response at an angular frequency in radians per sample.
    fn response(&self, angular_frequency: f64) -> Complex64 {
        let delay_squared = Complex64::from_polar(1.0, -2.0 * angular_frequency);
        let start = if self.delayed {
            Complex64::from_polar(1.0, -angular_frequency)
        } else {
            Complex64::ONE
        };
        self.sections().fold(start, |response, coefficient| {
            response * (coefficient - delay_squared) / (1.0 - delay_squared * coefficient)
        })
    }
}

impl AllpassPath {
    /// Creates a path without signal history.
    #[must_use]
    pub const fn new(coefficients: AllpassCoefficients) -> Self {
        Self {
            coefficients,
            states: [AllpassSectionState {
                inputs: [0.0; 2],
                outputs: [0.0; 2],
            }; MAX_SECTIONS],
            delayed_input: 0.0,
        }
    }

    /// Filters one sample through every section, each computing `y[n] = c x[n] - x[n-2] + c y[n-2]`.
    #[must_use]
    #[inline]
    pub fn process(&mut self, input: f64) -> f64 {
        let first = if self.coefficients.delayed {
            std::mem::replace(&mut self.delayed_input, input)
        } else {
            input
        };
        self.coefficients
            .sections()
            .zip(&mut self.states)
            .fold(first, |signal, (coefficient, state)| state.process(signal, coefficient))
    }

    /// Returns whether the signal history is finite.
    ///
    /// A non-finite input sample stays in the recursive outputs forever,
    /// so the owner checks this once per block and resets the path when it fails.
    #[must_use]
    pub fn has_finite_state(&self) -> bool {
        self.delayed_input.is_finite() && self.states.iter().all(AllpassSectionState::is_finite)
    }

    /// Clears the signal history without changing the coefficients.
    pub fn reset(&mut self) {
        self.states = [AllpassSectionState::default(); MAX_SECTIONS];
        self.delayed_input = 0.0;
    }
}

impl TransitionParameters {
    /// Computes the elliptic parameters for a transition band given as a share of the sample rate below one half.
    fn new(transition: f64) -> Self {
        let selectivity = (2.0_f64.mul_add(-transition, 1.0) * FRAC_PI_4).tan();
        let modulus = selectivity * selectivity;
        let root = modulus.mul_add(-modulus, 1.0).powf(0.25);
        let ratio = 0.5 * (1.0 - root) / (1.0 + root);
        let ratio_fourth = ratio.powi(4);
        let series = 150.0_f64.mul_add(ratio_fourth, 15.0).mul_add(ratio_fourth, 2.0);
        Self {
            modulus,
            nome: ratio * series.mul_add(ratio_fourth, 1.0),
        }
    }

    /// Computes one allpass coefficient of a halfband polyphase design with a total number of coefficients.
    fn coefficient(self, count: usize, index: usize) -> f64 {
        let angle = (index + 1) as f64 * PI / (count * 2 + 1) as f64;
        let numerator = self.numerator_series(angle) * self.nome.powf(0.25);
        let value = numerator / (self.denominator_series(angle) + 0.5);
        let value_squared = value * value;
        let product = value_squared.mul_add(-self.modulus, 1.0) * (1.0 - value_squared / self.modulus);
        let root = product.sqrt() / (1.0 + value_squared);
        (1.0 - root) / (1.0 + root)
    }

    /// Sums the numerator series of the elliptic function value at an angle.
    fn numerator_series(self, angle: f64) -> f64 {
        alternating_series(0, |index| {
            self.nome.powi(index * (index + 1)) * (f64::from(index * 2 + 1) * angle).sin()
        })
    }

    /// Sums the denominator series of the elliptic function value at an angle.
    fn denominator_series(self, angle: f64) -> f64 {
        -alternating_series(1, |index| {
            self.nome.powi(index * index) * (f64::from(index * 2) * angle).cos()
        })
    }
}

impl AllpassSectionState {
    /// Filters one sample through this section.
    #[inline]
    fn process(&mut self, input: f64, coefficient: f64) -> f64 {
        let [newest_input, oldest_input] = self.inputs;
        let [newest_output, oldest_output] = self.outputs;
        let output = coefficient.mul_add(input + oldest_output, -oldest_input);
        self.inputs = [input, newest_input];
        self.outputs = [output, newest_output];
        output
    }

    /// Returns whether the history of this section is finite.
    fn is_finite(&self) -> bool {
        self.inputs.into_iter().chain(self.outputs).all(f64::is_finite)
    }
}

/// Sums terms with alternating signs, starting with a positive one at the first index,
/// until a term falls to `SERIES_TERM_LIMIT` or after `MAX_SERIES_TERMS` terms.
fn alternating_series(first: i32, term: impl Fn(i32) -> f64) -> f64 {
    let mut sum = 0.0;
    let mut sign = 1.0;
    for index in first..first + MAX_SERIES_TERMS {
        let value = term(index) * sign;
        sum += value;
        sign = -sign;
        if value.abs() <= SERIES_TERM_LIMIT {
            break;
        }
    }
    sum
}
