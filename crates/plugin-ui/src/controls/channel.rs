//! Channel switches with vector arrows and channel-specific polarity marks.

use iced::widget::canvas::Path;
use iced::widget::tooltip;
use iced::{Element, Point, Size, Vector};
use iced_baseview as iced;
use plugin_shared_framework::ParameterSpec;

use super::{Chrome, Symbol, hint};
use crate::sound_editor::ControlMessage;

/// Channel operations in signal order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelAction {
    /// Exchange the channels.
    Swap,
    /// Reverse left polarity.
    InvertLeft,
    /// Reverse right polarity.
    InvertRight,
}

impl ChannelAction {
    /// Order of the buttons in a group.
    pub const ALL: [Self; 3] = [Self::Swap, Self::InvertLeft, Self::InvertRight];

    /// Names a standalone input switch.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Swap => "Swap L/R",
            Self::InvertLeft => "Invert Left",
            Self::InvertRight => "Invert Right",
        }
    }

    /// Explains the operation independently of the band name in the parameter title.
    #[must_use]
    pub const fn band_hint(self) -> &'static str {
        match self {
            Self::Swap => "Exchange this band's left and right channels before polarity inversion",
            Self::InvertLeft => "Reverse the polarity of this band's left channel",
            Self::InvertRight => "Reverse the polarity of this band's right channel",
        }
    }

    /// Uses the host title for the accessible name and the stable parameter id for keyboard traversal.
    #[must_use]
    pub fn button(
        self,
        spec: ParameterSpec,
        size: Size,
        active: bool,
        enabled: bool,
        explanation: &str,
    ) -> Element<'static, ControlMessage> {
        let message = enabled.then_some(ControlMessage::Toggle(spec.id));
        let icon = Chrome::new(Symbol::Channel(self), size, message, active)
            .id(format!("channel-switch-{}", spec.id))
            .label(spec.title);
        let reason = if enabled { "" } else { ". Requires stereo input" };
        hint(
            icon,
            format!("{}: {explanation}{reason}", spec.title),
            tooltip::Position::Bottom,
        )
    }

    /// Draws opposing arrows or a slashed circle beside a stroked L or R in logical pixels.
    pub(super) fn path(self, center: Point) -> Path {
        let point = |x, y| center + Vector::new(x, y);
        Path::new(|path| {
            if self == Self::Swap {
                for sign in [-1.0, 1.0] {
                    path.move_to(point(-6.0 * sign, -3.0 * sign));
                    path.line_to(point(6.0 * sign, -3.0 * sign));
                    path.move_to(point(3.0 * sign, -6.0 * sign));
                    path.line_to(point(6.0 * sign, -3.0 * sign));
                    path.line_to(point(3.0 * sign, 0.0));
                }
                return;
            }
            path.circle(point(-3.5, 0.0), 3.5);
            path.move_to(point(-6.5, 4.5));
            path.line_to(point(-0.5, -4.5));
            path.move_to(point(3.0, 4.0));
            path.line_to(point(3.0, -4.0));
            if self == Self::InvertRight {
                path.line_to(point(5.0, -4.0));
                path.bezier_curve_to(point(8.0, -4.0), point(8.0, 0.0), point(5.0, 0.0));
                path.line_to(point(3.0, 0.0));
            } else {
                path.move_to(point(3.0, 4.0));
            }
            path.line_to(point(7.0, 4.0));
        })
    }
}
