/// Tests the settings pieces both plugins share, in ImageControl's Settings panel and editor:
/// the Interface section with the theme, the editor scale, and the meter range,
/// the gear button that opens the settings, and the callout that holds them.
/// Also tests the setting descriptors of ImageControl and the reset of its display appearance.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "plugin-shared/ui/Theme.h"
#include "tests/CompactBandTestSupport.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "tests/ViewInteractionTestSupport.h"
#include "ui/SettingsChoices.h"
#include "ui/SettingsPanel.h"

#include <gtest/gtest.h>

#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <limits>

namespace esgrove::image_control::test
{
/// The Interface section sits between the display toggles and the footer buttons,
/// with a heading and one row each for the theme, the editor scale, and the meter range.
TEST(SettingsControls, InterfaceSectionHoldsThemeScaleAndMeterRangeInRows)
{
    ImageControlProcessor processor;
    const SettingsPanel panel(processor.getParameters(), processor.getHistory(), processor.getEditorState());
    const auto* heading = settingsControl<juce::Label>(panel, "interfaceSection");
    auto* theme = settingsControl<plugin_shared::RadioChoice>(panel, "theme");
    auto* scale = settingsControl<plugin_shared::RadioChoice>(panel, EDITOR_SCALE_PROPERTY);
    const auto* bottom = settingsControl<juce::ComboBox>(panel, plugin_shared::METER_MIN_DB_PROPERTY);
    const auto* top = settingsControl<juce::ComboBox>(panel, plugin_shared::METER_MAX_DB_PROPERTY);
    const auto* frameRate = settingsControl<juce::ToggleButton>(panel, SHOW_FPS_PROPERTY);
    const auto* reset = settingsControl<juce::TextButton>(panel, "resetDisplayAppearance");
    ASSERT_NE(heading, nullptr);
    ASSERT_NE(theme, nullptr);
    ASSERT_NE(scale, nullptr);
    ASSERT_NE(bottom, nullptr);
    ASSERT_NE(top, nullptr);
    ASSERT_NE(frameRate, nullptr);
    ASSERT_NE(reset, nullptr);
    const auto* section = dynamic_cast<plugin_shared::InterfaceSettings*>(heading->getParentComponent());
    ASSERT_NE(section, nullptr);
    EXPECT_EQ(heading->getText(), "Interface");
    EXPECT_FLOAT_EQ(heading->getFont().getHeight(), 18.0F);
    EXPECT_TRUE(heading->getFont().isBold());
    EXPECT_EQ(theme->getTitle(), "Theme");
    EXPECT_EQ(scale->getTitle(), "Editor scale");
    EXPECT_EQ(section->getHeight(), plugin_shared::INTERFACE_SETTINGS_HEIGHT);

    // The rows follow the heading in order, inside the section, without overlapping.
    const std::array<const juce::Component*, 4> rows {heading, theme, scale, bottom};
    for (std::size_t row = 0; row < rows.size(); ++row) {
        EXPECT_EQ(rows.at(row)->getParentComponent(), section);
        EXPECT_TRUE(section->getLocalBounds().contains(rows.at(row)->getBounds()));
        if (row > 0) {
            EXPECT_GE(rows.at(row)->getY(), rows.at(row - 1)->getBottom());
        }
    }
    EXPECT_EQ(top->getParentComponent(), section);
    EXPECT_EQ(top->getY(), bottom->getY());
    EXPECT_GT(top->getX(), bottom->getRight());
    EXPECT_LE(top->getRight(), section->getWidth());

    // Every option shows its whole text, and the theme options line up with the first scale options.
    for (const auto* choice : {theme, scale}) {
        for (std::size_t option = 0; option < choice->optionCount(); ++option) {
            EXPECT_GE(choice->option(option).getWidth(), choice->naturalOptionWidth(option))
                << choice->option(option).getButtonText();
        }
        EXPECT_LE(choice->option(choice->optionCount() - 1).getRight(), choice->getWidth());
    }
    ASSERT_GE(scale->optionCount(), theme->optionCount());
    EXPECT_EQ(theme->getX(), scale->getX());
    for (std::size_t option = 0; option < theme->optionCount(); ++option) {
        EXPECT_EQ(theme->option(option).getX(), scale->option(option).getX()) << option;
    }

    // The section stands below the last display toggle and above the footer buttons, with a section gap above.
    EXPECT_GE(section->getY() - frameRate->getBottom(), 12);
    EXPECT_GE(reset->getY(), section->getBottom());
    EXPECT_GT(panel.getNaturalHeight(), section->getBottom());
}

/// The Settings button gets a gear with a separate image under the pointer,
/// drawn again when the theme changes, on a button without a background of its own.
TEST(SettingsControls, GearButtonHasAHoverImageAndIsDrawnAgainForATheme)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    juce::DrawableButton button("Settings", juce::DrawableButton::ImageFitted);
    EXPECT_EQ(button.getNormalImage(), nullptr);
    plugin_shared::configureSettingsButton(button);
    ASSERT_NE(button.getNormalImage(), nullptr);
    ASSERT_NE(button.getOverImage(), nullptr);
    EXPECT_NE(button.getNormalImage(), button.getOverImage());
    EXPECT_TRUE(button.findColour(juce::DrawableButton::backgroundColourId).isTransparent());
    EXPECT_TRUE(button.findColour(juce::DrawableButton::backgroundOnColourId).isTransparent());
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        // The resting gear stays readable against the header, and the hovered one stands out more.
        const auto& palette = plugin_shared::paletteOf(theme);
        const double resting = plugin_shared::test::contrastRatio(palette.textSecondary, palette.window);
        EXPECT_GE(resting, 3.0);
        EXPECT_GT(plugin_shared::test::contrastRatio(palette.textStrong, palette.window), resting);
    }
}

/// The editor opens its Settings panel in the shared callout, which shows the Interface section.
TEST(SettingsControls, EditorOpensTheSharedCalloutWithTheInterfaceSection)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess(editor).disableDisplayCallbacks();
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* settings = dynamic_cast<juce::DrawableButton*>(editingControl(editor, "display-settings"));
    ASSERT_NE(settings, nullptr);
    EXPECT_NE(settings->getNormalImage(), nullptr);
    EXPECT_NE(settings->getOverImage(), nullptr);
    settings->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    EXPECT_NE(dynamic_cast<plugin_shared::SettingsCallout*>(callout), nullptr);
    // Only the button that opened the callout keeps receiving events while it is modal.
    EXPECT_TRUE(callout->canModalEventBeSentToComponent(settings));
    EXPECT_FALSE(callout->canModalEventBeSentToComponent(&editor));
    const auto* heading = editingControl(*callout, "interfaceSection");
    ASSERT_NE(heading, nullptr);
    EXPECT_NE(dynamic_cast<plugin_shared::InterfaceSettings*>(heading->getParentComponent()), nullptr);
}

/// The Processing section opens the settings with the Phase and Slope choices of the crossovers,
/// whose options line up in columns with room for their whole text, and the full-band panel has no such choices.
TEST(SettingsControls, ProcessingSectionHoldsThePhaseAndSlopeChoices)
{
    ImageControlProcessor processor;
    processor.getEditorState().setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, true, nullptr);
    const SettingsPanel panel(processor.getParameters(), processor.getHistory(), processor.getEditorState());
    const auto* heading = settingsControl<juce::Label>(panel, "processingSection");
    const auto* phase = settingsControl<plugin_shared::RadioChoice>(panel, PHASE_ID);
    const auto* slope = settingsControl<plugin_shared::RadioChoice>(panel, SLOPE_ID);
    const auto* appearance = settingsControl<juce::Label>(panel, "displayAppearanceSection");
    ASSERT_NE(heading, nullptr);
    ASSERT_NE(phase, nullptr);
    ASSERT_NE(slope, nullptr);
    ASSERT_NE(appearance, nullptr);
    const auto* section = dynamic_cast<plugin_shared::ProcessingSettings*>(heading->getParentComponent());
    ASSERT_NE(section, nullptr);
    EXPECT_EQ(heading->getText(), "Processing");
    EXPECT_EQ(phase->getTitle(), "Crossover Phase");
    EXPECT_EQ(slope->getTitle(), "Crossover Slope");
    EXPECT_EQ(phase->option(0).getButtonText(), "Linear");
    EXPECT_EQ(phase->option(1).getButtonText(), "Minimum");
    EXPECT_EQ(section->getHeight(), section->naturalHeight());
    EXPECT_EQ(section->getY(), 4);
    EXPECT_GE(appearance->getY() - section->getBottom(), 12);
    EXPECT_GE(phase->getY(), heading->getBottom());
    EXPECT_GE(slope->getY(), phase->getBottom());
    EXPECT_EQ(phase->getX(), slope->getX());
    EXPECT_EQ(phase->option(1).getX(), slope->option(1).getX());
    for (const auto* choice : {phase, slope}) {
        for (std::size_t option = 0; option < choice->optionCount(); ++option) {
            EXPECT_GE(choice->option(option).getWidth(), choice->naturalOptionWidth(option));
            EXPECT_TRUE(choice->getLocalBounds().contains(choice->option(option).getBounds()));
        }
    }

    ImageControlEditor editor(processor);
    MeterDisplayTestAccess(editor).disableDisplayCallbacks();
    EXPECT_EQ(childWithTitle(editor, "Crossover Phase"), nullptr);
    EXPECT_EQ(childWithTitle(editor, "Crossover Slope"), nullptr);
}

/// The Phase and Slope choices of the open settings edit their parameters with undo and redo,
/// follow host changes without entering the history,
/// and Slope is dimmed while linear-phase mode leaves it without effect, yet stays selectable.
TEST(SettingsControls, PhaseAndSlopeChoicesEditTheirParametersAndDimSlopeInLinearMode)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* settings = dynamic_cast<juce::DrawableButton*>(editingControl(editor, "display-settings"));
    ASSERT_NE(settings, nullptr);
    settings->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    auto& history = processor.getHistory();
    auto* phase = dynamic_cast<plugin_shared::RadioChoice*>(editingControl(*callout, PHASE_ID));
    auto* slope = dynamic_cast<plugin_shared::RadioChoice*>(editingControl(*callout, SLOPE_ID));
    ASSERT_NE(phase, nullptr);
    ASSERT_NE(slope, nullptr);
    EXPECT_EQ(phase->selectedIndex(), 0U);
    EXPECT_LT(slope->getAlpha(), 1.0F);

    slope->setSelectedIndex(1, juce::sendNotificationSync);
    EXPECT_FLOAT_EQ(processor.getParameters().getRawParameterValue(SLOPE_ID)->load(), 1.0F);
    phase->setSelectedIndex(1, juce::sendNotificationSync);
    EXPECT_FLOAT_EQ(processor.getParameters().getRawParameterValue(PHASE_ID)->load(), 1.0F);
    access.refresh(0.0);
    EXPECT_FLOAT_EQ(slope->getAlpha(), 1.0F);

    ASSERT_TRUE(history.undo());
    EXPECT_FLOAT_EQ(processor.getParameters().getRawParameterValue(PHASE_ID)->load(), 0.0F);
    EXPECT_EQ(phase->selectedIndex(), 0U);
    access.refresh(0.0);
    EXPECT_LT(slope->getAlpha(), 1.0F);
    ASSERT_TRUE(history.redo());
    EXPECT_FLOAT_EQ(processor.getParameters().getRawParameterValue(PHASE_ID)->load(), 1.0F);

    // Host changes move the choice without entering local history.
    ASSERT_TRUE(history.undo());
    ASSERT_TRUE(history.undo());
    auto* parameter = processor.getParameters().getParameter(PHASE_ID);
    parameter->beginChangeGesture();
    parameter->setValueNotifyingHost(1.0F);
    parameter->endChangeGesture();
    EXPECT_EQ(phase->selectedIndex(), 1U);
    EXPECT_FALSE(history.canUndo());
}

/// Settings opened in minimum-phase mode show Slope at full strength from the start.
TEST(SettingsControls, SlopeChoiceIsActiveWhenSettingsOpenInMinimumPhaseMode)
{
    ImageControlProcessor minimumPhase;
    minimumPhase.getParameters().getParameter(PHASE_ID)->setValueNotifyingHost(1.0F);
    ImageControlEditor minimumEditor(minimumPhase);
    MeterDisplayTestAccess(minimumEditor).disableDisplayCallbacks();
    plugin_shared::test::showOnDesktop(minimumEditor);
    minimumEditor.setVisible(true);
    auto* minimumSettings = dynamic_cast<juce::DrawableButton*>(editingControl(minimumEditor, "display-settings"));
    ASSERT_NE(minimumSettings, nullptr);
    minimumSettings->onClick();
    auto* minimumCallout = settingsCallout(minimumEditor);
    ASSERT_NE(minimumCallout, nullptr);
    const auto* minimumSlope = editingControl(*minimumCallout, SLOPE_ID);
    ASSERT_NE(minimumSlope, nullptr);
    EXPECT_FLOAT_EQ(minimumSlope->getAlpha(), 1.0F);
}

/// Every option of every editor setting reads back as the selected one once it is applied,
/// and an index without an option changes nothing.
TEST(SettingsControls, DescriptorsRoundTripEveryOption)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    const auto shared = plugin_shared::interfaceChoices();
    const auto display = displayChoices();
    for (const auto* choice :
         {
             &shared.theme,
             &shared.editorScale,
             &shared.meterBottom,
             &shared.meterTop,
             &display.colour,
             &display.frequencyScale,
             &display.rendering,
             &display.historySpan,
             &display.historyTraces,
             &display.positionProfileRange,
         })
    {
        SCOPED_TRACE(choice->title.toStdString());
        ASSERT_GE(choice->options.size(), 2U);
        for (std::size_t index = 0; index < choice->options.size(); ++index) {
            plugin_shared::applySettingsChoice(*choice, state, index);
            EXPECT_EQ(choice->selectedIndex(state), index);
        }
        const auto before = state.createCopy();
        plugin_shared::applySettingsChoice(*choice, state, choice->options.size());
        EXPECT_TRUE(state.isEquivalentTo(before));
        EXPECT_EQ(choice->selectedIndex(state), choice->options.size() - 1);
    }
    // The last options hold what the rest of the plugin reads.
    // The lowest top, -24 dB, moved the bottom down to -36 dB, where it stays while the top rises.
    EXPECT_EQ(plugin_shared::activeTheme(), plugin_shared::Theme::light);
    EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_SCALE_PROPERTY)), 200);
    EXPECT_EQ(plugin_shared::meterRangeSetting(state), (plugin_shared::MeterRange {.minDb = -36, .maxDb = 12}));
    EXPECT_TRUE(booleanSetting(state, PHASE_COLOURS_PROPERTY));
    EXPECT_TRUE(booleanSetting(state, MEL_SCALE_PROPERTY));
    EXPECT_TRUE(booleanSetting(state, SOLID_RENDERING_PROPERTY));
    EXPECT_DOUBLE_EQ(historySpanSetting(state), 60.0);
    EXPECT_DOUBLE_EQ(positionProfileRangeSetting(state), 60.0);
    EXPECT_EQ(historyTracesSetting(state), HistoryTraces::width);
}

/// Every toggle reads back both of the states applied to it, in its own property.
TEST(SettingsControls, ToggleDescriptorsRoundTripBothStates)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    const auto toggles = displayToggles();
    for (const auto* toggle :
         {
             &toggles.frameRate,
             &toggles.bandCorrelation,
             &toggles.stereoHistory,
             &toggles.fullBandPanel,
             &toggles.fullBandHistory,
             &toggles.smoothCorrelationReadout,
             &toggles.bypassRendering,
             &toggles.hideSpectrogram,
             &toggles.maximizeSpectrogram,
             &toggles.positionProfile,
         })
    {
        SCOPED_TRACE(toggle->label.toStdString());
        for (const bool enabled : {true, false, true}) {
            plugin_shared::applySettingsToggle(*toggle, state, enabled);
            EXPECT_EQ(plugin_shared::settingsToggleState(*toggle, state), enabled);
            EXPECT_EQ(static_cast<bool>(state.getProperty(juce::Identifier(toggle->property))), enabled);
        }
    }
}

/// A missing or unknown stored value selects the setting's fallback, which the Settings panel shows too.
TEST(SettingsControls, DescriptorsSelectTheShownOptionForMissingAndUnknownValues)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    ImageControlProcessor processor;
    const auto shared = plugin_shared::interfaceChoices();
    const auto display = displayChoices();

    juce::ValueTree missing("EditorState");
    juce::ValueTree unknown("EditorState");
    unknown.setProperty(EDITOR_SCALE_PROPERTY, 137, nullptr);
    unknown.setProperty(plugin_shared::METER_MIN_DB_PROPERTY, std::numeric_limits<double>::quiet_NaN(), nullptr);
    unknown.setProperty(plugin_shared::METER_MAX_DB_PROPERTY, std::numeric_limits<double>::infinity(), nullptr);
    unknown.setProperty(PHASE_COLOURS_PROPERTY, "maybe", nullptr);
    unknown.setProperty(MEL_SCALE_PROPERTY, "maybe", nullptr);
    unknown.setProperty(SOLID_RENDERING_PROPERTY, "maybe", nullptr);
    unknown.setProperty(HISTORY_SECONDS_PROPERTY, 7.0, nullptr);
    unknown.setProperty(POSITION_PROFILE_RANGE_PROPERTY, 40.0, nullptr);
    unknown.setProperty(HISTORY_TRACES_PROPERTY, "loudness", nullptr);

    for (auto* state : {&missing, &unknown}) {
        SCOPED_TRACE(state == &missing ? "missing" : "unknown");
        EXPECT_EQ(shared.theme.selectedIndex(*state), 0U);
        EXPECT_EQ(shared.editorScale.selectedIndex(*state), 0U);
        // -48 dB and +6 dB.
        EXPECT_EQ(shared.meterBottom.selectedIndex(*state), 2U);
        EXPECT_EQ(shared.meterTop.selectedIndex(*state), 5U);
        EXPECT_EQ(display.colour.selectedIndex(*state), 0U);
        EXPECT_EQ(display.frequencyScale.selectedIndex(*state), 0U);
        EXPECT_EQ(display.rendering.selectedIndex(*state), 0U);
        // 36 dB, 10 s, and both readings.
        EXPECT_EQ(display.positionProfileRange.selectedIndex(*state), 1U);
        EXPECT_EQ(display.historySpan.selectedIndex(*state), 1U);
        EXPECT_EQ(display.historyTraces.selectedIndex(*state), 0U);

        const SettingsPanel panel(processor.getParameters(), processor.getHistory(), *state);
        for (const auto* choice :
             {
                 &shared.theme,
                 &shared.editorScale,
                 &display.colour,
                 &display.frequencyScale,
                 &display.rendering,
                 &display.historyTraces,
             })
        {
            SCOPED_TRACE(choice->title.toStdString());
            const auto* control = settingsControl<plugin_shared::RadioChoice>(panel, choice->property);
            ASSERT_NE(control, nullptr);
            EXPECT_EQ(control->selectedIndex(), choice->selectedIndex(*state));
        }
        for (const auto* choice :
             {&shared.meterBottom, &shared.meterTop, &display.historySpan, &display.positionProfileRange})
        {
            SCOPED_TRACE(choice->title.toStdString());
            const auto* control = settingsControl<juce::ComboBox>(panel, choice->property);
            ASSERT_NE(control, nullptr);
            EXPECT_EQ(control->getSelectedItemIndex(), static_cast<int>(choice->selectedIndex(*state)));
        }
    }
    EXPECT_FALSE(plugin_shared::settingsToggleState(displayToggles().frameRate, missing));
}

/// The display appearance resets on an editor state alone, and leaves every other setting as it is.
TEST(SettingsControls, DisplayAppearanceResetsWithoutASettingsPanel)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    state.setProperty(PERSISTENCE_PROPERTY, 1.5, nullptr);
    state.setProperty(CONTRAST_PROPERTY, 10.0, nullptr);
    state.setProperty(PAN_MIDPOINT_PROPERTY, 24.0, nullptr);
    state.setProperty(PAN_EDGE_PROPERTY, 27.0, nullptr);
    for (const auto* property :
         {
             PHASE_COLOURS_PROPERTY,
             MEL_SCALE_PROPERTY,
             SOLID_RENDERING_PROPERTY,
             SHOW_FPS_PROPERTY,
             HIDE_SPECTROGRAM_PROPERTY,
             SHOW_POSITION_PROFILE_PROPERTY,
         })
    {
        state.setProperty(property, true, nullptr);
    }
    state.setProperty(SMOOTH_CORRELATION_READOUT_PROPERTY, false, nullptr);
    state.setProperty(HISTORY_SECONDS_PROPERTY, 60.0, nullptr);
    state.setProperty(POSITION_PROFILE_RANGE_PROPERTY, 60.0, nullptr);
    state.setProperty(HISTORY_TRACES_PROPERTY, "width", nullptr);
    state.setProperty(EDITOR_SCALE_PROPERTY, 150, nullptr);

    resetDisplayAppearance(state);

    EXPECT_DOUBLE_EQ(static_cast<double>(state.getProperty(PERSISTENCE_PROPERTY)), 0.3);
    EXPECT_DOUBLE_EQ(static_cast<double>(state.getProperty(CONTRAST_PROPERTY)), 60.0);
    EXPECT_DOUBLE_EQ(static_cast<double>(state.getProperty(PAN_MIDPOINT_PROPERTY)), 12.0);
    EXPECT_DOUBLE_EQ(static_cast<double>(state.getProperty(PAN_EDGE_PROPERTY)), 32.0);
    EXPECT_FALSE(booleanSetting(state, PHASE_COLOURS_PROPERTY));
    EXPECT_FALSE(booleanSetting(state, MEL_SCALE_PROPERTY));
    EXPECT_FALSE(booleanSetting(state, SOLID_RENDERING_PROPERTY));
    EXPECT_FALSE(booleanSetting(state, SHOW_FPS_PROPERTY));
    EXPECT_TRUE(booleanSetting(state, SMOOTH_CORRELATION_READOUT_PROPERTY));
    EXPECT_DOUBLE_EQ(historySpanSetting(state), 10.0);
    EXPECT_DOUBLE_EQ(positionProfileRangeSetting(state), 36.0);
    EXPECT_EQ(state.getProperty(HISTORY_TRACES_PROPERTY).toString(), "both");
    EXPECT_TRUE(booleanSetting(state, HIDE_SPECTROGRAM_PROPERTY));
    EXPECT_TRUE(booleanSetting(state, SHOW_POSITION_PROFILE_PROPERTY));
    EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_SCALE_PROPERTY)), 150);
}
}  // namespace esgrove::image_control::test
