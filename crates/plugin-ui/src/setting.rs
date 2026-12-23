//! Descriptions of editor settings, which Settings and the context menus both show.
//!
//! Each option carries the message that selects it,
//! so a view only decides how the options look and never what they do.

use std::borrow::Cow;
use std::ops::RangeInclusive;

use plugin_shared_framework::ParameterSpec;

use crate::sound_editor::ControlMessage;

/// Shortest and longest persistence of a display in seconds.
pub const PERSISTENCE_SECONDS: RangeInclusive<f32> = 0.05..=3.0;

/// One option of a setting.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingOption<Message> {
    /// Text of the option.
    pub label: Cow<'static, str>,
    /// Message that selects the option.
    pub message: Message,
}

/// Setting with a few options, of which at most one is selected.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingChoice<Message> {
    /// Caption before the options.
    pub caption: &'static str,
    /// Name of the setting where no caption stands beside it, such as in a menu.
    pub title: &'static str,
    /// Explanation of the setting, or an empty text.
    pub hint: &'static str,
    /// Options in the order they are offered.
    pub options: Vec<SettingOption<Message>>,
    /// Index of the selected option, or nothing when the setting has another value.
    pub selected: Option<usize>,
    /// Whether the setting has an effect now. One without an effect is dimmed and can still be changed.
    pub active: bool,
}

/// Setting that is on or off.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingToggle<Message> {
    /// Text of the setting.
    pub label: &'static str,
    /// Explanation of the setting, or an empty text.
    pub hint: &'static str,
    /// Whether the setting is on.
    pub enabled: bool,
    /// Message that flips the setting.
    pub message: Message,
}

impl<Message> SettingChoice<Message> {
    /// Describes a choice between labelled values, with the caption as its title.
    #[must_use]
    pub fn new<Label: Into<Cow<'static, str>>, Value: PartialEq>(
        caption: &'static str,
        values: impl IntoIterator<Item = (Label, Value)>,
        selected: &Value,
        message: impl Fn(Value) -> Message,
    ) -> Self {
        let mut selected_index = None;
        let options = values
            .into_iter()
            .enumerate()
            .map(|(index, (label, value))| {
                if value == *selected {
                    selected_index = Some(index);
                }
                SettingOption {
                    label: label.into(),
                    message: message(value),
                }
            })
            .collect();
        Self {
            caption,
            title: caption,
            hint: "",
            options,
            selected: selected_index,
            active: true,
        }
    }

    /// Replaces the title.
    #[must_use]
    pub const fn title(mut self, title: &'static str) -> Self {
        self.title = title;
        self
    }

    /// Replaces the explanation.
    #[must_use]
    pub const fn hint(mut self, hint: &'static str) -> Self {
        self.hint = hint;
        self
    }

    /// Sets whether the setting has an effect now.
    #[must_use]
    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Wraps the message of every option.
    #[must_use]
    pub fn map<Wrapped>(self, wrap: impl Fn(Message) -> Wrapped) -> SettingChoice<Wrapped> {
        SettingChoice {
            caption: self.caption,
            title: self.title,
            hint: self.hint,
            options: self
                .options
                .into_iter()
                .map(|option| SettingOption {
                    label: option.label,
                    message: wrap(option.message),
                })
                .collect(),
            selected: self.selected,
            active: self.active,
        }
    }
}

impl<Message> SettingToggle<Message> {
    /// Describes a switch between two states.
    #[must_use]
    pub const fn new(label: &'static str, enabled: bool, message: Message, hint: &'static str) -> Self {
        Self {
            label,
            hint,
            enabled,
            message,
        }
    }

    /// Replaces the label, such as with a shorter one for a menu beside the element that the setting changes.
    #[must_use]
    pub const fn label(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }
}

/// Describes a few values of a setting that takes any hundredth in its range.
/// No option is selected for a value between them.
#[must_use]
pub fn hundredths_choice<Message>(
    caption: &'static str,
    values: [(&'static str, u16); 6],
    current: f32,
    message: fn(f32) -> Message,
) -> SettingChoice<Message> {
    let current = (current * 100.0).round() as u16;
    SettingChoice::new(caption, values, &current, |value| message(f32::from(value) / 100.0))
}

/// Describes a few of the persistence times that Settings offers as a slider.
#[must_use]
pub fn persistence_choice<Message>(seconds: f32, message: fn(f32) -> Message) -> SettingChoice<Message> {
    hundredths_choice(
        "Persistence",
        [
            ("0.1 s", 10),
            ("0.3 s", 30),
            ("0.6 s", 60),
            ("1 s", 100),
            ("2 s", 200),
            ("3 s", 300),
        ],
        seconds,
        message,
    )
}

/// Describes the choice of a sound parameter, whose options each write one undoable edit.
#[must_use]
pub fn parameter_choice(caption: &'static str, spec: ParameterSpec, normalized: f64) -> SettingChoice<ControlMessage> {
    let selected = spec.normalized_to_plain(normalized).round() as usize;
    SettingChoice::new(
        caption,
        spec.choices().iter().copied().zip(0_usize..),
        &selected,
        |index| ControlMessage::Select(spec.id, spec.plain_to_normalized(index as f64)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The selected option is the one with the current value, and another value selects none.
    #[test]
    fn a_choice_selects_the_option_with_the_current_value() {
        let choice = |selected| SettingChoice::new("Span", [("5 s", 5), ("10 s", 10)], &selected, |value| value);
        assert_eq!(choice(10).selected, Some(1));
        assert_eq!(choice(7).selected, None);
        assert_eq!(
            choice(5)
                .options
                .iter()
                .map(|option| option.message)
                .collect::<Vec<_>>(),
            [5, 10]
        );
        assert_eq!(
            choice(5)
                .map(|value| value * 2)
                .options
                .last()
                .map(|option| option.message),
            Some(20)
        );
    }
}
