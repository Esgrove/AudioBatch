//! Contracts of the zero-latency band split: its bands, its phase-matched reference, recovery, and its glides.

#[path = "support/noise.rs"]
mod noise;
mod support;

use std::f64::consts::PI;

use image_control_dsp::MinimumPhaseSplit;
use plugin_shared_dsp::{BankSample, CrossoverSlope};

use noise::noise;
use support::transform;

/// Sample rate of the tests, in hertz.
const SAMPLE_RATE: f32 = 48_000.0;
/// Crossovers of the tests, in hertz.
const CROSSOVERS: [f32; 3] = [100.0, 500.0, 5000.0];
/// Crossovers that a glide moves to, in hertz.
const MOVED_CROSSOVERS: [f32; 3] = [150.0, 900.0, 7000.0];
/// Both crossover slopes.
const SLOPES: [CrossoverSlope; 2] = [CrossoverSlope::Decibels24, CrossoverSlope::Decibels48];
/// Frequencies in hertz around and between the crossovers.
const CHECK_FREQUENCIES: [f64; 9] = [30.0, 70.0, 100.0, 180.0, 500.0, 1200.0, 5000.0, 9000.0, 16_000.0];
/// Samples of a measured impulse response, which the lowest crossover decays within.
const RESPONSE_SAMPLES: usize = 32_768;
/// Largest difference of a measured linear magnitude from its analytical value.
const MAGNITUDE_TOLERANCE: f64 = 1.0e-5;
/// Samples after which every 20 ms glide has settled.
const SETTLED_SAMPLES: usize = 1000;

/// Returns a split with the test rate and crossovers.
fn split(slope: CrossoverSlope) -> MinimumPhaseSplit {
    MinimumPhaseSplit::new(SAMPLE_RATE, CROSSOVERS, slope)
}

/// Returns the signals of a split for a unit impulse in Mid or in Side.
fn impulse_response(split: &mut MinimumPhaseSplit, side: bool) -> Vec<BankSample<3>> {
    let impulse = [1.0, if side { -1.0 } else { 1.0 }];
    std::iter::once(impulse)
        .chain(std::iter::repeat_n([0.0; 2], RESPONSE_SAMPLES - 1))
        .map(|frame| split.process(frame, true))
        .collect()
}

/// Returns every value of a sample as its bits.
fn bits(sample: &BankSample<3>) -> Vec<u32> {
    [sample.mid, sample.side, sample.quadrature]
        .into_iter()
        .flatten()
        .chain([sample.quadrature_full])
        .chain(sample.dry)
        .map(f32::to_bits)
        .collect()
}

/// Asserts that two splits return the same bits for the same noise.
fn assert_same_output(actual: &mut MinimumPhaseSplit, expected: &mut MinimumPhaseSplit) {
    for (index, frame) in noise(3).take(4096).enumerate() {
        assert_eq!(
            bits(&actual.process(frame, true)),
            bits(&expected.process(frame, true)),
            "sample {index}"
        );
    }
}

/// Returns the analytical magnitude of the bands up to and including one, below a crossover and above the others.
fn band_magnitude(band: usize, frequency: f64, slope: CrossoverSlope) -> f64 {
    let order = match slope {
        CrossoverSlope::Decibels24 => 4,
        CrossoverSlope::Decibels48 => 8,
    };
    let power = |crossover: f32| {
        let warp = |frequency: f64| (PI * frequency / f64::from(SAMPLE_RATE)).tan();
        (warp(frequency) / warp(f64::from(crossover))).powi(order)
    };
    let highpasses: f64 = CROSSOVERS
        .into_iter()
        .take(band)
        .map(|crossover| power(crossover) / (1.0 + power(crossover)))
        .product();
    let lowpass = CROSSOVERS
        .get(band)
        .map_or(1.0, |&crossover| 1.0 / (1.0 + power(crossover)));
    highpasses * lowpass
}

/// Each band is the difference of neighbouring lowpasses, the highest one up to the reference,
/// has the Linkwitz-Riley magnitude, and starts at the impulse itself. The reference has a flat magnitude.
#[test]
fn bands_have_linkwitz_riley_magnitudes_and_a_flat_sum() {
    for slope in SLOPES {
        for side in [false, true] {
            let response = impulse_response(&mut split(slope), side);
            let signal = |sample: &BankSample<3>| if side { sample.side } else { sample.mid };
            assert!(response[0].dry[0].abs() > 1.0e-3);
            for frequency in CHECK_FREQUENCIES {
                for band in 0..4 {
                    let values = response.iter().map(|sample| {
                        let lowpasses = signal(sample);
                        let upper = lowpasses.get(band).copied().unwrap_or(sample.dry[0]);
                        upper - if band == 0 { 0.0 } else { lowpasses[band - 1] }
                    });
                    let measured = transform(values, frequency, f64::from(SAMPLE_RATE)).norm();
                    let expected = band_magnitude(band, frequency, slope);
                    assert!(
                        (measured - expected).abs() < MAGNITUDE_TOLERANCE,
                        "{slope:?} band {band} at {frequency} Hz: {measured} and {expected}"
                    );
                }
                for channel in 0..2 {
                    let reference = response.iter().map(|sample| sample.dry[channel]);
                    let measured = transform(reference, frequency, f64::from(SAMPLE_RATE)).norm();
                    assert!(
                        (measured - 1.0).abs() < MAGNITUDE_TOLERANCE,
                        "{measured} at {frequency} Hz"
                    );
                }
            }
        }
    }
}

/// While recovery is engaged, the quadrature Side lags the ordinary Side by 90 degrees with the same magnitude.
#[test]
fn engaged_recovery_keeps_the_quadrature_side_ninety_degrees_apart() {
    for slope in SLOPES {
        let mut split = split(slope);
        split.set_recovering(true);
        split.reset();
        let response = impulse_response(&mut split, true);
        for frequency in CHECK_FREQUENCIES {
            let rate = f64::from(SAMPLE_RATE);
            let ordinary = transform(response.iter().map(|sample| sample.dry[0]), frequency, rate);
            let quadrature = transform(response.iter().map(|sample| sample.quadrature_full), frequency, rate);
            let relation = quadrature / ordinary;
            assert!(
                (relation.norm() - 1.0).abs() < MAGNITUDE_TOLERANCE,
                "{relation} at {frequency} Hz"
            );
            assert!(
                (relation.arg().to_degrees() + 90.0).abs() < 1.0,
                "{} degrees at {frequency} Hz",
                relation.arg().to_degrees()
            );
        }
    }
}

/// Reset ends the recovery crossfade and the crossover glides, so the split continues like one that had settled.
#[test]
fn reset_settles_the_crossfade_and_the_glides() {
    let mut reset = split(CrossoverSlope::Decibels24);
    let mut settled = reset.clone();
    for split in [&mut reset, &mut settled] {
        split.set_recovering(true);
        split.set_crossovers(MOVED_CROSSOVERS);
    }
    for frame in noise(1).take(100) {
        let _ = reset.process(frame, true);
    }
    reset.reset();
    for _ in 0..SETTLED_SAMPLES {
        let _ = settled.process([0.0; 2], true);
    }
    assert_same_output(&mut reset, &mut settled);
}

/// Glided crossovers land exactly on the filters designed for their targets.
#[test]
fn glides_land_on_the_designed_crossovers() {
    let mut glided = split(CrossoverSlope::Decibels48);
    glided.set_crossovers(MOVED_CROSSOVERS);
    for _ in 0..SETTLED_SAMPLES {
        let _ = glided.process([0.0; 2], true);
    }
    let mut designed = MinimumPhaseSplit::new(SAMPLE_RATE, MOVED_CROSSOVERS, CrossoverSlope::Decibels48);
    assert_same_output(&mut glided, &mut designed);
}

/// Engaging and releasing recovery while a tone plays moves the output by no more per sample than the tone itself does,
/// within the change of phase that the crossfade spreads over 20 ms.
#[test]
fn engaging_recovery_crossfades_without_a_jump() {
    let frequency = 440.0_f32;
    let step = std::f32::consts::TAU * frequency / SAMPLE_RATE;
    let mut split = split(CrossoverSlope::Decibels24);
    let mut previous = 0.0;
    let mut largest = 0.0_f32;
    for index in 0..30_000 {
        match index {
            10_000 => split.set_recovering(true),
            20_000 => split.set_recovering(false),
            _ => {}
        }
        let tone = (step * index as f32).sin() * 0.5;
        let [left, _] = split.process([tone, tone], true).dry;
        if index > 5000 {
            largest = largest.max((left - previous).abs());
        }
        previous = left;
    }
    assert!(largest < step * 0.5 * 1.1, "largest step {largest}");
}

/// A non-finite sample leaves no history behind, in stereo and mono.
#[test]
fn a_non_finite_sample_clears_the_filters() {
    for poison in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for stereo in [true, false] {
            let mut poisoned = split(CrossoverSlope::Decibels48);
            let mut fresh = poisoned.clone();
            for frame in noise(5).take(300) {
                let _ = poisoned.process(frame, stereo);
            }
            let _ = poisoned.process([poison, 0.25], stereo);
            for frame in noise(6).take(300) {
                assert_eq!(
                    bits(&poisoned.process(frame, stereo)),
                    bits(&fresh.process(frame, stereo))
                );
            }
        }
    }
}

/// Mono input is the Mid of equal channels, and has no Side signals.
#[test]
fn mono_splits_its_channel_as_mid() {
    let mut mono = split(CrossoverSlope::Decibels24);
    let mut stereo = mono.clone();
    for [sample, _] in noise(7).take(2000) {
        let mono = mono.process([sample, f32::NAN], false);
        let stereo = stereo.process([sample; 2], true);
        assert_eq!(
            bits(&mono),
            bits(&BankSample {
                side: [0.0; 3],
                quadrature: [0.0; 3],
                quadrature_full: 0.0,
                ..stereo
            })
        );
    }
}

/// Changing the slope gives the filters of a split designed with it.
#[test]
fn a_changed_slope_starts_like_a_new_split() {
    let mut changed = split(CrossoverSlope::Decibels24);
    for frame in noise(8).take(500) {
        let _ = changed.process(frame, true);
    }
    changed.set_slope(CrossoverSlope::Decibels48);
    assert_same_output(&mut changed, &mut split(CrossoverSlope::Decibels48));
}
