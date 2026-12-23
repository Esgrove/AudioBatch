//! Contracts of the minimum-phase mode through the shared controls and the complete processor.

#[path = "support/noise.rs"]
mod noise;

use image_control_dsp::{CrossoverSlope, Imager, PhaseMode, PhaseSelection, SharedState};

use noise::noise;

/// Latency of the linear-phase mode at 48 kHz, in samples.
const LINEAR_LATENCY: u32 = 4352;

/// Publishes a sound that changes every band and recovers Side.
fn publish_active_sound(shared: &SharedState) {
    for band in 0..4 {
        for (field, value) in [0.75, 0.8, 0.2, 0.5, 0.6].into_iter().enumerate() {
            shared.set_band_parameter(band, field, value);
        }
    }
    shared.set_full_band_parameter(0, 0.8);
}

/// Returns a prepared processor in minimum-phase mode with the active sound.
fn active_processor(offline: bool) -> Imager {
    let mut imager = Imager::new();
    imager.set_offline(offline);
    let shared = imager.shared();
    publish_active_sound(&shared);
    shared.set_phase_mode(PhaseMode::Minimum);
    assert!(imager.prepare(48_000.0));
    imager
}

/// Processes noise in blocks and applies a change before the block that starts at its frame.
fn render(imager: &mut Imager, block: usize, change_at: usize, change: impl Fn(&SharedState)) -> Vec<[u32; 2]> {
    let shared = imager.shared();
    noise(31)
        .take(12_288)
        .enumerate()
        .map(|(index, frame)| {
            if index == change_at {
                change(&shared);
            }
            if index % block == 0 || index == change_at {
                imager.begin_block();
            }
            imager.process_frame(frame).map(f32::to_bits)
        })
        .collect()
}

/// The shared controls start in linear phase with 24 dB per octave
/// and report the length of the requested mode without the processor's help, before and after its release.
#[test]
fn shared_controls_report_the_requested_mode() {
    let mut imager = Imager::new();
    let shared = imager.shared();
    assert_eq!(shared.phase(), PhaseSelection::default());
    assert_eq!((shared.latency_samples(), shared.tail_samples()), (0, 0));
    assert!(imager.prepare(48_000.0));
    assert_eq!(
        (shared.latency_samples(), shared.tail_samples()),
        (LINEAR_LATENCY, 4096)
    );
    shared.set_phase_mode(PhaseMode::Minimum);
    assert_eq!((shared.latency_samples(), shared.tail_samples()), (0, 0));
    assert_eq!((imager.latency_samples(), imager.tail_samples()), (0, 0));
    shared.set_crossover_slope(CrossoverSlope::Decibels48);
    assert_eq!(
        shared.phase(),
        PhaseSelection {
            mode: PhaseMode::Minimum,
            slope: CrossoverSlope::Decibels48
        }
    );
    assert_eq!(shared.latency_samples(), 0);
    shared.set_phase_mode(PhaseMode::Linear);
    assert_eq!(imager.latency_samples(), LINEAR_LATENCY);
    imager.release();
    assert_eq!(
        (shared.latency_samples(), shared.tail_samples()),
        (LINEAR_LATENCY, 4096)
    );
    assert_eq!(imager.latency_samples(), 0);
    assert!(imager.prepare(96_000.0));
    assert_eq!(shared.latency_samples(), 2 * 4096 + 256);
}

/// Preparation starts in the requested mode without a fade, and a saved bypass passes the input from the first frame,
/// with Delta requested, in real-time and offline rendering.
#[test]
fn a_saved_bypass_passes_the_input_from_the_first_frame() {
    for offline in [false, true] {
        let mut imager = Imager::new();
        imager.set_offline(offline);
        let shared = imager.shared();
        publish_active_sound(&shared);
        shared.set_phase_mode(PhaseMode::Minimum);
        shared.set_delta(true);
        shared.set_bypass(true);
        assert!(imager.prepare(48_000.0));
        for (index, frame) in noise(32).take(4096).enumerate() {
            if index % 512 == 0 {
                imager.begin_block();
            }
            assert_eq!(imager.process_frame(frame).map(f32::to_bits), frame.map(f32::to_bits));
        }
    }
}

/// The output does not depend on the block size of the host, while crossovers move and bypass fades.
#[test]
fn output_is_independent_of_the_block_size() {
    let change = |shared: &SharedState| {
        shared.set_crossover(1, 1200.0);
        shared.set_bypass(true);
    };
    let whole = render(&mut active_processor(false), 4096, 4096, change);
    for block in [1, 37, 256] {
        assert_eq!(
            render(&mut active_processor(false), block, 4096, change),
            whole,
            "block {block}"
        );
    }
}

/// Real-time and offline rendering give the same output through a crossover move, a slope change, and a mode change,
/// because the processing thread glides the filters and fades the switch without the kernel designer.
#[test]
fn realtime_and_offline_rendering_match() {
    let changes: [fn(&SharedState); 3] = [
        |shared| shared.set_crossover(0, 60.0),
        |shared| shared.set_crossover_slope(CrossoverSlope::Decibels48),
        |shared| shared.set_phase_mode(PhaseMode::Linear),
    ];
    for change in changes {
        assert_eq!(
            render(&mut active_processor(false), 256, 3072, change),
            render(&mut active_processor(true), 256, 3072, change)
        );
    }
}
