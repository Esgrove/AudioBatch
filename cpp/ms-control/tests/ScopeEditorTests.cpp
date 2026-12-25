/// Tests the stereo scope of MS Control's editor:
/// its settings and their fallbacks, its title row, its keyboard control, its grid,
/// its options in Settings and in its context menu, its frame rate,
/// the audio tap and the particle renderer that exist only while they are needed,
/// and the message without a usable renderer.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/tests/ContextMenuTestSupport.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/HistorySeries.h"
#include "plugin-shared/ui/particles/Particle.h"
#include "plugin-shared/ui/particles/ParticleRenderer.h"
#include "plugin-shared/ui/PlotReadout.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/Theme.h"
#include "scope/ScopeAnalysis.h"
#include "scope/ScopeChoices.h"
#include "scope/ScopeHistogram.h"
#include "scope/ScopeParticles.h"
#include "scope/ScopePlot.h"
#include "scope/ScopeSettings.h"
#include "scope/ScopeView.h"
#include "tests/EditorTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <numbers>
#include <optional>
#include <tuple>
#include <utility>
#include <vector>

namespace esgrove::plugin_shared::test
{
/// Reports the renderer of a test as unavailable, as a machine without a usable graphics device does.
struct ParticleRendererTestAccess {
    /// Sets the state that the render thread otherwise publishes.
    static void setUnavailable(ParticleRenderer& renderer, const bool unavailable)
    {
        renderer.status.unavailable = unavailable;
    }
};
}  // namespace esgrove::plugin_shared::test

namespace esgrove::ms_control::test
{
namespace
{
/// Sample rate of the test audio, in Hz.
constexpr double SAMPLE_RATE {48'000.0};
/// Frames of one processed block.
constexpr int BLOCK_FRAMES {512};
/// Time between two display refreshes, in seconds.
constexpr double FRAME_SECONDS {1.0 / 60.0};
/// Window sizes with the smallest scope beside the cards, below them, and in their place.
constexpr std::array SMALLEST_SCOPE_WINDOWS {
    std::pair {1008, EDITOR_MIN_HEIGHT},
    std::pair {EDITOR_MIN_WIDTH, 760},
    std::pair {EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT},
};

/// Returns a control of the scope card, cast to its type, or nullptr.
template<typename Control>
Control* scopeControl(MSControlEditor& editor, const juce::String& componentId)
{
    return dynamic_cast<Control*>(editor.getScopeView().findChildWithID(componentId));
}

/// Returns the saved name of the selected display.
juce::String shownDisplay(MSControlProcessor& processor)
{
    return processor.getEditorState().getProperty(SCOPE_MODE_PROPERTY).toString();
}

/// Returns the saved displays of the grid.
juce::String gridDisplays(MSControlProcessor& processor)
{
    return processor.getEditorState().getProperty(SCOPE_GRID_MODES_PROPERTY).toString();
}

/// Returns a press of the plot at the middle of a quadrant of the grid.
juce::MouseEvent pressOn(ScopePlot& plot, const std::size_t quadrant, const juce::ModifierKeys modifiers)
{
    const auto size = plot.getLocalBounds().toFloat();
    const juce::Point<float> position {
        size.getWidth() * (quadrant % 2 == 0 ? 0.25F : 0.75F),
        size.getHeight() * (quadrant < 2 ? 0.25F : 0.75F),
    };
    const auto now = juce::Time::getCurrentTime();
    return {
        juce::Desktop::getInstance().getMainMouseSource(),
        position,
        modifiers,
        1.0F,
        0.0F,
        0.0F,
        0.0F,
        0.0F,
        &plot,
        &plot,
        now,
        position,
        now,
        1,
        false,
    };
}

/// Presses a quadrant with the left button.
void clickQuadrant(ScopePlot& plot, const std::size_t quadrant)
{
    plot.mouseDown(pressOn(plot, quadrant, juce::ModifierKeys(juce::ModifierKeys::leftButtonModifier)));
}

/// Double-clicks a quadrant with the left button, as JUCE delivers it after the press.
void doubleClickQuadrant(ScopePlot& plot, const std::size_t quadrant)
{
    clickQuadrant(plot, quadrant);
    plot.mouseDoubleClick(pressOn(plot, quadrant, juce::ModifierKeys(juce::ModifierKeys::leftButtonModifier)));
}

/// Expects the labels of every pane to lie inside it without touching each other, and their texts to fit their boxes.
void expectTidyLabels(const ScopePlot& plot, const std::size_t leastLabels = 3)
{
    for (const auto& pane : plot.getPanes()) {
        const auto size = plot.getLocalBounds().toFloat();
        const juce::Rectangle<float> area {
            pane.viewport.x * size.getWidth(),
            pane.viewport.y * size.getHeight(),
            pane.viewport.width * size.getWidth(),
            pane.viewport.height * size.getHeight(),
        };
        const auto labels = plot.getLabels(pane);
        EXPECT_GE(labels.size(), leastLabels);
        EXPECT_TRUE(size.contains(plot.getFrameRateArea()));
        for (std::size_t first = 0; first < labels.size(); ++first) {
            const auto& label = labels.at(first);
            EXPECT_TRUE(area.contains(label.bounds)) << label.text;
            EXPECT_LE(
                juce::GlyphArrangement::getStringWidth(plugin_shared::monoFont(11.0F), label.text),
                label.bounds.getWidth()
            ) << label.text;
            for (std::size_t second = first + 1; second < labels.size(); ++second) {
                EXPECT_FALSE(label.bounds.intersects(labels.at(second).bounds))
                    << label.text << " overlaps " << labels.at(second).text;
            }
        }
    }
}

/// Selects an option of a scope setting in Settings, as a click does.
void selectInSettings(MSControlEditor& editor, const juce::String& property, const std::size_t index)
{
    if (auto* slider = settingsControl<juce::Slider>(editor, property); slider != nullptr) {
        slider->setValue(
            static_cast<double>(scopeChoices().persistence.options.at(index).value), juce::sendNotificationSync
        );
        return;
    }
    if (auto* list = settingsControl<juce::ComboBox>(editor, property); list != nullptr) {
        list->setSelectedId(static_cast<int>(index) + 1, juce::sendNotificationSync);
        return;
    }
    auto* choice = settingsControl<plugin_shared::RadioChoice>(editor, property);
    ASSERT_NE(choice, nullptr) << property;
    choice->option(index).setToggleState(true, juce::sendNotificationSync);
}

/// Returns the selected option of a scope setting in Settings.
std::size_t selectedInSettings(MSControlEditor& editor, const juce::String& property)
{
    if (const auto* slider = settingsControl<juce::Slider>(editor, property); slider != nullptr) {
        juce::ValueTree shown("EditorState");
        shown.setProperty(property, slider->getValue(), nullptr);
        return scopeChoices().persistence.selectedIndex(shown);
    }
    if (const auto* list = settingsControl<juce::ComboBox>(editor, property); list != nullptr) {
        return static_cast<std::size_t>(list->getSelectedId() - 1);
    }
    const auto* choice = settingsControl<plugin_shared::RadioChoice>(editor, property);
    return choice != nullptr ? choice->selectedIndex() : 0;
}

/// Returns the measured frame rate of the open scope, or nothing without a measurement.
std::optional<double> frameRate(const MSControlEditor& editor)
{
    const auto engine = editor.getScopeEngine();
    return engine.has_value() ? engine->get().getFramesPerSecond() : std::nullopt;
}

/// Returns the highest level of the position histogram.
float loudestPlace(const ScopeAnalysis& analysis)
{
    return std::ranges::max(analysis.getHistogram().getBins(), {}, &ScopeHistogramBin::level).level;
}

/// Returns the number of history buckets of an analysis, or zero without a history.
std::size_t historyBuckets(const ScopeAnalysis& analysis)
{
    const auto history = analysis.getHistory();
    return history.has_value() ? history->get().getSeries().size() : 0;
}

/// Returns whether the editor has a scope engine whose renderer is attached to its window.
bool isRendererAttached(const MSControlEditor& editor)
{
    const auto engine = editor.getScopeEngine();
    return engine.has_value() && engine->get().isAttached();
}

/// Reports the renderer of the open scope of an editor as unavailable, as a machine without a usable GPU does.
void makeRendererUnavailable(const MSControlEditor& editor)
{
    if (const auto engine = editor.getScopeEngine()) {
        plugin_shared::test::ParticleRendererTestAccess::setUnavailable(engine->get().getRenderer(), true);
    }
}

/// Renders a stereo sine with a quieter right channel through the processor.
void processSine(MSControlProcessor& processor, const int blocks)
{
    juce::MidiBuffer midi;
    juce::AudioBuffer<float> buffer(2, BLOCK_FRAMES);
    for (int block = 0; block < blocks; ++block) {
        for (int frame = 0; frame < BLOCK_FRAMES; ++frame) {
            const double phase = 2.0 * std::numbers::pi * 440.0 * (block * BLOCK_FRAMES + frame) / SAMPLE_RATE;
            const auto level = static_cast<float>(std::sin(phase)) * 0.5F;
            buffer.setSample(0, frame, level);
            buffer.setSample(1, frame, level * 0.25F);
        }
        processor.processBlock(buffer, midi);
    }
}

}  // namespace

/// A new state holds the defaults, and a state without the properties or with corrupt values reads as them,
/// while a valid value beside a corrupt one is kept.
TEST(ScopeEditor, SettingsFallBackToTheirDefaults)
{
    const auto expectDefaults = [](const juce::ValueTree& state) {
        const auto settings = scopeViewSettings(state);
        EXPECT_FALSE(settings.shown);
        EXPECT_FALSE(settings.paused);
        EXPECT_FALSE(settings.framesPerSecondShown);
        EXPECT_EQ(settings.layout, ScopeLayout::single);
        EXPECT_EQ(settings.placement, ScopePlacementChoice::automatic);
        EXPECT_EQ(settings.gridDisplays, DEFAULT_SCOPE_GRID_DISPLAYS);
        EXPECT_EQ(settings.display, ScopeDisplay::lissajous);
        EXPECT_EQ(settings.rendering, ScopeRendering::particles);
        EXPECT_EQ(settings.colours, ScopeColours::level);
        EXPECT_EQ(settings.trace, ScopeTrace::connected);
        EXPECT_EQ(settings.gain, ScopeGainChoice::automatic);
        EXPECT_DOUBLE_EQ(settings.persistenceSeconds, 0.3);
        EXPECT_DOUBLE_EQ(settings.historySeconds, 10.0);
    };
    MSControlProcessor processor;
    expectDefaults(processor.getEditorState());
    for (const auto* property : SCOPE_PROPERTIES) {
        EXPECT_TRUE(processor.getEditorState().hasProperty(property)) << property;
    }
    expectDefaults(juce::ValueTree("EditorState"));
    for (const auto& corrupt : {juce::var("nonsense"), juce::var(-7), juce::var(1.0e9), juce::var()}) {
        juce::ValueTree state("EditorState");
        for (const auto* property : SCOPE_PROPERTIES) {
            state.setProperty(property, corrupt, nullptr);
        }
        // The persistence takes any number and limits it to its range.
        if (corrupt.isInt() || corrupt.isDouble()) {
            const double expected = static_cast<double>(corrupt) < 0.0 ? 0.05 : 3.0;
            EXPECT_DOUBLE_EQ(scopeViewSettings(state).persistenceSeconds, expected);
            state.removeProperty(SCOPE_PERSISTENCE_PROPERTY, nullptr);
        }
        expectDefaults(state);
        state.setProperty(SCOPE_COLOURS_PROPERTY, "phase", nullptr);
        EXPECT_EQ(scopeViewSettings(state).colours, ScopeColours::phase);
    }
    juce::ValueTree saved("EditorState");
    saved.setProperty(SHOW_STEREO_SCOPE_PROPERTY, "1", nullptr);
    saved.setProperty(SCOPE_GAIN_PROPERTY, "12", nullptr);
    saved.setProperty(SCOPE_PERSISTENCE_PROPERTY, "0.6", nullptr);
    saved.setProperty(SCOPE_HISTORY_SECONDS_PROPERTY, "30", nullptr);
    EXPECT_TRUE(scopeViewSettings(saved).shown);
    EXPECT_EQ(scopeViewSettings(saved).gain, ScopeGainChoice::decibels12);
    EXPECT_DOUBLE_EQ(scopeViewSettings(saved).persistenceSeconds, 0.6);
    EXPECT_DOUBLE_EQ(scopeViewSettings(saved).historySeconds, 30.0);
}

/// A persistence between the values of the menu survives a saved project, and the slider in Settings shows it.
TEST(ScopeEditor, AnyPersistenceIsSavedAndShown)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* slider = settingsControl<juce::Slider>(editor, SCOPE_PERSISTENCE_PROPERTY);
    ASSERT_NE(slider, nullptr);
    EXPECT_DOUBLE_EQ(slider->getValue(), 0.3);
    slider->setValue(0.45, juce::sendNotificationSync);
    EXPECT_DOUBLE_EQ(scopeViewSettings(processor.getEditorState()).persistenceSeconds, 0.45);

    juce::MemoryBlock saved;
    processor.getStateInformation(saved);
    MSControlProcessor restored;
    MSControlEditor restoredEditor(restored);
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_DOUBLE_EQ(scopeViewSettings(restored.getEditorState()).persistenceSeconds, 0.45);
    const auto* restoredSlider = settingsControl<juce::Slider>(restoredEditor, SCOPE_PERSISTENCE_PROPERTY);
    ASSERT_NE(restoredSlider, nullptr);
    EXPECT_DOUBLE_EQ(restoredSlider->getValue(), 0.45);
}

/// The scope settings change neither the sound nor the history, undo leaves them alone,
/// and a host state with corrupt ones opens a closed scope.
TEST(ScopeEditor, SettingsStayOutsideTheSoundAndUndo)
{
    MSControlProcessor processor;
    const auto sound = processor.getSoundSnapshot();
    MSControlEditor editor(processor);
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_MODE_PROPERTY, "polarLevel", nullptr);
    EXPECT_TRUE(plugin_shared::sameProcessingState(sound, processor.getSoundSnapshot()));
    EXPECT_FALSE(processor.getHistory().canUndo());

    ASSERT_TRUE(editor.keyPressed(juce::KeyPress('b', juce::ModifierKeys::commandModifier, 0)));
    ASSERT_TRUE(processor.getHistory().undo());
    EXPECT_TRUE(editor.getScopeView().isVisible());
    EXPECT_EQ(shownDisplay(processor), "polarLevel");

    MSControlProcessor source;
    for (const auto* property : SCOPE_PROPERTIES) {
        source.getEditorState().setProperty(property, "corrupt", nullptr);
    }
    juce::MemoryBlock saved;
    source.getStateInformation(saved);
    MSControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    MSControlEditor reopened(restored);
    EXPECT_FALSE(reopened.getScopeView().isVisible());
    EXPECT_EQ(reopened.getWidth(), EDITOR_DEFAULT_WIDTH);
}

/// The disclosure opens and closes the scope, and every control has its id and accessible name.
TEST(ScopeEditor, ControlsHaveIdsAndNames)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* disclosure = control<juce::Button>(editor, "scope-disclosure");
    ASSERT_NE(disclosure, nullptr);
    EXPECT_EQ(disclosure->getTitle(), "Show stereo scope");
    disclosure->onClick();
    EXPECT_TRUE(editor.getScopeView().isVisible());
    EXPECT_EQ(disclosure->getTitle(), "Hide stereo scope");
    EXPECT_EQ(control<ScopeView>(editor, "scope")->getTitle(), "Stereo scope");
    for (const auto& [controlId, title] :
         {
             std::pair {"scope-previous", "Previous display"},
             std::pair {"scope-display", "Display: Lissajous"},
             std::pair {"scope-next", "Next display"},
             std::pair {"scope-grid", "Grid layout"},
             std::pair {"scope-colours", "Colours: Level"},
             std::pair {"scope-rendering", "Rendering: Particles"},
         })
    {
        auto* button = scopeControl<juce::Button>(editor, controlId);
        ASSERT_NE(button, nullptr) << controlId;
        EXPECT_EQ(button->getTitle(), title);
        EXPECT_TRUE(button->getWantsKeyboardFocus());
    }
    scopeControl<juce::Button>(editor, "scope-colours")->onClick();
    scopeControl<juce::Button>(editor, "scope-rendering")->onClick();
    EXPECT_EQ(scopeControl<juce::Button>(editor, "scope-colours")->getTitle(), "Colours: Frequency");
    EXPECT_EQ(scopeControl<juce::Button>(editor, "scope-rendering")->getTitle(), "Rendering: Solid");
    scopeControl<juce::Button>(editor, "scope-rendering")->onClick();
    EXPECT_EQ(scopeControl<juce::Button>(editor, "scope-rendering")->getTitle(), "Rendering: Particles");
    disclosure->onClick();
    EXPECT_FALSE(editor.getScopeView().isVisible());
}

/// The arrows and the Left and Right keys go through all five displays and wrap at both ends.
TEST(ScopeEditor, ArrowsAndKeysCycleTheDisplays)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    MSControlEditor editor(processor);
    auto& scope = editor.getScopeView();
    const auto next = [&editor] { scopeControl<juce::Button>(editor, "scope-next")->onClick(); };
    const auto previous = [&editor] { scopeControl<juce::Button>(editor, "scope-previous")->onClick(); };
    const auto right = [&scope] { EXPECT_TRUE(scope.keyPressed(juce::KeyPress(juce::KeyPress::rightKey))); };
    const auto left = [&scope] { EXPECT_TRUE(scope.keyPressed(juce::KeyPress(juce::KeyPress::leftKey))); };
    const auto expectCycle = [&processor](const auto& forwards, const auto& backwards) {
        for (std::size_t step = 1; step <= SCOPE_DISPLAY_NAMES.size(); ++step) {
            forwards();
            EXPECT_EQ(shownDisplay(processor), SCOPE_DISPLAY_NAMES.at(step % SCOPE_DISPLAY_NAMES.size()));
        }
        for (std::size_t step = SCOPE_DISPLAY_NAMES.size(); step > 0; --step) {
            backwards();
            EXPECT_EQ(shownDisplay(processor), SCOPE_DISPLAY_NAMES.at(step - 1));
        }
    };
    expectCycle(next, previous);
    expectCycle(right, left);
    EXPECT_FALSE(scope.keyPressed(juce::KeyPress(juce::KeyPress::rightKey, juce::ModifierKeys::commandModifier, 0)));
    EXPECT_FALSE(scope.keyPressed(juce::KeyPress(juce::KeyPress::upKey)));
}

/// A click on the name lists the displays with the current one ticked, and a choice shows that display.
TEST(ScopeEditor, NameOpensTheListOfDisplays)
{
    std::vector<juce::PopupMenu> menus;
    MSControlProcessor processor;
    setScopeShown(processor, true);
    MSControlEditor editor(processor, [&menus](juce::PopupMenu menu, const juce::PopupMenu::Options&) {
        menus.push_back(std::move(menu));
    });
    scopeControl<juce::Button>(editor, "scope-display")->onClick();
    ASSERT_EQ(menus.size(), 1U);
    std::vector<juce::PopupMenu::Item> items;
    for (juce::PopupMenu::MenuItemIterator iterator(menus.front()); iterator.next();) {
        items.push_back(iterator.getItem());
    }
    ASSERT_EQ(items.size(), SCOPE_DISPLAY_NAMES.size());
    EXPECT_EQ(items.at(4).text, "Position histogram");
    EXPECT_TRUE(items.at(0).isTicked);
    EXPECT_FALSE(items.at(4).isTicked);
    items.at(4).action();
    EXPECT_EQ(shownDisplay(processor), "positionHistogram");
}

/// Each invalid, missing, or extra name of the saved grid falls back in its own quadrant only.
TEST(ScopeGrid, InvalidDisplaysFallBackPerQuadrant)
{
    using enum ScopeDisplay;
    const auto displaysOf = [](const juce::var& saved) {
        juce::ValueTree state("EditorState");
        state.setProperty(SCOPE_GRID_MODES_PROPERTY, saved, nullptr);
        return scopeViewSettings(state).gridDisplays;
    };
    using Displays = std::array<ScopeDisplay, SCOPE_QUADRANT_COUNT>;
    EXPECT_EQ(
        displaysOf("polarSample,polarSample,lissajous,polarLevel"),
        (Displays {polarSample, polarSample, lissajous, polarLevel})
    );
    EXPECT_EQ(
        displaysOf("polarSample,nonsense,,polarLevel"),
        (Displays {polarSample, polarLevel, positionHistogram, polarLevel})
    );
    EXPECT_EQ(displaysOf("midSideHistory"), (Displays {midSideHistory, polarLevel, positionHistogram, midSideHistory}));
    EXPECT_EQ(
        displaysOf("lissajous,lissajous,lissajous,lissajous,polarLevel"),
        (Displays {lissajous, lissajous, lissajous, lissajous})
    );
    for (const auto& corrupt : {juce::var(), juce::var(""), juce::var(3.5), juce::var(",,,"), juce::var("Lissajous")}) {
        EXPECT_EQ(displaysOf(corrupt), DEFAULT_SCOPE_GRID_DISPLAYS);
    }
}

/// The toggle switches the layout and keeps both saved selections and the size of the editor.
TEST(ScopeGrid, ToggleKeepsTheDisplaysAndTheEditorSize)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_MODE_PROPERTY, "polarSample", nullptr);
    MSControlEditor editor(processor);
    const auto size = editor.getBounds();
    const auto grid = gridDisplays(processor);
    auto* toggle = scopeControl<juce::Button>(editor, "scope-grid");
    ASSERT_NE(toggle, nullptr);
    EXPECT_FALSE(toggle->getToggleState());
    EXPECT_EQ(editor.getScopeView().getPlot().getPanes().size(), 1U);
    toggle->onClick();
    EXPECT_TRUE(toggle->getToggleState());
    EXPECT_EQ(editor.getScopeView().getPlot().getPanes().size(), SCOPE_QUADRANT_COUNT);
    EXPECT_EQ(scopeControl<juce::Button>(editor, "scope-display")->getTitle(), "Display: Lissajous");
    toggle->onClick();
    EXPECT_EQ(scopeViewSettings(processor.getEditorState()).layout, ScopeLayout::single);
    EXPECT_EQ(scopeControl<juce::Button>(editor, "scope-display")->getTitle(), "Display: Polar sample");
    EXPECT_EQ(shownDisplay(processor), "polarSample");
    EXPECT_EQ(gridDisplays(processor), grid);
    EXPECT_EQ(editor.getBounds(), size);
}

/// The arrows, the keys, and the list of the name change only the quadrant that was clicked last,
/// which is the top left one in a new editor.
TEST(ScopeGrid, ControlsActOnTheSelectedQuadrant)
{
    std::vector<juce::PopupMenu> menus;
    MSControlProcessor processor;
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor, [&menus](juce::PopupMenu menu, const juce::PopupMenu::Options&) {
        menus.push_back(std::move(menu));
    });
    auto& scope = editor.getScopeView();
    EXPECT_EQ(scope.getPlot().getSelectedQuadrant(), 0U);
    scopeControl<juce::Button>(editor, "scope-next")->onClick();
    EXPECT_EQ(gridDisplays(processor), "polarSample,polarLevel,positionHistogram,midSideHistory");

    clickQuadrant(scope.getPlot(), 3);
    EXPECT_EQ(scopeControl<juce::Button>(editor, "scope-display")->getTitle(), "Display: Mid/Side history");
    EXPECT_TRUE(scope.keyPressed(juce::KeyPress(juce::KeyPress::leftKey)));
    EXPECT_EQ(gridDisplays(processor), "polarSample,polarLevel,positionHistogram,polarLevel");

    clickQuadrant(scope.getPlot(), 1);
    scopeControl<juce::Button>(editor, "scope-display")->onClick();
    ASSERT_EQ(menus.size(), 1U);
    plugin_shared::test::choose(menus.back(), "Lissajous");
    EXPECT_EQ(gridDisplays(processor), "polarSample,lissajous,positionHistogram,polarLevel");
    EXPECT_EQ(shownDisplay(processor), "lissajous");
    EXPECT_EQ(scopeControl<juce::Button>(editor, "scope-display")->getTitle(), "Display: Lissajous");

    MSControlEditor second(processor);
    EXPECT_EQ(second.getScopeView().getPlot().getSelectedQuadrant(), 0U);
}

/// A right click lists the displays of the quadrant under the pointer, and a choice changes only that quadrant.
TEST(ScopeGrid, RightClickChangesTheClickedQuadrant)
{
    std::vector<juce::PopupMenu> menus;
    MSControlProcessor processor;
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor, [&menus](juce::PopupMenu menu, const juce::PopupMenu::Options&) {
        menus.push_back(std::move(menu));
    });
    auto& plot = editor.getScopeView().getPlot();
    for (const auto modifiers : plugin_shared::test::popupPresses()) {
        storeScopeDefaults(processor.getEditorState());
        setScopeShown(processor, true);
        processor.getEditorState().setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
        const auto press = pressOn(plot, 2, modifiers);
        plot.mouseDown(press);
        editor.getContextMenus().mouseDown(press);
        ASSERT_FALSE(menus.empty());
        EXPECT_TRUE(plugin_shared::test::linesOf(menus.back()).contains("Scope display/Position histogram *"));
        plugin_shared::test::choose(menus.back(), "Scope display/Polar sample");
        EXPECT_EQ(gridDisplays(processor), "lissajous,polarLevel,polarSample,midSideHistory");
        EXPECT_EQ(shownDisplay(processor), "lissajous");
    }
}

/// A double click shows the quadrant under the pointer alone, and a second one restores the same grid.
TEST(ScopeGrid, DoubleClickExpandsAndRestores)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor);
    auto& plot = editor.getScopeView().getPlot();
    const auto grid = gridDisplays(processor);
    for (std::size_t quadrant = 0; quadrant < SCOPE_QUADRANT_COUNT; ++quadrant) {
        doubleClickQuadrant(plot, quadrant);
        const auto expanded = scopeViewSettings(processor.getEditorState());
        EXPECT_EQ(expanded.layout, ScopeLayout::single);
        EXPECT_EQ(expanded.display, DEFAULT_SCOPE_GRID_DISPLAYS.at(quadrant));
        // Another part of the plot than the quadrant's, since the single display covers all of it.
        doubleClickQuadrant(plot, (quadrant + 1) % SCOPE_QUADRANT_COUNT);
        EXPECT_EQ(scopeViewSettings(processor.getEditorState()).layout, ScopeLayout::grid);
        EXPECT_EQ(gridDisplays(processor), grid);
    }
}

/// A wide, low scope has its grid in one row, whose displays are found under the pointer
/// and cover the plot from left to right.
TEST(ScopeGrid, WideScopeHasOneRow)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor);
    const auto& plot = editor.getScopeView().getPlot();
    const auto expectGrid = [&plot](const std::size_t columns) {
        const auto panes = plot.getPanes();
        ASSERT_EQ(panes.size(), SCOPE_QUADRANT_COUNT);
        const std::size_t rows = SCOPE_QUADRANT_COUNT / columns;
        for (std::size_t quadrant = 0; quadrant < panes.size(); ++quadrant) {
            const auto& viewport = panes.at(quadrant).viewport;
            EXPECT_FLOAT_EQ(viewport.width, 1.0F / static_cast<float>(columns));
            EXPECT_FLOAT_EQ(viewport.height, 1.0F / static_cast<float>(rows));
            const std::size_t row = quadrant / columns;
            EXPECT_FLOAT_EQ(viewport.x, static_cast<float>(quadrant % columns) * viewport.width);
            EXPECT_FLOAT_EQ(viewport.y, static_cast<float>(row) * viewport.height);
            const juce::Point<float> centre {
                (viewport.x + viewport.width * 0.5F) * static_cast<float>(plot.getWidth()),
                (viewport.y + viewport.height * 0.5F) * static_cast<float>(plot.getHeight()),
            };
            EXPECT_EQ(plot.quadrantAt(centre), quadrant);
        }
    };
    editor.setSize(EDITOR_MIN_WIDTH, EDITOR_MIN_HEIGHT);
    expectGrid(4);
    editor.setSize(EDITOR_DEFAULT_WIDTH, EDITOR_DEFAULT_HEIGHT);
    expectGrid(2);
}

/// The labels of every display lie inside its quadrant without touching each other, and their texts fit their boxes,
/// at the smallest size of the scope beside, below, and in the place of the cards,
/// and for every meter range and history span.
TEST(ScopeGrid, LabelsFitTheSmallestQuadrants)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    auto& state = processor.getEditorState();
    state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor);
    auto& plot = editor.getScopeView().getPlot();
    const auto choices = plugin_shared::interfaceChoices();
    for (const auto& [width, height] : SMALLEST_SCOPE_WINDOWS) {
        SCOPED_TRACE(juce::String(width) + "x" + juce::String(height));
        editor.setSize(width, height);
        for (const auto* display : SCOPE_DISPLAY_NAMES) {
            juce::StringArray names;
            for (std::size_t quadrant = 0; quadrant < SCOPE_QUADRANT_COUNT; ++quadrant) {
                names.add(display);
            }
            state.setProperty(SCOPE_GRID_MODES_PROPERTY, names.joinIntoString(","), nullptr);
            for (std::size_t bottom = 0; bottom < choices.meterBottom.options.size(); ++bottom) {
                for (std::size_t top = 0; top < choices.meterTop.options.size(); ++top) {
                    SCOPED_TRACE(juce::String(display) + " " + juce::String(bottom) + " " + juce::String(top));
                    plugin_shared::applySettingsChoice(choices.meterBottom, state, bottom);
                    plugin_shared::applySettingsChoice(choices.meterTop, state, top);
                    expectTidyLabels(plot);
                }
            }
        }
    }
    // Its background fits the area, so the labels it covers are the ones left out.
    const auto rateArea = plot.getFrameRateArea();
    EXPECT_GT(plugin_shared::plotReadoutBounds("240 FPS", rateArea).getX(), rateArea.getX());
    // The frame rate takes the place of a label under it.
    plot.setFramesPerSecond(60.0);
    for (const auto& pane : plot.getPanes()) {
        for (const auto& label : plot.getLabels(pane)) {
            EXPECT_FALSE(label.bounds.intersects(plot.getFrameRateArea())) << label.text;
        }
    }
    // So does the readout of a soloed Side, on the other side of the plot.
    plot.setSideSoloed(true);
    EXPECT_TRUE(plot.getLocalBounds().toFloat().contains(plot.getSideSoloArea()));
    EXPECT_FALSE(plot.getSideSoloArea().intersects(rateArea));
    for (const auto& pane : plot.getPanes()) {
        for (const auto& label : plot.getLabels(pane)) {
            EXPECT_FALSE(label.bounds.intersects(plot.getSideSoloArea())) << label.text;
        }
    }
    plot.setSideSoloed(false);
    plot.setFramesPerSecond(std::nullopt);
    for (const double span : plugin_shared::HISTORY_SPAN_CHOICES) {
        state.setProperty(SCOPE_HISTORY_SECONDS_PROPERTY, span, nullptr);
        const auto label = plot.getLabels({.display = ScopeDisplay::midSideHistory}).back();
        EXPECT_EQ(label.text, juce::String(juce::roundToInt(span)) + " s");
    }
}

/// The smallest scope at a chosen side keeps the labels of a single display,
/// and the grid leaves out the labels of a quadrant that has no room for them.
TEST(ScopeGrid, LabelsFitTheSmallestChosenScope)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    auto& state = processor.getEditorState();
    MSControlEditor editor(processor);
    auto& plot = editor.getScopeView().getPlot();
    const auto expectTidyDisplays = [&state, &plot](const std::size_t leastLabels) {
        for (const auto* display : SCOPE_DISPLAY_NAMES) {
            SCOPED_TRACE(display);
            state.setProperty(SCOPE_MODE_PROPERTY, display, nullptr);
            juce::StringArray names;
            for (std::size_t quadrant = 0; quadrant < SCOPE_QUADRANT_COUNT; ++quadrant) {
                names.add(display);
            }
            state.setProperty(SCOPE_GRID_MODES_PROPERTY, names.joinIntoString(","), nullptr);
            expectTidyLabels(plot, leastLabels);
        }
    };
    for (const auto& [placement, width, height] :
         {
             std::tuple {"right", 878, EDITOR_MIN_HEIGHT},
             std::tuple {"above", EDITOR_MIN_WIDTH, 680},
         })
    {
        SCOPED_TRACE(placement);
        state.setProperty(SCOPE_PLACEMENT_PROPERTY, placement, nullptr);
        editor.setSize(width, height);
        state.setProperty(SCOPE_LAYOUT_PROPERTY, "single", nullptr);
        expectTidyDisplays(3);
        state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
        expectTidyDisplays(0);
    }
}

/// Every scope option writes the same value from Settings and from the context menu,
/// each shows what the other selected, and none of them enters undo or the sound.
TEST(ScopeOptions, SettingsAndTheMenuFollowEachOther)
{
    std::vector<juce::PopupMenu> menus;
    MSControlProcessor processor;
    setScopeShown(processor, true);
    auto& state = processor.getEditorState();
    // The default grid uses every option, so none is disabled.
    state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor, [&menus](juce::PopupMenu menu, const juce::PopupMenu::Options&) {
        menus.push_back(std::move(menu));
    });
    auto& plot = editor.getScopeView().getPlot();
    const auto openMenu = [&] {
        editor.getContextMenus().mouseDown(
            pressOn(plot, 0, juce::ModifierKeys(juce::ModifierKeys::rightButtonModifier))
        );
        return menus.back();
    };
    const auto sound = processor.getSoundSnapshot();
    const auto choices = scopeChoices();
    for (const auto* choice :
         {
             &choices.rendering,
             &choices.colours,
             &choices.trace,
             &choices.persistence,
             &choices.gain,
             &choices.historySpan,
             &choices.placement,
             &choices.layout,
         })
    {
        SCOPED_TRACE(choice->title);
        for (std::size_t index = 0; index < choice->options.size(); ++index) {
            state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
            selectInSettings(editor, choice->property, index);
            EXPECT_EQ(state.getProperty(choice->property), choice->options.at(index).value);
            const auto path = choice->title + "/" + choice->options.at(index).label;
            EXPECT_TRUE(plugin_shared::test::linesOf(openMenu()).contains(path + " *")) << path;

            state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
            state.setProperty(
                choice->property, choice->options.at((index + 1) % choice->options.size()).value, nullptr
            );
            // The single layout shows Lissajous, whose menu still offers the layout.
            plugin_shared::test::choose(openMenu(), path);
            EXPECT_EQ(state.getProperty(choice->property), choice->options.at(index).value);
            EXPECT_EQ(selectedInSettings(editor, choice->property), index);
        }
    }
    const auto toggles = scopeToggles();
    for (const auto* toggle : {&toggles.paused, &toggles.frameRate}) {
        SCOPED_TRACE(toggle->label);
        auto* button = settingsControl<juce::ToggleButton>(editor, toggle->property);
        ASSERT_NE(button, nullptr);
        EXPECT_FALSE(button->getToggleState());
        button->setToggleState(true, juce::sendNotificationSync);
        EXPECT_TRUE(plugin_shared::settingsToggleState(*toggle, state));
        const auto menu = openMenu();
        EXPECT_TRUE(plugin_shared::test::linesOf(menu).contains(toggle->label + " *"));
        plugin_shared::test::choose(menu, toggle->label);
        EXPECT_FALSE(plugin_shared::settingsToggleState(*toggle, state));
        EXPECT_FALSE(button->getToggleState());
    }
    EXPECT_FALSE(processor.getHistory().canUndo());
    EXPECT_TRUE(plugin_shared::sameProcessingState(sound, processor.getSoundSnapshot()));
}

/// For each display and for the default grid, the options without an effect are dimmed in Settings,
/// where they stay editable, and disabled in the context menu.
TEST(ScopeOptions, UnusedOptionsAreDimmedAndDisabled)
{
    std::vector<juce::PopupMenu> menus;
    MSControlProcessor processor;
    setScopeShown(processor, true);
    auto& state = processor.getEditorState();
    MSControlEditor editor(processor, [&menus](juce::PopupMenu menu, const juce::PopupMenu::Options&) {
        menus.push_back(std::move(menu));
    });
    const auto expectUsed = [&](const bool samples, const bool persistence, const bool history) {
        editor.getContextMenus().mouseDown(
            pressOn(editor.getScopeView().getPlot(), 0, juce::ModifierKeys(juce::ModifierKeys::rightButtonModifier))
        );
        const auto choices = scopeChoices();
        for (const auto& [choice, used] :
             std::array {
                 std::pair {&choices.layout, true},
                 std::pair {&choices.rendering, true},
                 std::pair {&choices.colours, true},
                 std::pair {&choices.trace, samples},
                 std::pair {&choices.gain, samples},
                 std::pair {&choices.persistence, persistence},
                 std::pair {&choices.historySpan, history},
             })
        {
            SCOPED_TRACE(choice->title);
            const auto* control = settingsControl<juce::Component>(editor, choice->property);
            ASSERT_NE(control, nullptr);
            EXPECT_EQ(control->getAlpha() < 1.0F, !used);
            EXPECT_TRUE(control->isEnabled());
            for (const auto& line : plugin_shared::test::itemsOf(menus.back())) {
                if (line.path.startsWith(choice->title + "/")) {
                    EXPECT_EQ(line.enabled, used) << line.path;
                }
            }
        }
    };
    for (const auto& [display, samples, persistence, history] :
         {
             std::tuple {"lissajous", true, true, false},
             std::tuple {"polarSample", true, true, false},
             std::tuple {"polarLevel", false, true, false},
             std::tuple {"midSideHistory", false, false, true},
             std::tuple {"positionHistogram", false, true, false},
         })
    {
        SCOPED_TRACE(display);
        state.setProperty(SCOPE_MODE_PROPERTY, display, nullptr);
        expectUsed(samples, persistence, history);
    }
    // The grid counts and the single display behind it does not.
    state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    expectUsed(true, true, true);
    state.setProperty(SCOPE_GRID_MODES_PROPERTY, "polarLevel,polarLevel,polarLevel,polarLevel", nullptr);
    expectUsed(false, true, false);
}

/// Hide closes the scope and restores the editor width. Pause keeps the card and stops the audio copy.
TEST(ScopeOptions, HideClosesTheScopeAndPauseKeepsTheCard)
{
    std::vector<juce::PopupMenu> menus;
    MSControlProcessor processor;
    MSControlEditor editor(processor, [&menus](juce::PopupMenu menu, const juce::PopupMenu::Options&) {
        menus.push_back(std::move(menu));
    });
    const auto size = editor.getBounds();
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    setScopeShown(processor, true);
    editor.updateScope(FRAME_SECONDS);
    EXPECT_TRUE(processor.isScopeTapEnabled());
    editor.getContextMenus().mouseDown(
        pressOn(editor.getScopeView().getPlot(), 0, juce::ModifierKeys(juce::ModifierKeys::rightButtonModifier))
    );
    ASSERT_EQ(menus.size(), 1U);
    plugin_shared::test::choose(menus.back(), "Pause scope");
    EXPECT_FALSE(processor.isScopeTapEnabled());
    EXPECT_TRUE(editor.getScopeView().isVisible());
    EXPECT_TRUE(editor.getScopeEngine().has_value());
    plugin_shared::test::choose(menus.back(), "Hide scope");
    EXPECT_FALSE(editor.getScopeView().isVisible());
    EXPECT_FALSE(editor.getScopeEngine().has_value());
    EXPECT_EQ(editor.getWidth(), size.getWidth());
    EXPECT_EQ(editor.getHeight(), size.getHeight());
}

/// The frame rate is the average over half a second of the refreshes that moved the picture.
/// The Mid/Side history moves without the renderer, so its rate does not depend on a GPU.
TEST(ScopeOptions, FrameRateAveragesTheRefreshes)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_MODE_PROPERTY, "midSideHistory", nullptr);
    MSControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    editor.updateScope(0.125);
    EXPECT_FALSE(frameRate(editor).has_value());
    for (int refresh = 0; refresh < 3; ++refresh) {
        editor.updateScope(0.125);
    }
    EXPECT_DOUBLE_EQ(frameRate(editor).value_or(0.0), 8.0);
    processor.getEditorState().setProperty(SCOPE_PAUSED_PROPERTY, true, nullptr);
    editor.setVisible(false);
}

/// The audio copy runs only while the scope is open, not paused, showing, and stereo.
TEST(ScopeEditor, TapRunsOnlyWhileThePictureMoves)
{
    MSControlProcessor processor;
    {
        MSControlEditor editor(processor);
        plugin_shared::test::showOnDesktop(editor);
        editor.setVisible(true);
        editor.updateScope(FRAME_SECONDS);
        EXPECT_FALSE(processor.isScopeTapEnabled());
        setScopeShown(processor, true);
        EXPECT_TRUE(processor.isScopeTapEnabled());

        processor.getEditorState().setProperty(SCOPE_PAUSED_PROPERTY, true, nullptr);
        EXPECT_FALSE(processor.isScopeTapEnabled());
        EXPECT_TRUE(editor.getScopeView().isVisible());
        processor.getEditorState().setProperty(SCOPE_PAUSED_PROPERTY, false, nullptr);
        EXPECT_TRUE(processor.isScopeTapEnabled());

        editor.setVisible(false);
        EXPECT_FALSE(processor.isScopeTapEnabled());
        editor.setVisible(true);
        EXPECT_TRUE(processor.isScopeTapEnabled());

        juce::AudioProcessor::BusesLayout mono;
        mono.inputBuses.add(juce::AudioChannelSet::mono());
        mono.outputBuses.add(juce::AudioChannelSet::mono());
        ASSERT_TRUE(processor.setBusesLayout(mono));
        editor.refresh();
        editor.updateScope(FRAME_SECONDS);
        EXPECT_FALSE(processor.isScopeTapEnabled());
        EXPECT_TRUE(static_cast<bool>(editor.getScopeView().getProperties()[DIMMED_PROPERTY]));
        juce::AudioProcessor::BusesLayout stereo;
        stereo.inputBuses.add(juce::AudioChannelSet::stereo());
        stereo.outputBuses.add(juce::AudioChannelSet::stereo());
        ASSERT_TRUE(processor.setBusesLayout(stereo));
        editor.refresh();
        editor.updateScope(FRAME_SECONDS);
        EXPECT_TRUE(processor.isScopeTapEnabled());
        EXPECT_FALSE(static_cast<bool>(editor.getScopeView().getProperties()[DIMMED_PROPERTY]));

        setScopeShown(processor, false);
        EXPECT_FALSE(processor.isScopeTapEnabled());
        setScopeShown(processor, true);
    }
    EXPECT_FALSE(processor.isScopeTapEnabled());
}

/// A mono output fades the card, which keeps its full alpha.
/// A lower one would blend away the opening through which the plot shows the particles below the window.
TEST(ScopeEditor, MonoOutputDimsTheCardWithoutAnAlpha)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    MSControlEditor editor(processor);
    auto& view = editor.getScopeView();
    const auto isDimmed = [&view] { return static_cast<bool>(view.getProperties()[DIMMED_PROPERTY]); };
    editor.refresh();
    EXPECT_FALSE(isDimmed());
    EXPECT_FLOAT_EQ(view.getAlpha(), 1.0F);

    juce::AudioProcessor::BusesLayout mono;
    mono.inputBuses.add(juce::AudioChannelSet::mono());
    mono.outputBuses.add(juce::AudioChannelSet::mono());
    ASSERT_TRUE(processor.setBusesLayout(mono));
    editor.refresh();
    EXPECT_TRUE(isDimmed());
    EXPECT_FLOAT_EQ(view.getAlpha(), 1.0F);

    // Every pixel is the picture of the card at the opacity of a dimmed control over the panel.
    const auto picture = [&view] { return view.createComponentSnapshot(view.getLocalBounds(), true, 1.0F); };
    const auto dimmed = picture();
    view.setVeil(0.0F);
    const auto plain = picture();
    const juce::Colour panel(plugin_shared::activePalette().panel);
    int brightest = 0;
    for (int row = 0; row < plain.getHeight(); ++row) {
        for (int column = 0; column < plain.getWidth(); ++column) {
            const auto original = plain.getPixelAt(column, row);
            if (original.getAlpha() < 255) {
                // The rounded corners show what is behind the card.
                continue;
            }
            const auto expected = panel.interpolatedWith(original, DIMMED_ALPHA);
            const auto actual = dimmed.getPixelAt(column, row);
            ASSERT_NEAR(actual.getRed(), expected.getRed(), 2) << column << ", " << row;
            ASSERT_NEAR(actual.getGreen(), expected.getGreen(), 2) << column << ", " << row;
            ASSERT_NEAR(actual.getBlue(), expected.getBlue(), 2) << column << ", " << row;
            brightest = std::max(brightest, static_cast<int>(original.getGreen()));
        }
    }
    EXPECT_GT(brightest, 128);
}

/// The tap stops when a component around the editor hides, without another display refresh.
TEST(ScopeEditor, HiddenAncestorStopsTheTap)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    juce::Component host;
    MSControlEditor editor(processor);
    host.setSize(editor.getWidth(), editor.getHeight());
    host.addAndMakeVisible(editor);
    plugin_shared::test::showOnDesktop(host);
    host.setVisible(true);
    EXPECT_TRUE(processor.isScopeTapEnabled());
    host.setVisible(false);
    EXPECT_FALSE(processor.isScopeTapEnabled());
    host.setVisible(true);
    EXPECT_TRUE(processor.isScopeTapEnabled());
}

/// The renderer is attached and shows its picture only while the scope is open,
/// over repeated openings and with an editor closed over it.
TEST(ScopeEditor, PictureShowsOnlyWhileTheScopeIsOpen)
{
    MSControlProcessor processor;
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_FRAMES);
    for (int editorIndex = 0; editorIndex < 2; ++editorIndex) {
        MSControlEditor editor(processor);
        plugin_shared::test::showOnDesktop(editor);
        editor.setVisible(true);
        for (int opening = 0; opening < 3; ++opening) {
            setScopeShown(processor, true);
            EXPECT_TRUE(isRendererAttached(editor));
            processSine(processor, 4);
            editor.updateScope(FRAME_SECONDS);
#if JUCE_MAC
            // Direct3D shows its picture only after the first frame, which needs a graphics card.
            const auto engine = editor.getScopeEngine();
            EXPECT_TRUE(engine.has_value() && engine->get().getRenderer().isPictureShown());
            EXPECT_TRUE(engine.has_value() && !engine->get().getRenderer().isUnavailable());
#endif
            setScopeShown(processor, false);
            EXPECT_FALSE(editor.getScopeEngine().has_value());
            editor.updateScope(FRAME_SECONDS);
        }
        setScopeShown(processor, true);
    }
}

/// Without a usable renderer the plot says so, the histogram and the history show
/// without the message, and the controls still edit.
TEST(ScopeEditor, UnavailableRendererShowsAMessageAndKeepsTheControls)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    MSControlEditor editor(processor);
    editor.updateScope(FRAME_SECONDS);
    const auto& plot = editor.getScopeView().getPlot();
    EXPECT_TRUE(plot.getStatusText().isEmpty());
    makeRendererUnavailable(editor);
    editor.updateScope(FRAME_SECONDS);
    EXPECT_TRUE(plot.getStatusText().contains("unavailable"));
    ASSERT_TRUE(editor.keyPressed(juce::KeyPress('b', juce::ModifierKeys::commandModifier, 0)));
    EXPECT_FLOAT_EQ(processor.getParameters().getParameter(BYPASS_ID)->getValue(), 1.0F);
    scopeControl<juce::Button>(editor, "scope-previous")->onClick();
    EXPECT_EQ(shownDisplay(processor), "positionHistogram");
    EXPECT_TRUE(plot.getStatusText().isEmpty());
    EXPECT_FALSE(plot.usesRenderer());
    scopeControl<juce::Button>(editor, "scope-previous")->onClick();
    EXPECT_EQ(shownDisplay(processor), "midSideHistory");
    EXPECT_TRUE(plot.getStatusText().isEmpty());
}

/// For random audio, no particle of any display leaves the quadrant it is drawn in.
TEST(ScopeAnalysis, ParticlesStayInTheirQuadrants)
{
    MSControlProcessor processor;
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_FRAMES);
    processor.setScopeTapEnabled(true);
    ScopeAnalysis analysis(processor.getScopeFifo());
    juce::Random random(44);
    juce::MidiBuffer midi;
    juce::AudioBuffer<float> buffer(2, BLOCK_FRAMES);
    for (const auto display :
         {
             ScopeDisplay::lissajous,
             ScopeDisplay::polarSample,
             ScopeDisplay::polarLevel,
         })
    {
        for (const auto gain : {ScopeGainChoice::automatic, ScopeGainChoice::decibels24}) {
            for (std::size_t quadrant = 0; quadrant < SCOPE_QUADRANT_COUNT; ++quadrant) {
                const ScopeViewport viewport {
                    .x = quadrant % 2 == 0 ? 0.0F : 0.5F,
                    .y = quadrant < 2 ? 0.0F : 0.5F,
                    .width = 0.5F,
                    .height = 0.5F,
                    .plotAspect = 1.1F,
                };
                analysis.setSettings({.panes = {{.display = display, .viewport = viewport}}, .gain = gain});
                for (int block = 0; block < 32; ++block) {
                    const float level = random.nextFloat() * 2.0F;
                    for (int frame = 0; frame < BLOCK_FRAMES; ++frame) {
                        buffer.setSample(0, frame, (random.nextFloat() * 2.0F - 1.0F) * level);
                        buffer.setSample(1, frame, (random.nextFloat() * 2.0F - 1.0F) * level);
                    }
                    processor.processBlock(buffer, midi);
                }
                const auto particles = analysis.update(FRAME_SECONDS);
                EXPECT_FALSE(particles.empty());
                EXPECT_TRUE(std::ranges::all_of(particles, [&viewport](const plugin_shared::Particle& particle) {
                    return particle.x >= viewport.x && particle.x <= viewport.x + viewport.width
                        && particle.y >= viewport.y && particle.y <= viewport.y + viewport.height;
                }));
            }
        }
    }
}

/// A longer persistence lowers the weight of each particle, but not by as much as it collects more of them.
TEST(ScopeAnalysis, ALongPersistenceDrawsLighterParticles)
{
    for (const auto display : {ScopeDisplay::lissajous, ScopeDisplay::polarLevel}) {
        const auto weight = [display](const double persistenceSeconds) {
            MSControlProcessor processor;
            processor.prepareToPlay(SAMPLE_RATE, BLOCK_FRAMES);
            processor.setScopeTapEnabled(true);
            ScopeAnalysis analysis(processor.getScopeFifo());
            analysis.setSettings({.panes = {{.display = display}}, .persistenceSeconds = persistenceSeconds});
            processSine(processor, 32);
            double total {0.0};
            for (const auto& particle : analysis.update(FRAME_SECONDS)) {
                total += static_cast<double>(particle.green);
            }
            return total;
        };
        const double normal = weight(0.3);
        EXPECT_NEAR(weight(1.2) / normal, 0.5, 1.0e-3);
        EXPECT_NEAR(weight(0.075) / normal, 2.0, 1.0e-3);
    }
}

/// The four quadrants share one refresh: each particle display draws in its own quadrant,
/// and the histogram and the history fill.
TEST(ScopeAnalysis, GridRunsEveryPaneInOneRefresh)
{
    MSControlProcessor processor;
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_FRAMES);
    setScopeShown(processor, true);
    processor.getEditorState().setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor);
    processor.setScopeTapEnabled(true);
    ScopeAnalysis analysis(processor.getScopeFifo());
    analysis.setSettings({.panes = editor.getScopeView().getPlot().getPanes()});
    processSine(processor, 32);
    std::array<int, SCOPE_QUADRANT_COUNT> counts {};
    for (const auto& particle : analysis.update(FRAME_SECONDS)) {
        ++counts.at((particle.x > 0.5F ? 1U : 0U) + (particle.y > 0.5F ? 2U : 0U));
    }
    EXPECT_GT(counts.at(0), 0);
    EXPECT_GT(counts.at(1), 0);
    EXPECT_EQ(counts.at(2), 0);
    EXPECT_EQ(counts.at(3), 0);
    EXPECT_GT(historyBuckets(analysis), 0U);
    EXPECT_GT(loudestPlace(analysis), 0.0F);
}

/// The histogram draws no particles, fades when the host stops sending audio, and restarts with a new stream.
TEST(ScopeAnalysis, HistogramFollowsTheAudio)
{
    MSControlProcessor processor;
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_FRAMES);
    processor.setScopeTapEnabled(true);
    ScopeAnalysis analysis(processor.getScopeFifo());
    analysis.setSettings({.panes = {{.display = ScopeDisplay::positionHistogram}}});
    processSine(processor, 64);
    EXPECT_TRUE(analysis.update(FRAME_SECONDS).empty());
    const float playing = loudestPlace(analysis);
    EXPECT_GT(playing, 0.0F);

    // A refresh between two host blocks keeps the level.
    EXPECT_TRUE(analysis.update(FRAME_SECONDS).empty());
    EXPECT_FLOAT_EQ(loudestPlace(analysis), playing);
    EXPECT_TRUE(analysis.update(0.3).empty());
    EXPECT_NEAR(loudestPlace(analysis) / playing, std::exp(-1.0F), 1.0e-4F);

    processor.setScopeTapEnabled(false);
    processor.setScopeTapEnabled(true);
    EXPECT_TRUE(analysis.update(FRAME_SECONDS).empty());
    EXPECT_FLOAT_EQ(loudestPlace(analysis), 0.0F);

    processSine(processor, 64);
    EXPECT_TRUE(analysis.update(FRAME_SECONDS).empty());
    EXPECT_GT(loudestPlace(analysis), 0.0F);
    analysis.setSettings({.panes = {{.display = ScopeDisplay::midSideHistory}}});
    EXPECT_FLOAT_EQ(loudestPlace(analysis), 0.0F);
}

/// The analysis draws particles for the particle displays and fills the history only while it is shown,
/// and drops the audio of an earlier stream.
TEST(ScopeAnalysis, RunsOnlyWhatThePanesNeed)
{
    MSControlProcessor processor;
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_FRAMES);
    processor.setScopeTapEnabled(true);
    ScopeAnalysis analysis(processor.getScopeFifo());
    const auto show
        = [&analysis](const ScopeDisplay display) { analysis.setSettings({.panes = {{.display = display}}}); };
    for (const auto display :
         {
             ScopeDisplay::lissajous,
             ScopeDisplay::polarSample,
             ScopeDisplay::polarLevel,
         })
    {
        show(display);
        processSine(processor, 32);
        EXPECT_FALSE(analysis.update(FRAME_SECONDS).empty());
        EXPECT_EQ(historyBuckets(analysis), 0U);
        EXPECT_TRUE(analysis.update(FRAME_SECONDS).empty());
    }
    show(ScopeDisplay::midSideHistory);
    processSine(processor, 32);
    EXPECT_TRUE(analysis.update(FRAME_SECONDS).empty());
    EXPECT_GT(historyBuckets(analysis), 0U);

    show(ScopeDisplay::lissajous);
    processSine(processor, 2);
    processor.setScopeTapEnabled(false);
    processor.setScopeTapEnabled(true);
    EXPECT_TRUE(analysis.update(FRAME_SECONDS).empty());
}

/// The plot opens the picture of the window down to the particles, also over the opaque black of a plugin wrapper,
/// but stays opaque for a display that draws no particles and without a picture behind it.
TEST(ScopeEditor, PlotOpensTheWindowOnlyForParticles)
{
    ScopePlot plot([](std::size_t /*quadrant*/) {}, [] {});
    plot.setSize(200, 200);
    const auto isOpen = [&plot] {
        const juce::Image window(
            juce::Image::ARGB, plot.getWidth(), plot.getHeight(), true, juce::SoftwareImageType {}
        );
        {
            juce::Graphics graphics(window);
            graphics.fillAll(juce::Colours::black);
            plot.paintEntireComponent(graphics, true);
        }
        const juce::Image::BitmapData pixels(window, juce::Image::BitmapData::readOnly);
        for (int row = 0; row < window.getHeight(); ++row) {
            for (int column = 0; column < window.getWidth(); ++column) {
                if (!pixels.getPixelColour(column, row).isOpaque()) {
                    return true;
                }
            }
        }
        return false;
    };
    plot.setSettings({.display = ScopeDisplay::lissajous});
    EXPECT_FALSE(isOpen());
    plot.setPictureShown(true);
    EXPECT_TRUE(isOpen());
    plot.setSettings({.display = ScopeDisplay::midSideHistory});
    EXPECT_FALSE(isOpen());
}
}  // namespace esgrove::ms_control::test
