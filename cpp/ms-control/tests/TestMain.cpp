/// Runs the MS Control unit tests with GoogleTest inside an initialised JUCE environment,
/// so tests can create processors, value trees, and editors.
/// With `--snapshots <directory>` it writes pictures of the editor and its open Settings instead,
/// at the content sizes of `--size` and the editor scales of `--scale`, for looking at a design by eye.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/SpatialAnalyzer.h"
#include "plugin-shared/tests/SnapshotSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/ThemePreference.h"
#include "scope/ScopeHistogram.h"
#include "scope/ScopePlot.h"
#include "scope/ScopeSettings.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

#include <cmath>
#include <cstddef>
#include <functional>
#include <numbers>
#include <optional>
#include <span>
#include <utility>
#include <vector>

namespace esgrove::ms_control::test
{
namespace
{
/// Sample rate of the signal the pictures meter.
constexpr double SNAPSHOT_SAMPLE_RATE {48'000.0};
/// Block size of the signal the pictures meter.
constexpr int SNAPSHOT_BLOCK {512};
/// Number of blocks rendered before a picture, about a quarter of a second.
constexpr int SNAPSHOT_BLOCKS {24};
/// Amplitude and frequency of the left and right sines.
/// They differ, so the output has a Mid above 0 dBFS, a lower Side, and a correlation between the ends.
constexpr float SNAPSHOT_LEFT_AMPLITUDE {0.9F};
constexpr float SNAPSHOT_RIGHT_AMPLITUDE {0.5F};
constexpr double SNAPSHOT_LEFT_FREQUENCY {1000.0};
constexpr double SNAPSHOT_RIGHT_FREQUENCY {1500.0};
/// Size of the plot of the position histogram, in pixels.
constexpr int HISTOGRAM_WIDTH {480};
constexpr int HISTOGRAM_HEIGHT {320};
/// Audio that fills the scope before a picture, in seconds.
constexpr double SCOPE_SECONDS {9.0};
/// Half the rate at which the levels of the scope signal swell, in Hz.
constexpr double SCOPE_SWELL_FREQUENCY {0.15};

/// Renders two sines through the processor and shows their readings on the editor's meters,
/// so a picture shows the meters with levels instead of empty.
void showMeterLevels(MSControlProcessor& processor, MSControlEditor& editor)
{
    processor.prepareToPlay(SNAPSHOT_SAMPLE_RATE, SNAPSHOT_BLOCK);
    juce::MidiBuffer midi;
    juce::AudioBuffer<float> buffer(2, SNAPSHOT_BLOCK);
    for (int block = 0; block < SNAPSHOT_BLOCKS; ++block) {
        for (int sample = 0; sample < SNAPSHOT_BLOCK; ++sample) {
            const double turns = 2.0 * std::numbers::pi * (block * SNAPSHOT_BLOCK + sample) / SNAPSHOT_SAMPLE_RATE;
            buffer.setSample(
                0, sample, SNAPSHOT_LEFT_AMPLITUDE * static_cast<float>(std::sin(turns * SNAPSHOT_LEFT_FREQUENCY))
            );
            buffer.setSample(
                1, sample, SNAPSHOT_RIGHT_AMPLITUDE * static_cast<float>(std::sin(turns * SNAPSHOT_RIGHT_FREQUENCY))
            );
        }
        processor.processBlock(buffer, midi);
    }
    editor.updateMeters(0.0);
}

/// Turns the audition controls of the audition picture on or off:
/// Listen Side, Mono, Delta, and the Solo of the second band.
void setAudition(MSControlProcessor& processor, const bool active)
{
    const auto set = [&processor](const juce::String& parameterId, const float plain) {
        auto* parameter = processor.getParameters().getParameter(parameterId);
        parameter->setValueNotifyingHost(parameter->convertTo0to1(plain));
    };
    set(LISTEN_ID, static_cast<float>(active ? Listen::side : Listen::stereo));
    for (const auto& switchId : {juce::String(MONO_ID), juce::String(DELTA_ID), bandSoloParameterId(1)}) {
        set(switchId, active ? 1.0F : 0.0F);
    }
}

/// Writes the editor of a processor with its current band count, named with an ending for the theme, size, and scale:
/// the editor itself, with both ends of its Settings for two bands, which leave them the least room,
/// and with its audition controls on for four bands.
/// Returns whether all were written.
bool writeEditorSnapshots(
    MSControlProcessor& processor,
    const int bands,
    const juce::String& ending,
    const juce::File& directory
)
{
    MSControlEditor editor(processor);
    editor.refresh();
    showMeterLevels(processor, editor);
    const auto name = "ms-control-editor-" + juce::String(bands) + "-bands-" + ending;
    bool written = plugin_shared::test::writeSnapshot(editor, directory, name);
    if (std::cmp_equal(bands, MIN_BANDS)) {
        editor.openSettings();
        written = plugin_shared::test::writeSnapshot(editor, directory, "ms-control-settings-" + ending) && written;
        if (const auto panel = editor.getSettingsPanel(); panel.has_value()) {
            panel->get().setScrollPosition(panel->get().getNaturalHeight());
            written
                = plugin_shared::test::writeSnapshot(editor, directory, "ms-control-settings-end-" + ending) && written;
        }
    }
    if (std::cmp_equal(bands, MAX_BANDS)) {
        setAudition(processor, true);
        editor.refresh();
        written = plugin_shared::test::writeSnapshot(editor, directory, "ms-control-audition-" + ending) && written;
        setAudition(processor, false);
    }
    return written;
}

/// Fills the scope of a shown editor with SCOPE_SECONDS of two sines whose levels swell in turn,
/// so the Mid/Side history has a shape. The other displays draw with OpenGL, which a picture does not capture.
void fillScope(MSControlProcessor& processor, MSControlEditor& editor)
{
    processor.prepareToPlay(SNAPSHOT_SAMPLE_RATE, SNAPSHOT_BLOCK);
    juce::MidiBuffer midi;
    juce::AudioBuffer<float> buffer(2, SNAPSHOT_BLOCK);
    const int blocks = juce::roundToInt(SCOPE_SECONDS * SNAPSHOT_SAMPLE_RATE / SNAPSHOT_BLOCK);
    for (int block = 0; block < blocks; ++block) {
        for (int sample = 0; sample < SNAPSHOT_BLOCK; ++sample) {
            const double turns = 2.0 * std::numbers::pi * (block * SNAPSHOT_BLOCK + sample) / SNAPSHOT_SAMPLE_RATE;
            const double swell = std::pow(std::sin(turns * SCOPE_SWELL_FREQUENCY), 2.0);
            const double mid = swell * std::sin(turns * SNAPSHOT_LEFT_FREQUENCY);
            const double side = (1.0 - swell) * 0.5 * std::sin(turns * SNAPSHOT_RIGHT_FREQUENCY);
            buffer.setSample(0, sample, static_cast<float>(mid + side));
            buffer.setSample(1, sample, static_cast<float>(mid - side));
        }
        processor.processBlock(buffer, midi);
        // Often enough that the queue never fills.
        if (block % SNAPSHOT_BLOCKS == 0) {
            editor.updateScope(0.0);
        }
    }
    editor.updateScope(0.0);
    editor.updateMeters(0.0);
}

/// Writes the editor of a processor with the scope open on every display and on the grid,
/// and with the Mid/Side history also as Solid layers coloured by phase. Returns whether all were written.
bool writeScopeSnapshots(
    MSControlProcessor& processor,
    const int bands,
    const juce::String& ending,
    const juce::File& directory
)
{
    auto& state = processor.getEditorState();
    state.setProperty(SHOW_STEREO_SCOPE_PROPERTY, true, nullptr);
    MSControlEditor editor(processor);
    // The scope analyzes audio only in a shown editor.
    editor.addToDesktop(0);
    editor.setVisible(true);
    editor.refresh();
    bool written = true;
    const auto write = [&](const juce::String& scene) {
        const auto name = "ms-control-scope-" + scene + "-" + juce::String(bands) + "-bands-" + ending;
        written = plugin_shared::test::writeSnapshot(editor, directory, name) && written;
    };
    for (const auto* display : SCOPE_DISPLAY_NAMES) {
        state.setProperty(SCOPE_MODE_PROPERTY, display, nullptr);
        fillScope(processor, editor);
        write(display);
    }
    state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    fillScope(processor, editor);
    write("grid");
    state.setProperty(SCOPE_LAYOUT_PROPERTY, "single", nullptr);
    state.setProperty(SCOPE_MODE_PROPERTY, "midSideHistory", nullptr);
    state.setProperty(SCOPE_RENDERING_PROPERTY, "solid", nullptr);
    state.setProperty(SCOPE_COLOURS_PROPERTY, "phase", nullptr);
    fillScope(processor, editor);
    write("midSideHistory-solid");
    storeScopeDefaults(state);
    return written;
}

/// Returns the position histogram of a mix: a bass in the centre, a darker voice on the left,
/// a brighter one on the right, and a wide background.
ScopeHistogram mixHistogram()
{
    ScopeHistogram histogram;
    plugin_shared::SpatialAnalyzer analyzer(plugin_shared::SINGLE_TIER_LAYOUTS);
    analyzer.prepare(SNAPSHOT_SAMPLE_RATE);
    analyzer.setFrameCallback([&histogram](
                                  const std::span<const plugin_shared::SpectralPoint> points,
                                  const plugin_shared::SpectralFrameInfo& info
                              ) { histogram.addFrame(points, info.frameSeconds); });
    juce::Random random(1);
    const auto noise = [&random] { return random.nextFloat() * 2.0F - 1.0F; };
    const auto samples = static_cast<std::size_t>(SNAPSHOT_SAMPLE_RATE);
    std::vector<float> left(samples);
    std::vector<float> right(samples);
    float dark {0.0F};
    for (std::size_t sample = 0; sample < samples; ++sample) {
        const double turns = 2.0 * std::numbers::pi * static_cast<double>(sample) / SNAPSHOT_SAMPLE_RATE;
        const auto bass = static_cast<float>(0.3 * std::sin(turns * 80.0));
        dark += (noise() - dark) * 0.05F;
        const float bright = noise() * 0.05F;
        left[sample] = bass + dark * 0.8F + bright * 0.4F + noise() * 0.01F;
        right[sample] = bass + dark * 0.3F + bright + noise() * 0.01F;
    }
    analyzer.pushSamples(left, right);
    return histogram;
}

/// Writes the plot of the position histogram alone, in every colour scheme and both renderings.
/// A plot without an OpenGL context paints itself, so these pictures show it on every platform.
/// Returns whether all were written.
bool writeHistogramSnapshots(const juce::File& directory)
{
    const auto histogram = mixHistogram();
    bool written = true;
    for (std::size_t colours = 0; colours < SCOPE_COLOUR_NAMES.size(); ++colours) {
        for (std::size_t rendering = 0; rendering < SCOPE_RENDERING_NAMES.size(); ++rendering) {
            ScopePlot plot([](std::size_t /*quadrant*/) {}, [] {});
            plot.setSize(HISTOGRAM_WIDTH, HISTOGRAM_HEIGHT);
            plot.setSettings({
                .display = ScopeDisplay::positionHistogram,
                .rendering = static_cast<ScopeRendering>(rendering),
                .colours = static_cast<ScopeColours>(colours),
            });
            plot.setReadings({.histogram = std::cref(histogram), .history = std::nullopt}, true);
            const auto name = juce::String("ms-control-histogram-") + SCOPE_COLOUR_NAMES.at(colours) + "-"
                + SCOPE_RENDERING_NAMES.at(rendering);
            written = plugin_shared::test::writeSnapshot(plot, directory, name) && written;
        }
    }
    return written;
}

/// Writes the plots of the histogram,
/// and the editor scenes for every band count at every selected size and scale, in both themes.
/// Returns whether all were written.
bool writeSnapshots(const plugin_shared::test::SnapshotOptions& options)
{
    bool written = writeHistogramSnapshots(options.directory);
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        const plugin_shared::test::ScopedTheme scoped(theme);
        const juce::String themeName = theme == plugin_shared::Theme::dark ? "dark" : "light";
        MSControlProcessor processor;
        auto* bandCount = processor.getParameters().getParameter(BAND_COUNT_ID);
        for (const int scale : options.scales) {
            for (const auto& size : options.sizes) {
                for (const int bands : {2, 3, 4}) {
                    // Every editor saves the size it opened with, so each one asks for the selected size again.
                    plugin_shared::test::requestSnapshotLayout(
                        processor.getEditorState(), size, scale, EDITOR_WIDTH_PROPERTY, EDITOR_HEIGHT_PROPERTY
                    );
                    // The plain value of the band count choice is its index, which counts from the fewest bands.
                    bandCount->setValueNotifyingHost(
                        bandCount->convertTo0to1(static_cast<float>(bands - static_cast<int>(MIN_BANDS)))
                    );
                    const auto ending = themeName + "-" + size.name + "-" + juce::String(scale);
                    written = writeEditorSnapshots(processor, bands, ending, options.directory) && written;
                    written = writeScopeSnapshots(processor, bands, ending, options.directory) && written;
                }
            }
        }
    }
    return written;
}
}  // namespace
}  // namespace esgrove::ms_control::test

/// Initialises JUCE, then writes the snapshots when asked to, and otherwise runs every registered test.
int main(int argc, char** argv)
{
    const juce::ScopedJuceInitialiser_GUI juce;
    // Editors under test keep the theme in the process, so the user's preference file is neither read nor written.
    esgrove::plugin_shared::ThemePreference::setSharedFile(juce::File());
    const std::span arguments(argv, static_cast<std::size_t>(argc));
    if (const auto exitCode
        = esgrove::plugin_shared::test::runSnapshotMode(arguments, esgrove::ms_control::test::writeSnapshots))
    {
        return *exitCode;
    }
    testing::InitGoogleTest(&argc, argv);
    return RUN_ALL_TESTS();
}
