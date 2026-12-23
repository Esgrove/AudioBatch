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
        }
    }

    /// Parses finite double-precision text with optional units, then clamps and snaps like plain-unit conversion.
    /// Pan accepts signed percentages or L/R direction suffixes, including `35% L`. Band gain accepts `Off` as mute.
    /// Malformed, non-finite, overflowing, and nonzero-underflowing numeric input is rejected.
    #[must_use]
    pub fn parse(self, text: &str) -> Option<f64> {
        let text = text.trim().to_ascii_lowercase();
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
