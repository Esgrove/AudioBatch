/// Tests contextual display geometry, disclosure affordances, and owned Settings navigation in the real editor,
/// with the overlay placement that keeps them clear of a native OpenGL window.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/state/ParameterHistory.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/tests/ThemeTestSupport.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/DisplayDisclosure.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/Theme.h"
#include "ProcessingState.h"
#include "tests/CompactBandTestSupport.h"
#include "ui/BandStrip.h"
#include "ui/FullBandPanel.h"
#include "ui/SettingsPanel.h"
#include "ui/SpatialSpectrogramView.h"
#include "ui/SplitDivider.h"

#include <gtest/gtest.h>

#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdlib>
#include <memory>

namespace esgrove::image_control::test
{
using plugin_shared::DisclosureDirection;
using plugin_shared::DisplayDisclosure;

namespace
{
/// How long a test lets the Settings callout settle before acting outside it, in milliseconds.
/// JUCE raises a desktop callout and gives it focus 100 ms after it opens,
/// even when it has already been dismissed, which takes focus from the window chosen meanwhile.
/// Nobody can click elsewhere that quickly, so tests wait for that raise like a person would.
constexpr double CALLOUT_SETTLE_MILLISECONDS {300.0};
}  // namespace

/// Handles stay centered and focusable without requesting a strong selected outline, and highlight only on request.
TEST(EditingWorkflow, DisclosuresAreCenteredAndHighlightOnlyNearThePointer)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    for (const auto* identifier : {"spectrogram-disclosure", "correlation-disclosure", "band-controls-disclosure"}) {
        auto* disclosure = dynamic_cast<DisplayDisclosure*>(editingControl(editor, identifier));
        ASSERT_NE(disclosure, nullptr);
        // Disclosures centre on the content beside the collapsed full-band rail.
        const int contentCentre = (8 + editor.getWidth() - 8 - FULL_BAND_RAIL_WIDTH - 8) / 2;
        EXPECT_LE(std::abs(boundsInEditor(editor, *disclosure).getCentreX() - contentCentre), 1);
        EXPECT_TRUE(disclosure->getWantsKeyboardFocus());
        EXPECT_FALSE(disclosure->hasFocusOutline());
        disclosure->setHighlighted(false);
        EXPECT_FALSE(disclosure->isHighlighted());
        disclosure->setHighlighted(true);
        EXPECT_TRUE(disclosure->isHighlighted());
        disclosure->onClick();
        disclosure->setHighlighted(false);
        EXPECT_FALSE(disclosure->isHighlighted());
        EXPECT_FALSE(disclosure->hasFocusOutline());
    }
}

/// Chevrons point the way their sections close, and each sits in the space above its section, clear of its content:
/// above the plot, in the gap above the correlation meters, and in the action row above the band strips.
TEST(EditingWorkflow, DisclosureDirectionsAndPlacementFollowLayout)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    auto* view = editingChild<SpatialSpectrogramView>(editor);
    auto* spectrum = dynamic_cast<DisplayDisclosure*>(editingControl(editor, "spectrogram-disclosure"));
    auto* correlation = dynamic_cast<DisplayDisclosure*>(editingControl(editor, "correlation-disclosure"));
    auto* controls = dynamic_cast<DisplayDisclosure*>(editingControl(editor, "band-controls-disclosure"));
    const auto* meter = editingChild<plugin_shared::CorrelationMeter>(editor);
    ASSERT_NE(view, nullptr);
    ASSERT_NE(spectrum, nullptr);
    ASSERT_NE(correlation, nullptr);
    ASSERT_NE(controls, nullptr);
    ASSERT_NE(meter, nullptr);
    const auto chevronInEditor = [&editor](const DisplayDisclosure& disclosure) {
        return editor.getLocalArea(&disclosure, disclosure.getIndicatorBounds().getSmallestIntegerContainer());
    };
    for (const int width : {760, 1000, 2000}) {
        SCOPED_TRACE(width);
        editor.setSize(width, 900);
        EXPECT_FALSE(spectrum->isIndicatorPointingDown());
        for (const auto* disclosure : {spectrum, correlation, controls}) {
            EXPECT_TRUE(disclosure->isIndicatorShown());
            EXPECT_LE(disclosure->getIndicatorBounds().getWidth(), 16.0F);
            EXPECT_TRUE(disclosure->getTabBounds().contains(disclosure->getIndicatorBounds()));
        }
        const auto viewBounds = boundsInEditor(editor, *view);
        const int plotTop = viewBounds.getY() + juce::roundToInt(std::floor(view->getPlotBounds().getY()));
        EXPECT_GE(chevronInEditor(*spectrum).getY(), viewBounds.getY());
        EXPECT_LE(chevronInEditor(*spectrum).getBottom(), plotTop);

        const auto meterBounds = boundsInEditor(editor, *meter);
        EXPECT_GE(chevronInEditor(*correlation).getY(), viewBounds.getBottom());
        EXPECT_LE(chevronInEditor(*correlation).getBottom(), meterBounds.getY());

        const auto* strip = editingChild<BandStrip>(editor);
        ASSERT_NE(strip, nullptr);
        const auto stripBounds = boundsInEditor(editor, *strip);
        EXPECT_GE(chevronInEditor(*controls).getY(), meterBounds.getBottom());
        EXPECT_LE(chevronInEditor(*controls).getBottom(), stripBounds.getY());
        for (const auto* disclosure : {correlation, controls}) {
            EXPECT_TRUE(disclosure->isIndicatorPointingDown());
            disclosure->onClick();
            EXPECT_FALSE(disclosure->isIndicatorPointingDown());
            disclosure->onClick();
            EXPECT_TRUE(disclosure->isIndicatorPointingDown());
        }
    }
    // Compact strips keep the handle in the same row above them.
    controls->onClick();
    const auto* compactStrip = editingChild<BandStrip>(editor);
    ASSERT_NE(compactStrip, nullptr);
    EXPECT_LE(chevronInEditor(*controls).getBottom(), boundsInEditor(editor, *compactStrip).getY());
    spectrum->onClick();
    EXPECT_TRUE(spectrum->isIndicatorPointingDown());
}

/// A resting chevron is visible without hovering and readable on the window and panel backgrounds of both themes,
/// and the highlight makes it stronger.
TEST(EditingWorkflow, DisclosureChevronIsVisibleAtRestInBothThemes)
{
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        SCOPED_TRACE(static_cast<int>(theme));
        const plugin_shared::test::ScopedTheme scoped(theme);
        const auto& palette = plugin_shared::activePalette();
        DisplayDisclosure disclosure("Spectrogram");
        disclosure.setVisible(true);
        disclosure.setSize(48, 16);
        EXPECT_TRUE(disclosure.isIndicatorShown());
        EXPECT_FALSE(disclosure.isHighlighted());
        EXPECT_GT(disclosure.getIndicatorColour().getFloatAlpha(), 0.5F);
        std::array<double, 2> rest {};
        const std::array backgrounds {palette.window, palette.panel};
        for (std::size_t index = 0; index < backgrounds.size(); ++index) {
            const auto background = juce::Colour(backgrounds.at(index));
            rest.at(index) = plugin_shared::test::contrastRatio(
                background.overlaidWith(disclosure.getIndicatorColour()).getARGB(), background.getARGB()
            );
            EXPECT_GE(rest.at(index), 3.0);
        }
        disclosure.setHighlighted(true);
        disclosure.advance(1.0);
        EXPECT_FLOAT_EQ(disclosure.getHighlight(), 1.0F);
        for (std::size_t index = 0; index < backgrounds.size(); ++index) {
            const auto background = juce::Colour(backgrounds.at(index));
            EXPECT_GT(
                plugin_shared::test::contrastRatio(
                    background.overlaidWith(disclosure.getIndicatorColour()).getARGB(), background.getARGB()
                ),
                rest.at(index)
            );
        }
    }
}

/// A labelled restore row keeps its chevron beside the label, and a handle only as wide as its label shows no chevron.
TEST(EditingWorkflow, RestoreHandleShowsItsChevronOnlyBesideTheLabel)
{
    DisplayDisclosure row("Correlation", true, DisclosureDirection::down);
    row.setExpanded(false);
    row.setSize(600, 18);
    EXPECT_TRUE(row.isIndicatorShown());
    row.setSize(56, 12);
    EXPECT_FALSE(row.isIndicatorShown());
    row.setExpanded(true);
    EXPECT_TRUE(row.isIndicatorShown());
}

/// A handle whose section closes to the right is a sideways chevron on a tab turned with it,
/// pointing right while the section is open and left while it is closed.
TEST(EditingWorkflow, DisclosureThatClosesRightwardsPointsRightWhileOpenAndLeftWhileClosed)
{
    DisplayDisclosure disclosure("Scope", false, DisclosureDirection::right);
    disclosure.setVisible(true);
    disclosure.setSize(16, 60);
    EXPECT_EQ(disclosure.getIndicatorDirection(), DisclosureDirection::right);
    const auto chevron = disclosure.getIndicatorBounds();
    EXPECT_GT(chevron.getHeight(), chevron.getWidth());
    EXPECT_GT(disclosure.getTabBounds().getHeight(), disclosure.getTabBounds().getWidth());
    EXPECT_TRUE(disclosure.getTabBounds().contains(chevron));
    EXPECT_TRUE(disclosure.getActivationBounds().contains(disclosure.getTabBounds()));
    disclosure.setExpanded(false);
    EXPECT_EQ(disclosure.getIndicatorDirection(), DisclosureDirection::left);
    EXPECT_TRUE(disclosure.isIndicatorShown());
}

/// A small local proximity region controls a bounded eased highlight without a whole-section hover or lingering tail.
TEST(EditingWorkflow, DisclosureProximityAndFadeStayLocalAndBounded)
{
    DisplayDisclosure disclosure("Spectrogram");
    disclosure.setVisible(true);
    disclosure.setSize(48, 20);
    const auto activation = disclosure.getActivationBounds();
    EXPECT_FLOAT_EQ(activation.getWidth(), 72.0F);
    EXPECT_FLOAT_EQ(activation.getHeight(), 20.0F);
    EXPECT_FLOAT_EQ(disclosure.getHighlight(), 0.0F);
    disclosure.setPointerPosition(disclosure.getIndicatorBounds().getCentre());
    EXPECT_TRUE(disclosure.isHighlighted());
    EXPECT_FLOAT_EQ(disclosure.getHighlight(), 0.0F);
    disclosure.advance(0.035);
    const float first = disclosure.getHighlight();
    EXPECT_GT(first, 0.0F);
    disclosure.advance(0.035);
    EXPECT_GT(disclosure.getHighlight(), first);
    EXPECT_LT(disclosure.getHighlight(), 1.0F);
    disclosure.advance(0.07);
    EXPECT_NEAR(disclosure.getHighlight(), 1.0F, 0.0001F);
    for (const auto position :
         {
             juce::Point<float>(activation.getCentreX(), activation.getBottom() + 1.0F),
             juce::Point<float>(activation.getRight() + 1.0F, activation.getCentreY()),
         })
    {
        disclosure.setPointerPosition(position);
        EXPECT_FALSE(disclosure.isHighlighted());
        disclosure.advance(0.05);
        EXPECT_GT(disclosure.getHighlight(), 0.0F);
        EXPECT_LT(disclosure.getHighlight(), 1.0F);
        disclosure.advance(0.05);
        EXPECT_FLOAT_EQ(disclosure.getHighlight(), 0.0F);
        disclosure.setPointerPosition(activation.getCentre());
        disclosure.advance(0.14);
    }
    disclosure.setSize(1000, 18);
    disclosure.setPointerPosition({20.0F, 9.0F});
    EXPECT_FALSE(disclosure.isHighlighted());
    disclosure.advance(0.1);
    EXPECT_FLOAT_EQ(disclosure.getHighlight(), 0.0F);
    disclosure.setPointerPosition(disclosure.getIndicatorBounds().getCentre());
    EXPECT_TRUE(disclosure.isHighlighted());
    disclosure.advance(0.14);
    disclosure.setPointerPosition({500.0F, 80.0F});
    EXPECT_FALSE(disclosure.isHighlighted());
    disclosure.advance(0.1);
    EXPECT_FLOAT_EQ(disclosure.getHighlight(), 0.0F);
}

/// Divider visibility follows interaction rather than an always-visible resize handle.
TEST(EditingWorkflow, DividerGripIsHiddenUntilHoverOrDrag)
{
    SplitDivider divider;
    divider.setSize(200, 16);
    const auto now = juce::Time::getCurrentTime();
    const juce::MouseEvent event {
        juce::Desktop::getInstance().getMainMouseSource(),
        {100.0F, 8.0F},
        juce::ModifierKeys::leftButtonModifier,
        1.0F,
        0.0F,
        0.0F,
        0.0F,
        0.0F,
        &divider,
        &divider,
        now,
        {100.0F, 8.0F},
        now,
        1,
        false,
    };
    EXPECT_FALSE(divider.isGripVisible());
    divider.mouseEnter(event);
    EXPECT_TRUE(divider.isGripVisible());
    divider.mouseExit(event);
    EXPECT_FALSE(divider.isGripVisible());
    divider.mouseDown(event);
    EXPECT_TRUE(divider.isGripVisible());
    divider.mouseExit(event);
    EXPECT_TRUE(divider.isGripVisible());
    divider.mouseUp(event);
    EXPECT_FALSE(divider.isGripVisible());
}

/// Equal compact plot margins retain the same geometry for renderer and pointer mapping.
TEST(EditingWorkflow, SpectrogramHasEqualReducedSideInsets)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    auto* view = editingChild<SpatialSpectrogramView>(editor);
    ASSERT_NE(view, nullptr);
    for (const int width : {760, 940, 1200}) {
        editor.setSize(width, editor.getHeight());
        const auto plot = view->getPlotBounds();
        EXPECT_FLOAT_EQ(plot.getX(), static_cast<float>(view->getWidth()) - plot.getRight());
        EXPECT_FLOAT_EQ(plot.getX(), 16.0F);
    }
}

/// Contextual display actions preserve the expanded layout and remain reachable in every visibility combination.
TEST(EditingWorkflow, DisplayDisclosuresPreserveGeometryAndRestoreHiddenSections)
{
    for (const bool toolbarShown : {false, true}) {
        for (const bool spectrumShown : {false, true}) {
            for (const bool correlationShown : {false, true}) {
                ImageControlProcessor processor;
                auto& state = processor.getEditorState();
                state.setProperty(EDITOR_HEIGHT_PROPERTY, 900, nullptr);
                state.setProperty(BAND_SECTION_HEIGHT_PROPERTY, 304, nullptr);
                state.setProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, toolbarShown, nullptr);
                state.setProperty(HIDE_SPECTROGRAM_PROPERTY, !spectrumShown, nullptr);
                state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, correlationShown, nullptr);
                ImageControlEditor editor(processor);
                auto* spectrum = dynamic_cast<juce::Button*>(editingControl(editor, "spectrogram-disclosure"));
                auto* correlation = dynamic_cast<juce::Button*>(editingControl(editor, "correlation-disclosure"));
                auto* settings = dynamic_cast<juce::Button*>(editingControl(editor, "display-settings"));
                ASSERT_NE(spectrum, nullptr);
                ASSERT_NE(correlation, nullptr);
                ASSERT_NE(settings, nullptr);
                for (const int width : {760, 939, 940, 1000, 1200}) {
                    editor.setSize(width, editor.getHeight());
                    EXPECT_TRUE(editor.getLocalBounds().contains(boundsInEditor(editor, *spectrum)));
                    EXPECT_TRUE(editor.getLocalBounds().contains(correlation->getBounds()));
                    EXPECT_TRUE(spectrum->isVisible());
                    EXPECT_TRUE(correlation->isVisible());
                    EXPECT_TRUE(spectrum->getWantsKeyboardFocus());
                    EXPECT_TRUE(correlation->getWantsKeyboardFocus());
                    EXPECT_EQ(spectrum->getToggleState(), spectrumShown);
                    EXPECT_EQ(correlation->getToggleState(), correlationShown);
                    const auto* strip = editingChild<BandStrip>(editor);
                    ASSERT_NE(strip, nullptr);
                    EXPECT_EQ(strip->getHeight(), 304);
                }
                spectrum->onClick();
                EXPECT_EQ(static_cast<bool>(state.getProperty(HIDE_SPECTROGRAM_PROPERTY)), spectrumShown);
                spectrum->onClick();
                EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_HEIGHT_PROPERTY)), 900);
                correlation->onClick();
                EXPECT_EQ(static_cast<bool>(state.getProperty(SHOW_BAND_CORRELATION_PROPERTY)), !correlationShown);
                correlation->onClick();
                EXPECT_EQ(static_cast<int>(state.getProperty(EDITOR_HEIGHT_PROPERTY)), 900);
                EXPECT_EQ(editingChild<BandStrip>(editor)->getHeight(), 304);
            }
        }
    }
}

/// Settings uses available below-toolbar space before introducing a scrollbar and stops at natural content height.
TEST(EditingWorkflow, SettingsExpandsToAvailableBottomBeforeScrolling)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* settings = dynamic_cast<juce::Button*>(editingControl(editor, "display-settings"));
    ASSERT_NE(settings, nullptr);
    settings->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    auto* panel = editingChild<SettingsPanel>(*callout);
    ASSERT_NE(panel, nullptr);
    auto* viewport = dynamic_cast<juce::Viewport*>(editingControl(*panel, "settings-viewport"));
    if (viewport == nullptr) {
        viewport = editingChild<juce::Viewport>(*panel);
    }
    ASSERT_NE(viewport, nullptr);
    for (const int height : {900, 600, 764, 1200, 600}) {
        editor.setSize(1000, height);
        const int available = height - settings->getBottom() - callout->getBorderSize() * 2;
        EXPECT_EQ(panel->getHeight(), std::min(available, panel->getNaturalHeight()));
        EXPECT_TRUE(editor.getLocalBounds().contains(boundsInEditor(editor, *callout)));
        EXPECT_EQ(viewport->getVerticalScrollBar().isVisible(), available < panel->getNaturalHeight());
    }
}

/// The minimum expanded editor still fits full-size strips and a usable spectrogram with both restore handles.
TEST(EditingWorkflow, MinimumHeightFitsAllOptionalRows)
{
    for (const bool toolbar : {false, true}) {
        for (const bool correlation : {false, true}) {
            ImageControlProcessor processor;
            auto& state = processor.getEditorState();
            state.setProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, toolbar, nullptr);
            state.setProperty(SHOW_BAND_CORRELATION_PROPERTY, correlation, nullptr);
            ImageControlEditor editor(processor);
            editor.setSize(760, 600);
            const auto* strip = editingChild<BandStrip>(editor);
            const auto* spectrum = editingChild<SpatialSpectrogramView>(editor);
            ASSERT_NE(strip, nullptr);
            ASSERT_NE(spectrum, nullptr);
            EXPECT_GE(strip->getHeight(), BAND_STRIP_MIN_HEIGHT);
            EXPECT_GE(spectrum->getHeight(), 160);
            EXPECT_TRUE(editor.getLocalBounds().contains(strip->getBounds()));
            EXPECT_TRUE(editor.getLocalBounds().contains(spectrum->getBounds()));
        }
    }
}

/// F1 enters the bounded Settings submenu without replacing the callout or adding another desktop window.
TEST(EditingWorkflow, SettingsToggleAndF1ShareNestedShortcutsCallout)
{
    ImageControlProcessor processor;
    processor.getEditorState().setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
    ImageControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* toolbar = editingChild<plugin_shared::ProcessingToolbar>(editor);
    auto* button = dynamic_cast<juce::Button*>(editingControl(editor, "display-settings"));
    ASSERT_NE(toolbar, nullptr);
    ASSERT_NE(button, nullptr);
    const auto& desktop = juce::Desktop::getInstance();
    const int desktopComponents = desktop.getNumComponents();
    button->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    // Windows opens the callout in its own window, so the native OpenGL window cannot cover it.
    const int calloutWindows = callout->isOnDesktop() ? 1 : 0;
    EXPECT_EQ(callout->isOnDesktop(), plugin_shared::OVERLAY_PLACEMENT == plugin_shared::OverlayPlacement::desktop);
    auto* settings = editingChild<SettingsPanel>(*callout);
    ASSERT_NE(settings, nullptr);
    // The callout draws with the editor's palette also as a desktop window, which has no parent to inherit it from.
    EXPECT_EQ(&callout->getLookAndFeel(), &editor.getLookAndFeel());
    EXPECT_EQ(&settings->getLookAndFeel(), &editor.getLookAndFeel());
    EXPECT_LE(settings->getHeight(), editor.getHeight() - 40);
    EXPECT_TRUE(editor.getLocalBounds().contains(boundsInEditor(editor, *callout)));
    EXPECT_EQ(editingControl(*settings, "displayControlsHelp"), nullptr);
    const juce::Component::SafePointer<juce::CallOutBox> safeCallout(callout);
    const auto calloutBounds = callout->getBounds();
    const auto panelBounds = settings->getBounds();
    auto* output = editingChild<plugin_shared::ControlSlider>(editor);
    ASSERT_NE(output, nullptr);
    EXPECT_TRUE(callout->canModalEventBeSentToComponent(button));
    EXPECT_FALSE(callout->canModalEventBeSentToComponent(output));
    auto* reference = editingControl(*settings, "keyboardShortcuts");
    auto* preferences = editingControl(*settings, "displaySettingsViewport");
    ASSERT_NE(reference, nullptr);
    ASSERT_NE(preferences, nullptr);
    EXPECT_FALSE(reference->isVisible());
    for (int activation = 0; activation < 2; ++activation) {
        EXPECT_TRUE(editor.keyPressed(juce::KeyPress(juce::KeyPress::F1Key)));
        EXPECT_EQ(settingsCallout(editor), callout);
        EXPECT_EQ(editingChild<SettingsPanel>(*callout), settings);
        EXPECT_TRUE(reference->isVisible());
        EXPECT_FALSE(preferences->isVisible());
        EXPECT_FALSE(reference->isOnDesktop());
        EXPECT_EQ(callout->getBounds(), calloutBounds);
        EXPECT_EQ(settings->getBounds(), panelBounds);
        EXPECT_EQ(desktop.getNumComponents(), desktopComponents + calloutWindows);
    }
    for (int index = 0; index < desktop.getNumComponents(); ++index) {
        EXPECT_NE(desktop.getComponent(index)->getComponentID(), "keyboard-shortcuts-window");
    }
    EXPECT_TRUE(settings->keyPressed(juce::KeyPress(juce::KeyPress::escapeKey)));
    EXPECT_EQ(settingsCallout(editor), callout);
    EXPECT_FALSE(reference->isVisible());
    EXPECT_TRUE(preferences->isVisible());
    EXPECT_FALSE(settings->keyPressed(juce::KeyPress(juce::KeyPress::escapeKey)));
    EXPECT_TRUE(callout->keyPressed(juce::KeyPress(juce::KeyPress::escapeKey)));
    pumpEditing(*toolbar, [&] { return safeCallout == nullptr; });
    EXPECT_EQ(settingsCallout(editor), nullptr);

    EXPECT_TRUE(editor.keyPressed(juce::KeyPress(juce::KeyPress::F1Key)));
    auto* first = settingsCallout(editor);
    ASSERT_NE(first, nullptr);
    auto* openedReference = editingControl(*first, "keyboardShortcuts");
    ASSERT_NE(openedReference, nullptr);
    EXPECT_TRUE(openedReference->isVisible());
    EXPECT_EQ(desktop.getNumComponents(), desktopComponents + calloutWindows);
    const juce::Component::SafePointer<juce::CallOutBox> safeFirst(first);
    // A rapid double activation cannot queue a replacement while dismissal is pending.
    button->onClick();
    button->onClick();
    pumpEditing(*toolbar, [&] { return safeFirst == nullptr; });
    EXPECT_EQ(settingsCallout(editor), nullptr);
}

/// A host that hides the editor, as when it switches plugin tabs, also closes Settings.
/// On Windows the callout is its own desktop window, which the editor's visibility would not otherwise hide.
TEST(EditingWorkflow, HidingTheEditorClosesSettings)
{
    ImageControlProcessor processor;
    processor.getEditorState().setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
    ImageControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* toolbar = editingChild<plugin_shared::ProcessingToolbar>(editor);
    auto* button = dynamic_cast<juce::Button*>(editingControl(editor, "display-settings"));
    ASSERT_NE(toolbar, nullptr);
    ASSERT_NE(button, nullptr);
    button->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    ASSERT_TRUE(callout->isShowing());
    const juce::Component::SafePointer<juce::CallOutBox> safeCallout(callout);
    editor.setVisible(false);
    pumpEditing(*toolbar, [&] { return safeCallout == nullptr; });
    EXPECT_EQ(settingsCallout(editor), nullptr);
}

/// Footer and Back navigation retain the same callout, preference scroll position, and unmodified sound.
TEST(EditingWorkflow, SettingsFooterAndBackPreserveOwnedCalloutAndPreferences)
{
    ImageControlProcessor processor;
    processor.getEditorState().setProperty(HIDE_SPECTROGRAM_PROPERTY, true, nullptr);
    ImageControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* button = dynamic_cast<juce::Button*>(editingControl(editor, "display-settings"));
    ASSERT_NE(button, nullptr);
    button->onClick();
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    auto* settings = editingChild<SettingsPanel>(*callout);
    auto* shortcuts = dynamic_cast<juce::Button*>(editingControl(*callout, "showKeyboardShortcuts"));
    auto* back = dynamic_cast<juce::Button*>(editingControl(*callout, "keyboardShortcutsBack"));
    auto* preferences = dynamic_cast<juce::Viewport*>(editingControl(*callout, "displaySettingsViewport"));
    auto* reference = editingControl(*callout, "keyboardShortcuts");
    ASSERT_NE(settings, nullptr);
    ASSERT_NE(shortcuts, nullptr);
    ASSERT_NE(back, nullptr);
    ASSERT_NE(preferences, nullptr);
    ASSERT_NE(reference, nullptr);
    preferences->setViewPosition(0, preferences->getViewedComponent()->getHeight());
    shortcuts->grabKeyboardFocus();
    const auto scrollPosition = preferences->getViewPositionY();
    ASSERT_GT(scrollPosition, 0);
    const auto settingsState = processor.getEditorState().createCopy();
    const auto sound = processor.getSoundSnapshot();
    const auto bounds = callout->getBounds();
    shortcuts->onClick();
    EXPECT_EQ(settingsCallout(editor), callout);
    EXPECT_TRUE(reference->isVisible());
    EXPECT_FALSE(preferences->isVisible());
    EXPECT_TRUE(back->hasKeyboardFocus(false));
    EXPECT_EQ(callout->getBounds(), bounds);
    back->onClick();
    EXPECT_EQ(settingsCallout(editor), callout);
    EXPECT_FALSE(reference->isVisible());
    EXPECT_TRUE(preferences->isVisible());
    EXPECT_EQ(preferences->getViewPositionY(), scrollPosition);
    EXPECT_TRUE(shortcuts->hasKeyboardFocus(false));
    EXPECT_EQ(callout->getBounds(), bounds);
    EXPECT_TRUE(processor.getEditorState().isEquivalentTo(settingsState));
    EXPECT_TRUE(sameProcessingState(processor.getSoundSnapshot(), sound));
    EXPECT_FALSE(processor.getHistory().canUndo());
}

/// Deferred dismissal does not take focus away from a control selected outside the settings callout.
TEST(EditingWorkflow, SettingsDismissalPreservesNewControlFocus)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* toolbar = editingChild<plugin_shared::ProcessingToolbar>(editor);
    ASSERT_NE(toolbar, nullptr);
    EXPECT_TRUE(editor.keyPressed(juce::KeyPress(',', juce::ModifierKeys::commandModifier, 0)));
    auto* callout = settingsCallout(editor);
    ASSERT_NE(callout, nullptr);
    const juce::Component::SafePointer<juce::CallOutBox> safeCallout(callout);
    auto* slider = editingChild<plugin_shared::ControlSlider>(editor);
    ASSERT_NE(slider, nullptr);
    const auto settled = juce::Time::getMillisecondCounterHiRes() + CALLOUT_SETTLE_MILLISECONDS;
    pumpEditing(*toolbar, [settled] { return juce::Time::getMillisecondCounterHiRes() >= settled; });
    ASSERT_NE(safeCallout, nullptr);
    callout->exitModalState(0);
    slider->grabKeyboardFocus();
    pumpEditing(*toolbar, [&] { return safeCallout == nullptr; });
    EXPECT_TRUE(slider->hasKeyboardFocus(true));
}

/// Closing Settings or its shortcuts submenu destroys editor-owned content before processor state disappears.
TEST(EditingWorkflow, OpenSettingsAndShortcutsTearDownSynchronouslyWithEditor)
{
    for (const bool submenu : {false, true}) {
        SCOPED_TRACE(submenu);
        juce::Component::SafePointer<juce::CallOutBox> callout;
        juce::Component::SafePointer<SettingsPanel> panel;
        juce::Component::SafePointer<juce::Component> reference;
        auto processor = std::make_unique<ImageControlProcessor>();
        auto editor = std::make_unique<ImageControlEditor>(*processor);
        plugin_shared::test::showOnDesktop(*editor);
        editor->setVisible(true);
        const auto key = submenu ? juce::KeyPress(juce::KeyPress::F1Key)
                                 : juce::KeyPress(',', juce::ModifierKeys::commandModifier, 0);
        EXPECT_TRUE(editor->keyPressed(key));
        callout = settingsCallout(*editor);
        ASSERT_NE(callout, nullptr);
        panel = editingChild<SettingsPanel>(*callout);
        ASSERT_NE(panel, nullptr);
        reference = editingControl(*panel, "keyboardShortcuts");
        ASSERT_NE(reference, nullptr);
        EXPECT_EQ(reference->isVisible(), submenu);
        editor.reset();
        EXPECT_EQ(callout, nullptr);
        EXPECT_EQ(panel, nullptr);
        EXPECT_EQ(reference, nullptr);
        processor = nullptr;
    }
    juce::ModalComponentManager::getInstance()->cancelAllModalComponents();
}

/// The shown spectrogram action belongs to the component
/// that owns the OpenGL context, so its native window never covers it,
/// and the restore handle of the hidden spectrogram returns to the editor with keyboard focus intact.
TEST(EditingWorkflow, SpectrogramDisclosureFollowsTheOpenGLSurface)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* view = editingChild<SpatialSpectrogramView>(editor);
    auto* spectrum = dynamic_cast<DisplayDisclosure*>(editingControl(editor, "spectrogram-disclosure"));
    ASSERT_NE(view, nullptr);
    ASSERT_NE(spectrum, nullptr);
    const juce::Component* shownParent = plugin_shared::OPENGL_SURFACE == plugin_shared::OpenGLSurface::spectrogram
        ? static_cast<const juce::Component*>(view)
        : static_cast<const juce::Component*>(&editor.getContent());
    EXPECT_EQ(spectrum->getParentComponent(), shownParent);
    spectrum->grabKeyboardFocus();
    ASSERT_TRUE(spectrum->hasKeyboardFocus(false));
    spectrum->onClick();
    EXPECT_EQ(spectrum->getParentComponent(), &editor.getContent());
    EXPECT_TRUE(spectrum->hasKeyboardFocus(false));
    EXPECT_TRUE(editor.getLocalBounds().contains(spectrum->getBounds()));
    spectrum->onClick();
    EXPECT_EQ(spectrum->getParentComponent(), shownParent);
    EXPECT_TRUE(spectrum->hasKeyboardFocus(false));
    // The restored handle returns to the padding above the plot.
    const float chevronCentre
        = static_cast<float>(boundsInEditor(editor, *spectrum).getY()) + spectrum->getIndicatorBounds().getCentreY();
    EXPECT_GT(chevronCentre, static_cast<float>(view->getY()));
    EXPECT_LT(chevronCentre, static_cast<float>(view->getY()) + view->getPlotBounds().getY());
}

/// A desktop overlay follows its target on screen in the target's own units, at the target's combined scale.
TEST(EditingWorkflow, DesktopOverlayGeometryFollowsTargetScale)
{
    juce::Component parent;
    juce::Component target;
    parent.setBounds(0, 0, 400, 300);
    parent.addAndMakeVisible(target);
    target.setBounds(30, 40, 100, 80);
    EXPECT_EQ(plugin_shared::desktopAreaFor(target, {5, 6, 20, 10}, 1.0F), juce::Rectangle<int>(35, 46, 20, 10));
    EXPECT_EQ(plugin_shared::desktopAreaFor(target, {5, 6, 20, 10}, 2.0F), juce::Rectangle<int>(18, 23, 20, 10));

    // Neither component has a window here, so only the target's transform sets the scale.
    const juce::Component window;
    EXPECT_FLOAT_EQ(plugin_shared::desktopScaleMatching(window, target), 1.0F);
    parent.setTransform(juce::AffineTransform::scale(1.5F));
    EXPECT_FLOAT_EQ(plugin_shared::desktopScaleMatching(window, target), 1.5F);
}
}  // namespace esgrove::image_control::test
