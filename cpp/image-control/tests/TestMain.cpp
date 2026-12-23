/// Runs the ImageControl unit tests with GoogleTest inside an initialised JUCE environment,
/// so tests can create processors, value trees, and threads.
/// With `--snapshots <directory>` it writes pictures of the Settings panel and the editor instead,
/// at the content sizes of `--size` and the editor scales of `--scale`,
/// for looking at a design by eye.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/tests/SnapshotSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/ThemePreference.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "ui/FullBandPanel.h"
#include "ui/PositionProfile.h"
#include "ui/SettingsPanel.h"
#include "ui/SpatialSpectrogramView.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

#include <array>
#include <cmath>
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
    /// Shows the history lane of the open full-band panel, which otherwise gives its height to the meters.
    bool fullBandHistory {true};
    /// Shows the band controls in their compact strip.
    bool compactBands {false};
    /// Shows the position profile beside the spectrogram, holding SNAPSHOT_PROFILE_PEAKS.
    bool positionProfile {false};
};

/// Peak levels the full-band meters show in the pictures, in dBFS: one inside the range and one above 0 dBFS.
constexpr float SNAPSHOT_MID_PEAK_DB {-9.0F};
constexpr float SNAPSHOT_SIDE_PEAK_DB {3.0F};
/// Bins with energy in the picture of the position profile: a centred source and a quieter one on the left.
constexpr std::array SNAPSHOT_PROFILE_PEAKS {24, 64};
/// The editor layouts whose pictures the snapshot mode writes.
constexpr std::array EDITOR_SCENES {
    EditorScene {
        .name = "editor",
        .fullBandPanel = false,
        .history = false,
        .fullBandHistory = true,
        .compactBands = false,
    },
    EditorScene {
        .name = "editor-full-band",
        .fullBandPanel = true,
        .history = true,
        .fullBandHistory = true,
        .compactBands = false,
    },
    EditorScene {
        .name = "editor-compact",
        .fullBandPanel = false,
        .history = false,
        .fullBandHistory = true,
        .compactBands = true,
    },
    EditorScene {
        .name = "editor-compact-full-band",
        .fullBandPanel = true,
        .history = true,
        .fullBandHistory = false,
        .compactBands = true,
    },
    EditorScene {
        .name = "editor-position-profile",
        .fullBandPanel = false,
        .history = false,
        .fullBandHistory = true,
        .compactBands = false,
        .positionProfile = true,
    },
};

/// Returns a profile with a soft hump around each of SNAPSHOT_PROFILE_PEAKS, the later ones louder.
PositionProfile snapshotProfile()
{
    PositionProfile profile {};
    float level = 0.1F;
    for (const int peak : SNAPSHOT_PROFILE_PEAKS) {
        for (std::size_t bin = 0; bin < POSITION_PROFILE_BINS; ++bin) {
            const auto distance = static_cast<float>(static_cast<int>(bin) - peak);
            profile.at(bin) += level * std::exp(-0.05F * distance * distance);
        }
        level = 1.0F;
    }
    return profile;
}

/// Writes the Settings panel at every selected scale, and every editor scene at every selected size and scale,
/// in both themes, and returns whether all were written.
/// The editors draw without particles or display callbacks, so the spectrogram area stays empty.
bool writeSnapshots(const plugin_shared::test::SnapshotOptions& options)
{
    bool written = true;
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        const plugin_shared::test::ScopedTheme scoped(theme);
        const juce::String themeName = theme == plugin_shared::Theme::dark ? "dark" : "light";
        ImageControlProcessor processor;
        auto& state = processor.getEditorState();
        for (const int scale : options.scales) {
            const auto ending = "-" + themeName + "-" + juce::String(scale);
            state.setProperty(EDITOR_SCALE_PROPERTY, scale, nullptr);
            {
                plugin_shared::PluginLookAndFeel lookAndFeel;
                lookAndFeel.applyTheme();
                SettingsPanel panel(processor.getParameters(), processor.getHistory(), state);
                panel.setLookAndFeel(&lookAndFeel);
                plugin_shared::refreshTheme(panel);
                // The panel has no editor around it to scale it, so the picture is magnified instead.
                const auto imageScale = static_cast<float>(plugin_shared::editorScaleFactor(scale));
                written = plugin_shared::test::writeSnapshot(
                              panel, options.directory, "image-control-settings" + ending, imageScale
                          )
                    && written;
                panel.setLookAndFeel(nullptr);
            }
            for (const auto& size : options.sizes) {
                for (const auto& scene : EDITOR_SCENES) {
                    // Every editor saves the size it opened with, so each scene asks for the selected size again.
                    plugin_shared::test::requestSnapshotLayout(
                        state, size, scale, EDITOR_WIDTH_PROPERTY, EDITOR_HEIGHT_PROPERTY
                    );
                    state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, scene.fullBandPanel, nullptr);
                    state.setProperty(SHOW_STEREO_HISTORY_PROPERTY, scene.history, nullptr);
                    state.setProperty(SHOW_FULL_BAND_HISTORY_PROPERTY, scene.fullBandHistory, nullptr);
                    state.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, scene.compactBands, nullptr);
                    state.setProperty(SHOW_POSITION_PROFILE_PROPERTY, scene.positionProfile, nullptr);
                    ImageControlEditor editor(processor);
                    MeterDisplayTestAccess access(editor);
                    access.disableDisplayCallbacks();
                    access.refresh(0.0);
                    // The meters show a Mid level below 0 dBFS and a Side level above it,
                    // so the bars, the hold markers, and the alert colour are in the picture.
                    if (auto* panel = settingsControl<FullBandPanel>(editor, "full-band-panel")) {
                        panel->pushPeaks(
                            juce::Decibels::decibelsToGain(SNAPSHOT_MID_PEAK_DB),
                            juce::Decibels::decibelsToGain(SNAPSHOT_SIDE_PEAK_DB),
                            0.0
                        );
                    }
                    if (auto* view = childOfType<SpatialSpectrogramView>(editor);
                        view != nullptr && scene.positionProfile)
                    {
                        view->setPositionProfile(snapshotProfile());
                    }
                    const auto name = "image-control-" + juce::String(scene.name) + "-" + themeName + "-" + size.name
                        + "-" + juce::String(scale);
                    written = plugin_shared::test::writeSnapshot(editor, options.directory, name) && written;
                }
            }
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
