//! The look of the app: its color palette and its bundled Roboto fonts.
//!
//! The dark and light palettes and the fonts match those of the C++ application,
//! so both applications look alike on screen.
//! Each palette is applied as a gpui-kit theme configuration,
//! so the components and the results table pick it up through their theme colors,
//! while the custom views read the palette of the active theme through [`palette`].
//! The theme follows the system appearance unless the settings select one.
//! The fonts are embedded from the repository's shared `assets` directory.
//! It also builds the plain text tooltips the views share, which take their colors from the theme.

use std::borrow::Cow;
use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Theme, ThemeConfig, ThemeConfigColors, ThemeMode};
use gpui_kit::{AnyView, App, Context, Hsla, Rgba, SharedString, Subscription, Window, WindowAppearance, hsla, rgba};

use crate::settings::ThemePreference;

/// Colors of the dark theme.
pub static DARK_PALETTE: Palette = Palette {
    window: PaletteColor::new("#121315"),
    panel: PaletteColor::new("#1A1C20"),
    field: PaletteColor::new("#202329"),
    control: PaletteColor::new("#30343C"),
    control_hover: PaletteColor::new("#3A3F48"),
    control_active: PaletteColor::new("#262A30"),
    muted: PaletteColor::new("#686F79"),
    text_secondary: PaletteColor::new("#AAB0B9"),
    text: PaletteColor::new("#DCE0E5"),
    text_strong: PaletteColor::new("#F3F5F7"),
    on_accent: PaletteColor::new("#F3F5F7"),
    on_primary: PaletteColor::new("#121315"),
    accent: PaletteColor::new("#76A8DA"),
    accent_hover: PaletteColor::new("#8DB7E1"),
    accent_active: PaletteColor::new("#5F94C9"),
    accent_selection: PaletteColor::new("#76A8DA3D"),
    accent_drop_target: PaletteColor::new("#76A8DA26"),
    accent_row: PaletteColor::new("#76A8DA38"),
    accent_slider: PaletteColor::new("#76A8DAB3"),
    accent_link: PaletteColor::new("#76A8DAE6"),
    success: PaletteColor::new("#69B786"),
    success_hover: PaletteColor::new("#7BC495"),
    success_active: PaletteColor::new("#58A475"),
    alert: PaletteColor::new("#DD8B65"),
    caution: PaletteColor::new("#CEAF6C"),
    danger: PaletteColor::new("#D66565"),
    danger_hover: PaletteColor::new("#DD7A7A"),
    danger_active: PaletteColor::new("#C25353"),
    vivid: PaletteColor::new("#FF4500"),
    overlay: PaletteColor::new("#FFFFFF"),
    curve_outline: PaletteColor::new("#000000"),
    row_hover: PaletteColor::new("#FFFFFF08"),
    scrollbar: PaletteColor::new("#686F7999"),
    scrollbar_hover: PaletteColor::new("#808791"),
};

/// Colors of the light theme, whose roles shared with `ImageControl` and MS Control have the values of their themes.
pub static LIGHT_PALETTE: Palette = Palette {
    window: PaletteColor::new("#E4E7EC"),
    panel: PaletteColor::new("#F4F5F7"),
    field: PaletteColor::new("#FFFFFF"),
    control: PaletteColor::new("#CDD2DA"),
    control_hover: PaletteColor::new("#BFC5CF"),
    control_active: PaletteColor::new("#B3BAC5"),
    muted: PaletteColor::new("#7A828D"),
    text_secondary: PaletteColor::new("#59616C"),
    text: PaletteColor::new("#2B2F36"),
    text_strong: PaletteColor::new("#15171A"),
    on_accent: PaletteColor::new("#FFFFFF"),
    on_primary: PaletteColor::new("#FFFFFF"),
    accent: PaletteColor::new("#2F6FB5"),
    accent_hover: PaletteColor::new("#3F80C7"),
    accent_active: PaletteColor::new("#265C98"),
    accent_selection: PaletteColor::new("#2F6FB53D"),
    accent_drop_target: PaletteColor::new("#2F6FB526"),
    accent_row: PaletteColor::new("#2F6FB538"),
    accent_slider: PaletteColor::new("#2F6FB5B3"),
    accent_link: PaletteColor::new("#2F6FB5E6"),
    success: PaletteColor::new("#2E8053"),
    success_hover: PaletteColor::new("#379260"),
    success_active: PaletteColor::new("#256B45"),
    alert: PaletteColor::new("#C25A30"),
    caution: PaletteColor::new("#97700F"),
    danger: PaletteColor::new("#B83A3A"),
    danger_hover: PaletteColor::new("#C84A4A"),
    danger_active: PaletteColor::new("#9E3030"),
    vivid: PaletteColor::new("#D03800"),
    overlay: PaletteColor::new("#15171A"),
    curve_outline: PaletteColor::new("#FFFFFF"),
    row_hover: PaletteColor::new("#15171A0A"),
    scrollbar: PaletteColor::new("#7A828D99"),
    scrollbar_hover: PaletteColor::new("#626A75"),
};

/// Proportional text font.
pub const TEXT_FONT: &str = "Roboto";

/// Monospaced font for tabular values.
pub const MONO_FONT: &str = "Roboto Mono";

/// A fully transparent color.
const TRANSPARENT: PaletteColor = PaletteColor::new("#00000000");

/// Base font size used by the GPUI theme.
const THEME_FONT_SIZE: f32 = 15.0;

/// Monospaced font size used by the GPUI theme.
const THEME_MONO_FONT_SIZE: f32 = 14.0;

/// General corner radius used by the GPUI theme.
const THEME_RADIUS: usize = 4;

/// Large corner radius used by the GPUI theme.
const THEME_RADIUS_LG: usize = 6;

/// Roboto Regular, from the repository's shared assets.
const ROBOTO: &[u8] = include_bytes!("../../../assets/Roboto-Regular.ttf");

/// Roboto Mono Regular, from the repository's shared assets.
const ROBOTO_MONO: &[u8] = include_bytes!("../../../assets/RobotoMono-Regular.ttf");

/// The colors of one theme, named by their role, so the same role reads well in either theme.
///
/// The C++ application uses the same values.
#[derive(Debug)]
pub struct Palette {
    /// Window and title bar background.
    pub window: PaletteColor,
    /// Even table rows, the table header, panels, and menus.
    pub panel: PaletteColor,
    /// Odd table rows, metric cards, and the waveform background.
    pub field: PaletteColor,
    /// Outlines and buttons.
    pub control: PaletteColor,
    /// Hovered buttons.
    pub control_hover: PaletteColor,
    /// Pressed buttons.
    pub control_active: PaletteColor,
    /// Inactive text and neutral fills.
    pub muted: PaletteColor,
    /// Captions and secondary text.
    pub text_secondary: PaletteColor,
    /// Ordinary text.
    pub text: PaletteColor,
    /// Emphasized text, values, and slider thumbs.
    pub text_strong: PaletteColor,
    /// Text on the success and danger buttons.
    pub on_accent: PaletteColor,
    /// Text on the primary button, which the accent fills.
    pub on_primary: PaletteColor,
    /// The waveform, selection, and progress.
    pub accent: PaletteColor,
    /// The hovered primary button.
    pub accent_hover: PaletteColor,
    /// The pressed primary button.
    pub accent_active: PaletteColor,
    /// The translucent selection of a text input.
    pub accent_selection: PaletteColor,
    /// The translucent drag target background.
    pub accent_drop_target: PaletteColor,
    /// The translucent background of selected rows.
    pub accent_row: PaletteColor,
    /// The filled part of a slider track.
    pub accent_slider: PaletteColor,
    /// Link text.
    pub accent_link: PaletteColor,
    /// Success indicators and the button that starts playback.
    pub success: PaletteColor,
    /// The hovered success button.
    pub success_hover: PaletteColor,
    /// The pressed success button.
    pub success_active: PaletteColor,
    /// Source true-peak overloads, distinct from decoded sample-peak warnings.
    pub alert: PaletteColor,
    /// Warnings and source sample-peak overloads.
    pub caution: PaletteColor,
    /// Errors and the button that stops playback.
    pub danger: PaletteColor,
    /// The hovered danger button.
    pub danger_hover: PaletteColor,
    /// The pressed danger button.
    pub danger_active: PaletteColor,
    /// The loudness curve, which stands out from the accent of the waveform.
    pub vivid: PaletteColor,
    /// Base of the translucent lines, labels, and table text that contrast with the backgrounds.
    pub overlay: PaletteColor,
    /// Outline that separates the loudness curve from the waveform under it.
    pub curve_outline: PaletteColor,
    /// The subtle background of a hovered row.
    pub row_hover: PaletteColor,
    /// The translucent scrollbar thumb.
    pub scrollbar: PaletteColor,
    /// The hovered scrollbar thumb.
    pub scrollbar_hover: PaletteColor,
}

/// A palette color, written once as a `#RRGGBB` or `#RRGGBBAA` literal.
///
/// The literal is parsed at compile time for custom views and given to the gpui-kit theme unchanged,
/// so an invalid color fails the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteColor {
    /// The color as `0xRRGGBBAA`.
    rgba: u32,
    /// The literal the color was defined with.
    hex: &'static str,
}

impl Palette {
    /// Returns the overlay color with the given opacity, for lines, labels, and table text over the backgrounds.
    #[must_use]
    pub fn overlay(&self, alpha: f32) -> Hsla {
        color(self.overlay).opacity(alpha)
    }
}

impl PaletteColor {
    /// Defines a color from an uppercase `#RRGGBB` or `#RRGGBBAA` literal, panicking on any other text.
    // Slice patterns and `assert!` replace indexing and `panic!`, which the workspace lints forbid.
    const fn new(hex: &'static str) -> Self {
        let digits: &[u8] = match hex.as_bytes() {
            [b'#', digits @ ..] => digits,
            _ => &[],
        };
        assert!(
            digits.len() == 6 || digits.len() == 8,
            "palette colors must be #RRGGBB or #RRGGBBAA"
        );
        let mut value: u32 = 0;
        let mut rest = digits;
        while let [byte, tail @ ..] = rest {
            let digit = match *byte {
                b'0'..=b'9' => *byte - b'0',
                b'A'..=b'F' => *byte - b'A' + 10,
                _ => u8::MAX,
            };
            assert!(digit < 16, "palette colors must use uppercase hexadecimal digits");
            value = (value << 4) | digit as u32;
            rest = tail;
        }
        let rgba = if digits.len() == 6 { (value << 8) | 0xFF } else { value };
        Self { rgba, hex }
    }

    /// Returns the gpui-kit theme representation without allocating.
    const fn theme_value(self) -> SharedString {
        SharedString::new_static(self.hex)
    }
}

impl From<PaletteColor> for Rgba {
    fn from(color: PaletteColor) -> Self {
        rgba(color.rgba)
    }
}

/// Returns a palette color, or an opaque color from [`gpui_kit::rgb`], preserving its alpha.
#[must_use]
pub fn color(value: impl Into<Rgba>) -> Hsla {
    value.into().into()
}

/// Returns the palette of the active theme.
#[must_use]
pub fn palette(cx: &App) -> &'static Palette {
    if Theme::global(cx).is_dark() {
        &DARK_PALETTE
    } else {
        &LIGHT_PALETTE
    }
}

/// Returns the palette of everything drawn over the spectrogram, which stays dark in every theme.
#[must_use]
pub fn plot_palette() -> &'static Palette {
    &DARK_PALETTE
}

/// Returns black with the given opacity.
#[must_use]
pub const fn black(alpha: f32) -> Hsla {
    hsla(0.0, 0.0, 0.0, alpha)
}

/// Returns a tooltip builder for a plain text tooltip, for the `tooltip` method of an element with an id.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// Refreshes the system motion preference when this window becomes active.
/// The owner retains the subscription, and explicit application overrides remain authoritative.
pub fn observe_system_reduce_motion<T: 'static>(window: &mut Window, cx: &Context<T>) -> Subscription {
    cx.observe_window_activation(window, |_, window, cx| {
        if window.is_window_active() {
            gpui_kit::base::apply_system_reduce_motion(cx);
        }
    })
}

/// Embeds the fonts and registers the dark and light palettes, starting with the dark theme.
/// [`apply_preference`] selects the theme once the settings are loaded.
pub fn install(cx: &mut App) {
    if let Err(error) = cx
        .text_system()
        .add_fonts(vec![Cow::Borrowed(ROBOTO), Cow::Borrowed(ROBOTO_MONO)])
    {
        tracing::error!("Failed to load the bundled fonts: {error:#}");
    }
    let theme = Theme::global_mut(cx);
    theme.apply_config(&Rc::new(theme_config(ThemeMode::Light)));
    theme.apply_config(&Rc::new(theme_config(ThemeMode::Dark)));
    Theme::change(ThemeMode::Dark, None, cx);
}

/// Applies the theme that a preference selects to every window.
///
/// On macOS the native title bars and menus follow the preference too,
/// and the system preference removes that override before reading the system appearance.
/// gpui has no such override on Windows, so the native title bars follow the system there.
pub fn apply_preference(preference: ThemePreference, cx: &mut App) {
    cx.set_window_appearance(match preference {
        ThemePreference::System => None,
        ThemePreference::Dark => Some(WindowAppearance::Dark),
        ThemePreference::Light => Some(WindowAppearance::Light),
    });
    let mode = resolve_mode(preference, cx.window_appearance());
    if Theme::global(cx).mode != mode {
        Theme::change(mode, None, cx);
    }
}

/// Returns the theme mode a preference selects under the given system appearance.
fn resolve_mode(preference: ThemePreference, system: WindowAppearance) -> ThemeMode {
    match preference {
        ThemePreference::System => system.into(),
        ThemePreference::Dark => ThemeMode::Dark,
        ThemePreference::Light => ThemeMode::Light,
    }
}

/// Builds the palette of a theme mode as a typed gpui-kit theme configuration.
fn theme_config(mode: ThemeMode) -> ThemeConfig {
    let palette = if mode.is_dark() { &DARK_PALETTE } else { &LIGHT_PALETTE };
    let mut colors = ThemeConfigColors::default();
    colors.background = Some(palette.window.theme_value());
    colors.foreground = Some(palette.text.theme_value());
    colors.border = Some(palette.control.theme_value());
    colors.input = Some(palette.control.theme_value());
    colors.ring = Some(palette.accent.theme_value());
    colors.caret = Some(palette.accent.theme_value());
    colors.selection = Some(palette.accent_selection.theme_value());
    colors.muted = Some(palette.field.theme_value());
    colors.muted_foreground = Some(palette.text_secondary.theme_value());
    colors.accent = Some(palette.control.theme_value());
    colors.accent_foreground = Some(palette.text_strong.theme_value());
    colors.primary = Some(palette.accent.theme_value());
    colors.primary_foreground = Some(palette.on_primary.theme_value());
    colors.primary_hover = Some(palette.accent_hover.theme_value());
    colors.primary_active = Some(palette.accent_active.theme_value());
    colors.secondary = Some(palette.control.theme_value());
    colors.secondary_foreground = Some(palette.text_strong.theme_value());
    colors.secondary_hover = Some(palette.control_hover.theme_value());
    colors.secondary_active = Some(palette.control_active.theme_value());
    colors.button = Some(palette.control.theme_value());
    colors.button_foreground = Some(palette.text_strong.theme_value());
    colors.button_hover = Some(palette.control_hover.theme_value());
    colors.button_active = Some(palette.control_active.theme_value());
    colors.button_primary = Some(palette.accent.theme_value());
    colors.button_primary_foreground = Some(palette.on_primary.theme_value());
    colors.button_primary_hover = Some(palette.accent_hover.theme_value());
    colors.button_primary_active = Some(palette.accent_active.theme_value());
    colors.button_success = Some(palette.success.theme_value());
    colors.button_success_foreground = Some(palette.on_accent.theme_value());
    colors.button_success_hover = Some(palette.success_hover.theme_value());
    colors.button_success_active = Some(palette.success_active.theme_value());
    colors.button_danger = Some(palette.danger.theme_value());
    colors.button_danger_foreground = Some(palette.on_accent.theme_value());
    colors.button_danger_hover = Some(palette.danger_hover.theme_value());
    colors.button_danger_active = Some(palette.danger_active.theme_value());
    colors.success = Some(palette.success.theme_value());
    colors.success_foreground = Some(palette.on_primary.theme_value());
    colors.danger = Some(palette.danger.theme_value());
    colors.danger_foreground = Some(palette.on_accent.theme_value());
    colors.warning = Some(palette.caution.theme_value());
    colors.warning_foreground = Some(palette.on_primary.theme_value());
    colors.info = Some(palette.accent.theme_value());
    colors.info_foreground = Some(palette.on_primary.theme_value());
    colors.popover = Some(palette.panel.theme_value());
    colors.popover_foreground = Some(palette.text.theme_value());
    colors.drop_target = Some(palette.accent_drop_target.theme_value());
    colors.list = Some(palette.panel.theme_value());
    colors.list_even = Some(palette.field.theme_value());
    colors.list_active = Some(palette.accent_row.theme_value());
    colors.list_active_border = Some(palette.accent.theme_value());
    colors.list_hover = Some(palette.row_hover.theme_value());
    colors.list_head = Some(palette.panel.theme_value());
    colors.table = Some(palette.panel.theme_value());
    colors.table_even = Some(palette.field.theme_value());
    colors.table_active = Some(palette.accent_row.theme_value());
    colors.table_active_border = Some(palette.accent.theme_value());
    colors.table_head = Some(palette.panel.theme_value());
    colors.table_head_foreground = Some(palette.text.theme_value());
    colors.table_hover = Some(palette.row_hover.theme_value());
    colors.table_row_border = Some(TRANSPARENT.theme_value());
    colors.scrollbar = Some(TRANSPARENT.theme_value());
    colors.scrollbar_thumb = Some(palette.scrollbar.theme_value());
    colors.scrollbar_thumb_hover = Some(palette.scrollbar_hover.theme_value());
    colors.slider_bar = Some(palette.accent_slider.theme_value());
    colors.slider_thumb = Some(palette.text_strong.theme_value());
    colors.progress_bar = Some(palette.accent.theme_value());
    colors.link = Some(palette.accent_link.theme_value());
    colors.title_bar = Some(palette.window.theme_value());
    colors.title_bar_border = Some(palette.control.theme_value());
    colors.window_border = Some(palette.control.theme_value());

    let mut config = ThemeConfig::default();
    config.name = "AudioBatch".into();
    config.mode = mode;
    config.font_family = Some(TEXT_FONT.into());
    config.font_size = Some(THEME_FONT_SIZE);
    config.mono_font_family = Some(MONO_FONT.into());
    config.mono_font_size = Some(THEME_MONO_FONT_SIZE);
    config.radius = Some(THEME_RADIUS);
    config.radius_lg = Some(THEME_RADIUS_LG);
    config.shadow = Some(false);
    config.colors = colors;
    config
}

#[cfg(test)]
mod test_theme {
    use super::*;

    /// The typed configuration retains the application's typography and geometry.
    #[test]
    fn theme_settings() {
        let config = theme_config(ThemeMode::Dark);
        assert_eq!(config.name.as_ref(), "AudioBatch");
        assert_eq!(config.mode, ThemeMode::Dark);
        assert_eq!(config.font_family.as_deref(), Some(TEXT_FONT));
        assert_eq!(config.font_size, Some(THEME_FONT_SIZE));
        assert_eq!(config.mono_font_family.as_deref(), Some(MONO_FONT));
        assert_eq!(config.mono_font_size, Some(THEME_MONO_FONT_SIZE));
        assert_eq!(config.radius, Some(THEME_RADIUS));
        assert_eq!(config.radius_lg, Some(THEME_RADIUS_LG));
        assert_eq!(config.shadow, Some(false));
    }

    /// Opaque palette colors are written to the theme as `#RRGGBB`.
    #[test]
    fn opaque_theme_colors() {
        let colors = theme_config(ThemeMode::Dark).colors;
        for (actual, expected) in [
            (colors.primary, "#76A8DA"),
            (colors.primary_hover, "#8DB7E1"),
            (colors.background, "#121315"),
            (colors.foreground, "#DCE0E5"),
            (colors.border, "#30343C"),
            (colors.danger, "#D66565"),
            (colors.scrollbar_thumb_hover, "#808791"),
        ] {
            assert_eq!(actual.as_deref(), Some(expected));
        }
    }

    /// The typed configuration preserves alpha in translucent theme colors.
    #[test]
    fn translucent_theme_colors() {
        let colors = theme_config(ThemeMode::Dark).colors;
        for (actual, expected) in [
            (colors.selection, "#76A8DA3D"),
            (colors.drop_target, "#76A8DA26"),
            (colors.list_active, "#76A8DA38"),
            (colors.table_active, "#76A8DA38"),
            (colors.list_hover, "#FFFFFF08"),
            (colors.table_row_border, "#00000000"),
            (colors.scrollbar_thumb, "#686F7999"),
            (colors.slider_bar, "#76A8DAB3"),
            (colors.link, "#76A8DAE6"),
        ] {
            assert_eq!(actual.as_deref(), Some(expected));
        }
    }

    /// Custom views get the same color, including alpha, as the theme.
    #[test]
    fn custom_view_colors_keep_alpha() {
        assert_eq!(color(DARK_PALETTE.accent), Hsla::from(rgba(0x76A8_DAFF)));
        assert_eq!(color(DARK_PALETTE.accent_selection), Hsla::from(rgba(0x76A8_DA3D)));
        assert!((color(TRANSPARENT).a).abs() < f32::EPSILON);
        assert!((color(DARK_PALETTE.scrollbar).a - f32::from(0x99_u8) / 255.0).abs() < 1e-6);
    }

    /// Opaque literals parse with full alpha, and translucent ones keep their alpha.
    #[test]
    fn literals_parse_to_rgba() {
        assert_eq!(PaletteColor::new("#76A8DA").rgba, 0x76A8_DAFF);
        assert_eq!(PaletteColor::new("#76A8DA3D").rgba, 0x76A8_DA3D);
        assert_eq!(PaletteColor::new("#00000000").rgba, 0);
        assert_eq!(color(gpui_kit::rgb(0x00FF_4500)), color(DARK_PALETTE.vivid));
    }

    /// Malformed literals are rejected, which fails the build for palette constants.
    #[test]
    fn malformed_literals_are_rejected() {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let accepted: Vec<_> = ["76A8DA", "#76A8D", "#76A8DA3", "#76a8da", "#76A8DG", "#76A8DA3D00"]
            .into_iter()
            .filter(|literal| std::panic::catch_unwind(|| PaletteColor::new(literal)).is_ok())
            .collect();
        std::panic::set_hook(default_hook);
        assert!(accepted.is_empty(), "accepted malformed literals: {accepted:?}");
    }
}

#[cfg(test)]
mod test_theme_preference {
    use gpui_kit::TestAppContext;

    use super::*;

    /// The light theme keeps the roles that it shares with the light theme of `ImageControl` and MS Control.
    #[test]
    fn light_palette_matches_the_plugins() {
        let palette = &LIGHT_PALETTE;
        for (color, expected) in [
            (palette.window, "#E4E7EC"),
            (palette.panel, "#F4F5F7"),
            (palette.field, "#FFFFFF"),
            (palette.control, "#CDD2DA"),
            (palette.muted, "#7A828D"),
            (palette.text_secondary, "#59616C"),
            (palette.text, "#2B2F36"),
            (palette.text_strong, "#15171A"),
            (palette.on_accent, "#FFFFFF"),
            (palette.accent, "#2F6FB5"),
            (palette.success, "#2E8053"),
            (palette.alert, "#C25A30"),
            (palette.caution, "#97700F"),
        ] {
            assert_eq!(color.hex, expected);
        }
        let colors = theme_config(ThemeMode::Light).colors;
        assert_eq!(colors.background.as_deref(), Some("#E4E7EC"));
        assert_eq!(colors.button_primary_foreground.as_deref(), Some("#FFFFFF"));
        assert_eq!(colors.selection.as_deref(), Some("#2F6FB53D"));
    }

    #[test]
    fn only_the_system_preference_follows_the_system() {
        for (system, mode) in [
            (WindowAppearance::Dark, ThemeMode::Dark),
            (WindowAppearance::VibrantDark, ThemeMode::Dark),
            (WindowAppearance::Light, ThemeMode::Light),
            (WindowAppearance::VibrantLight, ThemeMode::Light),
        ] {
            assert_eq!(resolve_mode(ThemePreference::System, system), mode);
            assert_eq!(resolve_mode(ThemePreference::Dark, system), ThemeMode::Dark);
            assert_eq!(resolve_mode(ThemePreference::Light, system), ThemeMode::Light);
        }
    }

    /// The components and the custom views change theme together.
    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "the GPUI test macro provides a mutable test context"
    )]
    #[gpui_kit::test]
    fn preferences_select_the_component_theme_and_the_view_palette(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            install(cx);
            for (preference, expected) in [
                (ThemePreference::Light, &LIGHT_PALETTE),
                (ThemePreference::Dark, &DARK_PALETTE),
                (ThemePreference::Light, &LIGHT_PALETTE),
            ] {
                apply_preference(preference, cx);
                assert!(std::ptr::eq(palette(cx), expected));
                let theme = Theme::global(cx);
                assert_eq!(theme.colors.background, color(expected.window));
                assert_eq!(theme.colors.foreground, color(expected.text));
            }
        });
    }
}
