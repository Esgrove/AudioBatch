/// Tests the stereo scope of MS Control's editor:
/// its settings and their fallbacks, the width it adds, its title row, its keyboard control, its grid,
/// its options in Settings and in its context menu, its frame rate,
/// the audio tap and the OpenGL context that exist only while they are needed,
/// and the message without a usable renderer.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/state/ProcessingState.h"
#include "plugin-shared/tests/ContextMenuTestSupport.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/gl/Particle.h"
#include "plugin-shared/ui/gl/ParticleRenderer.h"
#include "plugin-shared/ui/HistorySeries.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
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
/// Reports the renderer of a test as unavailable, as a context without OpenGL 3.3 does.
struct ParticleRendererTestAccess {
    /// Sets the state that the render thread otherwise publishes.
    static void setUnavailable(ParticleRenderer& renderer, const bool unavailable)
    {
        renderer.unavailable = unavailable;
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

/// Returns a control of the scope card, cast to its type, or nullptr.
template<typename Control>
Control* scopeControl(MSControlEditor& editor, const juce::String& componentId)
{
    return dynamic_cast<Control*>(editor.getScopeView().findChildWithID(componentId));
}

/// Opens or closes the scope as its disclosure does.
void setScopeShown(MSControlProcessor& processor, const bool shown)
{
    processor.getEditorState().setProperty(SHOW_STEREO_SCOPE_PROPERTY, shown, nullptr);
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

/// Returns whether the editor has a scope engine with an attached OpenGL context.
bool isContextAttached(const MSControlEditor& editor)
{
    const auto engine = editor.getScopeEngine();
    return engine.has_value() && engine->get().isAttached();
}

/// Reports OpenGL as unavailable to the open scope of an editor, as a context without OpenGL 3.3 does.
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

/// Opening the scope adds the square card and the gap to the editor and its limits, and closing it restores the width,
/// for every band count and scale, also for a pixel width between two logical ones.
TEST(ScopeEditor, OpeningAndClosingRestoresTheExactWidth)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    for (const int percent : EDITOR_SCALES) {
        editor.setEditorScale(percent);
        for (const int bands : {2, 3, 4}) {
            SCOPED_TRACE(juce::String(percent) + "%, " + juce::String(bands) + " bands");
            setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
            editor.refresh();
            for (const int offset : {0, 1, 2, 3}) {
                const int width = plugin_shared::scaledEditorLength(900, percent) + offset;
                editor.setSize(width, editor.getHeight());
                const int saved = processor.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY);
                const int height = editor.getHeight();
                const int extra = plugin_shared::scaledEditorLength(scopeCardSide(bands) + SCOPE_GAP, percent);

                setScopeShown(processor, true);
                EXPECT_EQ(editor.getWidth(), width + extra);
                EXPECT_EQ(editor.getHeight(), height);
                EXPECT_EQ(
                    editor.getConstrainer()->getMinimumWidth(),
                    plugin_shared::scaledEditorLength(EDITOR_MIN_WIDTH, percent) + extra
                );
                EXPECT_EQ(
                    editor.getConstrainer()->getMaximumWidth(),
                    plugin_shared::scaledEditorLength(EDITOR_MAX_WIDTH, percent) + extra
                );
                EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY)), saved);

                setScopeShown(processor, false);
                EXPECT_EQ(editor.getWidth(), width);
                EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY)), saved);
            }
        }
    }
}

/// The card is a square beside the main cards, the Bands card, and the Meters card at every band count,
/// and the layout stays tidy at the smallest and the largest width. A resize while it is open changes the saved width.
TEST(ScopeEditor, CardStaysSquareAndTidy)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    MSControlEditor editor(processor);
    constexpr std::array sides {358, 386, 414};
    for (const int bands : {2, 3, 4}) {
        SCOPED_TRACE(bands);
        setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
        editor.refresh();
        const int side = sides.at(static_cast<std::size_t>(bands) - 2);
        EXPECT_EQ(scopeCardSide(bands), side);
        for (const int width : {EDITOR_MIN_WIDTH, EDITOR_MAX_WIDTH}) {
            editor.setSize(width + side + SCOPE_GAP, editor.getHeight());
            EXPECT_EQ(static_cast<int>(processor.getEditorState().getProperty(EDITOR_WIDTH_PROPERTY)), width);
            const auto card = editor.getScopeView().getBounds();
            EXPECT_EQ(card.getWidth(), side);
            EXPECT_EQ(card.getHeight(), side);
            const auto cards = editor.getCards();
            EXPECT_EQ(card.getY(), cards.front().getY());
            EXPECT_EQ(card.getBottom(), cards.back().getBottom());
            EXPECT_EQ(card.getX() - cards.back().getRight(), SCOPE_GAP);
            expectTidyLayout(editor);
            const auto& children = editor.getScopeView().getChildren();
            for (int first = 0; first < children.size(); ++first) {
                EXPECT_FALSE(children[first]->getBounds().isEmpty());
                EXPECT_TRUE(editor.getScopeView().getLocalBounds().contains(children[first]->getBounds()));
                for (int second = first + 1; second < children.size(); ++second) {
                    EXPECT_FALSE(children[first]->getBounds().intersects(children[second]->getBounds()));
                }
            }
        }
    }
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

/// The labels of every display lie inside its quadrant without touching each other, and their texts fit their boxes,
/// at two bands, where a quadrant is smallest, and for every meter range and history span.
TEST(ScopeGrid, LabelsFitTheSmallestQuadrants)
{
    MSControlProcessor processor;
    setScopeShown(processor, true);
    auto& state = processor.getEditorState();
    state.setProperty(SCOPE_LAYOUT_PROPERTY, "grid", nullptr);
    MSControlEditor editor(processor);
    const auto& plot = editor.getScopeView().getPlot();
    const auto choices = plugin_shared::interfaceChoices();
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
                for (const auto& pane : plot.getPanes()) {
                    const auto size = plot.getLocalBounds().toFloat();
                    const juce::Rectangle<float> area {
                        pane.viewport.x * size.getWidth(),
                        pane.viewport.y * size.getHeight(),
                        pane.viewport.width * size.getWidth(),
                        pane.viewport.height * size.getHeight(),
                    };
                    const auto labels = plot.getLabels(pane);
                    EXPECT_GE(labels.size(), 3U);
                    EXPECT_TRUE(size.contains(plot.getFrameRateArea()));
                    for (std::size_t first = 0; first < labels.size(); ++first) {
                        const auto& label = labels.at(first);
                        EXPECT_TRUE(area.contains(label.bounds)) << label.text;
                        EXPECT_FALSE(label.bounds.intersects(plot.getFrameRateArea())) << label.text;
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
        }
    }
    for (const double span : plugin_shared::HISTORY_SPAN_CHOICES) {
        state.setProperty(SCOPE_HISTORY_SECONDS_PROPERTY, span, nullptr);
        const auto label = plot.getLabels({.display = ScopeDisplay::midSideHistory}).back();
        EXPECT_EQ(label.text, juce::String(juce::roundToInt(span)) + " s");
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

/// The context exists only while the scope is open, over repeated openings and with an editor closed over it.
TEST(ScopeEditor, ContextExistsOnlyWhileTheScopeIsOpen)
{
    MSControlProcessor processor;
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_FRAMES);
    for (int editorIndex = 0; editorIndex < 2; ++editorIndex) {
        MSControlEditor editor(processor);
        plugin_shared::test::showOnDesktop(editor);
        editor.setVisible(true);
        for (int opening = 0; opening < 3; ++opening) {
            setScopeShown(processor, true);
            EXPECT_TRUE(isContextAttached(editor));
            processSine(processor, 4);
            editor.updateScope(FRAME_SECONDS);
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
}  // namespace esgrove::ms_control::test
