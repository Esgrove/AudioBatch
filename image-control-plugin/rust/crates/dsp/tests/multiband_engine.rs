//! Low-level production FIR and convolution contracts with independent direct-convolution expectations.

#[path = "../src/convolver.rs"]
mod convolver;
#[path = "../src/correlation.rs"]
mod correlation;
#[path = "../src/crossover.rs"]
mod crossover;
#[path = "../src/denormal.rs"]
mod denormal;
#[path = "../src/kernel_worker.rs"]
mod kernel_worker;
#[path = "../src/multiband.rs"]
mod multiband;

use convolver::{KernelSpectra, PartitionedConvolver};
use crossover::{DEFAULT_CROSSOVERS, PARTITION_SIZE, design_kernels, half_length, order_crossovers};
use multiband::{BandControls, ControlOffsets, MultibandImager};

/// An output change that starts in a later partition leaves the current partition on the exact-neutral copy path,
/// then ramps to its target from its own sample.
/// Ramps advance as partitions are computed,
/// so a change starting at input frame 400 reaches the output from the partition computed
/// after that frame onward, which plays one partition later.
#[test]
fn later_offsets_keep_the_current_partition_exact() {
    let mut changed = MultibandImager::new(48_000.0).expect("imager");
    let mut reference = MultibandImager::new(48_000.0).expect("imager");
    changed.reset();
    reference.reset();
    let frames = changed.latency_samples() + 2048;
    let mut outputs = Vec::with_capacity(frames);
    for index in 0..frames {
        if index == 100 {
            let offsets = ControlOffsets {
                gain: 300,
                ..ControlOffsets::default()
            };
            assert!(changed.set_output_controls_at(0.5, 1.0, false, &offsets));
        }
        let phase = index as f32;
        let frame = [(phase * 0.01).sin() * 0.5, (phase * 0.013).cos() * 0.25];
        outputs.push((changed.process_frame(frame), reference.process_frame(frame)));
    }
    // Partitions computed before input frame 400 play unchanged, bit for bit, through output frame 511.
    for (index, (actual, expected)) in outputs.iter().enumerate().take(2 * PARTITION_SIZE) {
        assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits), "frame {index}");
    }
    let settled = 400 + PARTITION_SIZE + 960 + 16;
    let (actual, expected) = outputs.get(settled).copied().expect("settled frame");
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!(
            expected.mul_add(-0.5, actual).abs() < 1.0e-5,
            "frame {settled}: {actual} vs {expected}"
        );
    }
}

/// Re-sending unchanged controls with offsets, as every host block does,
/// never restarts a ramp or leaves the exact copy.
#[test]
fn unchanged_controls_with_offsets_stay_exact() {
    let mut offset = MultibandImager::new(48_000.0).expect("imager");
    let mut reference = MultibandImager::new(48_000.0).expect("imager");
    assert!(reference.set_full_band(1.0, 1.0, 1.0));
    offset.reset();
    reference.reset();
    let offsets = ControlOffsets {
        bands: [[37; 5]; 4],
        solo: 91,
        gain: 13,
        width: 7,
        delta: 300,
        mono: 0,
        full_band_mid: 53,
        full_band_side: 211,
    };
    for index in 0..offset.latency_samples() + 1024 {
        if index % 64 == 0 {
            offset.set_controls_at([BandControls::default(); 4], &offsets);
            assert!(offset.set_output_controls_at(1.0, 1.0, false, &offsets));
            assert!(offset.set_full_band_at(1.0, 1.0, 1.0, &offsets));
        }
        let phase = index as f32;
        let frame = [(phase * 0.02).sin() * 0.5, (phase * 0.007).cos() * 0.25];
        assert_eq!(
            offset.process_frame(frame).map(f32::to_bits),
            reference.process_frame(frame).map(f32::to_bits),
            "frame {index}"
        );
    }
}

#[test]
fn low_level_monitoring_api_publishes_unavailable_until_power_exists() {
    let mut imager = MultibandImager::new(48_000.0).expect("imager");
    imager.set_correlation_enabled(true);
    for _ in 0..256 {
        let _ = imager.process_frame([0.0; 2]);
    }
    assert!(imager.correlation_readings().iter().all(|value| value.is_nan()));
    assert!(imager.correlation_widths().iter().all(|value| value.is_nan()));
    assert!(imager.full_band_correlation().is_nan());
    assert!(imager.full_band_width().is_nan());
    assert!(imager.correlation_revision() > 0);
}

#[test]
fn partitioned_overlap_save_matches_independent_direct_convolution() {
    let taps: Vec<_> = (0..1027)
        .map(|sample| (sample as f32 * 0.071).cos() * (-0.006 * sample as f32).exp() * 0.01)
        .collect();
    let input: Vec<_> = (0..768).map(|sample| (sample as f32 * 0.037).sin()).collect();
    let kernels = KernelSpectra::new(std::slice::from_ref(&taps), DEFAULT_CROSSOVERS).expect("kernels");
    let mut convolver = PartitionedConvolver::new(kernels.partitions());
    let mut output = [0.0; PARTITION_SIZE];
    for block in 0..8 {
        let partition =
            std::array::from_fn(|sample| input.get(block * PARTITION_SIZE + sample).copied().unwrap_or_default());
        convolver.push_input(&partition);
        convolver.convolve(&kernels, 0, &mut output);
        for (sample, actual) in output.iter().enumerate() {
            let position = block * PARTITION_SIZE + sample;
            let expected: f64 = taps
                .iter()
                .enumerate()
                .filter_map(|(tap, &coefficient)| {
                    position
                        .checked_sub(tap)
                        .and_then(|source| input.get(source))
                        .map(|&value| f64::from(value) * f64::from(coefficient))
                })
                .sum();
            assert!(
                (f64::from(*actual) - expected).abs() < 2.0e-7,
                "sample {position}: {actual} vs {expected}"
            );
        }
    }
}

#[test]
fn frequency_sampled_lowpasses_are_symmetric_unity_dc_and_complementary() {
    let half_length = half_length(48_000.0).expect("rate");
    let kernels = design_kernels(DEFAULT_CROSSOVERS, 48_000.0, half_length).expect("design");
    for kernel in kernels.iter().take(3) {
        let sum: f64 = kernel.iter().map(|&value| f64::from(value)).sum();
        assert!((sum - 1.0).abs() < 1.0e-7);
        for (&positive, &negative) in kernel.iter().zip(kernel.iter().rev()) {
            assert!((positive - negative).abs() < 2.0e-8);
        }
    }
    for kernel in kernels.iter().skip(3) {
        for (&positive, &negative) in kernel.iter().zip(kernel.iter().rev()) {
            assert!((positive + negative).abs() < f32::EPSILON);
        }
    }
    for tap in 0..=half_length * 2 {
        let low = kernels
            .first()
            .and_then(|kernel| kernel.get(tap))
            .copied()
            .expect("tap");
        let low_mid = kernels.get(1).and_then(|kernel| kernel.get(tap)).copied().expect("tap");
        let high_mid = kernels.get(2).and_then(|kernel| kernel.get(tap)).copied().expect("tap");
        let delayed = f32::from(tap == half_length);
        let sum = low + (low_mid - low) + (high_mid - low_mid) + (delayed - high_mid);
        assert!((sum - delayed).abs() < 2.0e-8);
    }
}

#[test]
fn crossover_ordering_retains_minimum_third_octave_spacing() {
    let ordered = order_crossovers([20_000.0, -100.0, 1.0]).expect("finite");
    assert!(ordered.into_iter().all(|value| (20.0..=20_000.0).contains(&value)));
    for pair in ordered.windows(2) {
        let [lower, upper] = pair else { continue };
        assert!(*upper >= *lower * 1.259_921_1);
    }
}

#[test]
fn recovery_accepts_finite_amplitude_multipliers_through_two() {
    for recover in [0.0, 0.5, 1.0, 1.5, 2.0] {
        let controls = BandControls::new(1.0, 1.0, 0.0, recover, 0.0, false).expect("Recover in range");
        assert_eq!(controls.recover(), recover);
    }
    for recover in [-0.01, 2.0_f32.next_up(), f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(BandControls::new(1.0, 1.0, 0.0, recover, 0.0, false).is_none());
    }
}

#[test]
fn private_module_public_api_supports_warm_processing_and_offline_replacement() {
    let mut imager = MultibandImager::new(48_000.0).expect("rate");
    let controls = BandControls::new(0.7, 0.8, 0.4, 0.9, 0.2, false).expect("controls");
    assert!((controls.mid_gain() - 0.7).abs() < f32::EPSILON);
    assert!((controls.side_gain() - 0.8).abs() < f32::EPSILON);
    assert!((controls.width() - 0.4).abs() < f32::EPSILON);
    assert!((controls.recover() - 0.9).abs() < f32::EPSILON);
    assert!((controls.pan() - 0.2).abs() < f32::EPSILON);
    assert!(!controls.solo());
    imager.set_controls([controls; 4]);
    assert!(imager.set_output_controls(0.8, 1.0, true));
    imager.reset();
    imager.set_offline(true).expect("offline");
    assert!(imager.set_crossovers([80.0, 800.0, 8000.0]));
    for _ in 0..imager.latency_samples() + imager.tail_samples() {
        assert!(imager.process_frame([0.5, -0.25]).into_iter().all(f32::is_finite));
        assert!(imager.dry_reference().into_iter().all(f32::is_finite));
    }
    assert_eq!(imager.active_crossovers(), [80.0, 800.0, 8000.0]);
    assert!(!imager.kernel_worker_failed());
    assert!(imager.set_channels(1));
    assert!(imager.process_mono(0.5).is_finite());
}

/// Feeds independent, equal-power Mid and Side tones spread over all four bands.
/// The meter moments restart after 100 ms, once the 20 ms control ramps have settled,
/// so the following second measures only the current settings.
fn feed_full_band(imager: &mut MultibandImager) {
    for sample in 0..52_928_u32 {
        if sample == 4800 {
            imager.set_correlation_enabled(false);
            imager.set_correlation_enabled(true);
        }
        let (mid, side) = [55.0, 330.0, 2200.0, 9000.0]
            .into_iter()
            .fold((0.0, 0.0), |(mid, side), frequency| {
                let phase = std::f64::consts::TAU * frequency * f64::from(sample) / 48_000.0;
                (phase.cos().mul_add(0.1, mid), phase.sin().mul_add(0.1, side))
            });
        let _ = imager.process_frame([(mid + side) as f32, (mid - side) as f32]);
    }
}

/// The full-band meter reads the band sum after the full-band stage:
/// equal Mid and Side power measures width 1 and no correlation,
/// Width 0 leaves Mid alone with correlation 1 and width 0,
/// and a muted Mid leaves Side alone with correlation -1 and infinite width.
/// The band meters observe the bands before the stage, so the stage never changes them.
#[test]
fn full_band_meter_reads_the_band_sum_after_the_full_band_stage() {
    let mut imager = MultibandImager::new(48_000.0).expect("imager");
    imager.set_correlation_enabled(true);
    feed_full_band(&mut imager);
    let bands = imager.correlation_widths();
    assert!(
        (imager.full_band_width() - 1.0).abs() < 0.02,
        "{}",
        imager.full_band_width()
    );
    assert!(
        imager.full_band_correlation().abs() < 0.02,
        "{}",
        imager.full_band_correlation()
    );

    assert!(imager.set_full_band(1.0, 1.0, 0.0));
    feed_full_band(&mut imager);
    assert!(
        (imager.full_band_correlation() - 1.0).abs() < 1.0e-5,
        "correlation {} width {}",
        imager.full_band_correlation(),
        imager.full_band_width()
    );
    assert!(imager.full_band_width() < 1.0e-3);
    for (band, width) in imager.correlation_widths().into_iter().zip(bands) {
        assert!((band - width).abs() < 0.02, "band width {band} changed from {width}");
    }

    assert!(imager.set_full_band(0.0, 1.0, 1.0));
    feed_full_band(&mut imager);
    assert!((imager.full_band_correlation() + 1.0).abs() < 1.0e-5);
    assert_eq!(imager.full_band_width(), f32::INFINITY);
}
