/// Tests the audition controls of MSControlEditor through its real components:
/// the Listen segments, the Mono and Delta buttons with the Delta shortcut,
/// the Delta choice of Listen that hosts and older projects can hold, and the Solo button of every band row.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "tests/EditorTestSupport.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <cstddef>
#include <utility>

namespace esgrove::ms_control::test
{
namespace
{
/// Returns the plain value of the parameter with an id.
float plainValueOf(MSControlProcessor& processor, const juce::String& parameterId)
{
    return plainValue(*processor.getParameters().getParameter(parameterId));
}

/// Returns whether the switch parameter with an id is on.
bool isOn(MSControlProcessor& processor, const juce::String& parameterId)
{
    return plainValueOf(processor, parameterId) >= 0.5F;
}
}  // namespace

/// Listen is one group of three joined text buttons, Stereo, Mid, and Side,
/// which writes the parameter on a selection and follows the host.
TEST(Audition, ListenSegmentsSelectStereoMidOrSide)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    auto* listen = control<plugin_shared::RadioChoice>(editor, LISTEN_ID);
    ASSERT_NE(listen, nullptr);
    ASSERT_EQ(listen->optionCount(), 3U);
    const juce::StringArray names {"Stereo", "Mid", "Side"};
    for (std::size_t option = 0; option < 3; ++option) {
        SCOPED_TRACE(option);
        auto& segment = listen->option(option);
        EXPECT_NE(dynamic_cast<juce::TextButton*>(&segment), nullptr);
        EXPECT_EQ(segment.getButtonText(), names[static_cast<int>(option)]);
        EXPECT_EQ(segment.isConnectedOnLeft(), option > 0);
        EXPECT_EQ(segment.isConnectedOnRight(), option < 2);
        EXPECT_EQ(segment.getHeight(), listen->getHeight());
        if (option > 0) {
            EXPECT_EQ(segment.getX(), listen->option(option - 1).getRight());
        }
    }
    EXPECT_EQ(listen->option(0).getX(), 0);
    EXPECT_EQ(listen->option(2).getRight(), listen->getWidth());
    EXPECT_EQ(listen->selectedIndex(), 0U);

    listen->option(2).setToggleState(true, juce::sendNotificationSync);
    EXPECT_FLOAT_EQ(plainValueOf(processor, LISTEN_ID), static_cast<float>(Listen::side));
    setPlainValue(processor, LISTEN_ID, static_cast<float>(Listen::mid));
    EXPECT_EQ(listen->selectedIndex(), 1U);
    EXPECT_TRUE(listen->option(1).getToggleState());
    EXPECT_FALSE(listen->option(2).getToggleState());
}

/// Mono and Delta are separate toggling text buttons that write their parameters and follow the host.
/// Command D toggles Delta as one local edit, and a mono output dims Mono, which has nothing to fold there.
TEST(Audition, MonoAndDeltaButtonsToggleTheirParameters)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    for (const auto* switchId : {MONO_ID, DELTA_ID}) {
        SCOPED_TRACE(switchId);
        auto* button = control<juce::TextButton>(editor, switchId);
        ASSERT_NE(button, nullptr);
        EXPECT_TRUE(button->isVisible());
        EXPECT_FALSE(button->getToggleState());
        button->setToggleState(true, juce::sendNotificationSync);
        EXPECT_TRUE(isOn(processor, switchId));
        setPlainValue(processor, switchId, 0.0F);
        editor.refresh();
        EXPECT_FALSE(button->getToggleState());
    }
    EXPECT_FLOAT_EQ(plainValueOf(processor, LISTEN_ID), static_cast<float>(Listen::stereo));

    const juce::KeyPress deltaShortcut('d', juce::ModifierKeys::commandModifier, 0);
    ASSERT_TRUE(editor.keyPressed(deltaShortcut));
    editor.refresh();
    EXPECT_TRUE(isOn(processor, DELTA_ID));
    EXPECT_TRUE(control<juce::TextButton>(editor, DELTA_ID)->getToggleState());
    ASSERT_TRUE(editor.keyPressed(deltaShortcut));
    EXPECT_FALSE(isOn(processor, DELTA_ID));

    const auto dimmed = [&editor] {
        return static_cast<bool>(
            control<juce::Component>(editor, MONO_ID)->getProperties().getWithDefault(DIMMED_PROPERTY, false)
        );
    };
    EXPECT_FALSE(dimmed());
    juce::AudioProcessor::BusesLayout monoToMono;
    monoToMono.inputBuses.add(juce::AudioChannelSet::mono());
    monoToMono.outputBuses.add(juce::AudioChannelSet::mono());
    ASSERT_TRUE(processor.setBusesLayout(monoToMono));
    editor.refresh();
    EXPECT_TRUE(dimmed());
}

/// The Delta choice of the Listen parameter, which hosts and older projects can hold,
/// shows as what it plays: the Stereo segment with Delta lit, without writing any parameter.
/// Turning Delta off there, with the button or the shortcut, returns Listen to Stereo,
/// and selecting another segment leaves it too.
TEST(Audition, DeltaChoiceOfListenShowsAsStereoWithDelta)
{
    MSControlProcessor processor;
    setPlainValue(processor, LISTEN_ID, static_cast<float>(Listen::delta));
    MSControlEditor editor(processor);
    auto* listen = control<plugin_shared::RadioChoice>(editor, LISTEN_ID);
    auto* delta = control<juce::TextButton>(editor, DELTA_ID);
    ASSERT_NE(listen, nullptr);
    ASSERT_NE(delta, nullptr);
    const auto expectShownAsDelta = [&] {
        editor.refresh();
        EXPECT_EQ(listen->selectedIndex(), 0U);
        EXPECT_TRUE(listen->option(0).getToggleState());
        EXPECT_TRUE(delta->getToggleState());
        EXPECT_FLOAT_EQ(plainValueOf(processor, LISTEN_ID), static_cast<float>(Listen::delta));
        EXPECT_FALSE(isOn(processor, DELTA_ID));
    };
    const auto expectPlainStereo = [&] {
        editor.refresh();
        EXPECT_FLOAT_EQ(plainValueOf(processor, LISTEN_ID), static_cast<float>(Listen::stereo));
        EXPECT_FALSE(isOn(processor, DELTA_ID));
        EXPECT_FALSE(delta->getToggleState());
        EXPECT_EQ(listen->selectedIndex(), 0U);
    };
    expectShownAsDelta();

    delta->setToggleState(false, juce::sendNotificationSync);
    expectPlainStereo();

    setPlainValue(processor, LISTEN_ID, static_cast<float>(Listen::delta));
    expectShownAsDelta();
    ASSERT_TRUE(editor.keyPressed(juce::KeyPress('d', juce::ModifierKeys::commandModifier, 0)));
    expectPlainStereo();

    setPlainValue(processor, LISTEN_ID, static_cast<float>(Listen::delta));
    expectShownAsDelta();
    listen->option(1).setToggleState(true, juce::sendNotificationSync);
    editor.refresh();
    EXPECT_FLOAT_EQ(plainValueOf(processor, LISTEN_ID), static_cast<float>(Listen::mid));
    EXPECT_FALSE(delta->getToggleState());
}

/// Every band row has a Solo button with the headphone icon, named for its band,
/// shown with the row, inside the Bands card, which writes the band's solo parameter and follows the host.
TEST(Audition, BandRowsHaveSoloButtons)
{
    MSControlProcessor processor;
    MSControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    for (const int bands : {2, 3, 4}) {
        setPlainValue(processor, BAND_COUNT_ID, static_cast<float>(bands - 2));
        editor.refresh();
        const auto bandsCard = editor.getCards()[MAIN_CARD_COUNT];
        for (std::size_t band = 0; band < MAX_BANDS; ++band) {
            SCOPED_TRACE(juce::String(bands) + " bands, band " + juce::String(band + 1));
            const auto soloId = bandSoloParameterId(band);
            auto* solo = control<juce::DrawableButton>(editor, soloId);
            ASSERT_NE(solo, nullptr);
            EXPECT_EQ(solo->getTitle(), "Band " + juce::String(band + 1) + " Solo");
            const bool shown = std::cmp_less(band, bands);
            EXPECT_EQ(solo->isVisible(), shown);
            if (!shown) {
                continue;
            }
            EXPECT_TRUE(bandsCard.contains(solo->getBounds()));
            EXPECT_EQ(solo->getWidth(), solo->getHeight());
            const auto* trim = control<juce::Component>(editor, bandMidParameterId(band));
            EXPECT_LT(solo->getRight(), trim->getX());
            EXPECT_EQ(solo->getBounds().getCentreY(), trim->getBounds().getCentreY());
            auto* handler = solo->getAccessibilityHandler();
            ASSERT_NE(handler, nullptr);
            EXPECT_EQ(handler->getRole(), juce::AccessibilityRole::button);
            EXPECT_TRUE(handler->getCurrentState().isCheckable());

            EXPECT_FALSE(solo->getToggleState());
            solo->setToggleState(true, juce::sendNotificationSync);
            EXPECT_TRUE(isOn(processor, soloId));
            setPlainValue(processor, soloId, 0.0F);
            EXPECT_FALSE(solo->getToggleState());
        }
    }
}
}  // namespace esgrove::ms_control::test
