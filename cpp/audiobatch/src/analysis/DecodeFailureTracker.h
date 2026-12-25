/// Shared rules for read failures while decoding an audio file block by block.
/// Declares DecodeFailureTracker, used by analysis, normalization, and plugin processing,
/// so a file that can be analyzed can also be rewritten, and no pass silently works on truncated audio.

#pragma once

#include "utils/StringFormat.h"

#include <JuceHeader.h>

namespace audiobatch
{
/// Tracks block read failures for one decode pass over a file.
/// A failed read in the final block is tolerated,
/// because MP3 files often report a length that overshoots the decodable audio.
/// Isolated failures elsewhere are tolerated too, because the built-in MP3 decoder can fail mid-stream on files
/// that other decoders handle fine.
/// A failed block keeps the samples a floating point decoder produced before the error and is silent otherwise,
/// as utils::readFloatSamples describes.
/// Several failures in a row mean the rest of the file cannot be decoded, and the pass must stop with an error.
/// The notice also covers the damage that the reader itself worked around:
/// sections it replaced with silence, and a file that ends well short of its stated length.
class DecodeFailureTracker
{
public:
    /// Creates a tracker for one pass over the whole stream of the reader, which must outlive the tracker.
    explicit DecodeFailureTracker(const juce::AudioFormatReader& audioReader) noexcept :
        reader(audioReader),
        totalSamples(audioReader.lengthInSamples)
    {}

    ~DecodeFailureTracker() = default;

    DecodeFailureTracker(const DecodeFailureTracker&) = delete;
    DecodeFailureTracker(DecodeFailureTracker&&) = delete;
    DecodeFailureTracker& operator=(const DecodeFailureTracker&) = delete;
    DecodeFailureTracker& operator=(DecodeFailureTracker&&) = delete;

    /// Returns the user-facing error after recordBlock returned false.
    [[nodiscard]] juce::String getErrorMessage() const
    {
        return utils::format("Audio decoding failed at sample {} of {}", stoppedAt, totalSamples);
    }

    /// Returns a user-facing notice about the tolerated failures of a completed pass,
    /// or an empty string when everything before the final block decoded and the audio is as long as the file states.
    /// A pass that writes output reports it, because the output may hold a short dropout or end early.
    [[nodiscard]] juce::String getNotice() const
    {
        juce::StringArray notices;

        if (const auto failures = failedBlocks + reader.damage.numSilencedSections; failures > 0) {
            const auto silenced = reader.damage.firstSilencedSample;
            const auto first = failedBlockPosition < 0 || (silenced >= 0 && silenced < failedBlockPosition)
                ? silenced
                : failedBlockPosition;
            notices.add(utils::format("{} audio section(s) failed to decode, first at sample {}", failures, first));
        }

        if (const auto stated = reader.damage.statedLengthInSamples; totalSamples + truncationTolerance() < stated) {
            notices.add(utils::format("The audio ended at sample {} of the {} the file states", totalSamples, stated));
        }

        return notices.joinIntoString(". ");
    }

    /// Returns the sample position of the first failed block before the final block, or -1 when there was none.
    [[nodiscard]] juce::int64 getFirstFailurePosition() const noexcept
    {
        return failedBlockPosition;
    }

    /// Returns the number of failed blocks before the final block.
    [[nodiscard]] int getFailedBlockCount() const noexcept
    {
        return failedBlocks;
    }

    /// Records the outcome of reading one block.
    /// Returns false when decoding must stop, after which getErrorMessage describes the failure.
    [[nodiscard]] bool recordBlock(
        const bool readSucceeded,
        const juce::int64 samplePosition,
        const int samplesInBlock
    ) noexcept
    {
        if (readSucceeded) {
            consecutiveFailures = 0;
            return true;
        }
        if (samplePosition + samplesInBlock >= totalSamples) {
            return true;
        }
        ++failedBlocks;
        ++consecutiveFailures;
        if (failedBlockPosition < 0) {
            failedBlockPosition = samplePosition;
        }
        if (consecutiveFailures >= MAXIMUM_CONSECUTIVE_FAILURES) {
            stoppedAt = samplePosition;
            return false;
        }
        return true;
    }

    /// Number of consecutive failed blocks, outside the final block, after which decoding stops.
    static constexpr int MAXIMUM_CONSECUTIVE_FAILURES {3};

private:
    /// Returns the number of samples that may be missing from the end of the audio without a notice.
    [[nodiscard]] juce::int64 truncationTolerance() const noexcept
    {
        return static_cast<juce::int64>(reader.sampleRate) / TRUNCATION_TOLERANCE_DIVISOR;
    }

    /// Missing audio up to a tenth of a second is not reported, since encoders and tags round the stated length.
    static constexpr juce::int64 TRUNCATION_TOLERANCE_DIVISOR {10};

    /// Reader of this pass, which records the damage that it worked around.
    const juce::AudioFormatReader& reader;
    /// Position of the first failed block before the final block, or -1 when there was none.
    juce::int64 failedBlockPosition {-1};
    /// Position of the block at which decoding gave up, or -1 while it goes on.
    juce::int64 stoppedAt {-1};
    /// Length of the decoded audio in samples, which locates the final block.
    juce::int64 totalSamples;
    /// Failed blocks in a row up to the last recorded block.
    int consecutiveFailures {0};
    /// Failed blocks before the final block.
    int failedBlocks {0};
};
}  // namespace audiobatch
