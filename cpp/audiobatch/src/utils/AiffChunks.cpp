/// Implementation of the AIFF chunk reading and copy.
/// Walks the chunks of the source within its FORM chunk, collects the ones that describe the audio,
/// and appends them to the finished output, whose FORM size then covers them.

#include "utils/AiffChunks.h"

#include "utils/Log.h"
#include <string_view>

#include <algorithm>
#include <array>
#include <concepts>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <utility>

namespace audiobatch::utils
{
namespace
{
/// Id of a chunk or a form type.
using ChunkId = std::array<char, 4>;

/// Chunks that are copied: the name, author, copyright, annotations, markers, comments, and instrument settings.
/// Chunks of applications, such as APPL, describe data only their application understands and are left out.
constexpr std::array<std::string_view, 7> DESCRIPTIVE_CHUNKS {"NAME", "AUTH", "(c) ", "ANNO", "MARK", "COMT", "INST"};
/// Size of the id and the length field in front of every chunk body.
constexpr juce::int64 CHUNK_HEADER_BYTES {8};
/// Size of the FORM header and its form type, which the first chunk follows.
constexpr juce::int64 FORM_HEADER_BYTES {12};
/// Position of the FORM size.
constexpr juce::int64 FORM_SIZE_POSITION {4};
/// Id of the chunks that hold notes on the audio.
constexpr std::string_view ANNOTATION_CHUNK {"ANNO"};
/// Most bytes of one annotation that are read, the limit of the other text fields.
constexpr juce::int64 MAXIMUM_ANNOTATION_BYTES {32'768};
/// Most bytes that are copied, shared with the Rust application, so a damaged source cannot fill the memory.
constexpr juce::int64 MAXIMUM_COPIED_BYTES {juce::int64 {16} * 1024 * 1024};

/// The id and the body size of one chunk.
struct ChunkHeader {
    /// Four character id.
    ChunkId identifier;
    /// Size of the body, without the padding of an odd one.
    std::uint32_t bodyBytes;

    /// Returns the id as text.
    [[nodiscard]] std::string_view name() const noexcept
    {
        return {identifier.data(), identifier.size()};
    }
};

/// Reads a four character id at the current position, or nothing when the stream ends or fails.
std::optional<ChunkId> readChunkId(juce::InputStream& stream)
{
    ChunkId identifier {};
    if (stream.read(identifier.data(), static_cast<int>(identifier.size())) != static_cast<int>(identifier.size())) {
        return std::nullopt;
    }
    return identifier;
}

/// Reads the header of the chunk at the position, or nothing when the stream ends or fails.
std::optional<ChunkHeader> readChunkHeader(juce::InputStream& stream, const juce::int64 position)
{
    if (!stream.setPosition(position)) {
        return std::nullopt;
    }
    const auto identifier = readChunkId(stream);
    std::array<std::uint8_t, sizeof(std::uint32_t)> size {};
    if (!identifier || stream.read(size.data(), static_cast<int>(size.size())) != static_cast<int>(size.size())) {
        return std::nullopt;
    }
    return ChunkHeader {.identifier = *identifier, .bodyBytes = juce::ByteOrder::bigEndianInt(size.data())};
}

/// Returns the position where the FORM chunk of an AIFF or AIFF-C stream ends, or nothing for another format.
std::optional<juce::int64> readFormEnd(juce::InputStream& stream)
{
    const auto header = readChunkHeader(stream, 0);
    const auto formType = header ? readChunkId(stream) : std::nullopt;
    if (!formType || header->name() != "FORM") {
        return std::nullopt;
    }
    const std::string_view type {formType->data(), formType->size()};
    if (type != "AIFF" && type != "AIFC") {
        return std::nullopt;
    }
    return CHUNK_HEADER_BYTES + static_cast<juce::int64>(header->bodyBytes);
}

/// Calls the visitor with every chunk that lies within an AIFF or AIFF-C stream, positioned at its body.
/// There are none in another file format, and a chunk that runs past the end of the file ends the walk.
/// Returns false when the stream cannot be read, or when the visitor returns false.
template<std::predicate<const ChunkHeader&> Visitor>
bool visitAiffChunks(juce::InputStream& source, const Visitor& visitor)
{
    const auto length = source.getTotalLength();
    const auto formEnd = length < FORM_HEADER_BYTES ? std::nullopt : readFormEnd(source);
    if (!formEnd) {
        return true;
    }
    const auto end = std::min(*formEnd, length);
    auto position = FORM_HEADER_BYTES;
    while (position + CHUNK_HEADER_BYTES <= end) {
        const auto header = readChunkHeader(source, position);
        if (!header) {
            return false;
        }
        const auto bodyBytes = static_cast<juce::int64>(header->bodyBytes);
        const auto bodyEnd = position + CHUNK_HEADER_BYTES + bodyBytes;
        if (bodyEnd > end) {
            break;
        }
        if (!visitor(*header)) {
            return false;
        }
        position = bodyEnd + (bodyBytes % 2);
    }
    return true;
}

/// Decodes the text of a chunk, which should be ASCII, as UTF-8, or as Latin-1 when it is not valid UTF-8.
juce::String decodeChunkText(const std::string& text)
{
    const auto size = static_cast<int>(text.size());
    if (juce::CharPointer_UTF8::isValidString(text.data(), size)) {
        return juce::String::fromUTF8(text.data(), size);
    }
    juce::String decoded;
    for (const auto character : text) {
        decoded += static_cast<juce::juce_wchar>(static_cast<unsigned char>(character));
    }
    return decoded;
}

/// Appends chunks to a finished AIFF file and adds their size to its FORM header.
/// Returns false when the output is not an AIFF file, would outgrow the 32-bit sizes of the format,
/// or cannot be read or written.
bool appendAiffChunks(const juce::File& destinationFile, const juce::MemoryBlock& chunks)
{
    const auto length = destinationFile.getSize();
    {
        juce::FileInputStream input(destinationFile);
        if (input.failedToOpen() || readFormEnd(input) != length) {
            return false;
        }
    }
    const auto formBytes = length + static_cast<juce::int64>(chunks.getSize()) - CHUNK_HEADER_BYTES;
    if (!std::in_range<std::uint32_t>(formBytes)) {
        return false;
    }
    juce::FileOutputStream output(destinationFile);
    if (output.failedToOpen() || !output.setPosition(length) || !output.write(chunks.getData(), chunks.getSize())
        || !output.setPosition(FORM_SIZE_POSITION)
        || !output.writeIntBigEndian(static_cast<int>(static_cast<std::uint32_t>(formBytes))))
    {
        return false;
    }
    output.flush();
    return output.getStatus().wasOk();
}
}  // namespace

/// Reads the annotations of an AIFF or AIFF-C stream in their order, or as many as can be read.
/// Text that is not valid UTF-8 is read as Latin-1, and the zero characters that some writers pad it with are left out.
juce::StringArray readAiffAnnotations(juce::InputStream& source)
{
    juce::StringArray annotations;
    const auto completed = visitAiffChunks(source, [&source, &annotations](const ChunkHeader& header) {
        if (header.name() != ANNOTATION_CHUNK || static_cast<juce::int64>(header.bodyBytes) > MAXIMUM_ANNOTATION_BYTES)
        {
            return true;
        }
        std::string text(header.bodyBytes, '\0');
        if (source.read(text.data(), static_cast<int>(text.size())) != static_cast<int>(text.size())) {
            return false;
        }
        text.resize(text.find_last_not_of('\0') + 1);
        annotations.add(decodeChunkText(text));
        return true;
    });
    if (!completed) {
        logWarn("Could not read every annotation of an AIFF file");
    }
    return annotations;
}

/// Reads the descriptive chunks of an AIFF or AIFF-C stream with their headers and padding, ready to be appended.
/// The result is empty for another file format, and a chunk that runs past the end of the file is left out.
/// Returns nothing when the source cannot be read.
std::optional<juce::MemoryBlock> readDescriptiveAiffChunks(juce::InputStream& source)
{
    juce::MemoryOutputStream copied;
    const auto completed = visitAiffChunks(source, [&source, &copied](const ChunkHeader& header) {
        if (!std::ranges::contains(DESCRIPTIVE_CHUNKS, header.name())) {
            return true;
        }
        const auto bodyBytes = static_cast<juce::int64>(header.bodyBytes);
        const auto padding = bodyBytes % 2;
        const auto copiedBytes = static_cast<juce::int64>(copied.getDataSize());
        if (copiedBytes + CHUNK_HEADER_BYTES + bodyBytes + padding > MAXIMUM_COPIED_BYTES) {
            logWarn("Skipping a {} chunk of {} bytes that is too large to copy", header.name(), bodyBytes);
            return true;
        }
        copied.write(header.identifier.data(), header.identifier.size());
        copied.writeIntBigEndian(static_cast<int>(header.bodyBytes));
        if (copied.writeFromInputStream(source, bodyBytes) != bodyBytes) {
            return false;
        }
        copied.writeRepeatedByte(0, static_cast<std::size_t>(padding));
        return true;
    });
    if (!completed) {
        return std::nullopt;
    }
    return copied.getMemoryBlock();
}

/// Copies the descriptive chunks of an AIFF source onto the finished destination, before a tag is written after them.
/// Returns false when the source cannot be opened or read, or when its chunks cannot be written.
bool copyAiffChunks(const juce::File& sourceFile, const juce::File& destinationFile)
{
    juce::FileInputStream source(sourceFile);
    if (source.failedToOpen()) {
        logError("Could not open {} to copy its metadata", sourceFile.getFullPathName().quoted());
        return false;
    }
    const auto chunks = readDescriptiveAiffChunks(source);
    if (!chunks) {
        logError("Could not read the AIFF chunks of {}", sourceFile.getFullPathName().quoted());
        return false;
    }
    if (!chunks->isEmpty() && !appendAiffChunks(destinationFile, *chunks)) {
        logError("Failed to write the AIFF chunks to {}", destinationFile.getFullPathName().quoted());
        return false;
    }
    return true;
}
}  // namespace audiobatch::utils
