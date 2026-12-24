/// Tests MS Control's Settings through the real editor and panel:
/// the callout below the gear and its scrolling, the Stereo scope section, the Pan law
/// and the crossover Phase and Slope with local undo, the choices dimmed while they have no effect,
/// the Pan tooltip that names the law, the editor scale and theme choices, and the build information.
/// Also tests the setting descriptors on MS Control's editor state.

#include "BuildInfo.h"
#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/BuildInfoButton.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/SettingsChoices.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "plugin-shared/ui/Theme.h"
#include "plugin-shared/ui/ThemePreference.h"
#include "SettingsPanel.h"
#include "tests/EditorTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>

namespace esgrove::ms_control::test
{
namespace
{
/// Returns the component ids of the Stereo scope section, which are the editor state properties of its settings.
juce::StringArray scopeSettingIds()
{
    return {
        SHOW_STEREO_SCOPE_PROPERTY,
        SCOPE_LAYOUT_PROPERTY,
        SCOPE_PLACEMENT_PROPERTY,
        SCOPE_RENDERING_PROPERTY,
        SCOPE_COLOURS_PROPERTY,
        SCOPE_TRACE_PROPERTY,
        SCOPE_PERSISTENCE_PROPERTY,
        SCOPE_GAIN_PROPERTY,
        SCOPE_HISTORY_SECONDS_PROPERTY,
        SCOPE_PAUSED_PROPERTY,
        SHOW_SCOPE_FPS_PROPERTY,
    };
}
}  // namespace

/// The gear and Command comma open Settings in a callout that is a child of the content.
/// The panel keeps its width below the gear inside the content, for every band count at the smallest width.
TEST(Settings, OpenInACalloutBelowTheGearInsideTheEditor)
{
    for (const int bands : {2, 3, 4}) {
        SCOPED_TRACE(bands);
        MSControlProcessor processor;
        setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
        MSControlEditor editor(processor);
        editor.setSize(EDITOR_MIN_WIDTH, editor.getHeight());
        auto* gear = control<juce::Button>(editor, "settings");
        ASSERT_NE(gear, nullptr);
        EXPECT_FALSE(editor.getSettingsPanel().has_value());
        if (bands == 2) {
            gear->onClick();
        } else {
            ASSERT_TRUE(editor.keyPressed(juce::KeyPress(',', juce::ModifierKeys::commandModifier, 0)));
        }
        EXPECT_TRUE(editor.getSettingsPanel().has_value());
        const auto& content = editor.getContent();
        const auto* opened = dynamic_cast<SettingsPanel*>(findDescendant(content, "settings-panel"));
        ASSERT_NE(opened, nullptr);
        const auto& panel = *opened;
        const auto* callout = content.findChildWithID("settings-callout");
        ASSERT_NE(callout, nullptr);
        EXPECT_TRUE(callout->isVisible());
        EXPECT_TRUE(callout->isParentOf(&panel));
        EXPECT_TRUE(content.getLocalBounds().contains(callout->getBounds()));
        EXPECT_EQ(panel.getWidth(), plugin_shared::SETTINGS_PANEL_WIDTH);
        const auto panelBounds = content.getLocalArea(&panel, panel.getLocalBounds());
        EXPECT_GE(panelBounds.getY(), gear->getBottom());
        // The panel follows the gear when the editor resizes under it.
        editor.setSize(EDITOR_DEFAULT_WIDTH, editor.getHeight());
        EXPECT_TRUE(content.getLocalBounds().contains(callout->getBounds()));
    }
}

/// Opening and closing the scope keeps the open Settings, their scroll position, and their place inside the editor.
TEST(Settings, StayOpenInsideTheEditorWhileTheScopeOpens)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    const int desktopComponents = juce::Desktop::getInstance().getNumComponents();
    auto* viewport = settingsControl<juce::Viewport>(editor, "settings-viewport");
    ASSERT_NE(viewport, nullptr);
    const auto& content = editor.getContent();
    const auto* callout = content.findChildWithID("settings-callout");
    ASSERT_NE(callout, nullptr);
    viewport->setViewPosition(0, 40);
    const int position = viewport->getViewPositionY();
    for (const bool shown : {true, false}) {
        SCOPED_TRACE(shown);
        setScopeShown(processor, shown);
        EXPECT_EQ(content.findChildWithID("settings-callout"), callout);
        EXPECT_TRUE(content.getLocalBounds().contains(callout->getBounds()));
        EXPECT_EQ(juce::Desktop::getInstance().getNumComponents(), desktopComponents);
    }
    EXPECT_EQ(viewport->getViewPositionY(), position);
}

/// Every control of Settings can be scrolled into view inside the content,
/// at the smallest editor for every band count and editor scale, and no control is cut off at the side.
TEST(Settings, EveryControlIsReachableInTheSmallestEditor)
{
    for (const int bands : {2, 3, 4}) {
        for (const int scale : EDITOR_SCALES) {
            SCOPED_TRACE(juce::String(bands) + " bands at " + juce::String(scale) + "%");
            MSControlProcessor processor;
            setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
            MSControlEditor editor(processor);
            editor.setEditorScale(scale);
            editor.setSize(plugin_shared::scaledEditorLength(EDITOR_MIN_WIDTH, scale), editor.getHeight());
            auto* viewport = settingsControl<juce::Viewport>(editor, "settings-viewport");
            ASSERT_NE(viewport, nullptr);
            const auto& content = editor.getContent();
            juce::StringArray ids {"theme", "buildInfo", EDITOR_SCALE_PROPERTY, PAN_LAW_ID, PHASE_ID, SLOPE_ID};
            ids.addArray(scopeSettingIds());
            for (const auto& controlId : ids) {
                SCOPED_TRACE(controlId);
                const auto* control = findDescendant(*viewport, controlId);
                ASSERT_NE(control, nullptr);
                plugin_shared::revealSettingsControl(*viewport, *control);
                const auto shown = viewport->getLocalArea(control, control->getLocalBounds());
                EXPECT_TRUE(viewport->getLocalBounds().withWidth(viewport->getViewWidth()).contains(shown));
                EXPECT_TRUE(
                    content.getLocalBounds().contains(content.getLocalArea(control, control->getLocalBounds()))
                );
            }
        }
    }
}

/// The Stereo scope section offers every scope option except the display, under its own accessible name,
/// with the whole text of the options that stand side by side.
TEST(Settings, ScopeSectionShowsEveryOption)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    for (const auto& controlId : scopeSettingIds()) {
        SCOPED_TRACE(controlId);
        const auto* control = settingsControl<juce::Component>(editor, controlId);
        ASSERT_NE(control, nullptr);
        EXPECT_TRUE(control->isVisible());
        EXPECT_TRUE(control->getTitle().isNotEmpty());
    }
    EXPECT_EQ(settingsControl<juce::Component>(editor, SCOPE_MODE_PROPERTY), nullptr);
    for (const auto* controlId :
         {SCOPE_LAYOUT_PROPERTY, SCOPE_RENDERING_PROPERTY, SCOPE_COLOURS_PROPERTY, SCOPE_TRACE_PROPERTY})
    {
        const auto* choice = settingsControl<plugin_shared::RadioChoice>(editor, controlId);
        ASSERT_NE(choice, nullptr);
        for (std::size_t option = 0; option < choice->optionCount(); ++option) {
            EXPECT_GE(choice->option(option).getWidth(), choice->naturalOptionWidth(option))
                << choice->option(option).getButtonText();
        }
    }
}

/// Opening and closing the scope from Settings keeps the size of the editor and keeps Settings open.
TEST(Settings, ShowStereoScopeOpensAndClosesTheScope)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto bounds = editor.getBounds();
    auto* show = settingsControl<juce::ToggleButton>(editor, SHOW_STEREO_SCOPE_PROPERTY);
    ASSERT_NE(show, nullptr);
    show->setToggleState(true, juce::sendNotificationSync);
    EXPECT_TRUE(editor.getScopeEngine().has_value());
    EXPECT_EQ(editor.getBounds(), bounds);
    show->setToggleState(false, juce::sendNotificationSync);
    EXPECT_FALSE(editor.getScopeEngine().has_value());
    EXPECT_EQ(editor.getBounds(), bounds);
    EXPECT_TRUE(editor.getSettingsPanel().has_value());
}

/// Settings hold the Pan law and the crossover Phase and Slope under their accessible names,
/// with the whole text of every option, and each selection is one undoable edit of its parameter.
/// Phase switches the reported latency.
TEST(Settings, ProcessingChoicesEditTheirParametersWithUndo)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* panLaw = settingsControl<plugin_shared::RadioChoice>(editor, PAN_LAW_ID);
    auto* phase = settingsControl<plugin_shared::RadioChoice>(editor, PHASE_ID);
    auto* slope = settingsControl<plugin_shared::RadioChoice>(editor, SLOPE_ID);
    ASSERT_NE(panLaw, nullptr);
    ASSERT_NE(phase, nullptr);
    ASSERT_NE(slope, nullptr);
    EXPECT_EQ(panLaw->getTitle(), "Pan law");
    EXPECT_EQ(phase->getTitle(), "Crossover phase");
    EXPECT_EQ(slope->getTitle(), "Crossover slope");
    for (auto* choice : {panLaw, phase, slope}) {
        SCOPED_TRACE(choice->getTitle());
        auto* handler = choice->getAccessibilityHandler();
        ASSERT_NE(handler, nullptr);
        EXPECT_EQ(handler->getRole(), juce::AccessibilityRole::group);
        for (std::size_t option = 0; option < choice->optionCount(); ++option) {
            EXPECT_GE(choice->option(option).getWidth(), choice->naturalOptionWidth(option))
                << choice->option(option).getButtonText();
            EXPECT_TRUE(choice->getLocalBounds().contains(choice->option(option).getBounds()))
                << choice->option(option).getButtonText();
        }
    }
    // The main editor shows none of them.
    for (const auto* choiceId : {PAN_LAW_ID, PHASE_ID, SLOPE_ID}) {
        EXPECT_EQ(editor.getContent().findChildWithID(choiceId), nullptr) << choiceId;
    }
    const auto& parameters = processor.getParameters();
    const auto& panLawParameter = *parameters.getParameter(PAN_LAW_ID);
    const auto& phaseParameter = *parameters.getParameter(PHASE_ID);
    const auto& slopeParameter = *parameters.getParameter(SLOPE_ID);
    EXPECT_EQ(panLaw->selectedIndex(), 0U);
    EXPECT_EQ(phase->selectedIndex(), 1U);

    panLaw->option(1).setToggleState(true, juce::sendNotificationSync);
    EXPECT_FLOAT_EQ(plainValue(panLawParameter), 1.0F);
    slope->option(1).setToggleState(true, juce::sendNotificationSync);
    EXPECT_FLOAT_EQ(plainValue(slopeParameter), 1.0F);
    phase->option(0).setToggleState(true, juce::sendNotificationSync);
    EXPECT_FLOAT_EQ(plainValue(phaseParameter), 0.0F);
    EXPECT_GT(processor.getLatencySamples(), 0);

    auto& history = processor.getHistory();
    ASSERT_TRUE(history.undo());
    EXPECT_FLOAT_EQ(plainValue(phaseParameter), 1.0F);
    EXPECT_EQ(processor.getLatencySamples(), 0);
    EXPECT_EQ(phase->selectedIndex(), 1U);
    ASSERT_TRUE(history.undo());
    EXPECT_FLOAT_EQ(plainValue(slopeParameter), 0.0F);
    ASSERT_TRUE(history.undo());
    EXPECT_FLOAT_EQ(plainValue(panLawParameter), 0.0F);
    EXPECT_EQ(panLaw->selectedIndex(), 0U);
    EXPECT_FALSE(history.canUndo());
}

/// Settings dim Slope while it has no effect, in Linear mode,
/// and the Pan law while the output is mono. The choices stay editable.
TEST(Settings, DimTheChoicesWithoutEffect)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto* panLaw = settingsControl<plugin_shared::RadioChoice>(editor, PAN_LAW_ID);
    const auto* slope = settingsControl<plugin_shared::RadioChoice>(editor, SLOPE_ID);
    ASSERT_NE(panLaw, nullptr);
    ASSERT_NE(slope, nullptr);
    // Settings open with the right state, before the next refresh.
    EXPECT_FLOAT_EQ(slope->getAlpha(), 1.0F);
    EXPECT_FLOAT_EQ(panLaw->getAlpha(), 1.0F);
    setPlainValue(processor, PHASE_ID, 0.0F);
    editor.refresh();
    EXPECT_LT(slope->getAlpha(), 1.0F);
    EXPECT_TRUE(slope->isEnabled());

    juce::AudioProcessor::BusesLayout monoToMono;
    monoToMono.inputBuses.add(juce::AudioChannelSet::mono());
    monoToMono.outputBuses.add(juce::AudioChannelSet::mono());
    ASSERT_TRUE(processor.setBusesLayout(monoToMono));
    editor.refresh();
    EXPECT_LT(panLaw->getAlpha(), 1.0F);
    EXPECT_TRUE(panLaw->isEnabled());
}

/// The tooltip of Pan names the Pan law of Settings, and follows a change of it at the next refresh.
TEST(Settings, PanTooltipNamesThePanLaw)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* pan = control<juce::Slider>(editor, PAN_ID);
    ASSERT_NE(pan, nullptr);
    EXPECT_TRUE(pan->getTooltip().contains("Transfer pan law of Settings")) << pan->getTooltip();
    setPlainValue(processor, PAN_LAW_ID, 1.0F);
    editor.refresh();
    EXPECT_TRUE(pan->getTooltip().contains("Balance pan law of Settings")) << pan->getTooltip();
    EXPECT_TRUE(pan->getTooltip().endsWith("Double-click to centre"));
}

/// Settings offer every editor scale and both themes with the current ones selected,
/// and a scale selection resizes the editor and stays outside the local history.
TEST(Settings, ScaleAndThemeChoicesShowAndSetTheCurrentValues)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    editor.setEditorScale(150);
    auto* scale = settingsControl<plugin_shared::RadioChoice>(editor, EDITOR_SCALE_PROPERTY);
    const auto* theme = settingsControl<plugin_shared::RadioChoice>(editor, "theme");
    ASSERT_NE(scale, nullptr);
    ASSERT_NE(theme, nullptr);
    ASSERT_EQ(scale->optionCount(), EDITOR_SCALES.size());
    for (std::size_t option = 0; option < scale->optionCount(); ++option) {
        EXPECT_EQ(scale->option(option).getButtonText(), juce::String(EDITOR_SCALES.at(option)) + "%");
    }
    EXPECT_EQ(scale->selectedIndex(), 2U);
    ASSERT_EQ(theme->optionCount(), 2U);
    EXPECT_EQ(theme->option(0).getButtonText(), "Dark");
    EXPECT_EQ(theme->option(1).getButtonText(), "Light");
    EXPECT_EQ(theme->selectedIndex(), 0U);

    scale->option(3).setToggleState(true, juce::sendNotificationSync);
    EXPECT_EQ(editor.editorScale(), 200);
    EXPECT_EQ(editor.getWidth(), 2 * EDITOR_DEFAULT_WIDTH);
    EXPECT_FALSE(processor.getHistory().canUndo());
    // Settings stay open inside the editor at the new scale.
    const auto* callout = editor.getContent().findChildWithID("settings-callout");
    ASSERT_NE(callout, nullptr);
    EXPECT_TRUE(editor.getContent().getLocalBounds().contains(callout->getBounds()));
}

/// Every editor follows the shared theme preference at once, with its open Settings,
/// whose Theme choice selects the theme for all of them.
TEST(Settings, EditorsFollowTheSharedThemePreference)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    const juce::SharedResourcePointer<plugin_shared::ThemePreference> preference;
    MSControlProcessor firstProcessor;
    MSControlProcessor secondProcessor;
    MSControlEditor first(firstProcessor);
    MSControlEditor second(secondProcessor);
    auto* firstTheme = settingsControl<plugin_shared::RadioChoice>(first, "theme");
    const auto* secondTheme = settingsControl<plugin_shared::RadioChoice>(second, "theme");
    ASSERT_NE(firstTheme, nullptr);
    ASSERT_NE(secondTheme, nullptr);
    for (const auto theme : {plugin_shared::Theme::light, plugin_shared::Theme::dark}) {
        EXPECT_TRUE(preference->select(theme).wasOk());
        const auto window = juce::Colour(plugin_shared::paletteOf(theme).window);
        const std::size_t selected = theme == plugin_shared::Theme::light ? 1 : 0;
        EXPECT_EQ(first.findColour(juce::ResizableWindow::backgroundColourId), window);
        EXPECT_EQ(second.findColour(juce::ResizableWindow::backgroundColourId), window);
        EXPECT_EQ(firstTheme->selectedIndex(), selected);
        EXPECT_EQ(secondTheme->selectedIndex(), selected);
    }
    firstTheme->option(1).setToggleState(true, juce::sendNotificationSync);
    EXPECT_EQ(plugin_shared::activeTheme(), plugin_shared::Theme::light);
    EXPECT_EQ(secondTheme->selectedIndex(), 1U);
    EXPECT_EQ(
        second.findColour(juce::ResizableWindow::backgroundColourId),
        juce::Colour(plugin_shared::paletteOf(plugin_shared::Theme::light).window)
    );
}

/// The footer of Settings shows MS Control's own version, which is independent of ImageControl's.
TEST(Settings, FooterShowsTheVersion)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    const auto* footer = settingsControl<plugin_shared::BuildInfoButton>(editor, "buildInfo");
    ASSERT_NE(footer, nullptr);
    EXPECT_TRUE(footer->getText().startsWith("Version " + juce::String(build_info::VERSION) + " "))
        << footer->getText();
    EXPECT_TRUE(footer->getText().contains(build_info::COMMIT));
}

/// Every option of the Interface settings reads back as the selected one once it is applied to MS Control's state.
TEST(Settings, InterfaceDescriptorsRoundTripEveryOption)
{
    const plugin_shared::test::ScopedTheme restore(plugin_shared::Theme::dark);
    MSControlProcessor processor;
    auto& state = processor.getEditorState();
    const auto shared = plugin_shared::interfaceChoices();
    for (const auto* choice : {&shared.theme, &shared.editorScale, &shared.meterBottom, &shared.meterTop}) {
        SCOPED_TRACE(choice->title.toStdString());
        for (std::size_t index = 0; index < choice->options.size(); ++index) {
            plugin_shared::applySettingsChoice(*choice, state, index);
            EXPECT_EQ(choice->selectedIndex(state), index);
        }
    }
}

/// The Processing descriptors name one option for every choice of their parameters.
TEST(Settings, ProcessingDescriptorsNameEveryParameterChoice)
{
    MSControlProcessor processor;
    const auto choices = processingChoices();
    ASSERT_EQ(choices.size(), 3U);
    for (const auto& choice : choices) {
        SCOPED_TRACE(choice.parameterId.toStdString());
        const auto* parameter = processor.getParameters().getParameter(choice.parameterId);
        ASSERT_NE(parameter, nullptr);
        EXPECT_EQ(parameter->getNumSteps(), choice.options.size());
    }
}
}  // namespace esgrove::ms_control::test
