//! What the editor shows from outside itself, compared to find out when its view is out of date.

use ms_control_dsp::{SharedState, StripLayout};
use plugin_shared_framework::{EditorGeometry, EditorScale, LogicalSize, NormalizedValues};
use plugin_shared_ui::theme_preference::{EditorTheme, ThemePreference};

use crate::editor_preferences::EditorPreferences;
use crate::params::Parameters;

/// Everything that the host, a restored project, or another editor can change.
#[derive(PartialEq)]
pub struct Observation {
    /// Values of the parameters.
    values: NormalizedValues,
    /// Number of restored projects.
    restore_generation: u64,
    /// Saved editor choices.
    preferences: EditorPreferences,
    /// Theme of every editor.
    theme: EditorTheme,
    /// Scale of this editor.
    scale: EditorScale,
    /// Accepted content size of the window.
    size: LogicalSize,
    /// Channels of the processor.
    layout: StripLayout,
}

impl Observation {
    /// Reads atomics and immutable snapshots, without waiting for the audio thread or an editor.
    pub fn read(
        parameters: &Parameters,
        shared: &SharedState,
        theme: &ThemePreference,
        geometry: &EditorGeometry,
    ) -> Self {
        Self {
            values: parameters.values(),
            restore_generation: parameters.restore_generation(),
            preferences: parameters.editor.snapshot(),
            theme: theme.current(),
            scale: geometry.scale(),
            size: geometry.snapshot(),
            layout: shared.layout(),
        }
    }
}

#[cfg(test)]
mod tests {
    use ms_control_dsp::StripProcessor;

    use super::*;
    use crate::params::MID_PARAMETER;
    use crate::plugin::EDITOR_SIZES;

    /// Everything that the view shows changes the observation, and the meter readings do not.
    #[test]
    fn every_shown_change_is_observed() {
        let parameters = Parameters::new();
        let mut processor = StripProcessor::new();
        let shared = processor.shared();
        let theme = ThemePreference::in_memory();
        let geometry = EditorGeometry::new(&EDITOR_SIZES);
        let read = || Observation::read(&parameters, &shared, &theme, &geometry);
        let mut before = read();
        shared.set_metering_enabled(true);
        assert!(read() == before);
        let mut assert_changed = |change: &str| {
            let after = read();
            assert!(after != before, "{change}");
            before = after;
        };
        assert!(parameters.set(MID_PARAMETER, 0.25));
        assert_changed("parameter");
        let mut preferences = parameters.editor.snapshot();
        preferences.scope.paused = true;
        assert!(parameters.editor.publish(preferences));
        assert_changed("preferences");
        theme.select(EditorTheme::Light).expect("theme in memory");
        assert_changed("theme");
        geometry.set_scale(EditorScale::Percent150);
        assert_changed("scale");
        geometry.publish(LogicalSize {
            width: 900.0,
            height: 612.0,
        });
        assert_changed("size");
        processor.set_layout(StripLayout::Mono);
        assert_changed("layout");
    }
}
