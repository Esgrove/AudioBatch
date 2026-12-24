/// Opens audio files for TagLib to read their tags, without the right to change them.
/// It corrects one misreading of ID3v2.3 tags on the way, so every reader of tags opens its file through it.

#pragma once

#include <juce_core/juce_core.h>

#include <cstddef>
#include <tbytevector.h>
#include <tfilestream.h>

namespace audiobatch::utils
{
/// A read-only file stream that lets TagLib find the frames behind an extended ID3v2.3 header.
/// The size field of that header does not count its own four bytes, unlike the one of ID3v2.4.
/// TagLib treats both the same, so it would look for the first frame four bytes early and report an empty tag.
/// The stream hands out a size that counts them.
class TagReadStream final : public TagLib::FileStream
{
public:
    explicit TagReadStream(const juce::File& file);

    TagLib::ByteVector readBlock(std::size_t length) override;

private:
    /// Position of the extended header that follows the tag header read last, or -1 when it has none.
    TagLib::offset_t extendedHeaderPosition {-1};
};
}  // namespace audiobatch::utils
