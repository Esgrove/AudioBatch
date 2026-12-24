//! Which controls have an effect with the present channels and values, so the editor can dim the others.

use ms_control_dsp::{PhaseMode, StripLayout, StripParameters};

use crate::params::{
    BAND_PARAMETERS, INVERT_RIGHT_PARAMETER, MID_PARAMETER, MONO_PARAMETER, PAN_LAW_PARAMETER, PAN_PARAMETER,
    RECOVER_PARAMETER, SIDE_PARAMETER, SLOPE_PARAMETER, SWAP_PARAMETER, WIDTH_PARAMETER,
};

/// Reasons why controls have no effect.
///
/// A mono input that plays on both channels has no Side, unless one of them is inverted,
/// which turns the whole signal into Side and leaves no Mid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControlEffects {
    /// Whether the main input has one channel, so there is nothing to swap.
    mono_input: bool,
    /// Whether the main output has one channel, so it has no stereo image.
    mono_output: bool,
    /// Whether the signal can have a Mid.
    has_mid: bool,
    /// Whether the signal can have a Side.
    has_side: bool,
    /// Whether a band narrows its Side, so Recover has something to return.
    narrows: bool,
    /// Whether the crossovers have a slope to choose.
    has_slope: bool,
}

impl ControlEffects {
    /// Finds the reasons for a layout and plain values.
    pub fn new(layout: StripLayout, strip: &StripParameters) -> Self {
        let mono_input = layout.has_mono_input();
        let mono_output = layout.has_mono_output();
        let one_inverted = strip.invert_left != strip.invert_right;
        Self {
            mono_input,
            mono_output,
            has_mid: !mono_input || mono_output || !one_inverted,
            has_side: !mono_input || (!mono_output && one_inverted),
            narrows: strip
                .bands
                .iter()
                .take(strip.band_count)
                .any(|band| strip.width * band.width < 1.0),
            has_slope: strip.phase_mode == PhaseMode::Minimum,
        }
    }

    /// Returns whether the output has two channels, which the meters of the stereo image and the scope need.
    pub const fn has_stereo_output(self) -> bool {
        !self.mono_output
    }

    /// Returns whether a parameter changes the sound now.
    pub fn is_effective(self, id: u32) -> bool {
        match id {
            SWAP_PARAMETER => !self.mono_input,
            _ if super::band_channel_action(id).is_some() => !self.mono_input,
            MID_PARAMETER => self.has_mid,
            SIDE_PARAMETER | WIDTH_PARAMETER => self.has_side,
            RECOVER_PARAMETER => self.has_side && self.narrows,
            PAN_PARAMETER | PAN_LAW_PARAMETER | INVERT_RIGHT_PARAMETER | MONO_PARAMETER => !self.mono_output,
            SLOPE_PARAMETER => self.has_slope,
            _ if BAND_PARAMETERS.iter().any(|band| band.mid == id) => self.has_mid,
            _ if BAND_PARAMETERS.iter().any(|band| band.side == id || band.width == id) => self.has_side,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{
        BAND_COUNT_PARAMETER, BYPASS_PARAMETER, CROSSOVER_PARAMETERS, DELTA_PARAMETER, INVERT_LEFT_PARAMETER,
        LISTEN_PARAMETER, OUTPUT_GAIN_PARAMETER, PARAMETER_COUNT, PHASE_PARAMETER,
    };

    /// Controls that always have an effect.
    fn unconditional() -> Vec<u32> {
        let mut ids = vec![
            OUTPUT_GAIN_PARAMETER,
            INVERT_LEFT_PARAMETER,
            BYPASS_PARAMETER,
            DELTA_PARAMETER,
            LISTEN_PARAMETER,
            BAND_COUNT_PARAMETER,
            PHASE_PARAMETER,
        ];
        ids.extend(CROSSOVER_PARAMETERS);
        ids.extend(BAND_PARAMETERS.map(|band| band.solo));
        ids
    }

    /// Asserts that exactly the given controls have no effect, besides Slope with linear phase.
    fn assert_ineffective(layout: StripLayout, strip: &StripParameters, expected: &[u32]) {
        let effects = ControlEffects::new(layout, strip);
        let ineffective: Vec<u32> = (0..PARAMETER_COUNT as u32)
            .filter(|&id| !effects.is_effective(id))
            .collect();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(ineffective, expected, "{layout:?}");
        assert!(unconditional().iter().all(|id| !ineffective.contains(id)));
    }

    /// Parameters with a Width below one, so Recover has an effect.
    fn narrowed() -> StripParameters {
        StripParameters {
            width: 0.5,
            phase_mode: PhaseMode::Minimum,
            ..StripParameters::default()
        }
    }

    /// The channels decide which parts of the signal exist, as in the C++ editor.
    #[test]
    fn channels_decide_what_has_an_effect() {
        let mids = std::iter::once(MID_PARAMETER).chain(BAND_PARAMETERS.map(|band| band.mid));
        let mids: Vec<u32> = mids.collect();
        let mut sides = vec![SIDE_PARAMETER, WIDTH_PARAMETER, RECOVER_PARAMETER];
        sides.extend(BAND_PARAMETERS.iter().flat_map(|band| [band.side, band.width]));
        let stereo_only = [PAN_PARAMETER, PAN_LAW_PARAMETER, INVERT_RIGHT_PARAMETER, MONO_PARAMETER];
        assert_ineffective(StripLayout::Stereo, &narrowed(), &[]);
        let inverted = |left, right| StripParameters {
            invert_left: left,
            invert_right: right,
            ..narrowed()
        };
        for (left, right) in [(false, false), (true, true), (true, false), (false, true)] {
            let strip = inverted(left, right);
            assert_ineffective(StripLayout::Stereo, &strip, &[]);
            let mut mono = vec![SWAP_PARAMETER];
            mono.extend(36..48);
            mono.extend(&sides);
            mono.extend(stereo_only);
            assert_ineffective(StripLayout::Mono, &strip, &mono);
            let mut mono_to_stereo = vec![SWAP_PARAMETER];
            mono_to_stereo.extend(36..48);
            mono_to_stereo.extend(if left == right { &sides } else { &mids });
            assert_ineffective(StripLayout::MonoToStereo, &strip, &mono_to_stereo);
        }
    }

    /// Recover needs a shown band whose Width, the global one times its own, is below one.
    #[test]
    fn recover_needs_a_narrowed_band() {
        let mut strip = StripParameters {
            band_count: 2,
            phase_mode: PhaseMode::Minimum,
            ..StripParameters::default()
        };
        assert_ineffective(StripLayout::Stereo, &strip, &[RECOVER_PARAMETER]);
        strip.bands[2].width = 0.5;
        assert_ineffective(StripLayout::Stereo, &strip, &[RECOVER_PARAMETER]);
        strip.band_count = 3;
        assert_ineffective(StripLayout::Stereo, &strip, &[]);
        strip.width = 2.0;
        assert_ineffective(StripLayout::Stereo, &strip, &[RECOVER_PARAMETER]);
    }

    /// Only the minimum-phase crossovers have a slope to choose.
    #[test]
    fn slope_needs_minimum_phase() {
        let linear = StripParameters {
            phase_mode: PhaseMode::Linear,
            ..narrowed()
        };
        assert_ineffective(StripLayout::Stereo, &linear, &[SLOPE_PARAMETER]);
    }
}
