//! Settings of the stereo scope, described once for its title row, for Settings, and for the context menus.

use std::borrow::Cow;

use ms_control_dsp::scope::{HISTORY_SPAN_CHOICES, ScopeColors, ScopeDisplay, ScopeGainChoice, ScopeTrace};
use plugin_shared_ui::setting::{SettingChoice, SettingToggle, persistence_choice};

use super::super::Message;
use super::ScopeMessage;
use crate::editor_preferences::{ScopeLayout, ScopePlacement, ScopePreferences, ScopeRendering};

/// Settings with several options, in the order of Settings and the context menus.
pub struct ScopeChoices {
    /// One display or the grid.
    pub layout: SettingChoice<Message>,
    /// Side of the cards that the scope stands on.
    pub placement: SettingChoice<Message>,
    /// Display of the single layout or of one quadrant.
    pub display: SettingChoice<Message>,
    /// Particles or solid layers.
    pub rendering: SettingChoice<Message>,
    /// What colors the picture.
    pub colors: SettingChoice<Message>,
    /// Dots or a connected line.
    pub trace: SettingChoice<Message>,
    /// A few of the times that the picture can take to fade, which Settings offers as a slider.
    pub persistence: SettingChoice<Message>,
    /// Gain of the sample displays.
    pub gain: SettingChoice<Message>,
    /// Seconds that the history shows.
    pub history_span: SettingChoice<Message>,
}

/// Settings that are on or off.
pub struct ScopeToggles {
    /// Whether the scope is open.
    pub shown: SettingToggle<Message>,
    /// Whether the scope is stopped.
    pub paused: SettingToggle<Message>,
    /// Whether the scope shows its frame rate.
    pub frame_rate: SettingToggle<Message>,
}

/// Kinds of displays that the present layout shows, which decide the options that have an effect.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ShownKinds {
    /// A display draws the samples, so the trace and the gain have an effect.
    samples: bool,
    /// A display fades, so the persistence has an effect.
    fading: bool,
    /// A display is the history, so its span has an effect.
    history: bool,
}

/// One change of the saved settings of the scope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScopeChange {
    /// Opens or closes the scope.
    Shown(bool),
    /// Stops or continues the scope.
    Paused(bool),
    /// Shows or hides the frame rate.
    FrameRate(bool),
    /// Arranges the plot.
    Layout(ScopeLayout),
    /// Chooses the side of the cards.
    Placement(ScopePlacement),
    /// Chooses the display of the single layout.
    Display(ScopeDisplay),
    /// Chooses the display of a quadrant of the grid.
    GridDisplay(usize, ScopeDisplay),
    /// Chooses how the picture is drawn.
    Rendering(ScopeRendering),
    /// Chooses what colors the picture.
    Colors(ScopeColors),
    /// Chooses whether the samples are connected.
    Trace(ScopeTrace),
    /// Chooses the time constant of the fade in seconds.
    Persistence(f64),
    /// Chooses the gain of the sample displays.
    Gain(ScopeGainChoice),
    /// Chooses the span of the history in seconds.
    HistorySpan(f64),
}

impl ScopeChoices {
    /// Describes the settings with the display that a quadrant shows in the grid.
    /// The options that no shown display uses have no effect.
    pub fn new(preferences: &ScopePreferences, quadrant: usize) -> Self {
        let kinds = ShownKinds::of(preferences);
        Self {
            layout: SettingChoice::new(
                "Layout",
                [("Single", ScopeLayout::Single), ("Grid", ScopeLayout::Grid)],
                &preferences.layout,
                |layout| ScopeChange::Layout(layout).message(),
            )
            .title("Scope layout")
            .hint("Shows one display or four at once"),
            placement: placement_choice(preferences.placement),
            display: display_choice(preferences, quadrant),
            rendering: SettingChoice::new(
                "Rendering",
                [ScopeRendering::Particles, ScopeRendering::Solid]
                    .map(|rendering| (rendering_name(rendering), rendering)),
                &preferences.rendering,
                |rendering| ScopeChange::Rendering(rendering).message(),
            )
            .title("Scope rendering")
            .hint("Draws the scope as glowing particles or as solid layers of density"),
            colors: SettingChoice::new(
                "Colours",
                ScopeColors::ALL.map(|colors| (colors_name(colors), colors)),
                &preferences.colors,
                |colors| ScopeChange::Colors(colors).message(),
            )
            .title("Scope colours")
            .hint(
                "Level: dark blue is quiet, through cyan, green, and yellow to amber, and red is -1 dBFS or higher. \
                 Frequency: red is bass, green the middle, and blue to violet the highs. \
                 Phase: blue is in phase, purple is unrelated channels, and red is out of phase and cancels in mono",
            ),
            trace: SettingChoice::new(
                "Trace",
                [("Dots", ScopeTrace::Dots), ("Connected", ScopeTrace::Connected)],
                &preferences.trace,
                |trace| ScopeChange::Trace(trace).message(),
            )
            .title("Scope trace")
            .hint("Draws the samples of Lissajous and Polar sample as dots or as a connected line")
            .active(kinds.samples),
            persistence: persistence_choice(preferences.persistence_seconds as f32, persistence_message)
                .title("Scope persistence")
                .hint("How long the picture takes to fade. The Mid/Side history does not fade")
                .active(kinds.fading),
            gain: SettingChoice::new(
                "Gain",
                ScopeGainChoice::ALL.map(|gain| (gain_name(gain), gain)),
                &preferences.gain,
                |gain| ScopeChange::Gain(gain).message(),
            )
            .title("Scope gain")
            .hint("Enlarges Lissajous and Polar sample. Auto follows the signal level. Display only")
            .active(kinds.samples),
            history_span: SettingChoice::new(
                "History span",
                HISTORY_SPAN_CHOICES.map(|seconds| (seconds_name(seconds), seconds)),
                &preferences.history_seconds,
                |seconds| ScopeChange::HistorySpan(seconds).message(),
            )
            .title("Scope history span")
            .hint("How many seconds the Mid/Side history shows")
            .active(kinds.history),
        }
    }
}

impl ScopeToggles {
    /// Describes the switches.
    pub const fn new(preferences: &ScopePreferences) -> Self {
        Self {
            shown: SettingToggle::new(
                "Show stereo scope",
                preferences.shown,
                ScopeChange::Shown(!preferences.shown).message(),
                "Opens the stereo scope inside the window",
            ),
            paused: SettingToggle::new(
                "Pause scope",
                preferences.paused,
                ScopeChange::Paused(!preferences.paused).message(),
                "Stops the picture and its analysis",
            ),
            frame_rate: SettingToggle::new(
                "Show frame rate",
                preferences.show_fps,
                ScopeChange::FrameRate(!preferences.show_fps).message(),
                "Shows the refresh rate of the scope. It does not measure audio performance",
            ),
        }
    }
}

impl ShownKinds {
    /// Looks at the single display, or at every quadrant of the grid.
    fn of(preferences: &ScopePreferences) -> Self {
        let displays = match preferences.layout {
            ScopeLayout::Single => std::slice::from_ref(&preferences.display),
            ScopeLayout::Grid => preferences.grid_displays.as_slice(),
        };
        let history = |display: &ScopeDisplay| *display == ScopeDisplay::MidSideHistory;
        Self {
            samples: displays.iter().any(|display| display.shows_samples()),
            fading: !displays.iter().all(history),
            history: displays.iter().any(history),
        }
    }
}

impl ScopeChange {
    /// Applies the change.
    pub fn apply(self, preferences: &mut ScopePreferences) {
        match self {
            Self::Shown(shown) => preferences.shown = shown,
            Self::Paused(paused) => preferences.paused = paused,
            Self::FrameRate(shown) => preferences.show_fps = shown,
            Self::Layout(layout) => preferences.layout = layout,
            Self::Placement(placement) => preferences.placement = placement,
            Self::Display(display) => preferences.display = display,
            Self::GridDisplay(quadrant, display) => {
                if let Some(shown) = preferences.grid_displays.get_mut(quadrant) {
                    *shown = display;
                }
            }
            Self::Rendering(rendering) => preferences.rendering = rendering,
            Self::Colors(colors) => preferences.colors = colors,
            Self::Trace(trace) => preferences.trace = trace,
            Self::Persistence(seconds) => preferences.persistence_seconds = seconds,
            Self::Gain(gain) => preferences.gain = gain,
            Self::HistorySpan(seconds) => preferences.history_seconds = seconds,
        }
    }

    /// Returns the message of the change.
    pub const fn message(self) -> Message {
        Message::Scope(ScopeMessage::Change(self))
    }
}

/// Returns the display that the title row and the menus act on: the single one, or that of a quadrant of the grid.
pub fn shown_display(preferences: &ScopePreferences, quadrant: usize) -> ScopeDisplay {
    match preferences.layout {
        ScopeLayout::Single => preferences.display,
        ScopeLayout::Grid => preferences
            .grid_displays
            .get(quadrant)
            .copied()
            .unwrap_or(preferences.display),
    }
}

/// Describes the display of the single layout, or that of a quadrant of the grid.
pub fn display_choice(preferences: &ScopePreferences, quadrant: usize) -> SettingChoice<Message> {
    let layout = preferences.layout;
    SettingChoice::new(
        "Display",
        ScopeDisplay::ALL.map(|display| (display_name(display), display)),
        &shown_display(preferences, quadrant),
        move |display| {
            match layout {
                ScopeLayout::Single => ScopeChange::Display(display),
                ScopeLayout::Grid => ScopeChange::GridDisplay(quadrant, display),
            }
            .message()
        },
    )
    .title("Scope display")
    .hint("What the scope shows. The name of the display in the scope explains how to read it")
}

/// Returns the message that selects the option after the selected one, or the one before it, around both ends.
pub fn stepped(choice: &SettingChoice<Message>, backwards: bool) -> Option<Message> {
    let count = choice.options.len();
    let step = if backwards { count.checked_sub(1)? } else { 1 };
    let index = (choice.selected? + step).checked_rem(count)?;
    choice.options.get(index).map(|option| option.message.clone())
}

/// Returns the name of a display.
pub const fn display_name(display: ScopeDisplay) -> &'static str {
    match display {
        ScopeDisplay::Lissajous => "Lissajous",
        ScopeDisplay::PolarSample => "Polar sample",
        ScopeDisplay::PolarLevel => "Polar level",
        ScopeDisplay::MidSideHistory => "Mid/Side history",
        ScopeDisplay::PositionHistogram => "Position histogram",
    }
}

/// Explains the axes of a display, and how mono, wide, and out-of-phase sound look in it.
pub const fn display_explanation(display: ScopeDisplay) -> &'static str {
    match display {
        ScopeDisplay::Lissajous => {
            "Every sample, with Mid upward and Side sideways. \
             Mono is a vertical line, wide sound a round cloud, and out-of-phase sound a horizontal line. \
             A single channel lies on its diagonal"
        }
        ScopeDisplay::PolarSample => {
            "The samples of Lissajous, folded into a half disc. \
             Mono points straight up, wide sound fills a fan, and out-of-phase sound lies along the bottom. \
             A single channel lies on its diagonal"
        }
        ScopeDisplay::PolarLevel => {
            "The level of each frequency in its direction, louder further out. \
             Mono points straight up, wide sound fills a fan, and out-of-phase sound lies along the bottom. \
             A single channel lies on its diagonal"
        }
        ScopeDisplay::MidSideHistory => {
            "The recent peak levels of Mid and Side, with the newest on the right. \
             The closer Side comes to Mid, the wider the sound. \
             Check the sound in mono where Side is louder than Mid"
        }
        ScopeDisplay::PositionHistogram => {
            "The level at each position from left to right, averaged over the persistence. \
             A peak in the middle is centred sound, and a broad line is spread between the channels. \
             Out-of-phase sound of equal level also stands in the middle"
        }
    }
}

/// Returns the name of what colors the picture.
pub const fn colors_name(colors: ScopeColors) -> &'static str {
    match colors {
        ScopeColors::Level => "Level",
        ScopeColors::Frequency => "Frequency",
        ScopeColors::Phase => "Phase",
    }
}

/// Returns the name of a rendering.
pub const fn rendering_name(rendering: ScopeRendering) -> &'static str {
    match rendering {
        ScopeRendering::Particles => "Particles",
        ScopeRendering::Solid => "Solid",
    }
}

/// Returns the message that stores a persistence, rounded to the hundredths that the slider steps through.
pub fn persistence_message(seconds: f32) -> Message {
    ScopeChange::Persistence((f64::from(seconds) * 100.0).round() / 100.0).message()
}

/// Describes the side of the cards that the scope stands on.
fn placement_choice(selected: ScopePlacement) -> SettingChoice<Message> {
    SettingChoice::new(
        "Placement",
        [
            ("Auto", ScopePlacement::Auto),
            ("Right", ScopePlacement::Right),
            ("Left", ScopePlacement::Left),
            ("Below", ScopePlacement::Below),
            ("Above", ScopePlacement::Above),
        ],
        &selected,
        |placement| ScopeChange::Placement(placement).message(),
    )
    .title("Scope placement")
    .hint(
        "Side of the controls that the scope stands on. Auto picks the larger place. \
         In a window too small for both, the scope covers the controls",
    )
}

/// Returns the text of a gain in whole decibels.
fn gain_name(gain: ScopeGainChoice) -> Cow<'static, str> {
    gain.decibels()
        .map_or(Cow::Borrowed("Auto"), |decibels| format!("{decibels:.0} dB").into())
}

/// Returns the text of a number of seconds, without a decimal point for a whole number.
fn seconds_name(seconds: f64) -> String {
    format!("{seconds} s")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_preferences::{PERSISTENCE_SECONDS, SCOPE_QUADRANT_COUNT};

    /// Returns the texts of the options of a choice.
    fn labels(choice: &SettingChoice<Message>) -> Vec<&str> {
        choice.options.iter().map(|option| option.label.as_ref()).collect()
    }

    /// Applies the change of a message.
    fn apply(message: &Message, preferences: &mut ScopePreferences) {
        let Message::Scope(ScopeMessage::Change(change)) = message else {
            unreachable!("a setting of the scope changes the scope");
        };
        change.apply(preferences);
    }

    /// The texts are those of the C++ editor, and the numbers have no needless decimals.
    #[test]
    fn options_have_the_texts_of_the_editor() {
        let choices = ScopeChoices::new(&ScopePreferences::default(), 0);
        assert_eq!(labels(&choices.layout), ["Single", "Grid"]);
        assert_eq!(labels(&choices.placement), ["Auto", "Right", "Left", "Below", "Above"]);
        assert_eq!(
            labels(&choices.display),
            [
                "Lissajous",
                "Polar sample",
                "Polar level",
                "Mid/Side history",
                "Position histogram"
            ]
        );
        assert_eq!(labels(&choices.rendering), ["Particles", "Solid"]);
        assert_eq!(labels(&choices.colors), ["Level", "Frequency", "Phase"]);
        assert_eq!(labels(&choices.trace), ["Dots", "Connected"]);
        assert_eq!(
            labels(&choices.persistence),
            ["0.1 s", "0.3 s", "0.6 s", "1 s", "2 s", "3 s"]
        );
        assert_eq!(
            labels(&choices.gain),
            ["Auto", "0 dB", "6 dB", "12 dB", "18 dB", "24 dB"]
        );
        assert_eq!(labels(&choices.history_span), ["5 s", "10 s", "30 s", "60 s"]);
    }

    /// Every option of every setting selects itself, in the single layout and in every quadrant.
    #[test]
    fn every_option_selects_itself() {
        type Select = fn(ScopeChoices) -> SettingChoice<Message>;
        let settings: [Select; 9] = [
            |choices| choices.layout,
            |choices| choices.placement,
            |choices| choices.display,
            |choices| choices.rendering,
            |choices| choices.colors,
            |choices| choices.trace,
            |choices| choices.persistence,
            |choices| choices.gain,
            |choices| choices.history_span,
        ];
        for layout in [ScopeLayout::Single, ScopeLayout::Grid] {
            for quadrant in 0..SCOPE_QUADRANT_COUNT {
                let start = ScopePreferences {
                    layout,
                    ..ScopePreferences::default()
                };
                for select in settings {
                    let choice = select(ScopeChoices::new(&start, quadrant));
                    assert!(choice.selected.is_some(), "{}", choice.title);
                    for (index, option) in choice.options.iter().enumerate() {
                        let mut preferences = start;
                        apply(&option.message, &mut preferences);
                        // Another layout shows another display, so it is read back in its own terms.
                        let read = select(ScopeChoices::new(&preferences, quadrant));
                        assert_eq!(read.selected, Some(index), "{}", choice.title);
                    }
                }
            }
        }
    }

    /// The slider stores whole hundredths over its range, and no menu option is selected between them.
    #[test]
    fn the_persistence_takes_every_hundredth() {
        let mut preferences = ScopePreferences::default();
        for (slider, stored, option) in [
            (0.05, 0.05, None),
            (0.37, 0.37, None),
            (1.234, 1.23, None),
            (3.0, 3.0, Some(5)),
        ] {
            apply(&persistence_message(slider), &mut preferences);
            assert_eq!(preferences.persistence_seconds, stored);
            assert!(PERSISTENCE_SECONDS.contains(&preferences.persistence_seconds));
            assert_eq!(ScopeChoices::new(&preferences, 0).persistence.selected, option);
        }
    }

    /// Steps wrap around both ends.
    #[test]
    fn steps_wrap_around() {
        let mut preferences = ScopePreferences::default();
        let mut shown = Vec::new();
        for _ in ScopeDisplay::ALL {
            let next = stepped(&display_choice(&preferences, 0), false).expect("next display");
            apply(&next, &mut preferences);
            shown.push(preferences.display);
        }
        assert_eq!(shown[4], ScopeDisplay::Lissajous);
        assert_eq!(shown[..4], ScopeDisplay::ALL[1..]);
        let previous = stepped(&display_choice(&preferences, 0), true).expect("previous display");
        apply(&previous, &mut preferences);
        assert_eq!(preferences.display, ScopeDisplay::PositionHistogram);
    }

    /// Each display has an explanation of its own.
    #[test]
    fn every_display_is_explained() {
        let explanations: std::collections::BTreeSet<_> =
            ScopeDisplay::ALL.into_iter().map(display_explanation).collect();
        assert_eq!(explanations.len(), ScopeDisplay::ALL.len());
        assert!(explanations.iter().all(|explanation| !explanation.is_empty()));
    }

    /// Only the options that a shown display uses have an effect.
    #[test]
    fn unused_options_have_no_effect() {
        let active = |preferences: &ScopePreferences| {
            let choices = ScopeChoices::new(preferences, 0);
            assert!(choices.layout.active && choices.rendering.active && choices.colors.active);
            assert_eq!(choices.trace.active, choices.gain.active);
            [
                choices.trace.active,
                choices.persistence.active,
                choices.history_span.active,
            ]
        };
        for (display, expected) in [
            (ScopeDisplay::Lissajous, [true, true, false]),
            (ScopeDisplay::PolarSample, [true, true, false]),
            (ScopeDisplay::PolarLevel, [false, true, false]),
            (ScopeDisplay::MidSideHistory, [false, false, true]),
            (ScopeDisplay::PositionHistogram, [false, true, false]),
        ] {
            let mut preferences = ScopePreferences {
                display,
                ..ScopePreferences::default()
            };
            assert_eq!(active(&preferences), expected, "{display:?}");
            preferences.layout = ScopeLayout::Grid;
            assert_eq!(active(&preferences), [true, true, true]);
            preferences.grid_displays = [display; SCOPE_QUADRANT_COUNT];
            assert_eq!(active(&preferences), expected, "{display:?}");
        }
    }
}
