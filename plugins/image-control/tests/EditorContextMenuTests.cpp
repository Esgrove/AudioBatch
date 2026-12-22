/// Tests the context menus of the real ImageControl editor outside the spectrogram:
/// the items and ticks of each element's section, what choosing them stores, Reset strip height,
/// the keys that open a menu, and the popup presses that change nothing.
/// A presenter in place of the popup window keeps each menu.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "shared/state/ParameterHistory.h"
#include "shared/tests/ContextMenuTestSupport.h"
#include "shared/ui/ContextMenu.h"
#include "shared/ui/MeterRange.h"
#include "shared/ui/PeakMeter.h"
#include "shared/ui/RadioChoice.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/SettingsPanel.h"
#include "ui/SpatialSpectrogramView.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <stdexcept>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::test::choose;
using plugin_shared::test::FakeHostContext;
using plugin_shared::test::generalLines;
using plugin_shared::test::HOST_ITEM;
using plugin_shared::test::linesOf;
using plugin_shared::test::popupPresses;
using plugin_shared::test::withGeneralLines;

/// Reaches the editor's router, its presenter, and the layout values the menus change,
/// without a display refresh, an OpenGL context, or a popup window.
struct EditorContextMenuTestAccess {
    /// Detaches graphics and VBlank, and keeps the menus of the observed editor instead of showing them.
    explicit EditorContextMenuTestAccess(ImageControlEditor& observed) : editor(observed)
    {
        editor.openGLContext.detach();
        editor.vblankAttachment = juce::VBlankAttachment {};
        editor.menuPresenter
            = [this](juce::PopupMenu menu, const juce::PopupMenu::Options&) { menus.push_back(std::move(menu)); };
        editor.menuKeyState = [this] { return menuKeyIsDown; };
    }

    /// Restores the presenter and menu key, which refer to this accessor.
    ~EditorContextMenuTestAccess()
    {
        editor.menuPresenter = plugin_shared::showContextMenu;
        editor.menuKeyState = plugin_shared::isMenuKeyDown;
    }

    EditorContextMenuTestAccess(const EditorContextMenuTestAccess&) = delete;
    EditorContextMenuTestAccess(EditorContextMenuTestAccess&&) = delete;
    EditorContextMenuTestAccess& operator=(const EditorContextMenuTestAccess&) = delete;
    EditorContextMenuTestAccess& operator=(EditorContextMenuTestAccess&&) = delete;

    /// Applies the editor settings as one display refresh does.
    void refresh()
    {
        editor.applyViewSettings();
    }

    /// Delivers one press and its release, to the component and then to the router,
    /// in the order JUCE delivers them to a mouse listener.
    void press(juce::Component& component, const juce::ModifierKeys modifiers, const juce::Point<float> position = {})
    {
        const auto event = mouseEvent(component, position, position, modifiers);
        component.mouseDown(event);
        editor.contextMenus.mouseDown(event);
        component.mouseUp(event);
    }

    /// Returns the menu of a popup press on a component, or an empty menu when there is none.
    [[nodiscard]] juce::PopupMenu menuOf(juce::Component& component)
    {
        menus.clear();
        press(component, popupPresses().front());
        EXPECT_EQ(menus.size(), 1U);
        return menus.empty() ? juce::PopupMenu() : menus.back();
    }

    /// Returns the peak meters of the open panel and the rail.
    [[nodiscard]] auto peakMeters()
    {
        return editor.fullBandPanel->getPeakMeters();
    }

    /// Returns the height of the band strip section the layout uses.
    [[nodiscard]] int bandSectionHeight() const
    {
        return editor.bandSectionHeight;
    }

    /// Returns the open Settings panel, or null while Settings are closed.
    [[nodiscard]] SettingsPanel* settingsPanel() const
    {
        return editor.settingsPanel.get();
    }

    /// Editor under observation, which outlives this accessor.
    ImageControlEditor& editor;
    /// The menus the router presented.
    std::vector<juce::PopupMenu> menus;
    /// What the router reads as the state of the Windows menu key.
    bool menuKeyIsDown {false};
};

namespace
{
/// One slider of the editor, by its accessible title, and the parameter it edits.
struct SliderCase {
    /// Accessible title of the slider.
    juce::String title;
    /// Id of its parameter.
    juce::String parameterId;
};

/// Returns every parameter slider of the editor.
std::vector<SliderCase> sliderCases()
{
    std::vector<SliderCase> cases {
        {.title = "Output gain", .parameterId = OUTPUT_GAIN_ID},
        {.title = "Full band Mid", .parameterId = FULL_MID_ID},
        {.title = "Full band Side", .parameterId = FULL_SIDE_ID},
        {.title = "Full band Width", .parameterId = FULL_WIDTH_ID},
    };
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        const auto name = bandName(band);
        cases.push_back({.title = name + " Mid", .parameterId = midGainParameterId(band)});
        cases.push_back({.title = name + " Side", .parameterId = sideGainParameterId(band)});
        cases.push_back({.title = name + " Width", .parameterId = widthParameterId(band)});
        cases.push_back({.title = name + " Recover", .parameterId = recoverParameterId(band)});
        cases.push_back({.title = name + " Pan", .parameterId = panParameterId(band)});
    }
    return cases;
}

/// Returns the component with a title, component id, or button text.
/// Throws, which fails the test, when the editor has none.
juce::Component& element(const juce::Component& editor, const juce::String& name)
{
    auto* found = childWithTitle(editor, name);
    if (found == nullptr) {
        found = settingsControl<juce::Component>(editor, name);
    }
    if (found == nullptr) {
        found = buttonWithText(editor, name);
    }
    if (found == nullptr) {
        throw std::runtime_error("No editor element " + name.toStdString());
    }
    return *found;
}

/// Stores an editor setting and applies it.
void setSetting(
    ImageControlProcessor& processor,
    EditorContextMenuTestAccess& access,
    const char* property,
    const juce::var& value
)
{
    processor.getEditorState().setProperty(property, value, nullptr);
    access.refresh();
}

/// Returns a normalised value of a parameter that differs from its default.
float changedValue(const juce::AudioProcessorParameter& parameter)
{
    return parameter.getDefaultValue() < 0.5F ? 0.75F : 0.25F;
}

/// Returns the lines of the meter range choices with their default ticks.
juce::StringArray meterRangeLines()
{
    return {
        "Meter range maximum/-24 dB",
        "Meter range maximum/-18 dB",
        "Meter range maximum/-12 dB",
        "Meter range maximum/-6 dB",
        "Meter range maximum/0 dB",
        "Meter range maximum/+6 dB *",
        "Meter range maximum/+12 dB",
        "Meter range minimum/-60 dB",
        "Meter range minimum/-54 dB",
        "Meter range minimum/-48 dB *",
        "Meter range minimum/-42 dB",
        "Meter range minimum/-36 dB",
        "Meter range minimum/-30 dB",
        "Meter range minimum/-24 dB",
    };
}

/// Returns the lines of a history lane's section at the default span and readings, under its visibility toggle.
juce::StringArray historyLines(const juce::String& shownToggle)
{
    return {
        shownToggle,
        "Span/5 s",
        "Span/10 s *",
        "Span/30 s",
        "Span/60 s",
        "Traces/Both *",
        "Traces/Correlation",
        "Traces/Width",
    };
}

/// Drags the divider up or down by whole keyboard steps.
void stepDivider(juce::Component& divider, const int keyCode, const int steps)
{
    for (int step = 0; step < steps; ++step) {
        divider.keyPressed(juce::KeyPress(keyCode));
    }
}
}  // namespace

/// Every parameter slider offers Reset to default, which resets its own parameter as one undo step, Edit value,
/// and the host's items for that parameter.
TEST(EditorContextMenu, SlidersOfferResetEditValueAndTheirHostItems)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    setSetting(processor, access, SHOW_FULL_BAND_PANEL_PROPERTY, true);
    auto& history = processor.getHistory();

    for (const auto& [title, parameterId] : sliderCases()) {
        SCOPED_TRACE(title.toStdString());
        auto& slider = element(editor, title);
        auto& parameter = *processor.getParameters().getParameter(parameterId);
        FakeHostContext host(parameter);
        editor.setHostContext(&host);
        parameter.setValueNotifyingHost(changedValue(parameter));
        const float changed = parameter.getValue();

        const auto menu = access.menuOf(slider);
        EXPECT_EQ(linesOf(menu), withGeneralLines({"Reset to default", "Edit value", "-", HOST_ITEM}));
        choose(menu, "Reset to default");

        EXPECT_FLOAT_EQ(parameter.getValue(), parameter.getDefaultValue());
        ASSERT_TRUE(history.undo());
        EXPECT_FLOAT_EQ(parameter.getValue(), changed);
        EXPECT_FALSE(history.canUndo());
        editor.setHostContext(nullptr);
    }
}

/// Bypass, Delta, Mono, and each band Solo offer Reset to default and the host's items for their parameter.
TEST(EditorContextMenu, ParameterButtonsOfferResetAndTheirHostItems)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    std::vector<std::pair<juce::String, juce::String>> buttons {
        {"Bypass", BYPASS_ID},
        {"Delta", DELTA_ID},
        {"Mono", MONO_ID},
    };
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        buttons.emplace_back(bandName(band) + " Solo", soloParameterId(band));
    }

    for (const auto& [name, parameterId] : buttons) {
        SCOPED_TRACE(name.toStdString());
        auto& button = element(editor, name);
        auto& parameter = *processor.getParameters().getParameter(parameterId);
        FakeHostContext host(parameter);
        editor.setHostContext(&host);
        parameter.setValueNotifyingHost(1.0F);

        const auto menu = access.menuOf(button);
        EXPECT_EQ(linesOf(menu), withGeneralLines({"Reset to default", "-", HOST_ITEM}));
        choose(menu, "Reset to default");

        EXPECT_FLOAT_EQ(parameter.getValue(), 0.0F);
        editor.setHostContext(nullptr);
    }
}

/// The meters and scales of the open panel and the rail offer Reset peak hold, which resets all four meters,
/// and the meter range, which stores what Settings stores.
/// A scale takes presses between the meters without covering them.
TEST(EditorContextMenu, PeakMetersAndScalesOfferResetPeakHoldAndTheMeterRange)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    const auto meters = access.peakMeters();
    std::vector<juce::Component*> elements {
        &element(editor, "full-band-peak-scale"),
        &element(editor, "full-band-rail-peak-scale"),
    };
    for (plugin_shared::PeakMeter& meter : meters) {
        elements.push_back(&meter);
    }
    auto expected = meterRangeLines();
    expected.insert(0, "Reset peak hold");

    for (auto* target : elements) {
        for (plugin_shared::PeakMeter& meter : meters) {
            meter.push(0.5F, 0.0);
            ASSERT_TRUE(meter.heldPeakDecibels().has_value());
        }
        const auto menu = access.menuOf(*target);
        EXPECT_EQ(linesOf(menu), withGeneralLines(expected));
        choose(menu, "Reset peak hold");
        for (const plugin_shared::PeakMeter& meter : meters) {
            EXPECT_FALSE(meter.heldPeakDecibels().has_value());
        }
    }

    // The rail is shown by default, with its scale between its two meters.
    auto& scale = element(editor, "full-band-rail-peak-scale");
    auto& panel = element(editor, "full-band-panel");
    const auto between = panel.getLocalPoint(&scale, scale.getLocalBounds().getCentre());
    EXPECT_EQ(panel.getComponentAt(between), &scale);
    for (const plugin_shared::PeakMeter& meter : {meters.at(2), meters.at(3)}) {
        EXPECT_EQ(panel.getComponentAt(meter.getBounds().getCentre()), &meter);
    }

    choose(access.menuOf(scale), "Meter range maximum/-12 dB");
    EXPECT_EQ(plugin_shared::meterRangeSetting(processor.getEditorState()).maxDb, -12);
    access.refresh();
    EXPECT_EQ(meters.front().get().meterRange().maxDb, -12);
    EXPECT_TRUE(linesOf(access.menuOf(scale)).contains("Meter range maximum/-12 dB *"));
    EXPECT_FALSE(processor.getHistory().canUndo());
}

/// Each band's correlation meter and the full-band one offer the band correlation row and smoothed numbers.
TEST(EditorContextMenu, CorrelationMetersOfferTheBandRowAndSmoothNumbers)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    setSetting(processor, access, SHOW_FULL_BAND_PANEL_PROPERTY, true);
    const auto& state = processor.getEditorState();

    std::vector<juce::String> titles {"Full band correlation"};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        titles.push_back(bandName(band) + " correlation");
    }
    for (const auto& title : titles) {
        SCOPED_TRACE(title.toStdString());
        EXPECT_EQ(
            linesOf(access.menuOf(element(editor, title))),
            withGeneralLines({"Show band correlation *", "Smooth numbers *"})
        );
    }

    auto& meter = element(editor, "Full band correlation");
    choose(access.menuOf(meter), "Show band correlation");
    choose(access.menuOf(meter), "Smooth numbers");
    EXPECT_FALSE(static_cast<bool>(state.getProperty(SHOW_BAND_CORRELATION_PROPERTY)));
    EXPECT_FALSE(static_cast<bool>(state.getProperty(SMOOTH_CORRELATION_READOUT_PROPERTY)));
    access.refresh();
    EXPECT_FALSE(element(editor, "Low correlation").isVisible());
    EXPECT_EQ(linesOf(access.menuOf(meter)), withGeneralLines({"Show band correlation", "Smooth numbers"}));
    EXPECT_FALSE(processor.getHistory().canUndo());
}

/// The band lanes offer their visibility, and the full-band lane the panel history's,
/// both with the span and readings of every lane.
TEST(EditorContextMenu, HistoryLanesOfferTheirVisibilitySpanAndTraces)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    setSetting(processor, access, SHOW_STEREO_HISTORY_PROPERTY, true);
    setSetting(processor, access, SHOW_FULL_BAND_PANEL_PROPERTY, true);
    const auto& state = processor.getEditorState();

    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        auto& lane = element(editor, bandName(band) + " stereo history");
        EXPECT_EQ(linesOf(access.menuOf(lane)), withGeneralLines(historyLines("Show history *")));
    }
    auto& fullBandLane = element(editor, "Full band stereo history");
    EXPECT_EQ(linesOf(access.menuOf(fullBandLane)), withGeneralLines(historyLines("Show panel history *")));

    choose(access.menuOf(fullBandLane), "Span/30 s");
    choose(access.menuOf(fullBandLane), "Traces/Width");
    EXPECT_DOUBLE_EQ(historySpanSetting(state), 30.0);
    EXPECT_EQ(historyTracesSetting(state), HistoryTraces::width);
    const auto chosen = linesOf(access.menuOf(fullBandLane));
    EXPECT_TRUE(chosen.contains("Span/30 s *"));
    EXPECT_TRUE(chosen.contains("Traces/Width *"));

    choose(access.menuOf(element(editor, "Low stereo history")), "Show history");
    EXPECT_FALSE(booleanSetting(state, SHOW_STEREO_HISTORY_PROPERTY));
    choose(access.menuOf(fullBandLane), "Show panel history");
    EXPECT_FALSE(booleanSetting(state, SHOW_FULL_BAND_HISTORY_PROPERTY));
    EXPECT_FALSE(processor.getHistory().canUndo());
}

/// The rail, the panel, and its parts without a section of their own offer the panel and its history.
TEST(EditorContextMenu, FullBandPanelAndRailOfferTheirVisibility)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    const auto& state = processor.getEditorState();
    auto& panel = element(editor, "full-band-panel");

    EXPECT_EQ(linesOf(access.menuOf(panel)), withGeneralLines({"Show panel", "Show panel history *"}));
    choose(access.menuOf(element(editor, "full-band-chevron")), "Show panel");
    EXPECT_TRUE(booleanSetting(state, SHOW_FULL_BAND_PANEL_PROPERTY));
    access.refresh();
    EXPECT_EQ(linesOf(access.menuOf(panel)), withGeneralLines({"Show panel *", "Show panel history *"}));
    choose(access.menuOf(element(editor, "full-band-history-disclosure")), "Show panel history");
    EXPECT_FALSE(booleanSetting(state, SHOW_FULL_BAND_HISTORY_PROPERTY));
    choose(access.menuOf(panel), "Show panel");
    EXPECT_FALSE(booleanSetting(state, SHOW_FULL_BAND_PANEL_PROPERTY));
    EXPECT_FALSE(processor.getHistory().canUndo());
}

/// The toolbar and the divider offer the toolbar row and the strip height reset.
/// Each item leaves where it would change nothing: the toolbar toggle in a wide header that holds the toolbar,
/// and the reset without a divider.
TEST(EditorContextMenu, ToolbarAndDividerOfferTheToolbarAndTheStripHeight)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    const auto& state = processor.getEditorState();
    auto& toolbar = element(editor, "processing-toolbar");
    auto& divider = element(editor, "displayBandDivider");

    for (auto* target : {&toolbar, &element(editor, "comparison-a"), &divider}) {
        EXPECT_EQ(linesOf(access.menuOf(*target)), withGeneralLines({"Show toolbar *", "Reset strip height"}));
    }
    choose(access.menuOf(toolbar), "Show toolbar");
    EXPECT_FALSE(booleanSetting(state, SHOW_PROCESSING_TOOLBAR_PROPERTY));
    access.refresh();
    EXPECT_FALSE(toolbar.isVisible());
    EXPECT_EQ(linesOf(access.menuOf(divider)), withGeneralLines({"Show toolbar", "Reset strip height"}));
    EXPECT_FALSE(processor.getHistory().canUndo());

    editor.setSize(1600, 900);
    EXPECT_EQ(linesOf(access.menuOf(toolbar)), withGeneralLines({"Reset strip height"}));
    setSetting(processor, access, COMPACT_BAND_CONTROLS_PROPERTY, true);
    EXPECT_EQ(linesOf(access.menuOf(toolbar)), generalLines());
    setSetting(processor, access, COMPACT_BAND_CONTROLS_PROPERTY, false);
    setSetting(processor, access, HIDE_SPECTROGRAM_PROPERTY, true);
    EXPECT_EQ(linesOf(access.menuOf(toolbar)), generalLines());
}

/// Open Settings show what the menu items store, and the Settings item never closes them.
TEST(EditorContextMenu, OpenSettingsFollowTheMenuItems)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    auto& panel = element(editor, "full-band-panel");

    choose(access.menuOf(panel), "Settings...");
    auto* settings = access.settingsPanel();
    ASSERT_NE(settings, nullptr);
    choose(access.menuOf(panel), "Settings...");
    ASSERT_EQ(access.settingsPanel(), settings);

    const auto toggle = [settings](const char* property) {
        auto* button = settingsControl<juce::Button>(*settings, property);
        EXPECT_NE(button, nullptr) << property;
        return button != nullptr && button->getToggleState();
    };
    const auto selectedText = [settings](const char* property) {
        auto* choice = settingsControl<juce::ComboBox>(*settings, property);
        EXPECT_NE(choice, nullptr) << property;
        return choice != nullptr ? choice->getText() : juce::String();
    };
    choose(access.menuOf(panel), "Show panel");
    choose(access.menuOf(panel), "Show panel history");
    EXPECT_TRUE(toggle(SHOW_FULL_BAND_PANEL_PROPERTY));
    EXPECT_FALSE(toggle(SHOW_FULL_BAND_HISTORY_PROPERTY));
    access.refresh();

    auto& correlation = element(editor, "Low correlation");
    choose(access.menuOf(correlation), "Show band correlation");
    choose(access.menuOf(correlation), "Smooth numbers");
    EXPECT_FALSE(toggle(SHOW_BAND_CORRELATION_PROPERTY));
    EXPECT_FALSE(toggle(SMOOTH_CORRELATION_READOUT_PROPERTY));

    auto& lane = element(editor, "Low stereo history");
    choose(access.menuOf(lane), "Show history");
    choose(access.menuOf(lane), "Span/60 s");
    choose(access.menuOf(lane), "Traces/Width");
    EXPECT_TRUE(toggle(SHOW_STEREO_HISTORY_PROPERTY));
    EXPECT_EQ(selectedText(HISTORY_SECONDS_PROPERTY), "60 s");
    const auto* traces = settingsControl<plugin_shared::RadioChoice>(*settings, HISTORY_TRACES_PROPERTY);
    ASSERT_NE(traces, nullptr);
    EXPECT_EQ(traces->option(traces->selectedIndex()).getButtonText(), "Width");

    auto& scale = element(editor, "full-band-peak-scale");
    choose(access.menuOf(scale), "Meter range minimum/-36 dB");
    choose(access.menuOf(scale), "Meter range maximum/-12 dB");
    EXPECT_EQ(selectedText(plugin_shared::METER_MIN_DB_PROPERTY), "-36 dB");
    EXPECT_EQ(selectedText(plugin_shared::METER_MAX_DB_PROPERTY), "-12 dB");
}

/// Reset strip height restores the default height through the path of a divider drag,
/// or the largest height that fits a smaller window, and stores it.
TEST(EditorContextMenu, ResetStripHeightRestoresTheDefaultOrTheNearestThatFits)
{
    constexpr int defaultHeight {304};
    constexpr int dividerSteps {200};
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    const auto& state = processor.getEditorState();
    auto& divider = element(editor, "displayBandDivider");
    const auto storedHeight = [&state] { return static_cast<int>(state.getProperty(BAND_SECTION_HEIGHT_PROPERTY)); };

    editor.setSize(1000, 1200);
    stepDivider(divider, juce::KeyPress::upKey, dividerSteps);
    ASSERT_GT(access.bandSectionHeight(), defaultHeight);
    choose(access.menuOf(divider), "Reset strip height");
    EXPECT_EQ(access.bandSectionHeight(), defaultHeight);
    EXPECT_EQ(storedHeight(), defaultHeight);

    // The smallest window is too low for the default, so the reset gives what dragging all the way up gives.
    editor.setSize(1000, 600);
    stepDivider(divider, juce::KeyPress::upKey, dividerSteps);
    const int largest = access.bandSectionHeight();
    ASSERT_LT(largest, defaultHeight);
    choose(access.menuOf(divider), "Reset strip height");
    EXPECT_EQ(access.bandSectionHeight(), largest);
    EXPECT_EQ(storedHeight(), largest);
    EXPECT_FALSE(processor.getHistory().canUndo());
}

/// A popup press on Solo, Bypass, Delta, Mono, Pre, or Post opens a menu and changes no parameter,
/// editor setting, or history.
TEST(EditorContextMenu, PopupPressOnMonitoringAndTapButtonsChangesNothing)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    std::vector<juce::String> names {"Bypass", "Delta", "Mono", "Pre", "Post"};
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        names.push_back(bandName(band) + " Solo");
    }
    const auto& values = processor.getParameters().processor.getParameters();
    const auto parameterValues = [&values] {
        std::vector<float> current;
        for (const auto* parameter : values) {
            current.push_back(parameter->getValue());
        }
        return current;
    };

    for (const bool output : {false, true}) {
        setSetting(processor, access, ANALYZE_OUTPUT_PROPERTY, output);
        const auto before = parameterValues();
        const auto properties = processor.getEditorState().toXmlString();
        for (const auto& name : names) {
            SCOPED_TRACE(name.toStdString());
            auto& button = element(editor, name);
            for (const auto modifiers : popupPresses()) {
                access.menus.clear();
                access.press(button, modifiers);
                EXPECT_EQ(access.menus.size(), 1U);
            }
        }
        EXPECT_EQ(parameterValues(), before);
        EXPECT_EQ(processor.getEditorState().toXmlString(), properties);
        EXPECT_FALSE(processor.getHistory().canUndo());
    }
    for (const auto* tap : {"Pre", "Post"}) {
        EXPECT_EQ(linesOf(access.menuOf(element(editor, tap))), generalLines()) << tap;
    }
}

/// A popup press opens a menu without starting a spectrogram drag, a divider drag, or a preset name edit,
/// also as a Control click on macOS, which holds the left button.
TEST(EditorContextMenu, PopupPressStartsNoDragOrNameEdit)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    auto& spectrogram = *childOfType<SpatialSpectrogramView>(editor);
    auto& divider = element(editor, "displayBandDivider");
    auto& selector = element(editor, "preset-selector");
    const auto& nameEditor = element(editor, "preset-name-input");
    const int height = access.bandSectionHeight();
    const float crossoverX = xOf(spectrogram, static_cast<double>(DEFAULT_CROSSOVERS.at(1)));
    const juce::Point<float> onCrossover {crossoverX, spectrogram.getPlotBounds().getCentreY()};
    auto& crossover = *processor.getParameters().getParameter(crossoverParameterId(1));
    GestureCounter gestures;
    crossover.addListener(&gestures);

    for (const auto modifiers : popupPresses()) {
        access.menus.clear();
        access.press(spectrogram, modifiers, onCrossover);
        ASSERT_EQ(access.menus.size(), 1U);
        EXPECT_EQ(linesOf(access.menus.back()), generalLines());
        spectrogram.mouseDoubleClick(mouseEvent(spectrogram, onCrossover, onCrossover, modifiers));
        EXPECT_TRUE(gestures.events.empty());
        EXPECT_FALSE(processor.getHistory().canUndo());

        const juce::Point<float> start {1.0F, 1.0F};
        divider.mouseDown(mouseEvent(divider, start, start, modifiers));
        divider.mouseDrag(mouseEvent(divider, {1.0F, -40.0F}, start, modifiers));
        divider.mouseUp(mouseEvent(divider, {1.0F, -40.0F}, start, modifiers));
        EXPECT_EQ(access.bandSectionHeight(), height);

        access.press(selector, modifiers, start);
        EXPECT_FALSE(nameEditor.isVisible());
    }
    crossover.removeListener(&gestures);
}

/// Shift+F10 and the Windows menu key open the menu of the focused element, except in a text editor.
TEST(EditorContextMenu, MenuKeysOpenTheMenuOfTheFocusedElement)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    EditorContextMenuTestAccess access(editor);
    const juce::KeyPress shiftF10(juce::KeyPress::F10Key, juce::ModifierKeys::shiftModifier, 0);
    editor.addToDesktop(0);
    editor.setVisible(true);
    editor.toFront(true);
    auto& slider = dynamic_cast<juce::Slider&>(element(editor, "Output gain"));
    slider.grabKeyboardFocus();
    ASSERT_TRUE(slider.hasKeyboardFocus(false));
    const auto sliderLines = withGeneralLines({"Reset to default", "Edit value"});

    EXPECT_TRUE(editor.keyPressed(shiftF10));
    ASSERT_EQ(access.menus.size(), 1U);
    EXPECT_EQ(linesOf(access.menus.back()), sliderLines);

    access.menuKeyIsDown = true;
    EXPECT_TRUE(editor.keyStateChanged(true));
    access.menuKeyIsDown = false;
    EXPECT_TRUE(editor.keyStateChanged(false));
    ASSERT_EQ(access.menus.size(), 2U);
    EXPECT_EQ(linesOf(access.menus.back()), sliderLines);

    // Return opens the slider's text entry, which keeps its keys.
    ASSERT_TRUE(slider.keyPressed(juce::KeyPress(juce::KeyPress::returnKey)));
    ASSERT_NE(dynamic_cast<juce::TextEditor*>(juce::Component::getCurrentlyFocusedComponent()), nullptr);
    EXPECT_FALSE(editor.keyPressed(shiftF10));
    access.menuKeyIsDown = true;
    EXPECT_FALSE(editor.keyStateChanged(true));
    access.menuKeyIsDown = false;
    EXPECT_FALSE(editor.keyStateChanged(false));
    EXPECT_EQ(access.menus.size(), 2U);
    slider.hideTextBox(true);
}
}  // namespace esgrove::image_control::test
