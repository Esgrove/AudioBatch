/// Reads the descriptive chunks of an AIFF source, and copies them onto processed AIFF output.
/// An AIFF file names its audio, describes its markers and loops, and carries notes in chunks of its own,
/// separately from an ID3v2 tag.
/// Processing keeps the frame positions of the source, so the chunks stay valid and are copied byte for byte.
/// Tags and pictures are copied through metadata/AudioMetadata.h.

#pragma once

#include <juce_core/juce_core.h>

#include <optional>

namespace audiobatch::utils
{
[[nodiscard]] juce::StringArray readAiffAnnotations(juce::InputStream& source);
[[nodiscard]] std::optional<juce::MemoryBlock> readDescriptiveAiffChunks(juce::InputStream& source);
[[nodiscard]] bool copyAiffChunks(const juce::File& sourceFile, const juce::File& destinationFile);
}  // namespace audiobatch::utils
