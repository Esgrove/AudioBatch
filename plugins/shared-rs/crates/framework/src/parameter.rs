//! Parameter metadata with the plain-unit ranges, conversions, and text that hosts and editors share.

/// Normalized unity Width and centered Pan.
pub const NEUTRAL: f64 = 0.5;
/// Normalized zero-dB output gain on its -24..12 dB range.
pub const NEUTRAL_GAIN: f64 = 2.0 / 3.0;
/// Normalized zero-dB source trim on its -60..12 dB range.
pub const NEUTRAL_BAND_GAIN: f64 = 5.0 / 6.0;
/// Lower endpoint of the logarithmic crossover range in Hz.
pub const CROSSOVER_MINIMUM: f64 = 20.0;
/// Upper endpoint of the logarithmic crossover range in Hz.
pub const CROSSOVER_MAXIMUM: f64 = 20_000.0;
/// Frequency ratio across the full crossover slider, giving equal travel to equal octave spans.
const CROSSOVER_RATIO: f64 = CROSSOVER_MAXIMUM / CROSSOVER_MINIMUM;

/// Plain-unit endpoints and editing precision for one parameter domain.
#[derive(Clone, Copy, Debug)]
pub struct ParameterRange {
    /// Lowest accepted plain value.
    pub minimum: f64,
    /// Highest accepted plain value.
    pub maximum: f64,
    /// Editing increment, or zero for continuous values.
    pub step: f64,
}

/// Immutable metadata and conversion for one stable numeric parameter id.
#[derive(Clone, Copy, Debug)]
pub struct ParameterSpec {
    /// Stable automation and persistence identifier.
    pub id: u32,
    /// Host-facing title.
    pub title: &'static str,
    /// Host-facing plain-unit suffix.
    pub units: &'static str,
    /// Mapping used for numeric and textual conversions.
    pub kind: ParameterKind,
    /// Deterministic normalized fallback for missing state properties.
    pub default_normalized: f64,
    /// Whether hosts may record and play automation of the parameter.
    /// A parameter that changes the latency or the filter topology is edited by hand or recalled with a sound instead.
    pub automatable: bool,
}

/// Plain-unit mapping shared by host metadata, numeric conversion, and editor controls.
///
/// Gains use 0.01 dB editing steps, Width uses 0.01, and Recover/Pan use whole percentage points.
/// Crossovers are continuous and logarithmic. Midpoint step ties choose the upper plain value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParameterKind {
    /// Output trim in -24..12 dB.
    OutputGain,
    /// Independent band Side multiplier in 0..2.
    Width,
    /// Logarithmic frequency in 20..20000 Hz.
    Crossover,
    /// Source trim in -60..12 dB, with the lower endpoint muted.
    BandGain,
    /// Finite quadrature recovery in 0..200 percent.
    Recovery,
    /// Signed signal-transfer pan in -100..100 percent.
    Pan,
    /// Off/on switch changing at normalized one half.
    Switch,
    /// One of two or more named entries, whose plain value is the index of the entry.
    Choice(&'static [&'static str]),
}

impl ParameterSpec {
    /// Returns the plain-unit endpoints and editing step. Crossovers are continuous.
    #[must_use]
    pub const fn range(self) -> ParameterRange {
        match self.kind {
            ParameterKind::OutputGain => ParameterRange {
                minimum: -24.0,
                maximum: 12.0,
                step: 0.01,
            },
            ParameterKind::BandGain => ParameterRange {
                minimum: -60.0,
                maximum: 12.0,
                step: 0.01,
            },
            ParameterKind::Width => ParameterRange {
                minimum: 0.0,
                maximum: 2.0,
                step: 0.01,
            },
            ParameterKind::Recovery => ParameterRange {
                minimum: 0.0,
                maximum: 200.0,
                step: 1.0,
            },
            ParameterKind::Pan => ParameterRange {
                minimum: -100.0,
                maximum: 100.0,
                step: 1.0,
            },
            ParameterKind::Switch => ParameterRange {
                minimum: 0.0,
                maximum: 1.0,
                step: 1.0,
            },
            ParameterKind::Crossover => ParameterRange {
                minimum: CROSSOVER_MINIMUM,
                maximum: CROSSOVER_MAXIMUM,
                step: 0.0,
            },
            ParameterKind::Choice(names) => ParameterRange {
                minimum: 0.0,
                maximum: names.len().saturating_sub(1) as f64,
                step: 1.0,
            },
        }
    }

    /// Returns the names of a choice parameter in the order of their indices, or nothing for every other kind.
    #[must_use]
    pub const fn choices(self) -> &'static [&'static str] {
        match self.kind {
            ParameterKind::Choice(names) => names,
            _ => &[],
        }
    }

    /// Returns how many steps lead from the first to the last value of a switch or choice,
    /// or zero for the parameters that hosts show as continuous.
    #[must_use]
    pub const fn step_count(self) -> u32 {
        match self.kind {
            ParameterKind::Switch => 1,
            ParameterKind::Choice(names) => names.len().saturating_sub(1) as u32,
            _ => 0,
        }
    }

    /// Converts normalized host input to double-precision plain units, including the declared editing steps.
    /// Crossover frequency is `20 * 1000^normalized`, so equal slider travel covers equal octave spans.
    #[must_use]
    pub fn normalized_to_plain(self, normalized: f64) -> f64 {
        let normalized = normalized.clamp(0.0, 1.0);
        let range = self.range();
        if normalized <= 0.0 {
            return range.minimum;
        }
        if normalized >= 1.0 {
            return range.maximum;
        }
        if self.kind == ParameterKind::Crossover {
            CROSSOVER_MINIMUM * CROSSOVER_RATIO.powf(normalized)
        } else {
            self.snap_plain(normalized.mul_add(range.maximum - range.minimum, range.minimum))
        }
    }

    /// Clamps and snaps double-precision plain units into normalized host units with exact range endpoints.
    /// Zero-dB gains use the exact normalized neutral shared by host defaults and DSP publication.
    #[must_use]
    pub fn plain_to_normalized(self, plain: f64) -> f64 {
        let plain = self.snap_plain(plain);
        let range = self.range();
        if plain <= range.minimum {
            return 0.0;
        }
        if plain >= range.maximum {
            return 1.0;
        }
        if self.kind == ParameterKind::Crossover {
            (plain / CROSSOVER_MINIMUM).log(CROSSOVER_RATIO).clamp(0.0, 1.0)
        } else {
            ((plain - range.minimum) / (range.maximum - range.minimum)).clamp(0.0, 1.0)
        }
    }

    /// Returns the authoritative value accepted from a new host or editor edit.
    /// Continuous crossovers retain the normalized input without a redundant logarithmic round trip.
    #[must_use]
    pub fn snap_normalized(self, normalized: f64) -> f64 {
        if self.kind == ParameterKind::Crossover {
            normalized.clamp(0.0, 1.0)
        } else {
            self.plain_to_normalized(self.normalized_to_plain(normalized))
        }
    }

    /// Formats a normalized value outside the audio thread using the same units as the host.
    #[must_use]
    pub fn format(self, normalized: f64) -> String {
        let plain = self.normalized_to_plain(normalized);
        match self.kind {
            ParameterKind::Switch => if plain >= 0.5 { "On" } else { "Off" }.to_owned(),
            ParameterKind::BandGain if plain <= -60.0 => "-inf dB".to_owned(),
            ParameterKind::OutputGain | ParameterKind::BandGain => {
                let shown = (plain * 10.0).round() / 10.0 + 0.0;
                format!("{shown:.1} dB")
            }
            ParameterKind::Crossover if plain.round_ties_even() < 1000.0 => {
                format!("{} Hz", plain.round_ties_even() as u32)
            }
            ParameterKind::Crossover if plain < 10_000.0 => format!("{:.2} kHz", plain / 1000.0),
            ParameterKind::Crossover => format!("{:.1} kHz", plain / 1000.0),
            ParameterKind::Width => format!("{plain:.2}"),
            ParameterKind::Recovery => format!("{plain:.0}%"),
            ParameterKind::Pan if plain.abs() < 0.5 => "C".to_owned(),
            ParameterKind::Pan => format!("{:.0}{}", plain.abs(), if plain < 0.0 { "L" } else { "R" }),
            ParameterKind::Choice(names) => names.get(plain as usize).copied().unwrap_or_default().to_owned(),
        }
    }

    /// Parses finite double-precision text with optional units, then clamps and snaps like plain-unit conversion.
    /// Pan accepts signed percentages or L/R direction suffixes, including `35% L`. Band gain accepts `Off` as mute.
    /// A choice accepts the name of an entry in any case, or else its whole index, and nothing outside its entries.
    /// Malformed, non-finite, overflowing, and nonzero-underflowing numeric input is rejected.
    #[must_use]
    pub fn parse(self, text: &str) -> Option<f64> {
        let text = text.trim().to_ascii_lowercase();
        if let Some(index) = self.choices().iter().position(|name| name.eq_ignore_ascii_case(&text)) {
            return Some(self.plain_to_normalized(index as f64));
        }
        if (matches!(self.kind, ParameterKind::BandGain | ParameterKind::Recovery) && text == "off")
            || (self.kind == ParameterKind::Switch && matches!(text.as_str(), "off" | "false"))
        {
            return Some(0.0);
        }
        if self.kind == ParameterKind::Switch && matches!(text.as_str(), "on" | "true") {
            return Some(1.0);
        }
        if self.kind == ParameterKind::Pan && text == "c" {
            return Some(0.5);
        }
        let (number, multiplier) = match self.kind {
            ParameterKind::Crossover => text.strip_suffix("khz").map_or_else(
                || (text.strip_suffix("hz").unwrap_or(&text), 1.0),
                |number| (number, 1000.0),
            ),
            ParameterKind::OutputGain | ParameterKind::BandGain => (text.strip_suffix("db").unwrap_or(&text), 1.0),
            ParameterKind::Pan => {
                let (number, direction) = text.strip_suffix('l').map_or_else(
                    || (text.strip_suffix('r').unwrap_or(&text), 1.0),
                    |number| (number, -1.0),
                );
                let number = number.trim();
                (number.strip_suffix('%').unwrap_or(number), direction)
            }
            ParameterKind::Width if text.ends_with('%') => (text.strip_suffix('%')?, 0.01),
            ParameterKind::Recovery => (text.strip_suffix('%').unwrap_or(&text), 1.0),
            _ => (text.as_str(), 1.0),
        };
        let number = number.trim();
        if matches!(self.kind, ParameterKind::OutputGain | ParameterKind::BandGain)
            && matches!(number, "-inf" | "-infinity")
        {
            return Some(0.0);
        }
        let mut plain = number.parse::<f64>().ok()?;
        // Reject nonzero input lost to underflow rather than silently changing its meaning to zero.
        let mantissa = number.split('e').next()?;
        if plain == 0.0 && mantissa.bytes().any(|digit| matches!(digit, b'1'..=b'9')) {
            return None;
        }
        if self.kind == ParameterKind::Pan && (text.ends_with('l') || text.ends_with('r')) {
            plain = plain.abs();
        }
        let scaled = plain * multiplier;
        if scaled == 0.0 && plain != 0.0 {
            return None;
        }
        if let ParameterKind::Choice(_) = self.kind
            && (scaled.fract() != 0.0 || !(0.0..=self.range().maximum).contains(&scaled))
        {
            return None;
        }
        scaled.is_finite().then(|| self.plain_to_normalized(scaled))
    }

    /// Snaps in double precision from the range minimum. Half-step ties choose the upper step.
    /// Gain's zero-dB step is exactly zero rather than a residual from decimal-step multiplication.
    fn snap_plain(self, plain: f64) -> f64 {
        let range = self.range();
        let plain = plain.clamp(range.minimum, range.maximum);
        if plain <= range.minimum || plain >= range.maximum || range.step == 0.0 {
            return plain;
        }
        let step = ((plain - range.minimum) / range.step).round();
        let snapped = step
            .mul_add(range.step, range.minimum)
            .clamp(range.minimum, range.maximum);
        if matches!(self.kind, ParameterKind::OutputGain | ParameterKind::BandGain) && snapped.abs() < range.step * 0.5
        {
            0.0
        } else {
            snapped
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_schema::{GAIN, LISTEN, LISTEN_CHOICES, MODE, MODE_CHOICES, MONO, SCHEMA};

    /// Returns one parameter of the test schema.
    fn specification(id: u32) -> ParameterSpec {
        SCHEMA.parameter(id).expect("stable id")
    }

    /// Every entry shows its name, and the name parses back to the same entry in any case and with outer spaces.
    #[test]
    fn choices_convert_their_names_both_ways() {
        for (id, choices) in [(MODE, MODE_CHOICES), (LISTEN, LISTEN_CHOICES)] {
            let spec = specification(id);
            for (index, name) in choices.iter().enumerate() {
                let normalized = spec.plain_to_normalized(index as f64);
                assert_eq!(spec.normalized_to_plain(normalized).to_bits(), (index as f64).to_bits());
                assert_eq!(spec.format(normalized), *name);
                for text in [
                    (*name).to_owned(),
                    name.to_uppercase(),
                    name.to_lowercase(),
                    format!(" {name} "),
                ] {
                    assert_eq!(spec.parse(&text), Some(normalized), "{text}");
                }
            }
        }
    }

    /// The whole index of an entry is accepted too, unless it is the name of another entry.
    #[test]
    fn choices_accept_whole_indices_after_names() {
        let listen = specification(LISTEN);
        assert_eq!(listen.parse("0"), Some(0.0));
        assert_eq!(listen.parse("1.0"), Some(0.5));
        assert_eq!(listen.parse("2"), Some(0.5), "the name wins over the index");
        assert_eq!(specification(MODE).parse("1"), Some(1.0));
    }

    /// Text that names no entry is rejected instead of choosing the nearest one.
    #[test]
    fn choices_reject_every_other_text() {
        for id in [MODE, LISTEN] {
            for text in [
                "", " ", "-1", "0.5", "3", "1e9", "1e-400", "nan", "inf", "-inf", "on", "off", "true", "Del", "1 x",
            ] {
                assert_eq!(specification(id).parse(text), None, "{text}");
            }
        }
    }

    /// Only switches and choices are stepped, and only choices have names.
    #[test]
    fn step_counts_and_names_follow_the_kind() {
        assert_eq!(specification(GAIN).step_count(), 0);
        assert_eq!(specification(MONO).step_count(), 1);
        assert_eq!(specification(MODE).step_count(), 1);
        assert_eq!(specification(LISTEN).step_count(), 2);
        assert_eq!(specification(LISTEN).choices(), LISTEN_CHOICES);
        assert_eq!(specification(MONO).choices(), [""; 0]);
    }

    proptest::proptest! {
        /// Every normalized value of a choice settles on the nearest entry, whose text leads back to it.
        #[test]
        fn choice_values_settle_on_an_entry(normalized in 0.0..=1.0_f64) {
            for id in [MODE, LISTEN] {
                let spec = specification(id);
                let snapped = spec.snap_normalized(normalized);
                let half_step = 0.5 / f64::from(spec.step_count());
                proptest::prop_assert!((snapped - normalized).abs() <= half_step + 1.0e-12);
                proptest::prop_assert_eq!(spec.snap_normalized(snapped).to_bits(), snapped.to_bits());
                proptest::prop_assert_eq!(spec.parse(&spec.format(normalized)), Some(snapped));
            }
        }
    }
}
