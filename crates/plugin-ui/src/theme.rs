//! Dark and light palettes of the plugin editors, the widget styles that draw with them,
//! and the shared Roboto faces of labels and numeric values.
//!
//! Every style and widget resolves its colors from the Iced theme it is drawn with, so an editor changes theme at once.
//! The particle plots are the exception.
//! Their guides and labels use [`PLOT`], because particles add light to a dark plot.

use iced::advanced::text::Paragraph as _;
use iced::widget::{button, checkbox, container, overlay::menu, pick_list, radio, slider, text, text_input};
use iced::{Border, Color, Font, Theme};
use iced_baseview as iced;

/// Colors of the dark theme.
pub const DARK: Palette = Palette {
    window: rgb(0x12_13_15),
    panel: rgb(0x1a_1c_20),
    field: rgb(0x20_23_29),
    control: rgb(0x30_34_3c),
    muted: rgb(0x68_6f_79),
    text_secondary: rgb(0xaa_b0_b9),
    text: rgb(0xdc_e0_e5),
    text_strong: rgb(0xf3_f5_f7),
    on_accent: rgb(0xf3_f5_f7),
    accent: rgb(0x76_a8_da),
    side: rgb(0x69_b7_86),
    alert: rgb(0xdd_8b_65),
    caution: rgb(0xce_af_6c),
};
/// Colors of the light theme, with accents darkened to keep their contrast on light greys.
pub const LIGHT: Palette = Palette {
    window: rgb(0xe4_e7_ec),
    panel: rgb(0xf4_f5_f7),
    field: rgb(0xff_ff_ff),
    control: rgb(0xcd_d2_da),
    muted: rgb(0x7a_82_8d),
    text_secondary: rgb(0x59_61_6c),
    text: rgb(0x2b_2f_36),
    text_strong: rgb(0x15_17_1a),
    on_accent: rgb(0xff_ff_ff),
    accent: rgb(0x2f_6f_b5),
    side: rgb(0x2e_80_53),
    alert: rgb(0xc2_5a_30),
    caution: rgb(0x97_70_0f),
};
/// Colors of everything drawn over a particle plot, which stays dark in every theme.
pub const PLOT: Palette = DARK;

/// Regular face of labels.
pub const TEXT: Font = Font::with_name("Roboto");
/// Fixed-width face of numeric values.
pub const MONO: Font = Font::with_name("Roboto Mono");
/// Face of section titles.
pub const SEMIBOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..TEXT
};
/// Face of the plugin title.
pub const BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..TEXT
};
/// Font file of [`TEXT`].
pub const ROBOTO: &[u8] = include_bytes!("../../../../../assets/Roboto-Regular.ttf");
/// Font file of [`SEMIBOLD`].
pub const ROBOTO_SEMIBOLD: &[u8] = include_bytes!("../../../../../assets/Roboto-SemiBold.ttf");
/// Font file of [`BOLD`].
pub const ROBOTO_BOLD: &[u8] = include_bytes!("../../../../../assets/Roboto-Bold.ttf");
/// Font file of [`MONO`].
pub const ROBOTO_MONO: &[u8] = include_bytes!("../../../../../assets/RobotoMono-Regular.ttf");

/// Size of the plugin title. Every size here is in Iced em units, not JUCE ascent-plus-descent heights.
pub const TITLE_SIZE: f32 = 16.0;
/// Size of band titles.
pub const BAND_TITLE_SIZE: f32 = 13.0;
/// Size of a band's Link label.
pub const BAND_LINK_SIZE: f32 = 13.0;
/// Size of labels and the default text.
pub const LABEL_SIZE: f32 = 12.0;
/// Size of numeric values.
pub const VALUE_SIZE: f32 = 12.0;
/// Size of scale numbers and captions.
pub const ANNOTATION_SIZE: f32 = 10.0;
/// Size of panel titles.
pub const SECTION_TITLE_SIZE: f32 = 14.0;
/// Relative line height of single-line labels.
pub const LINE_HEIGHT: f32 = 1.0;
/// Corner radius of panels. Every radius here is in logical units, independent of the native scale.
pub const PANEL_RADIUS: f32 = 8.0;
/// Corner radius of buttons.
pub const CONTROL_RADIUS: f32 = 6.0;
/// Corner radius of fields, checkboxes, and tooltips.
pub const FIELD_RADIUS: f32 = 4.0;
/// Side length of a checkbox.
pub const CHECKBOX_SIZE: f32 = 16.0;

/// Widest tooltip bubble before its text wraps, as the C++ tooltip window.
pub const TOOLTIP_MAX_WIDTH: f32 = 400.0;

/// Opaque colors of one theme, named by their role, so the same role reads well in either theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Window background behind every panel.
    pub window: Color,
    /// Background of panels, band strips, and callouts.
    pub panel: Color,
    /// Background of value boxes, graphs, and tooltip bubbles.
    pub field: Color,
    /// Surface of buttons, slider and meter tracks, and outlines.
    pub control: Color,
    /// Ticks, disabled text, and unselected indicators.
    pub muted: Color,
    /// Secondary text: scale numbers, readouts, and resting icons.
    pub text_secondary: Color,
    /// Ordinary text.
    pub text: Color,
    /// Emphasised text, titles, slider thumbs, and hovered icons.
    pub text_strong: Color,
    /// Text on a control filled with the accent or the alert color.
    pub on_accent: Color,
    /// Selected controls, slider fills, and the Mid signal.
    pub accent: Color,
    /// The Side signal.
    pub side: Color,
    /// Levels above 0 dBFS, negative correlation, rejected drafts, and Bypass.
    pub alert: Color,
    /// Warnings, crossover lines, soloed bands, and Delta.
    pub caution: Color,
}

/// Names one color of a [`Palette`], for widgets that take a color as an argument and still follow the theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorRole {
    /// Color of [`Palette::window`].
    Window,
    /// Color of [`Palette::panel`].
    Panel,
    /// Color of [`Palette::field`].
    Field,
    /// Color of [`Palette::control`].
    Control,
    /// Color of [`Palette::muted`].
    Muted,
    /// Color of [`Palette::text_secondary`].
    TextSecondary,
    /// Color of [`Palette::text`].
    Text,
    /// Color of [`Palette::text_strong`].
    TextStrong,
    /// Color of [`Palette::on_accent`].
    OnAccent,
    /// Color of [`Palette::accent`].
    Accent,
    /// Color of [`Palette::side`].
    Side,
    /// Color of [`Palette::alert`].
    Alert,
    /// Color of [`Palette::caution`].
    Caution,
}

impl Palette {
    /// Returns the color of a role.
    #[must_use]
    pub const fn color(&self, role: ColorRole) -> Color {
        match role {
            ColorRole::Window => self.window,
            ColorRole::Panel => self.panel,
            ColorRole::Field => self.field,
            ColorRole::Control => self.control,
            ColorRole::Muted => self.muted,
            ColorRole::TextSecondary => self.text_secondary,
            ColorRole::Text => self.text,
            ColorRole::TextStrong => self.text_strong,
            ColorRole::OnAccent => self.on_accent,
            ColorRole::Accent => self.accent,
            ColorRole::Side => self.side,
            ColorRole::Alert => self.alert,
            ColorRole::Caution => self.caution,
        }
    }

    /// Returns the color of text on a control that a role fills.
    #[must_use]
    pub const fn text_on(&self, role: ColorRole) -> Color {
        match role {
            ColorRole::Caution => self.window,
            _ => self.on_accent,
        }
    }
}

/// Returns the palette of the light Iced theme, or the dark one for every other theme.
#[must_use]
pub const fn palette(theme: &Theme) -> &'static Palette {
    match theme {
        Theme::Light => &LIGHT,
        _ => &DARK,
    }
}

/// Styles text in the color of a role.
pub fn colored(role: ColorRole) -> impl Fn(&Theme) -> text::Style + Copy {
    move |theme| text::Style {
        color: Some(palette(theme).color(role)),
    }
}

/// Measures the same embedded face, shaping, and Iced em size used by production labels.
#[must_use]
pub fn text_width(content: &str, font: Font, size: f32) -> f32 {
    let paragraph =
        <iced::Renderer as iced::advanced::text::Renderer>::Paragraph::with_text(iced::advanced::text::Text {
            content,
            bounds: iced::Size::new(f32::INFINITY, size),
            size: size.into(),
            line_height: iced::advanced::text::LineHeight::Relative(LINE_HEIGHT),
            font,
            align_x: iced::advanced::text::Alignment::Left,
            align_y: iced::alignment::Vertical::Center,
            shaping: iced::advanced::text::Shaping::Basic,
            wrapping: iced::advanced::text::Wrapping::None,
        });
    paragraph.min_width().ceil()
}

/// Native inputs retain the palette while exposing focus and rejected drafts clearly.
#[must_use]
pub fn numeric_input(theme: &Theme, status: text_input::Status, invalid: bool) -> text_input::Style {
    let colors = palette(theme);
    text_input::Style {
        background: colors.field.into(),
        border: Border {
            radius: FIELD_RADIUS.into(),
            width: 1.0,
            color: if invalid {
                colors.alert
            } else if matches!(status, text_input::Status::Focused { .. }) {
                colors.accent
            } else if matches!(status, text_input::Status::Hovered) {
                colors.muted
            } else {
                colors.control
            },
        },
        icon: colors.text_secondary,
        placeholder: colors.muted,
        value: colors.text,
        selection: colors.accent.scale_alpha(0.3),
    }
}

/// Settings use a bounded surface over the editor, rather than an extra layout row.
#[must_use]
pub fn callout(theme: &Theme) -> container::Style {
    let colors = palette(theme);
    panel(theme).border(Border {
        color: colors.control,
        width: 1.0,
        radius: PANEL_RADIUS.into(),
    })
}

/// Styles explicit choices with the same muted background as the C++ combo boxes.
#[must_use]
pub fn choice(theme: &Theme, _: pick_list::Status) -> pick_list::Style {
    let colors = palette(theme);
    pick_list::Style {
        text_color: colors.text,
        placeholder_color: colors.muted,
        handle_color: colors.text_secondary,
        background: colors.field.into(),
        border: Border {
            color: colors.control,
            width: 1.0,
            radius: FIELD_RADIUS.into(),
        },
    }
}

/// Styles the open list of an explicit choice.
#[must_use]
pub fn choice_menu(theme: &Theme) -> menu::Style {
    let colors = palette(theme);
    menu::Style {
        background: colors.field.into(),
        border: Border {
            color: colors.control,
            width: 1.0,
            radius: FIELD_RADIUS.into(),
        },
        text_color: colors.text,
        selected_text_color: colors.on_accent,
        selected_background: colors.accent.into(),
        shadow: iced::Shadow::default(),
    }
}

/// Link and settings toggles use the plugin palette, not the Iced default blue theme.
#[must_use]
pub fn check(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let colors = palette(theme);
    let checked = match status {
        checkbox::Status::Active { is_checked }
        | checkbox::Status::Hovered { is_checked }
        | checkbox::Status::Disabled { is_checked } => is_checked,
    };
    checkbox::Style {
        background: colors.panel.into(),
        icon_color: if checked { colors.accent } else { colors.muted },
        border: Border {
            color: colors.muted,
            width: 1.0,
            radius: FIELD_RADIUS.into(),
        },
        text_color: Some(if matches!(status, checkbox::Status::Disabled { .. }) {
            colors.muted
        } else {
            colors.text
        }),
    }
}

/// Draws a tooltip bubble like the C++ editor's: dark grey with an outline and bright text.
#[must_use]
pub fn tooltip(theme: &Theme) -> container::Style {
    let colors = palette(theme);
    container::Style::default()
        .background(colors.field)
        .color(colors.text_strong)
        .border(Border {
            color: colors.control,
            width: 1.0,
            radius: FIELD_RADIUS.into(),
        })
}

/// Draws settings radio options like the toggles beside them:
/// a ring in the toggle outline colour that brightens under the pointer, and a blue dot when selected.
#[must_use]
pub fn radio_option(theme: &Theme, status: radio::Status) -> radio::Style {
    let colors = palette(theme);
    let hovered = matches!(status, radio::Status::Hovered { .. });
    radio::Style {
        background: colors.panel.into(),
        dot_color: colors.accent,
        border_width: 1.0,
        border_color: if hovered { colors.text } else { colors.muted },
        text_color: Some(colors.text),
    }
}

/// Compact values retain the slider's genuine input behavior without drawing tracks behind numeric text.
#[must_use]
pub fn compact_slider(theme: &Theme, status: slider::Status) -> slider::Style {
    let mut style = parameter_slider(theme, status);
    style.rail.backgrounds = (Color::TRANSPARENT.into(), Color::TRANSPARENT.into());
    style.handle.background = Color::TRANSPARENT.into();
    style.handle.border_width = 0.0;
    style
}

/// Styles the editor's background and default text, including unavailable analysis states.
#[must_use]
pub fn background(theme: &Theme) -> container::Style {
    let colors = palette(theme);
    container::Style::default().background(colors.window).color(colors.text)
}

/// Styles the area of a plot that no renderer fills, which is dark in every theme.
#[must_use]
pub fn plot(_: &Theme) -> container::Style {
    container::Style::default()
        .background(PLOT.window)
        .color(PLOT.text)
        .border(Border::default().rounded(CONTROL_RADIUS))
}

/// Gives analysis and band sections their quiet rounded surface.
#[must_use]
pub fn panel(theme: &Theme) -> container::Style {
    let colors = palette(theme);
    container::Style::default()
        .background(colors.panel)
        .color(colors.text)
        .border(Border {
            radius: PANEL_RADIUS.into(),
            ..Border::default()
        })
}

/// Styles a boxed numeric readout beside its slider.
#[must_use]
pub fn value(theme: &Theme) -> container::Style {
    let colors = palette(theme);
    container::Style::default()
        .background(colors.field)
        .color(colors.text)
        .border(Border {
            radius: FIELD_RADIUS.into(),
            color: colors.control,
            width: 1.0,
        })
}

/// Distinguishes toggle selection without adding badges or additional status decoration.
#[must_use]
pub fn control(theme: &Theme, status: button::Status, active: bool, accent: ColorRole) -> button::Style {
    let colors = palette(theme);
    let disabled = matches!(status, button::Status::Disabled);
    let background = if active {
        colors.color(accent)
    } else if matches!(status, button::Status::Hovered) {
        colors.control.scale_alpha(0.85)
    } else {
        colors.control
    };
    button::Style {
        background: Some(background.into()),
        text_color: if disabled {
            colors.muted
        } else if active {
            colors.text_on(accent)
        } else {
            colors.text_strong
        },
        border: Border {
            color: colors.control,
            width: 1.0,
            radius: CONTROL_RADIUS.into(),
        },
        ..button::Style::default()
    }
}

/// Uses a quiet six-pixel track and twelve-pixel thumb with native hover and drag feedback.
#[must_use]
pub fn parameter_slider(theme: &Theme, status: slider::Status) -> slider::Style {
    let colors = palette(theme);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (colors.accent.scale_alpha(0.7).into(), colors.control.into()),
            width: 6.0,
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 6.0 },
            background: colors.text_strong.into(),
            border_width: if matches!(status, slider::Status::Hovered | slider::Status::Dragged) {
                1.0
            } else {
                0.0
            },
            border_color: colors.accent,
        },
    }
}

/// Converts a shared opaque palette entry without a second floating-point source of truth.
const fn rgb(value: u32) -> Color {
    Color::from_rgb(
        (value >> 16 & 255) as f32 / 255.0,
        (value >> 8 & 255) as f32 / 255.0,
        (value & 255) as f32 / 255.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::graphics::text::{cosmic_text::fontdb, font_system};

    #[test]
    fn embedded_faces_resolve_exact_family_and_weight_without_fallback() {
        let mut system = font_system().write().expect("font system");
        for bytes in [ROBOTO, ROBOTO_SEMIBOLD, ROBOTO_BOLD, ROBOTO_MONO] {
            system.load_font(bytes.into());
        }
        let database = system.raw().db();
        for (family, weight) in [("Roboto", 400), ("Roboto", 600), ("Roboto", 700), ("Roboto Mono", 400)] {
            let id = database
                .query(&fontdb::Query {
                    families: &[fontdb::Family::Name(family)],
                    weight: fontdb::Weight(weight),
                    ..fontdb::Query::default()
                })
                .expect("embedded face");
            let face = database.face(id).expect("resolved face");
            assert_eq!(face.weight, fontdb::Weight(weight));
            assert!(face.families.iter().any(|(name, _)| name == family));
        }
        drop(system);
    }

    #[test]
    fn theme_radii_use_logical_units() {
        assert_eq!(
            panel(&Theme::Dark).border.radius,
            iced::border::Radius::from(PANEL_RADIUS)
        );
        assert_eq!(
            value(&Theme::Dark).border.radius,
            iced::border::Radius::from(FIELD_RADIUS)
        );
        const {
            assert!(PANEL_RADIUS > CONTROL_RADIUS);
        }
        assert_eq!(
            numeric_input(&Theme::Dark, text_input::Status::Active, true)
                .border
                .color,
            DARK.alert
        );
        assert_eq!(
            numeric_input(&Theme::Light, text_input::Status::Focused { is_hovered: false }, false)
                .border
                .color,
            LIGHT.accent
        );
    }

    /// Returns the contrast ratio of two opaque colors, as WCAG defines it.
    fn contrast(first: Color, second: Color) -> f32 {
        let [first, second] = [first, second].map(|color| color.relative_luminance() + 0.05);
        first.max(second) / first.min(second)
    }

    #[test]
    fn text_keeps_its_contrast_in_both_themes() {
        for theme in [Theme::Dark, Theme::Light] {
            let colors = palette(&theme);
            for background in [colors.window, colors.panel, colors.field] {
                for text in [colors.text, colors.text_strong] {
                    assert!(contrast(text, background) > 7.0, "{theme:?}");
                }
                assert!(contrast(colors.text_secondary, background) > 4.5, "{theme:?}");
            }
            assert!(contrast(colors.text_strong, colors.control) > 7.0);
            assert!(contrast(colors.text_on(ColorRole::Caution), colors.caution) > 3.0);
        }
        assert_eq!(*palette(&Theme::Light), LIGHT);
        assert_eq!(*palette(&Theme::Dark), DARK);
        assert_eq!(PLOT, DARK);
    }

    #[test]
    fn filled_controls_take_their_role_from_the_drawn_theme() {
        for (theme, colors) in [(Theme::Dark, DARK), (Theme::Light, LIGHT)] {
            let active = |role| control(&theme, button::Status::Active, true, role);
            assert_eq!(active(ColorRole::Alert).background, Some(colors.alert.into()));
            assert_eq!(active(ColorRole::Alert).text_color, colors.on_accent);
            assert_eq!(active(ColorRole::Caution).text_color, colors.window);
            assert_eq!(panel(&theme).background, Some(colors.panel.into()));
            assert_eq!(colored(ColorRole::Muted)(&theme).color, Some(colors.muted));
        }
    }
}
