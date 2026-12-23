/// Implements the validation of the peak meter range and its place in the editor state.

#include "plugin-shared/ui/MeterRange.h"

#include <juce_data_structures/juce_data_structures.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>

namespace esgrove::plugin_shared
{
namespace
{
/// Returns the choice nearest to a level, the default for a level that is not a number.
template<std::size_t Count>
int nearestChoice(const std::array<int, Count>& choices, const double decibels, const int fallback) noexcept
{
    if (!std::isfinite(decibels)) {
        return fallback;
    }
    const double clamped
        = std::clamp(decibels, static_cast<double>(choices.front()), static_cast<double>(choices.back()));
    const auto steps = std::lround((clamped - static_cast<double>(choices.front())) / PEAK_SCALE_TICK_DB);
    return choices.front() + static_cast<int>(steps) * PEAK_SCALE_TICK_DB;
}

/// Reads one end of the meter range from the editor state, the default when it is missing.
double rangeEndSetting(const juce::ValueTree& editorState, const char* property, const int fallback)
{
    const auto& value = editorState.getProperty(property);
    return value.isVoid() ? static_cast<double>(fallback) : static_cast<double>(value);
}
}  // namespace

/// Returns the meter range an editor state holds, the default ends for missing ones.
/// Each end snaps to its nearest choice, a value that is not a number selects the default,
/// and the bottom moves down when it is closer than MIN_METER_SPAN_DB to the top,
/// so a hand-edited state never gives the meters an empty or inverted scale.
/// Reads the live editor state, so it runs on the message thread.
MeterRange meterRangeSetting(const juce::ValueTree& editorState)
{
    const int top = nearestChoice(
        METER_MAX_DB_CHOICES,
        rangeEndSetting(editorState, METER_MAX_DB_PROPERTY, DEFAULT_METER_MAX_DB),
        DEFAULT_METER_MAX_DB
    );
    const int bottom = nearestChoice(
        METER_MIN_DB_CHOICES,
        rangeEndSetting(editorState, METER_MIN_DB_PROPERTY, DEFAULT_METER_MIN_DB),
        DEFAULT_METER_MIN_DB
    );
    return {.minDb = std::min(bottom, top - MIN_METER_SPAN_DB), .maxDb = top};
}

/// Returns a range with its top at the choice nearest to a level, the current top for a level that is not a number.
/// The bottom moves down when the new top would be closer than MIN_METER_SPAN_DB to it.
MeterRange meterRangeWithMax(const MeterRange range, const double maxDb) noexcept
{
    const int top = nearestChoice(METER_MAX_DB_CHOICES, maxDb, range.maxDb);
    return {.minDb = std::min(range.minDb, top - MIN_METER_SPAN_DB), .maxDb = top};
}

/// Returns a range with its bottom at the choice nearest to a level,
/// the current bottom for a level that is not a number.
/// The top moves up when the new bottom would be closer than MIN_METER_SPAN_DB to it.
MeterRange meterRangeWithMin(const MeterRange range, const double minDb) noexcept
{
    const int bottom = nearestChoice(METER_MIN_DB_CHOICES, minDb, range.minDb);
    return {.minDb = bottom, .maxDb = std::max(range.maxDb, bottom + MIN_METER_SPAN_DB)};
}

/// Returns where a level sits along a meter, from 0 at the bottom of its range to 1 at its top, clamped.
float peakMeterProportion(const float decibels, const MeterRange range) noexcept
{
    const auto bottom = static_cast<float>(range.minDb);
    return std::clamp((decibels - bottom) / static_cast<float>(range.maxDb - range.minDb), 0.0F, 1.0F);
}

/// Writes both ends of a meter range to an editor state, on the message thread.
void storeMeterRange(juce::ValueTree& editorState, const MeterRange range)
{
    editorState.setProperty(METER_MIN_DB_PROPERTY, range.minDb, nullptr);
    editorState.setProperty(METER_MAX_DB_PROPERTY, range.maxDb, nullptr);
}
}  // namespace esgrove::plugin_shared
