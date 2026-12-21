/// Declares the range of the peak meters that both plugins' editors offer in their settings:
/// the editor state properties, the selectable ends, the defaults, and the rule that keeps the ends apart.

#pragma once

#include <juce_data_structures/juce_data_structures.h>

#include <array>

namespace esgrove::plugin_shared
{
/// Editor state property of the level at the top of the peak meters, in dBFS,
/// outside sound snapshots, A/B, presets, and undo.
constexpr auto METER_MAX_DB_PROPERTY {"meterMaxDb"};
/// Editor state property of the level at the bottom of the peak meters, in dBFS,
/// outside sound snapshots, A/B, presets, and undo.
constexpr auto METER_MIN_DB_PROPERTY {"meterMinDb"};
/// Distance between the ticks of the peak meter scale and between the selectable ends of the meters, in dB.
constexpr int PEAK_SCALE_TICK_DB {6};
/// Levels the top of the peak meters can show, in dBFS, from the lowest.
constexpr std::array<int, 7> METER_MAX_DB_CHOICES {-24, -18, -12, -6, 0, 6, 12};
/// Levels the bottom of the peak meters can show, in dBFS, from the lowest.
constexpr std::array<int, 7> METER_MIN_DB_CHOICES {-60, -54, -48, -42, -36, -30, -24};
/// Level at the top of the peak meters of a new instance, in dBFS.
constexpr int DEFAULT_METER_MAX_DB {6};
/// Level at the bottom of the peak meters of a new instance, in dBFS.
constexpr int DEFAULT_METER_MIN_DB {-48};
/// Smallest distance between the ends of the peak meters, in dB.
/// Selecting an end closer than this to the other one moves the other end.
constexpr int MIN_METER_SPAN_DB {12};

/// The levels at the two ends of the peak meters and their scale, in dBFS.
/// Both are multiples of PEAK_SCALE_TICK_DB within their choices, at least MIN_METER_SPAN_DB apart.
struct MeterRange final {
    [[nodiscard]] bool operator==(const MeterRange&) const = default;

    /// Level at the bottom of the meters, one of METER_MIN_DB_CHOICES.
    int minDb {DEFAULT_METER_MIN_DB};
    /// Level at the top of the meters, one of METER_MAX_DB_CHOICES.
    int maxDb {DEFAULT_METER_MAX_DB};
};

[[nodiscard]] MeterRange meterRangeSetting(const juce::ValueTree& editorState);
[[nodiscard]] MeterRange meterRangeWithMax(MeterRange range, double maxDb) noexcept;
[[nodiscard]] MeterRange meterRangeWithMin(MeterRange range, double minDb) noexcept;
[[nodiscard]] float peakMeterProportion(float decibels, MeterRange range) noexcept;
void storeMeterRange(juce::ValueTree& editorState, MeterRange range);
}  // namespace esgrove::plugin_shared
