//! Contracts of the faded phase mode and slope switch, driven the way a plugin's block processing uses it.

#[path = "support/properties.rs"]
mod properties;

use plugin_shared_dsp::{CrossoverSlope, PhaseMode, PhaseSelection, PhaseSwitch, PhaseSwitchStage};
use proptest::prelude::*;

use properties::property_config;

/// Sample rate of the tests in hertz, which makes one fade 480 samples long.
const SAMPLE_RATE: f32 = 48_000.0;
/// Samples of one fade at the test sample rate.
const FADE_SAMPLES: usize = 480;
/// Linear-phase mode with the default slope.
const LINEAR: PhaseSelection = PhaseSelection {
    mode: PhaseMode::Linear,
    slope: CrossoverSlope::Decibels24,
};
/// Minimum-phase mode with the default slope.
const MINIMUM: PhaseSelection = PhaseSelection {
    mode: PhaseMode::Minimum,
    slope: CrossoverSlope::Decibels24,
};
/// Minimum-phase mode with the steeper slope.
const STEEP: PhaseSelection = PhaseSelection {
    mode: PhaseMode::Minimum,
    slope: CrossoverSlope::Decibels48,
};

/// A plugin path stand-in with a recursive state, so the output depends on the history since the last switch.
struct Path {
    /// Fade under test.
    switch: PhaseSwitch,
    /// Leaky sum of the inputs since the last switch.
    history: [f32; 2],
    /// Output samples before which the path switched.
    switches: Vec<usize>,
    /// Number of samples processed.
    processed: usize,
}

impl Path {
    /// Starts steady with a selection.
    fn new(selection: PhaseSelection) -> Self {
        Self {
            switch: PhaseSwitch::new(SAMPLE_RATE, selection),
            history: [0.0; 2],
            switches: Vec::new(),
            processed: 0,
        }
    }

    /// Processes one host block in place, in the segments the switch asks for.
    fn process(&mut self, block: &mut [[f32; 2]]) {
        let mut remaining = block;
        while !remaining.is_empty() {
            let length = self.switch.begin_segment(remaining.len());
            let (segment, rest) = remaining.split_at_mut(length);
            self.switch.fade_input(segment);
            let gain = match self.switch.active() {
                LINEAR => 0.25,
                MINIMUM => 0.5,
                _ => 1.0,
            };
            for frame in segment.iter_mut() {
                for (sample, history) in frame.iter_mut().zip(&mut self.history) {
                    *history = history.mul_add(0.9, *sample);
                    *sample = *history * gain;
                }
            }
            self.switch.fade_output(segment);
            self.processed += length;
            if self.switch.advance(length) {
                self.history = [0.0; 2];
                self.switches.push(self.processed);
            }
            remaining = rest;
        }
    }
}

/// Runs a constant signal through a switch in the given segments and returns the gain of every sample.
/// The path between the input and output fades is transparent.
fn fade_gains(switch: &mut PhaseSwitch, length: usize) -> Vec<f32> {
    let mut frames = vec![[1.0_f32]; length];
    let mut remaining = frames.as_mut_slice();
    while !remaining.is_empty() {
        let count = switch.begin_segment(remaining.len());
        let (segment, rest) = remaining.split_at_mut(count);
        switch.fade_input(segment);
        switch.fade_output(segment);
        let _ = switch.advance(count);
        remaining = rest;
    }
    frames.into_iter().flatten().collect()
}

/// A mode change ramps linearly to silence over 10 ms, changes the active mode there, and ramps back over 10 ms.
#[test]
fn a_mode_change_fades_out_switches_and_fades_in() {
    let mut switch = PhaseSwitch::new(SAMPLE_RATE, LINEAR);
    assert_eq!(switch.begin_segment(100), 100);
    assert!(!switch.advance(100));
    switch.request(MINIMUM);
    assert_eq!(switch.active(), LINEAR);
    assert_eq!(switch.requested(), MINIMUM);
    let gains = fade_gains(&mut switch, FADE_SAMPLES * 2 + 10);
    for (index, gain) in gains.into_iter().enumerate() {
        let expected = if index < FADE_SAMPLES {
            1.0 - (index + 1) as f32 / FADE_SAMPLES as f32
        } else {
            ((index + 1 - FADE_SAMPLES) as f32 / FADE_SAMPLES as f32).min(1.0)
        };
        assert!((gain - expected).abs() < 1.0e-6, "sample {index}: {gain} vs {expected}");
    }
    assert_eq!(switch.active(), MINIMUM);
    assert_eq!(switch.stage(), PhaseSwitchStage::Steady);
}

/// A slope change fades in minimum-phase mode.
/// In linear-phase mode it is silent, and the next switch to minimum phase uses it.
#[test]
fn a_slope_change_fades_only_in_minimum_phase_mode() {
    let mut switch = PhaseSwitch::new(SAMPLE_RATE, MINIMUM);
    switch.request(STEEP);
    assert_eq!(switch.begin_segment(10_000), FADE_SAMPLES);
    assert_eq!(switch.stage(), PhaseSwitchStage::FadingOut);

    let mut switch = PhaseSwitch::new(SAMPLE_RATE, LINEAR);
    switch.request(PhaseSelection {
        slope: CrossoverSlope::Decibels48,
        ..LINEAR
    });
    assert_eq!(switch.begin_segment(10_000), 10_000);
    assert_eq!(switch.stage(), PhaseSwitchStage::Steady);
    switch.request(STEEP);
    let _ = fade_gains(&mut switch, FADE_SAMPLES);
    assert_eq!(switch.active(), STEEP);
}

/// Taking a request back during its fade-out still completes both fades, so the level never jumps,
/// and a request during the fade-in starts a new fade-out only after it.
#[test]
fn requests_during_a_fade_do_not_jump() {
    let mut switch = PhaseSwitch::new(SAMPLE_RATE, LINEAR);
    switch.request(MINIMUM);
    let mut gains = fade_gains(&mut switch, FADE_SAMPLES / 2);
    switch.request(LINEAR);
    gains.extend(fade_gains(&mut switch, FADE_SAMPLES));
    assert_eq!(switch.stage(), PhaseSwitchStage::FadingIn);
    assert_eq!(switch.active(), LINEAR);
    switch.request(MINIMUM);
    gains.extend(fade_gains(&mut switch, FADE_SAMPLES * 3));
    assert_eq!(switch.active(), MINIMUM);
    assert_eq!(switch.stage(), PhaseSwitchStage::Steady);
    let largest_step = gains
        .windows(2)
        .map(|pair| {
            pair.iter()
                .copied()
                .reduce(|first, second| (second - first).abs())
                .expect("pair")
        })
        .fold(0.0, f32::max);
    assert!(largest_step < 1.5 / FADE_SAMPLES as f32, "{largest_step}");
}

/// Settling completes a pending change at once, from any stage.
#[test]
fn settling_completes_a_change_without_a_fade() {
    for processed in [0, 100, FADE_SAMPLES + 100] {
        let mut switch = PhaseSwitch::new(SAMPLE_RATE, LINEAR);
        switch.request(STEEP);
        let _ = fade_gains(&mut switch, processed);
        switch.settle();
        assert_eq!(switch.active(), STEEP);
        assert_eq!(switch.stage(), PhaseSwitchStage::Steady);
        assert!(
            fade_gains(&mut switch, 100)
                .into_iter()
                .all(|gain| gain.to_bits() == 1.0_f32.to_bits())
        );
    }
}

/// The fade is at least one sample long, so a switch also completes at the lowest sample rates.
#[test]
fn the_lowest_rates_still_switch() {
    let mut switch = PhaseSwitch::new(1.0, LINEAR);
    switch.request(MINIMUM);
    assert_eq!(switch.begin_segment(8), 1);
    assert!(switch.advance(1));
    assert_eq!(switch.active(), MINIMUM);
}

proptest! {
    #![proptest_config(property_config(64))]

    /// Requests at the same samples give the same output bits and switch positions for any host block split.
    #[test]
    fn the_output_does_not_depend_on_host_blocks(
        requests in prop::collection::vec(
            (1_usize..900, prop::sample::select(vec![LINEAR, MINIMUM, STEEP])),
            1..6,
        ),
        blocks in prop::collection::vec(1_usize..700, 1..12),
    ) {
        let mut whole = Path::new(LINEAR);
        let mut split = Path::new(LINEAR);
        let mut block_sizes = blocks.iter().copied().cycle();
        let mut start = 0;
        for (length, selection) in requests.into_iter().chain([(2000, LINEAR)]) {
            let signal: Vec<_> = (start..start + length)
                .map(|sample| [(sample as f32 * 0.05).sin(), (sample as f32 * 0.031).cos()])
                .collect();
            start += length;
            let mut whole_output = signal.clone();
            whole.process(&mut whole_output);
            let mut split_output = signal;
            let mut remaining = split_output.as_mut_slice();
            while !remaining.is_empty() {
                let size = block_sizes.next().unwrap_or(1).min(remaining.len());
                let (block, rest) = remaining.split_at_mut(size);
                split.process(block);
                remaining = rest;
            }
            for (actual, expected) in split_output.iter().zip(&whole_output) {
                prop_assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
            }
            whole.switch.request(selection);
            split.switch.request(selection);
        }
        prop_assert_eq!(whole.switches, split.switches);
    }
}
