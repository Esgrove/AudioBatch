/// Stable Serato tag identifiers and read outcomes for independent per-kind caching.
/// TagReadResult holds either the owned value of a present tag as a TagValue variant or the status of a missing one.
/// Transient failures are separate from stable negative results.

#pragma once

#include "serato/SeratoOverview.h"

#include <juce_graphics/juce_graphics.h>

#include <algorithm>
#include <array>
#include <cstdint>
#include <expected>
#include <optional>
#include <utility>
#include <variant>
#include <vector>

namespace audiobatch::serato
{
/// Persisted kind identifiers remain stable when additional parsers are introduced.
/// Cache encoding writes explicit 32-bit integers independently of the in-memory enum size.
enum class TagKind : std::uint8_t {
    overview = 1,
    analysis = 2,
    autotags = 3,
    beatGrid = 4,
    markers = 5,
    trackInfo = 6,
};

/// Present carries owned data. Absent, unsupported and invalid are stable negative outcomes.
/// I/O failure and cancellation must not be cached as missing tags.
enum class ReadStatus : std::uint8_t {
    present = 1,
    absent = 2,
    unsupported = 3,
    invalid = 4,
    ioError = 5,
    cancelled = 6,
};

inline constexpr std::array ALL_TAG_KINDS {
    TagKind::overview,
    TagKind::analysis,
    TagKind::autotags,
    TagKind::beatGrid,
    TagKind::markers,
    TagKind::trackInfo,
};

/// Serato's analysis engine version, not the musical key of the track.
struct Analysis {
    /// Major version of the analysis engine.
    std::uint8_t majorVersion {0};
    /// Minor version of the analysis engine.
    std::uint8_t minorVersion {0};
};

/// Serato tempo and gain adjustments in beats per minute and decibels.
struct Autotags {
    // Keep the tempo and gain fields in the order used by aggregate tag values.
    /// Tempo that Serato detected, in beats per minute.
    double bpm {0};
    /// Gain that Serato's automatic gain applies, in decibels.
    double autoGain {0};
    /// Gain that the user set in Serato, in decibels.
    double gain {0};
};

/// A grid anchor in seconds. The final anchor has BPM instead of beats until the next anchor.
struct BeatGridMarker {
    // Preserve position, beat count, and terminal tempo order in aggregate grid anchors.
    /// Position of the anchor in the track, in seconds.
    double positionSeconds {0};
    /// Beats from this anchor to the next one, zero for the final anchor.
    std::uint32_t beatsUntilNext {0};
    /// Tempo from the final anchor on, empty for the other anchors.
    std::optional<double> bpm;
};

/// Owned ordered grid anchors, including the terminal BPM anchor.
struct BeatGrid {
    /// The anchors in track order.
    std::vector<BeatGridMarker> markers;
};

/// An owned hot cue with its original zero-based index and millisecond position.
struct CuePoint {
    // Preserve the position, slot, colour, label aggregate contract used by marker readers and clients.
    /// Position of the cue in the track, in milliseconds.
    std::uint32_t positionMilliseconds {0};
    /// Zero-based hot cue slot, which the number keys jump to.
    std::uint8_t index {0};
    /// Colour Serato shows the cue in.
    juce::Colour colour;
    /// Label of the cue, or empty when it has none.
    juce::String name;
};

/// An owned saved loop and its lock state.
struct Loop {
    // Preserve the source-record field order used by aggregate marker values.
    /// Signed start of the loop in milliseconds, retaining negative lead-in positions.
    std::int32_t startMilliseconds {0};
    /// End of the loop in the track, in milliseconds, never before its start.
    std::int32_t endMilliseconds {0};
    /// Zero-based saved loop slot.
    std::uint8_t index {0};
    /// Colour Serato shows the loop in.
    juce::Colour colour;
    /// True when the loop is locked against changes in Serato.
    bool locked {false};
    /// Label of the loop, or empty when it has none.
    juce::String name;
};

/// Marker records retain absent colour and BPM lock separately from explicit values.
struct Markers {
    // Preserve the cue, loop, colour, and lock order of aggregate marker values.
    /// The hot cues in the order the tag stores them.
    std::vector<CuePoint> cues;
    /// The saved loops in the order the tag stores them.
    std::vector<Loop> loops;
    /// Colour of the track in the Serato library, or empty when the tag has none.
    std::optional<juce::Colour> colour;
    /// Whether the beat grid is locked, or empty when the tag does not say.
    std::optional<bool> bpmLocked;
};

/// Standard BPM, INITIALKEY, ALBUM, GENRE, DATE, and COMMENT metadata, independent of Serato's analysis version.
struct TrackInfo {
    /// Returns true when no field is set.
    [[nodiscard]] bool isEmpty() const noexcept
    {
        return !bpm && key.isEmpty() && album.isEmpty() && genre.isEmpty() && year.isEmpty() && comment.isEmpty();
    }

    /// Album name.
    juce::String album;
    /// Comment, or the DESCRIPTION of a Vorbis comment that has no COMMENT.
    juce::String comment;
    /// Genre name.
    juce::String genre;
    /// Musical key from the INITIALKEY tag.
    juce::String key;
    /// Release year, or the date as written when it does not start with a year.
    juce::String year;

    /// Tempo from the BPM tag, in beats per minute.
    std::optional<double> bpm;
};

/// Owned independent tag values for delivery from a worker to the preview UI.
/// Each kind is empty when the file has no usable tag of it.
struct SeratoData {
    /// The version of the Serato analysis.
    std::optional<Analysis> analysis;
    /// The tempo and gains of the Serato Autotags tag.
    std::optional<Autotags> autotags;
    /// The beat grid anchors.
    std::optional<BeatGrid> beatGrid;
    /// The cues, loops, track colour, and grid lock.
    std::optional<Markers> markers;
    /// The overview waveform colours.
    std::optional<Overview> overview;
    /// The standard tempo, key, album, genre, year, and comment tags.
    std::optional<TrackInfo> trackInfo;
};

/// The owned value of one present tag, with the alternatives in the order of allTagKinds.
using TagValue = std::variant<Overview, Analysis, Autotags, BeatGrid, Markers, TrackInfo>;

static_assert(std::variant_size_v<TagValue> == ALL_TAG_KINDS.size());

/// Returns the kind of tag a value belongs to.
[[nodiscard]] constexpr TagKind kindOf(const TagValue& value) noexcept
{
    return ALL_TAG_KINDS[value.index()];
}

/// Reports one requested kind, with the owned value of a present tag or the status that explains why there is none.
struct TagReadResult {
    /// Returns the result of a kind without a value, which must not have the status ReadStatus::present.
    [[nodiscard]] static TagReadResult missing(const TagKind tagKind, const ReadStatus status)
    {
        jassert(status != ReadStatus::present);
        return {.kind = tagKind, .value = std::unexpected(status)};
    }

    /// Returns the result of a present tag, whose kind follows from the value.
    [[nodiscard]] static TagReadResult present(TagValue tagValue)
    {
        const auto tagKind = kindOf(tagValue);
        return {.kind = tagKind, .value = std::move(tagValue)};
    }

    /// Returns ReadStatus::present for a tag with a value, otherwise the reason it has none.
    [[nodiscard]] ReadStatus status() const noexcept
    {
        return value.has_value() ? ReadStatus::present : value.error();
    }

    /// The kind that was requested.
    TagKind kind {TagKind::overview};
    /// The value of a present tag, which matches the kind, or the status of a missing one.
    std::expected<TagValue, ReadStatus> value {std::unexpected(ReadStatus::absent)};
};

/// Version of the cached track information rules.
/// Version 2 added the album, genre, year, and comment.
/// Version 3 reads every TagLib format and adds the KEY and YEAR fallbacks.
/// Version 4 reads AIFF annotations, broadcast wave files, and tags with an extended ID3v2.3 header.
/// Earlier outcomes are read again.
inline constexpr std::uint32_t TRACK_INFO_PARSER_VERSION {4};

/// Reports the independent numeric cache schema version for a supported kind.
/// Version two reparses native FLAC extraction failures
/// and preserves signed loops and exact Markers2 record exhaustion.
[[nodiscard]] constexpr std::uint32_t parserVersion(const TagKind kind)
{
    if (kind == TagKind::overview) {
        return OVERVIEW_PARSER_VERSION;
    }
    return kind == TagKind::trackInfo ? TRACK_INFO_PARSER_VERSION : 2;
}

/// Rejects unrecognized persisted kind identifiers.
[[nodiscard]] constexpr bool supportsTagKind(TagKind kind)
{
    return std::ranges::any_of(ALL_TAG_KINDS, [kind](const auto supported) { return kind == supported; });
}
}  // namespace audiobatch::serato
