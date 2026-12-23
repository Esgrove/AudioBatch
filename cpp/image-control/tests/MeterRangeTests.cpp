/// Tests the configurable range of the peak meters:
/// the validation of the saved ends and the rule that keeps them apart, the meter and scale
/// that draw a range, and the ImageControl editor, Settings panel, and saved state that hold it.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/ui/MeterRange.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "plugin-shared/ui/Theme.h"
#include "tests/ControlLayoutTestSupport.h"
#include "tests/MeterDisplayTestSupport.h"
#include "ui/SettingsPanel.h"

#include <gtest/gtest.h>

#include <juce_audio_basics/juce_audio_basics.h>
#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>
#include <juce_data_structures/juce_data_structures.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <algorithm>
#include <cmath>
#include <limits>
#include <ranges>
#include <rapidcheck.h>
#include <vector>

namespace esgrove::image_control::test
{
using plugin_shared::MeterRange;

namespace
{
/// The peak meters and the scale that one layout of the full-band panel shows.
struct PanelMeters final {
    /// Mid peak meter.
    plugin_shared::PeakMeter* mid {nullptr};
    /// Side peak meter.
    plugin_shared::PeakMeter* side {nullptr};
    /// Scale the two meters share.
    plugin_shared::PeakMeterScale* scale {nullptr};
};

/// Returns every range the two settings can select together.
std::vector<MeterRange> permittedRanges()
{
    std::vector<MeterRange> ranges;
    for (const int minDb : plugin_shared::METER_MIN_DB_CHOICES) {
        for (const int maxDb : plugin_shared::METER_MAX_DB_CHOICES) {
            if (maxDb - minDb >= plugin_shared::MIN_METER_SPAN_DB) {
                ranges.push_back({.minDb = minDb, .maxDb = maxDb});
            }
        }
    }
    return ranges;
}

/// Returns whether a range has both ends among their choices and at least the smallest span between them.
bool isPermitted(const MeterRange range)
{
    return std::ranges::contains(plugin_shared::METER_MIN_DB_CHOICES, range.minDb)
        && std::ranges::contains(plugin_shared::METER_MAX_DB_CHOICES, range.maxDb)
        && range.maxDb - range.minDb >= plugin_shared::MIN_METER_SPAN_DB;
}

/// Generates any double, including the values that are not numbers.
rc::Gen<double> anyLevel()
{
    return rc::gen::oneOf(
        rc::gen::arbitrary<double>(),
        rc::gen::map(rc::gen::inRange(-900, 300), [](const int tenths) { return static_cast<double>(tenths) * 0.1; }),
        rc::gen::element(
            std::numeric_limits<double>::quiet_NaN(),
            std::numeric_limits<double>::infinity(),
            -std::numeric_limits<double>::infinity()
        )
    );
}

/// Returns whether a component and every parent up to a root are visible, without needing a desktop peer.
bool isShownIn(const juce::Component& component, const juce::Component& root)
{
    for (const auto* current = &component; current != nullptr && current != &root;
         current = current->getParentComponent())
    {
        if (!current->isVisible()) {
            return false;
        }
    }
    return true;
}

/// Finds the shown peak meters and their scale in an editor, those of the open full-band panel or of its rail.
PanelMeters shownMeters(juce::Component& editor)
{
    PanelMeters meters;
    std::vector<juce::Component*> pending {&editor};
    while (!pending.empty()) {
        auto* component = pending.back();
        pending.pop_back();
        for (auto* child : component->getChildren()) {
            pending.push_back(child);
        }
        if (!isShownIn(*component, editor)) {
            continue;
        }
        if (auto* meter = dynamic_cast<plugin_shared::PeakMeter*>(component)) {
            (meter->caption() == "M" ? meters.mid : meters.side) = meter;
        } else if (auto* scale = dynamic_cast<plugin_shared::PeakMeterScale*>(component)) {
            meters.scale = scale;
        }
    }
    return meters;
}
}  // namespace

/// A new or older state without the settings shows the range the meters always had,
/// and saved ends snap to their choices with the bottom giving way to the top.
TEST(MeterRange, SettingValidatesSavedEnds)
{
    juce::ValueTree state("EditorState");
    EXPECT_EQ(plugin_shared::meterRangeSetting(state), (MeterRange {.minDb = -48, .maxDb = 6}));
    const auto setting = [&state](const juce::var& minDb, const juce::var& maxDb) {
        state.setProperty(plugin_shared::METER_MIN_DB_PROPERTY, minDb, nullptr);
        state.setProperty(plugin_shared::METER_MAX_DB_PROPERTY, maxDb, nullptr);
        return plugin_shared::meterRangeSetting(state);
    };
    for (const auto range : permittedRanges()) {
        EXPECT_EQ(setting(range.minDb, range.maxDb), range);
        plugin_shared::storeMeterRange(state, range);
        EXPECT_EQ(plugin_shared::meterRangeSetting(state), range);
    }
    EXPECT_EQ(setting(-60, 12), (MeterRange {.minDb = -60, .maxDb = 12}));
    EXPECT_EQ(setting(-100, 40), (MeterRange {.minDb = -60, .maxDb = 12}));
    EXPECT_EQ(setting(-24, -24), (MeterRange {.minDb = -36, .maxDb = -24}));
    EXPECT_EQ(setting(-24, -18), (MeterRange {.minDb = -30, .maxDb = -18}));
    EXPECT_EQ(setting(-45.2, 4.0), (MeterRange {.minDb = -48, .maxDb = 6}));
    EXPECT_EQ(setting("-36", "0"), (MeterRange {.minDb = -36, .maxDb = 0}));
    const double notANumber = std::numeric_limits<double>::quiet_NaN();
    EXPECT_EQ(setting(notANumber, notANumber), (MeterRange {.minDb = -48, .maxDb = 6}));
}

/// Selecting an end moves the other one only when the two would be closer than the smallest span.
TEST(MeterRange, SelectingAnEndPushesTheOtherOnlyWhenNeeded)
{
    const MeterRange defaults;
    EXPECT_EQ(plugin_shared::meterRangeWithMax(defaults, 12.0), (MeterRange {.minDb = -48, .maxDb = 12}));
    EXPECT_EQ(plugin_shared::meterRangeWithMax(defaults, -24.0), (MeterRange {.minDb = -48, .maxDb = -24}));
    EXPECT_EQ(plugin_shared::meterRangeWithMin(defaults, -24.0), (MeterRange {.minDb = -24, .maxDb = 6}));
    const MeterRange low {.minDb = -30, .maxDb = -12};
    EXPECT_EQ(plugin_shared::meterRangeWithMax(low, -24.0), (MeterRange {.minDb = -36, .maxDb = -24}));
    EXPECT_EQ(plugin_shared::meterRangeWithMin(low, -24.0), (MeterRange {.minDb = -24, .maxDb = -12}));
    const MeterRange narrow {.minDb = -36, .maxDb = -24};
    EXPECT_EQ(plugin_shared::meterRangeWithMin(narrow, -24.0), (MeterRange {.minDb = -24, .maxDb = -12}));
    const double notANumber = std::numeric_limits<double>::quiet_NaN();
    EXPECT_EQ(plugin_shared::meterRangeWithMax(low, notANumber), low);
    EXPECT_EQ(plugin_shared::meterRangeWithMin(low, notANumber), low);
}

/// Any saved values and any selection give a permitted range,
/// and a selected end lands on the choice nearest to the requested level.
TEST(MeterRangeProperties, AnyValuesGiveAPermittedRange)
{
    EXPECT_TRUE(rc::check([] {
        juce::ValueTree state("EditorState");
        state.setProperty(plugin_shared::METER_MIN_DB_PROPERTY, *anyLevel(), nullptr);
        state.setProperty(plugin_shared::METER_MAX_DB_PROPERTY, *anyLevel(), nullptr);
        const auto range = plugin_shared::meterRangeSetting(state);
        RC_ASSERT(isPermitted(range));
        plugin_shared::storeMeterRange(state, range);
        RC_ASSERT(plugin_shared::meterRangeSetting(state) == range);
    }));
    EXPECT_TRUE(rc::check([] {
        const auto ranges = permittedRanges();
        const auto range = *rc::gen::elementOf(ranges);
        const double level = *anyLevel();
        const auto top = plugin_shared::meterRangeWithMax(range, level);
        const auto bottom = plugin_shared::meterRangeWithMin(range, level);
        RC_ASSERT(isPermitted(top));
        RC_ASSERT(isPermitted(bottom));
        // The other end moves only away from the selected one.
        RC_ASSERT(top.minDb <= range.minDb);
        RC_ASSERT(bottom.maxDb >= range.maxDb);
        if (std::isfinite(level)) {
            const double highest = plugin_shared::METER_MAX_DB_CHOICES.back();
            const double lowest = plugin_shared::METER_MIN_DB_CHOICES.front();
            const double half = plugin_shared::PEAK_SCALE_TICK_DB * 0.5;
            RC_ASSERT(std::abs(top.maxDb - std::clamp(level, -24.0, highest)) <= half);
            RC_ASSERT(std::abs(bottom.minDb - std::clamp(level, lowest, -24.0)) <= half);
        } else {
            RC_ASSERT(top == range);
            RC_ASSERT(bottom == range);
        }
    }));
}

/// A level sits at 0 at the bottom of the range and 1 at its top, in between in order, and clamps outside.
TEST(MeterRange, ProportionSpansTheRange)
{
    for (const auto range : permittedRanges()) {
        EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(static_cast<float>(range.minDb), range), 0.0F);
        EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(static_cast<float>(range.maxDb), range), 1.0F);
        EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(-200.0F, range), 0.0F);
        EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(100.0F, range), 1.0F);
        EXPECT_FLOAT_EQ(plugin_shared::peakMeterProportion(-std::numeric_limits<float>::infinity(), range), 0.0F);
        float previous = 0.0F;
        for (int level = range.minDb + 1; level <= range.maxDb; ++level) {
            const float proportion = plugin_shared::peakMeterProportion(static_cast<float>(level), range);
            EXPECT_GT(proportion, previous) << level;
            previous = proportion;
        }
    }
}

/// The scale numbers every tick of its range once, 0 dBFS and both ends first,
/// and the default range keeps the order the fixed scale had.
TEST(MeterRange, ScaleNumbersEveryTickOfItsRange)
{
    EXPECT_EQ(
        plugin_shared::peakScaleLabelPriority({}), (std::vector<int> {0, -48, 6, -24, -12, -36, -6, -18, -30, -42})
    );
    for (const auto range : permittedRanges()) {
        const auto labels = plugin_shared::peakScaleLabelPriority(range);
        std::vector<int> ticks;
        for (int level = range.minDb; level <= range.maxDb; level += plugin_shared::PEAK_SCALE_TICK_DB) {
            ticks.push_back(level);
        }
        auto sorted = labels;
        std::ranges::sort(sorted);
        EXPECT_EQ(sorted, ticks) << range.minDb << " to " << range.maxDb;
        const bool holdsZero = range.maxDb >= 0;
        EXPECT_EQ(labels.front(), holdsZero ? 0 : range.minDb);
        const auto leading = labels | std::views::take(holdsZero && range.maxDb > 0 ? 3 : 2);
        EXPECT_TRUE(std::ranges::contains(leading, range.minDb));
        EXPECT_TRUE(std::ranges::contains(leading, range.maxDb));

        // A scale with room shows both ends, and a short one drops numbers instead of overlapping them.
        plugin_shared::PeakMeterScale scale;
        scale.setMeterRange(range);
        EXPECT_EQ(scale.meterRange(), range);
        scale.setSize(240, 14);
        // A horizontal scale keeps the tick of every level above its numbers.
        EXPECT_EQ(scale.ticks().size(), ticks.size());
        const auto wide = scale.labelledDecibels();
        EXPECT_TRUE(std::ranges::contains(wide, static_cast<float>(range.minDb)));
        EXPECT_TRUE(std::ranges::contains(wide, static_cast<float>(range.maxDb)));
        scale.setSize(40, 14);
        EXPECT_LE(scale.labelledDecibels().size(), wide.size());
        EXPECT_GE(scale.labelledDecibels().size(), 1U);
    }
}

/// Changing the range keeps the measured level, hold, and held peak,
/// and a falling bar goes silent once it passes the bottom of its own range.
TEST(MeterRange, MeterKeepsItsLevelsAndGoesSilentBelowItsRange)
{
    plugin_shared::PeakMeter meter("Mid", plugin_shared::ColourRole::accent, true);
    meter.setSize(160, 14);
    EXPECT_EQ(meter.meterRange(), MeterRange {});
    const float peak = juce::Decibels::decibelsToGain(-20.0F);
    meter.push(peak, 0.0);
    const MeterRange narrow {.minDb = -24, .maxDb = 0};
    meter.setMeterRange(narrow);
    EXPECT_EQ(meter.meterRange(), narrow);
    EXPECT_NEAR(meter.levelDecibels(), -20.0F, 1.0e-3F);
    EXPECT_NEAR(meter.holdDecibels(), -20.0F, 1.0e-3F);
    ASSERT_TRUE(meter.heldPeakDecibels().has_value());
    EXPECT_NEAR(meter.heldPeakDecibels().value_or(0.0F), -20.0F, 1.0e-3F);

    // A quarter of a second of release takes the bar 6 dB down, past -24 dBFS.
    meter.push(0.0F, 0.25);
    EXPECT_FALSE(std::isfinite(meter.levelDecibels()));

    plugin_shared::PeakMeter wide("Mid", plugin_shared::ColourRole::accent, true);
    wide.setMeterRange({.minDb = -60, .maxDb = 0});
    wide.push(peak, 0.0);
    wide.push(0.0F, 0.25);
    EXPECT_NEAR(wide.levelDecibels(), -26.0F, 1.0e-3F);

    // Every range paints, including the ones that end below 0 dBFS.
    for (const auto range : permittedRanges()) {
        meter.setMeterRange(range);
        meter.push(1.5F, 0.0);
        const auto snapshot = meter.createComponentSnapshot(meter.getLocalBounds());
        EXPECT_EQ(snapshot.getWidth(), 160);
    }
}

/// The editor shows the saved range on the rail and on the open panel,
/// and follows a change of either end at the next refresh.
TEST(MeterRange, EditorMetersFollowTheSetting)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    EXPECT_EQ(plugin_shared::meterRangeSetting(state), MeterRange {});
    const MeterRange saved {.minDb = -36, .maxDb = 0};
    plugin_shared::storeMeterRange(state, saved);
    ImageControlEditor editor(processor);
    MeterDisplayTestAccess access(editor);
    access.disableDisplayCallbacks();
    for (const bool open : {false, true}) {
        state.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, open, nullptr);
        for (const auto range :
             {saved, MeterRange {.minDb = -60, .maxDb = 12}, MeterRange {.minDb = -36, .maxDb = -24}})
        {
            plugin_shared::storeMeterRange(state, range);
            access.refresh(0.0);
            const auto meters = shownMeters(editor);
            ASSERT_NE(meters.mid, nullptr);
            ASSERT_NE(meters.side, nullptr);
            ASSERT_NE(meters.scale, nullptr);
            EXPECT_EQ(meters.mid->meterRange(), range);
            EXPECT_EQ(meters.side->meterRange(), range);
            EXPECT_EQ(meters.scale->meterRange(), range);
        }
    }
}

/// The two Settings choices show the range, write a selection to the editor state,
/// and show the end that a selection pushed.
TEST(MeterRange, SettingsChoicesSelectAndShowTheRange)
{
    ImageControlProcessor processor;
    auto& state = processor.getEditorState();
    SettingsPanel settings(processor.getParameters(), processor.getHistory(), state);
    auto* bottom = settingsControl<juce::ComboBox>(settings, plugin_shared::METER_MIN_DB_PROPERTY);
    auto* top = settingsControl<juce::ComboBox>(settings, plugin_shared::METER_MAX_DB_PROPERTY);
    ASSERT_NE(bottom, nullptr);
    ASSERT_NE(top, nullptr);
    EXPECT_EQ(bottom->getTitle(), "Meter range bottom");
    EXPECT_EQ(top->getTitle(), "Meter range top");
    EXPECT_EQ(bottom->getNumItems(), static_cast<int>(plugin_shared::METER_MIN_DB_CHOICES.size()));
    EXPECT_EQ(top->getNumItems(), static_cast<int>(plugin_shared::METER_MAX_DB_CHOICES.size()));
    EXPECT_EQ(bottom->getText(), "-48 dB");
    EXPECT_EQ(top->getText(), "+6 dB");
    EXPECT_FALSE(bottom->getBounds().intersects(top->getBounds()));
    EXPECT_EQ(bottom->getY(), top->getY());
    EXPECT_LT(bottom->getRight(), top->getX());

    top->setSelectedItemIndex(0, juce::sendNotificationSync);
    EXPECT_EQ(plugin_shared::meterRangeSetting(state), (MeterRange {.minDb = -48, .maxDb = -24}));
    EXPECT_EQ(top->getText(), "-24 dB");
    bottom->setSelectedItemIndex(bottom->getNumItems() - 1, juce::sendNotificationSync);
    EXPECT_EQ(plugin_shared::meterRangeSetting(state), (MeterRange {.minDb = -24, .maxDb = -12}));
    EXPECT_EQ(bottom->getText(), "-24 dB");
    EXPECT_EQ(top->getText(), "-12 dB");
    top->setSelectedItemIndex(0, juce::sendNotificationSync);
    EXPECT_EQ(plugin_shared::meterRangeSetting(state), (MeterRange {.minDb = -36, .maxDb = -24}));
    EXPECT_EQ(bottom->getText(), "-36 dB");

    plugin_shared::storeMeterRange(state, {.minDb = -60, .maxDb = 12});
    EXPECT_EQ(bottom->getText(), "-60 dB");
    EXPECT_EQ(top->getText(), "+12 dB");
    // The appearance reset leaves the range alone, as it leaves the editor scale.
    settings.resetDisplayAppearance();
    EXPECT_EQ(plugin_shared::meterRangeSetting(state), (MeterRange {.minDb = -60, .maxDb = 12}));
}

/// The range is saved with the host state, and a state saved without it restores the default range.
TEST(MeterRange, HostStateKeepsTheRangeAndOlderStatesGetTheDefault)
{
    ImageControlProcessor source;
    const MeterRange chosen {.minDb = -30, .maxDb = 12};
    plugin_shared::storeMeterRange(source.getEditorState(), chosen);
    juce::MemoryBlock saved;
    source.getStateInformation(saved);
    ImageControlProcessor restored;
    restored.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(plugin_shared::meterRangeSetting(restored.getEditorState()), chosen);

    const auto xml = juce::AudioProcessor::getXmlFromBinary(saved.getData(), static_cast<int>(saved.getSize()));
    ASSERT_NE(xml, nullptr);
    auto* editorState = xml->getChildByName("EditorState");
    ASSERT_NE(editorState, nullptr);
    editorState->removeAttribute(plugin_shared::METER_MIN_DB_PROPERTY);
    editorState->removeAttribute(plugin_shared::METER_MAX_DB_PROPERTY);
    juce::AudioProcessor::copyXmlToBinary(*xml, saved);
    ImageControlProcessor older;
    plugin_shared::storeMeterRange(older.getEditorState(), chosen);
    older.setStateInformation(saved.getData(), static_cast<int>(saved.getSize()));
    EXPECT_EQ(plugin_shared::meterRangeSetting(older.getEditorState()), MeterRange {});
}
}  // namespace esgrove::image_control::test
