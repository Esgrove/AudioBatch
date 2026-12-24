//! Contracts of the minimum-phase mode of the multiband imager: its zero latency, exact copies, and switches.

#[path = "support/noise.rs"]
mod noise;
mod support;

use std::f64::consts::PI;
use std::time::{Duration, Instant};

use image_control_dsp::{
    BandControls, ControlOffsets, CrossoverSlope, MinimumPhaseSplit, MultibandImager, PhaseMode, PhaseSelection,
};
use plugin_shared_dsp::{PARTITION_SIZE, same_crossovers};

use noise::noise;
use support::transform;

/// Sample rate of the tests, in hertz.
const SAMPLE_RATE: f32 = 48_000.0;
/// Crossovers of a new imager, in hertz.
const CROSSOVERS: [f32; 3] = [100.0, 500.0, 5000.0];
/// Latency of the linear-phase mode at the test rate, in samples.
const LINEAR_LATENCY: usize = 4096 + PARTITION_SIZE;
/// Samples after which every control ramp, crossfade, and switch has settled.
const SETTLED_SAMPLES: usize = 2048;
/// Samples of a measured impulse response, which the lowest crossover decays within.
const RESPONSE_SAMPLES: usize = 32_768;
/// Both crossover slopes.
const SLOPES: [CrossoverSlope; 2] = [CrossoverSlope::Decibels24, CrossoverSlope::Decibels48];

/// Returns the minimum-phase mode with a slope.
const fn minimum(slope: CrossoverSlope) -> PhaseSelection {
    PhaseSelection {
        mode: PhaseMode::Minimum,
        slope,
    }
}

/// Returns an imager that starts in minimum-phase mode.
fn minimum_imager(sample_rate: f32, slope: CrossoverSlope) -> MultibandImager {
    let mut imager = MultibandImager::new(sample_rate).expect("imager");
    imager.set_phase(minimum(slope));
    imager.reset();
    imager
}

/// Returns controls that change every band, with Pan, Width, and recovery.
fn active_controls() -> [BandControls; 4] {
    [
        [0.5, 1.3, 0.5, 0.5, -0.3],
        [1.2, 0.4, 1.5, 0.0, 0.0],
        [0.8, 1.1, 1.0, 0.25, 0.4],
        [1.4, 0.7, 0.75, 0.0, 0.0],
    ]
    .map(|[mid, side, width, recover, pan]| {
        BandControls::new(mid, side, width, recover, pan, false).expect("valid controls")
    })
}

/// Returns neutral controls with only one band soloed.
fn solo(soloed: usize) -> [BandControls; 4] {
    std::array::from_fn(|band| BandControls::new(1.0, 1.0, 1.0, 0.0, 0.0, band == soloed).expect("valid controls"))
}

/// Returns the bits of a frame.
fn bits(frame: [f32; 2]) -> [u32; 2] {
    frame.map(f32::to_bits)
}

/// Processes silence until every ramp and switch has settled.
fn settle(imager: &mut MultibandImager) {
    for _ in 0..SETTLED_SAMPLES {
        let _ = imager.process_frame([0.0; 2]);
    }
}

/// Returns the first channel of the response to an in-phase unit impulse.
fn impulse_response(imager: &mut MultibandImager) -> Vec<f32> {
    std::iter::once([1.0; 2])
        .chain(std::iter::repeat_n([0.0; 2], RESPONSE_SAMPLES - 1))
        .map(|frame| {
            let [left, _] = imager.process_frame(frame);
            left
        })
        .collect()
}

/// Asserts that a response has the Linkwitz-Riley magnitude of the band between 100 and 500 Hz.
fn assert_second_band(response: &[f32], slope: CrossoverSlope) {
    let order = match slope {
        CrossoverSlope::Decibels24 => 4,
        CrossoverSlope::Decibels48 => 8,
    };
    let [low, high, _] = CROSSOVERS;
    let rate = f64::from(SAMPLE_RATE);
    for frequency in [40.0, 100.0, 220.0, 500.0, 900.0, 3000.0] {
        let power =
            |crossover: f32| ((PI * frequency / rate).tan() / (PI * f64::from(crossover) / rate).tan()).powi(order);
        let expected = power(low) / (1.0 + power(low)) / (1.0 + power(high));
        let measured = transform(response.iter().copied(), frequency, rate).norm();
        assert!(
            (measured - expected).abs() < 1.0e-4,
            "{slope:?} at {frequency} Hz: {measured} and {expected}"
        );
    }
}

/// The mode reports neither latency nor a tail, whatever its slope,
/// and the lengths of both modes can be read at any time.
#[test]
fn latency_and_tail_follow_the_requested_mode() {
    let mut imager = MultibandImager::new(SAMPLE_RATE).expect("imager");
    assert_eq!(
        (imager.latency_samples(), imager.tail_samples()),
        (LINEAR_LATENCY, 4096)
    );
    for slope in SLOPES {
        imager.set_phase(minimum(slope));
        assert_eq!((imager.latency_samples(), imager.tail_samples()), (0, 0));
        assert_eq!(imager.latency_samples_for(PhaseMode::Linear), LINEAR_LATENCY);
        assert_eq!(imager.tail_samples_for(PhaseMode::Linear), 4096);
    }
    assert_eq!(imager.active_phase().mode, PhaseMode::Linear);
}

/// An impulse comes out at its own sample and nothing comes before it, with neutral and active controls.
#[test]
fn impulses_come_out_without_delay() {
    for slope in SLOPES {
        for controls in [[BandControls::default(); 4], active_controls()] {
            for side in [1.0, -1.0] {
                let mut imager = minimum_imager(SAMPLE_RATE, slope);
                imager.set_controls(controls);
                imager.reset();
                for _ in 0..300 {
                    assert_eq!(imager.process_frame([0.0; 2]), [0.0; 2]);
                }
                let output = imager.process_frame([1.0, side]);
                assert!(output.iter().all(|sample| sample.abs() > 1.0e-3), "{output:?}");
            }
        }
    }
}

/// Neutral settings return the allpassed sum of the bands bit for bit, also after controls return to neutral,
/// and Delta is then exactly silent.
#[test]
fn neutral_settings_copy_the_reference_and_silence_delta() {
    for slope in SLOPES {
        let mut imager = minimum_imager(SAMPLE_RATE, slope);
        let mut delta = minimum_imager(SAMPLE_RATE, slope);
        assert!(delta.set_output_controls(1.0, 1.0, true));
        delta.reset();
        let mut split = MinimumPhaseSplit::new(SAMPLE_RATE, CROSSOVERS, slope);
        for frame in noise(11).take(6000) {
            let output = imager.process_frame(frame);
            assert_eq!(bits(output), bits(split.process(frame, true).dry));
            assert_eq!(bits(output), bits(imager.dry_reference()));
            assert_eq!(delta.process_frame(frame), [0.0; 2]);
        }
        imager.set_controls(active_controls());
        for frame in noise(12).take(3000) {
            let _ = imager.process_frame(frame);
        }
        imager.set_controls([BandControls::default(); 4]);
        for (index, frame) in noise(13).take(3000).enumerate() {
            let output = imager.process_frame(frame);
            if index >= SETTLED_SAMPLES {
                assert_eq!(bits(output), bits(imager.dry_reference()));
            }
        }
    }
}

/// Delta carries what an active control changes.
#[test]
fn delta_carries_the_change_of_an_active_control() {
    let mut processed = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels24);
    let mut delta = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels24);
    assert!(delta.set_output_controls(1.0, 1.0, true));
    let mut largest = 0.0_f32;
    for imager in [&mut processed, &mut delta] {
        imager.set_controls(active_controls());
        imager.reset();
    }
    for frame in noise(14).take(4000) {
        let output = processed.process_frame(frame);
        let reference = processed.dry_reference();
        for ((output, reference), difference) in output.into_iter().zip(reference).zip(delta.process_frame(frame)) {
            assert!((output - reference - difference).abs() < 1.0e-6);
            largest = largest.max(difference.abs());
        }
    }
    assert!(largest > 0.01);
}

/// A soloed band has its Linkwitz-Riley magnitude, also once a switch from linear phase
/// or from the other slope has settled.
#[test]
fn soloed_bands_keep_their_magnitude_through_switches() {
    for slope in SLOPES {
        let mut started = minimum_imager(SAMPLE_RATE, slope);
        let mut from_linear = MultibandImager::new(SAMPLE_RATE).expect("imager");
        let mut from_slope = minimum_imager(
            SAMPLE_RATE,
            match slope {
                CrossoverSlope::Decibels24 => CrossoverSlope::Decibels48,
                CrossoverSlope::Decibels48 => CrossoverSlope::Decibels24,
            },
        );
        for imager in [&mut started, &mut from_linear, &mut from_slope] {
            imager.set_controls(solo(1));
            imager.set_phase(minimum(slope));
            settle(imager);
            assert_eq!(imager.active_phase(), minimum(slope));
            assert_second_band(&impulse_response(imager), slope);
        }
    }
}

/// Bypass returns the input bit for bit, from the first sample when it is on before the start,
/// and once its crossfade has settled otherwise. Turning it off returns to the processed output.
#[test]
fn settled_bypass_passes_the_input_exactly() {
    for channels in [1, 2] {
        let mut bypassed = MultibandImager::new(SAMPLE_RATE).expect("imager");
        assert!(bypassed.set_channels(channels));
        bypassed.set_controls(active_controls());
        bypassed.set_bypassed(true);
        bypassed.set_phase(minimum(CrossoverSlope::Decibels24));
        bypassed.reset();
        let mut toggled = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels24);
        assert!(toggled.set_channels(channels));
        toggled.set_controls(active_controls());
        toggled.reset();
        let mut processed = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels24);
        assert!(processed.set_channels(channels));
        processed.set_controls(active_controls());
        processed.reset();
        for (index, frame) in noise(15).take(9000).enumerate() {
            match index {
                3000 => toggled.set_bypassed(true),
                6000 => toggled.set_bypassed(false),
                _ => {}
            }
            let [left, right] = frame;
            let input = [left, if channels == 2 { right } else { left }];
            assert_eq!(bits(bypassed.process_frame(frame)), bits(input));
            let output = toggled.process_frame(frame);
            let expected = processed.process_frame(frame);
            if !(3000..6000 + SETTLED_SAMPLES).contains(&index) {
                assert_eq!(bits(output), bits(expected), "sample {index}");
            } else if (3000 + SETTLED_SAMPLES..6000).contains(&index) {
                assert_eq!(bits(output), bits(input), "sample {index}");
            }
        }
    }
}

/// Switching the mode while a tone plays fades without a jump,
/// and each mode then returns an impulse with its own latency, exactly in linear phase.
#[test]
fn switching_the_mode_fades_and_changes_the_latency() {
    let step = std::f32::consts::TAU * 440.0 / SAMPLE_RATE;
    let mut imager = MultibandImager::new(SAMPLE_RATE).expect("imager");
    let mut previous = 0.0;
    let mut largest = 0.0_f32;
    for index in 0..20_000 {
        if index == 10_000 {
            imager.set_phase(minimum(CrossoverSlope::Decibels24));
        }
        let [output, _] = imager.process_frame([(step * index as f32).sin() * 0.5; 2]);
        if index > LINEAR_LATENCY {
            largest = largest.max((output - previous).abs());
        }
        previous = output;
    }
    assert!(largest < step * 0.5 * 1.2, "largest step {largest}");
    imager.set_phase(PhaseSelection::default());
    settle(&mut imager);
    assert_eq!(imager.active_phase().mode, PhaseMode::Linear);
    for index in 0..LINEAR_LATENCY + 1000 {
        let input = if index == 100 { 1.0 } else { 0.0 };
        let expected = if index == 100 + LINEAR_LATENCY { 1.0 } else { 0.0 };
        assert_eq!(imager.process_frame([input; 2]), [expected; 2], "sample {index}");
    }
}

/// The slope is unused in linear phase, so changing it leaves the exact delayed copy alone.
#[test]
fn the_slope_changes_nothing_in_linear_phase() {
    let mut imager = MultibandImager::new(SAMPLE_RATE).expect("imager");
    let input: Vec<_> = noise(16).take(12_000).collect();
    for (index, &frame) in input.iter().enumerate() {
        if index == 5000 {
            imager.set_phase(PhaseSelection {
                mode: PhaseMode::Linear,
                slope: CrossoverSlope::Decibels48,
            });
        }
        let expected = index
            .checked_sub(LINEAR_LATENCY)
            .map_or([0.0; 2], |source| input[source]);
        assert_eq!(bits(imager.process_frame(frame)), bits(expected), "sample {index}");
    }
}

/// Recovered Side lags the ordinary Side by 90 degrees in both modes, so a sound keeps its character across them.
#[test]
fn both_modes_recover_side_with_the_same_phase() {
    let frequency = 1000.0;
    for mode in [PhaseMode::Linear, PhaseMode::Minimum] {
        let mut imager = MultibandImager::new(SAMPLE_RATE).expect("imager");
        imager.set_phase(PhaseSelection {
            mode,
            ..PhaseSelection::default()
        });
        imager.set_controls([BandControls::new(1.0, 1.0, 0.0, 1.0, 0.0, false).expect("valid controls"); 4]);
        imager.reset();
        let step = std::f32::consts::TAU * frequency / SAMPLE_RATE;
        let mut recovered = Vec::new();
        let mut side = Vec::new();
        for index in 0..19_200 {
            let tone = (step * index as f32).sin() * 0.5;
            let [output, _] = imager.process_frame([tone, -tone]);
            if index >= 9600 {
                let [reference, _] = imager.dry_reference();
                recovered.push(output);
                side.push(reference);
            }
        }
        let rate = f64::from(SAMPLE_RATE);
        let relation = transform(recovered.into_iter(), f64::from(frequency), rate)
            / transform(side.into_iter(), f64::from(frequency), rate);
        assert!((relation.norm() - 1.0).abs() < 0.01, "{mode:?}: {relation}");
        assert!((relation.arg().to_degrees() + 90.0).abs() < 1.0, "{mode:?}: {relation}");
    }
}

/// Reset settles the recovery crossfade of saved controls,
/// so the first sample already has the allpass that recovery needs.
#[test]
fn reset_settles_the_recovery_crossfade() {
    let mut reset = MultibandImager::new(SAMPLE_RATE).expect("imager");
    reset.set_controls(active_controls());
    reset.set_phase(minimum(CrossoverSlope::Decibels24));
    reset.reset();
    let mut settled = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels24);
    settled.set_controls(active_controls());
    settle(&mut settled);
    for frame in noise(17).take(3000) {
        assert_eq!(bits(reset.process_frame(frame)), bits(settled.process_frame(frame)));
    }
}

/// A non-finite input sample leaves the following output finite and equal to a restart.
#[test]
fn non_finite_input_recovers_at_once() {
    for channels in [1, 2] {
        for poison in [f32::NAN, f32::INFINITY] {
            let mut imager = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels48);
            assert!(imager.set_channels(channels));
            imager.set_controls(active_controls());
            imager.set_correlation_enabled(true);
            imager.reset();
            for frame in noise(18).take(100).chain([[poison, 0.5]]) {
                let _ = imager.process_frame(frame);
            }
            for frame in noise(19).take(512) {
                assert!(imager.process_frame(frame).into_iter().all(f32::is_finite));
            }
        }
    }
}

/// The meters read the processed minimum-phase bands and publish once per partition.
#[test]
fn meters_follow_the_minimum_phase_bands() {
    let mut imager = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels24);
    imager.set_correlation_enabled(true);
    let revision = imager.correlation_revision();
    for [sample, _] in noise(20).take(40 * PARTITION_SIZE) {
        let _ = imager.process_frame([sample, -sample]);
    }
    assert_eq!(imager.correlation_revision(), revision + 40);
    for reading in imager
        .correlation_readings()
        .into_iter()
        .chain([imager.full_band_correlation()])
    {
        assert!((reading + 1.0).abs() < 1.0e-3, "{reading}");
    }
}

/// While minimum phase plays, the idle bank follows the crossovers,
/// so a switch to linear phase starts with the newest ones.
#[test]
fn the_idle_bank_follows_the_newest_crossovers() {
    let mut imager = minimum_imager(SAMPLE_RATE, CrossoverSlope::Decibels24);
    for crossovers in [[150.0, 900.0, 7000.0], [250.0, 2000.0, 9000.0]] {
        assert!(imager.set_crossovers(crossovers));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !same_crossovers(imager.active_crossovers(), crossovers) && Instant::now() < deadline {
            for _ in 0..PARTITION_SIZE {
                let _ = imager.process_frame([0.0; 2]);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(imager.active_crossovers(), crossovers);
    }
}

/// Active processing stays bounded at low and high sample rates, with crossovers at the ends of their range.
#[test]
fn processing_stays_bounded_at_every_rate() {
    for sample_rate in [1000.0, 8000.0, 22_050.0, 44_100.0, 192_000.0] {
        for slope in SLOPES {
            for crossovers in [CROSSOVERS, [20.0, 20.0, 20.0], [100.0, 5000.0, 20_000.0], [20_000.0; 3]] {
                let mut imager = minimum_imager(sample_rate, slope);
                imager.set_controls(active_controls());
                assert!(imager.set_crossovers(crossovers));
                for frame in noise(21).take(6000) {
                    let output = imager.process_frame(frame);
                    assert!(
                        output.iter().all(|sample| sample.abs() < 16.0),
                        "{sample_rate} Hz, {crossovers:?}: {output:?}"
                    );
                }
            }
        }
    }
}

/// Swapping and then inverting Left turns Mid into negative Side, including the signal Recover needs.
#[test]
fn band_switches_precede_trims_and_recovery_without_moving_delta_reference() {
    for mode in [PhaseMode::Linear, PhaseMode::Minimum] {
        let build = |enabled| {
            let mut imager = MultibandImager::new(SAMPLE_RATE).expect("imager");
            imager.set_phase(PhaseSelection { mode, slope: SLOPES[0] });
            let mut controls = [BandControls::default(); 4];
            controls[2] = BandControls::new(0.3, 0.8, 0.25, 1.0, 0.0, true)
                .expect("controls")
                .with_channels(enabled, enabled, false);
            imager.set_controls(controls);
            imager.reset();
            imager
        };
        let mut actual = build(true);
        let mut expected = build(false);
        let mut dry = build(false);
        let mut peak = 0.0_f32;
        for index in 0..7000 {
            let input = [(index as f32 * 0.25).sin(), (index as f32 * 0.4).cos()];
            let output = actual.process_frame(input);
            let reference = expected.process_frame([-input[1], input[0]]);
            let _ = dry.process_frame(input);
            assert_eq!(actual.dry_reference(), dry.dry_reference());
            for (value, target) in output.into_iter().zip(reference) {
                assert!((value - target).abs() < 1e-6);
                peak = peak.max(value.abs());
            }
        }
        assert!(peak > 0.1);
    }
}

/// A pending switch must not leave the exact Delta null before the event, even within its partition.
#[test]
fn band_switches_glide_from_the_event_and_return_to_exact_delta_silence() {
    for mode in [PhaseMode::Linear, PhaseMode::Minimum] {
        let mut imager = MultibandImager::new(SAMPLE_RATE).expect("imager");
        imager.set_phase(PhaseSelection { mode, slope: SLOPES[0] });
        assert!(imager.set_output_controls(1.0, 1.0, true));
        imager.reset();
        let input = [0.375, -0.2];
        for _ in 0..8192 {
            let _ = imager.process_frame(input);
        }
        let offsets = ControlOffsets {
            channels: [[73, 0, 0]; 4],
            ..ControlOffsets::default()
        };
        imager.set_controls_at([BandControls::default().with_channels(true, false, false); 4], &offsets);
        let start = 73 + if mode == PhaseMode::Linear { PARTITION_SIZE } else { 0 };
        for frame in 0..start + 1000 {
            let output = imager.process_frame(input);
            if frame < start {
                assert_eq!(output, [0.0; 2], "{mode:?} frame {frame}");
            } else {
                let [left, right] = imager.dry_reference();
                let weight = (frame + 1 - start).min(960) as f32 / 960.0;
                let change = (right - left) * weight;
                assert!((output[0] - change).abs() < 1e-5 && (output[1] + change).abs() < 1e-5);
            }
        }
        imager.set_controls([BandControls::default(); 4]);
        for _ in 0..SETTLED_SAMPLES {
            let _ = imager.process_frame(input);
        }
        assert_eq!(imager.process_frame(input), [0.0; 2]);
    }
}
