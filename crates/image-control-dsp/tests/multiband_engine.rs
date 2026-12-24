//! Partition-level contracts of the multiband imager: event offsets, metering, and offline replacement.

use image_control_dsp::{BandControls, ControlOffsets, MultibandImager};
use plugin_shared_dsp::PARTITION_SIZE;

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
        channels: [[17; 3]; 4],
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
fn public_api_supports_warm_processing_and_offline_replacement() {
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

/// Constructs a settled imager with one control set in every band, metering its bands.
fn metered(bands: [BandControls; 4], delta: bool, channels: u8) -> MultibandImager {
    let mut imager = MultibandImager::new(48_000.0).expect("imager");
    assert!(imager.set_channels(channels));
    imager.set_controls(bands);
    assert!(imager.set_output_controls(0.8, 1.1, delta));
    imager.set_correlation_enabled(true);
    imager.reset();
    imager
}

/// Controls at rest use one set of levels for a whole partition.
/// A change that waits for a far later sample makes the other imager read its ramps at every sample,
/// and both give the same bits until that change starts.
#[test]
fn controls_at_rest_match_the_sample_by_sample_path_exactly() {
    let band = |mid, side, width, recover, pan, solo| {
        BandControls::new(mid, side, width, recover, pan, solo).expect("finite band controls")
    };
    let centered = [band(0.7, 1.3, 0.4, 0.9, 0.0, false); 4];
    let mut panned = centered;
    panned[1] = band(1.2, 0.6, 1.5, 0.0, -0.4, false);
    let mut soloed = panned;
    soloed[2] = band(1.0, 1.0, 1.0, 0.0, 0.25, true);
    let waiting = ControlOffsets {
        gain: 1_000_000,
        ..ControlOffsets::default()
    };
    for (bands, delta, channels) in [
        (centered, false, 2),
        (panned, true, 2),
        (soloed, true, 2),
        (centered, true, 1),
    ] {
        let mut resting = metered(bands, delta, channels);
        let mut stepped = metered(bands, delta, channels);
        assert!(stepped.set_output_controls_at(0.1, 1.1, delta, &waiting));
        for index in 0..resting.latency_samples() + 4 * PARTITION_SIZE {
            let phase = index as f32;
            let frame = [(phase * 0.21).sin() * 0.5, (phase * 0.013).cos() * 0.25];
            let output = resting.process_frame(frame);
            assert_eq!(output.map(f32::to_bits), stepped.process_frame(frame).map(f32::to_bits));
            assert_eq!(
                resting.dry_reference().map(f32::to_bits),
                stepped.dry_reference().map(f32::to_bits)
            );
        }
        assert_eq!(
            resting.correlation_readings().map(f32::to_bits),
            stepped.correlation_readings().map(f32::to_bits)
        );
        assert_eq!(resting.full_band_width().to_bits(), stepped.full_band_width().to_bits());
    }
}
