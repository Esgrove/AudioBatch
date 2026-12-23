//! Text of parameter values, shared by value entries, compact readouts, and labels.

use iced::Size;
use iced::advanced::text::Paragraph as _;
use iced_baseview as iced;
use plugin_shared_framework::{ParameterKind, ParameterSpec};

use crate::theme;

/// Formats band and header values using the same domains as their host metadata.
#[must_use]
pub fn format_value(spec: ParameterSpec, normalized: f64) -> String {
    let value = spec.normalized_to_plain(normalized);
    match spec.kind {
        ParameterKind::BandGain if value <= -60.0 => "-inf dB".into(),
        ParameterKind::BandGain | ParameterKind::OutputGain => {
            let value = if value.abs() < 0.05 { 0.0 } else { value };
            format!("{value:.1} dB")
        }
        ParameterKind::Width => format!("{value:.2}"),
        ParameterKind::Recovery => format!("{value:.0}%"),
        ParameterKind::Pan if value.round().abs() < 0.5 => "C".into(),
        ParameterKind::Pan => format!("{:.0}{}", value.abs(), if value < 0.0 { "L" } else { "R" }),
        ParameterKind::Crossover => format_frequency(value),
        ParameterKind::Choice(_) => spec.format(normalized),
        ParameterKind::Switch => {
            if value >= 0.5 {
                "On".into()
            } else {
                "Off".into()
            }
        }
    }
}

/// Keeps compact values in their parameter domains while appending the chosen field identity.
#[must_use]
pub fn format_compact_value(spec: ParameterSpec, normalized: f64, suffix: &str) -> String {
    let value = spec.normalized_to_plain(normalized);
    match spec.kind {
        ParameterKind::BandGain if value <= -60.0 => format!("-inf{suffix}"),
        ParameterKind::BandGain => format!("{value:+.1}{suffix}"),
        ParameterKind::Width => format!("{value:.2}{suffix}"),
        ParameterKind::Pan if value.round().abs() < 0.5 => format!("C{suffix}"),
        ParameterKind::Pan => format!("{:.0}{}{suffix}", value.abs(), if value < 0.0 { "L" } else { "R" }),
        _ => format_value(spec, normalized),
    }
}

/// Formats the visible frequency ranges and marker labels without redundant trailing precision.
#[must_use]
pub fn format_frequency(frequency: f64) -> String {
    if frequency.round() < 1000.0 {
        format!("{frequency:.0} Hz")
    } else if frequency < 10_000.0 {
        format!("{:.2} kHz", frequency * 0.001)
    } else {
        format!("{:.1} kHz", frequency * 0.001)
    }
}

/// Measures worst-case numeric glyphs once per view so compact full names never depend on the current value.
#[must_use]
pub fn compact_text_width(content: &str) -> f32 {
    let paragraph =
        <iced::Renderer as iced::advanced::text::Renderer>::Paragraph::with_text(iced::advanced::text::Text {
            content,
            bounds: Size::new(f32::INFINITY, 11.0),
            size: 11.0.into(),
            line_height: iced::advanced::text::LineHeight::Relative(1.0),
            font: theme::MONO,
            align_x: iced::advanced::text::Alignment::Center,
            align_y: iced::alignment::Vertical::Center,
            shaping: iced::advanced::text::Shaping::Basic,
            wrapping: iced::advanced::text::Wrapping::None,
        });
    paragraph.min_width().ceil() + 4.0
}
