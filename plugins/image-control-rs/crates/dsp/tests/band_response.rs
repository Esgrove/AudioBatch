//! The model of the realized bands against the responses of the real kernels and filters.

mod support;

use std::f64::consts::TAU;

use image_control_dsp::{
    BandResponseKey, BandResponseModel, CrossoverSlope, Imager, MinimumPhaseSplit, PhaseMode, PhaseSelection,
};
use plugin_shared_dsp::{crossover_lowpass_magnitude, design_kernels, half_length, order_crossovers};

use support::transform;

/// Crossover sets of the comparisons, in hertz, including the lowest ones, which the kernels cannot resolve.
const CROSSOVER_SETS: [[f32; 3]; 4] = [
    [100.0, 500.0, 5000.0],
    [20.0, 30.0, 50.0],
    [60.0, 1000.0, 15_000.0],
    [200.0, 8000.0, 20_000.0],
];
/// Frequencies of a comparison between its ends, spaced logarithmically.
const POINTS: usize = 40;

/// Returns the minimum-phase mode with a slope.
const fn minimum(slope: CrossoverSlope) -> PhaseSelection {
    PhaseSelection {
        mode: PhaseMode::Minimum,
        slope,
    }
}

/// Returns logarithmically spaced frequencies from 10 Hz to 45 percent of a sample rate, at most 20 kHz.
fn frequencies(sample_rate: f32) -> impl Iterator<Item = f64> {
    let highest = (f64::from(sample_rate) * 0.45).min(20_000.0);
    (0..=POINTS).map(move |point| 10.0 * (highest / 10.0).powf(point as f64 / POINTS as f64))
}

/// Returns the zero-phase response of a symmetric kernel at a frequency.
fn kernel_response(kernel: &[f32], frequency: f64, sample_rate: f32) -> f64 {
    let step = TAU * frequency / f64::from(sample_rate);
    let center = kernel.len() / 2;
    kernel
        .iter()
        .enumerate()
        .map(|(tap, &value)| f64::from(value) * (step * (tap as f64 - center as f64)).cos())
        .sum()
}

/// The linear-phase curves follow the designed kernels within 0.005, also where the kernels miss their target.
#[test]
fn linear_phase_bands_match_the_designed_kernels() {
    for sample_rate in [8000.0, 44_100.0, 48_000.0, 96_000.0] {
        let half_length = half_length(sample_rate).expect("supported rate");
        for requested in CROSSOVER_SETS {
            let crossovers = order_crossovers(requested).expect("finite crossovers");
            let kernels = design_kernels(crossovers, sample_rate, half_length).expect("kernels");
            let model = BandResponseModel::new(BandResponseKey::new(sample_rate, PhaseSelection::default(), requested));
            for frequency in frequencies(sample_rate) {
                let [low, low_mid, high_mid] =
                    std::array::from_fn(|index| kernel_response(&kernels[index], frequency, sample_rate));
                let measured = [low, low_mid - low, high_mid - low_mid, 1.0 - high_mid];
                for (band, (modelled, measured)) in model.magnitudes(frequency).into_iter().zip(measured).enumerate() {
                    assert!(
                        (modelled - measured).abs() < 0.005,
                        "{sample_rate} Hz, {crossovers:?}, band {band} at {frequency} Hz: {modelled} and {measured}"
                    );
                }
            }
        }
    }
}

/// A kernel cannot resolve a crossover at 20 Hz, so its response is off the target by more than a tenth there.
#[test]
fn low_crossovers_miss_their_target() {
    let half_length = half_length(48_000.0).expect("supported rate");
    let kernels = design_kernels([20.0, 500.0, 5000.0], 48_000.0, half_length).expect("kernels");
    let largest = frequencies(48_000.0)
        .map(|frequency| {
            (kernel_response(&kernels[0], frequency, 48_000.0) - crossover_lowpass_magnitude(frequency, 20.0)).abs()
        })
        .fold(0.0, f64::max);
    assert!(largest > 0.1, "largest deviation {largest}");
}

/// The minimum-phase curves are the magnitudes of the real filters for both slopes,
/// also where a low sample rate limits the highest crossover.
#[test]
fn minimum_phase_bands_match_the_filters() {
    for sample_rate in [22_050.0, 48_000.0] {
        for slope in [CrossoverSlope::Decibels24, CrossoverSlope::Decibels48] {
            for requested in [CROSSOVER_SETS[0], CROSSOVER_SETS[3]] {
                let crossovers = order_crossovers(requested).expect("finite crossovers");
                let mut split = MinimumPhaseSplit::new(sample_rate, crossovers, slope);
                let response: Vec<_> = std::iter::once([1.0; 2])
                    .chain(std::iter::repeat_n([0.0; 2], 32_767))
                    .map(|frame| {
                        let sample = split.process(frame, true);
                        let [low, low_mid, high_mid] = sample.mid;
                        [low, low_mid - low, high_mid - low_mid, sample.dry[0] - high_mid]
                    })
                    .collect();
                let model = BandResponseModel::new(BandResponseKey::new(sample_rate, minimum(slope), requested));
                for frequency in frequencies(sample_rate) {
                    for (band, modelled) in model.magnitudes(frequency).into_iter().enumerate() {
                        let values = response.iter().map(|bands| bands[band]);
                        let measured = transform(values, frequency, f64::from(sample_rate)).norm();
                        assert!(
                            (modelled - measured).abs() < 1.0e-4,
                            "{sample_rate} Hz, {slope:?}, band {band} at {frequency} Hz: {modelled} and {measured}"
                        );
                    }
                }
            }
        }
    }
}

/// The linear-phase bands share the whole signal, so their magnitudes sum to one at every frequency.
/// Only the highest minimum-phase band passes anything from the Nyquist frequency up.
#[test]
fn bands_share_the_signal() {
    let model = BandResponseModel::new(BandResponseKey::new(
        48_000.0,
        PhaseSelection::default(),
        [20.0, 30.0, 5000.0],
    ));
    for frequency in frequencies(48_000.0).chain([0.0, 24_000.0]) {
        let magnitudes = model.magnitudes(frequency);
        assert!(
            magnitudes
                .iter()
                .all(|magnitude| (0.0..=1.0 + 1.0e-12).contains(magnitude))
        );
        assert!((magnitudes.iter().sum::<f64>() - 1.0).abs() < 1.0e-9, "{magnitudes:?}");
    }
    let key = BandResponseKey::new(8000.0, minimum(CrossoverSlope::default()), CROSSOVER_SETS[0]);
    let nyquist = BandResponseModel::new(key).magnitudes(4000.0);
    assert!(
        nyquist
            .into_iter()
            .zip([0.0, 0.0, 0.0, 1.0])
            .all(|(actual, expected)| (actual - expected).abs() < 1.0e-12)
    );
}

/// The key follows what the processing realizes: its prepared rate, its phase mode, and its ordered crossovers.
/// The slope matters only in minimum phase, and an equal key leaves the curves alone.
#[test]
fn the_key_changes_only_with_the_realized_bands() {
    let mut imager = Imager::new();
    let shared = imager.shared();
    let mut model = BandResponseModel::new(shared.band_response_key());
    assert!(!model.update(shared.band_response_key()));
    assert!(imager.prepare(96_000.0));
    assert!(model.update(shared.band_response_key()));
    assert_eq!(model.key().sample_rate().to_bits(), 96_000.0_f32.to_bits());
    shared.set_crossover_slope(CrossoverSlope::Decibels48);
    assert!(!model.update(shared.band_response_key()));
    shared.set_phase_mode(PhaseMode::Minimum);
    assert!(model.update(shared.band_response_key()));
    shared.set_crossover_slope(CrossoverSlope::Decibels24);
    assert!(model.update(shared.band_response_key()));
    shared.set_crossover(0, 700.0);
    assert!(model.update(shared.band_response_key()));
    let [low, middle, high] = model.key().crossovers();
    assert!(low < middle && middle < high);
    // An updated model equals a new one, including the lobe of its rate.
    shared.set_phase_mode(PhaseMode::Linear);
    assert!(model.update(shared.band_response_key()));
    let fresh = BandResponseModel::new(shared.band_response_key());
    for frequency in frequencies(96_000.0) {
        assert_eq!(
            model.magnitudes(frequency).map(f64::to_bits),
            fresh.magnitudes(frequency).map(f64::to_bits)
        );
    }
}

/// An unsupported rate or a non-finite crossover still gives finite curves.
#[test]
fn malformed_requests_give_finite_curves() {
    for (sample_rate, crossover) in [(f32::NAN, 100.0), (0.0, 100.0), (48_000.0, f32::INFINITY)] {
        let key = BandResponseKey::new(sample_rate, PhaseSelection::default(), [crossover, 500.0, 5000.0]);
        assert!(
            BandResponseModel::new(key)
                .magnitudes(1000.0)
                .into_iter()
                .all(f64::is_finite)
        );
    }
}
