/// Runs the ImageControl unit tests with GoogleTest inside an initialised JUCE environment,
/// so tests can create processors, value trees, and threads.
/// With `--snapshots <directory>` it writes pictures of the Settings panel and the editor instead,
/// for looking at a design by eye.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "shared/tests/SnapshotSupport.h"
#include "shared/tests/ThemeTestSupport.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/Theme.h"
#include "shared/ui/ThemePreference.h"
#include "tests/MeterDisplayTestSupport.h"
#include "ui/SettingsPanel.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

#include <array>
#include <cstddef>
#include <span>

namespace esgrove::image_control::test
{
namespace
{
/// An editor layout to take a picture of, selected through the editor settings.
struct EditorScene {
    /// File name of the picture, before the theme.
    const char* name {""};
    /// Opens the full-band panel instead of its rail.
    bool fullBandPanel {false};
    /// Shows the correlation and width history lanes.
    bool history {false};
    /// Shows the band controls in their compact strip.
    bool compactBands {false};
};

/// The editor layouts whose pictures the snapshot mode writes.
constexpr std::array EDITOR_SCENES {
    EditorScene {.name = "editor", .fullBandPanel = false, .history = false, .compactBands = false},
    EditorScene {.name = "editor-full-band", .fullBandPanel = true, .history = true, .compactBands = false},
    EditorScene {.name = "editor-compact", .fullBandPanel = false, .history = false, .compactBands = true},
    EditorScene {.name = "editor-compact-full-band", .fullBandPanel = true, .history = true, .compactBands = true},
};

/// Writes the Settings panel and every editor scene in both themes, and returns whether all were written.
/// The editors draw without OpenGL or display callbacks, so the spectrogram area stays empty.
bool writeSnapshots(const juce::File& directory)
{
    bool written = true;
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        const plugin_shared::test::ScopedTheme scoped(theme);
        const juce::String suffix = theme == plugin_shared::Theme::dark ? "-dark" : "-light";
        ImageControlProcessor processor;
        auto& state = processor.getEditorState();
        {
            plugin_shared::PluginLookAndFeel lookAndFeel;
            lookAndFeel.applyTheme();
            SettingsPanel panel(state);
            panel.setLookAndFeel(&lookAndFeel);
            plugin_shared::refreshTheme(panel);
            written
                = plugin_shared::test::writeSnapshot(panel, directory, "image-control-settings" + suffix) && written;
            panel.setLookAndFeel(nullptr);
        }
        for (const auto& scene : EDITOR_SCENES) {
            state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, scene.fullBandPanel, nullptr);
            state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, scene.history, nullptr);
            state.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, scene.compactBands, nullptr);
            ImageControlEditor editor(processor);
            MeterDisplayTestAccess access(editor);
            access.disableDisplayCallbacks();
            access.refresh(0.0);
            written = plugin_shared::test::writeSnapshot(
                          editor, directory, "image-control-" + juce::String(scene.name) + suffix
                      )
                && written;
        }
    }
    return written;
}
}  // namespace
}  // namespace esgrove::image_control::test

/// Initialises JUCE, then writes the snapshots when asked to, and otherwise runs every registered test.
int main(int argc, char** argv)
{
    const juce::ScopedJuceInitialiser_GUI juce;
    // Editors under test keep the theme in the process, so the user's preference file is neither read nor written.
    esgrove::plugin_shared::ThemePreference::setSharedFile(juce::File());
    const std::span arguments(argv, static_cast<std::size_t>(argc));
    if (const auto exitCode
        = esgrove::plugin_shared::test::runSnapshotMode(arguments, esgrove::image_control::test::writeSnapshots))
    {
        return *exitCode;
    }
    testing::InitGoogleTest(&argc, argv);
    return RUN_ALL_TESTS();
}
