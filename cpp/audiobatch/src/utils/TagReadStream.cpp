/// Implementation of the read-only tag stream.
/// Recognizes the header of an ID3v2.3 tag as TagLib reads it, and corrects the size in the extended header after it.

#include "utils/TagReadStream.h"

#include "utils/AudioFormatUtils.h"

#include <cstddef>
#include <limits>

namespace audiobatch::utils
{
namespace
{
/// Size of an ID3v2 tag header, which TagLib reads in one block.
constexpr unsigned int ID3_HEADER_BYTES {10};
/// Position of the major version in the tag header.
constexpr int ID3_VERSION_POSITION {3};
/// Position of the flags in the tag header.
constexpr int ID3_FLAGS_POSITION {5};
/// Flag of a tag header that an extended header follows.
constexpr unsigned int ID3_EXTENDED_HEADER_FLAG {0x40};
/// Size of the size field that starts an extended header.
constexpr unsigned int EXTENDED_SIZE_BYTES {4};

/// Returns true for the header of an ID3v2.3 tag that an extended header follows.
bool announcesExtendedHeader(const TagLib::ByteVector& block)
{
    if (block.size() != ID3_HEADER_BYTES || !block.startsWith("ID3") || block[ID3_VERSION_POSITION] != 3) {
        return false;
    }
    const auto flags = static_cast<unsigned char>(block[ID3_FLAGS_POSITION]);
    return (flags & ID3_EXTENDED_HEADER_FLAG) != 0;
}
}  // namespace

/// Opens the file for reading only, since a writable open can change the native file status even without a change.
TagReadStream::TagReadStream(const juce::File& file) : FileStream(tagLibFileName(file.getFullPathName()), true) {}

/// Reads a block, counting the size field in the size of an extended ID3v2.3 header at its start.
TagLib::ByteVector TagReadStream::readBlock(const std::size_t length)
{
    const auto position = tell();
    auto block = FileStream::readBlock(length);
    if (position == extendedHeaderPosition && block.size() >= EXTENDED_SIZE_BYTES) {
        const auto size = block.toUInt(0U);
        if (size <= std::numeric_limits<unsigned int>::max() - EXTENDED_SIZE_BYTES) {
            block = TagLib::ByteVector::fromUInt(size + EXTENDED_SIZE_BYTES) + block.mid(EXTENDED_SIZE_BYTES);
        }
    }
    if (announcesExtendedHeader(block)) {
        extendedHeaderPosition = position + static_cast<TagLib::offset_t>(ID3_HEADER_BYTES);
    }
    return block;
}
}  // namespace audiobatch::utils
