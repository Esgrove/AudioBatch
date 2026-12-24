/// Extracts existing GEOB frames, native FLAC comments and standard properties without saving any file.
/// Bounded Base64 decoding validates documented wrappers before passing payloads to independent tag parsers.

#include "serato/SeratoTagReader.h"

#include "serato/SeratoTags.h"
#include "serato/SeratoTagTypes.h"
#include "utils/AiffChunks.h"
#include "utils/Log.h"
#include "utils/OptionalRef.h"
#include "utils/TagReadStream.h"
#include "utils/ThreadUtils.h"
#include <string_view>

#include <aifffile.h>
#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <fileref.h>
#include <flacfile.h>
#include <generalencapsulatedobjectframe.h>
#include <id3v2tag.h>
#include <ranges>
#include <span>
#include <string>
#include <tpropertymap.h>
#include <utility>
#include <vector>

namespace audiobatch::serato
{
namespace
{
constexpr std::size_t CONTAINER_CODE_BYTES {4};
constexpr std::size_t CONTAINER_TYPE_OFFSET {2 * CONTAINER_CODE_BYTES};
constexpr std::size_t CONTAINER_HEADER_BYTES {CONTAINER_TYPE_OFFSET + CONTAINER_CODE_BYTES};
/// File extensions of the containers that hold Serato tags, as ID3v2 GEOB frames or native FLAC comments.
constexpr std::string_view SERATO_CONTAINER_EXTENSIONS {"mp3;aif;aiff;aifc;wav;wave;bwf;flac"};

/// Rejects truncated or mislabeled RIFF containers that TagLib can otherwise report as valid empty tags.
bool hasValidContainerHeader(const juce::File& file)
{
    const auto input = file.createInputStream();
    if (input == nullptr) {
        return false;
    }
    if (!file.hasFileExtension("wav;wave;bwf;aif;aiff;aifc")) {
        return true;
    }
    std::array<char, CONTAINER_HEADER_BYTES> header {};
    if (input->read(header.data(), static_cast<int>(header.size())) != static_cast<int>(header.size())) {
        return false;
    }
    const std::string_view bytes(header.data(), header.size());
    const auto container = bytes.substr(0, CONTAINER_CODE_BYTES);
    const auto type = bytes.substr(CONTAINER_TYPE_OFFSET, CONTAINER_CODE_BYTES);
    return file.hasFileExtension("wav;wave;bwf") ? container == "RIFF" && type == "WAVE"
                                                 : container == "FORM" && (type == "AIFF" || type == "AIFC");
}

/// Parses one bounded GEOB object, copying the signed TagLib bytes into the unsigned parser input.
TagReadResult parseId3Payload(const TagKind kind, const TagLib::ByteVector& payload, const bool legacy)
{
    if (payload.size() > MAX_TAG_PAYLOAD_BYTES) {
        return TagReadResult::missing(kind, ReadStatus::invalid);
    }
    const std::vector<std::uint8_t> bytes(payload.begin(), payload.end());
    return parseTagPayload(kind, bytes, legacy);
}

/// Searches one GEOB description, recovering malformed duplicates within the existing record bound.
TagReadResult readId3Frames(
    const TagLib::ID3v2::Tag& tag,
    const TagKind kind,
    const bool legacy,
    const utils::CancellationCheck& isCancelled
)
{
    auto result = TagReadResult::missing(kind, ReadStatus::absent);
    const auto names = getTagNames(kind, legacy);
    if (!names.has_value()) {
        return result;
    }
    const TagLib::String expected(std::string(names->description));
    std::size_t matchingRecords = 0;
    for (const auto* frame : tag.frameList("GEOB")) {
        if (utils::isCancellationRequested(isCancelled)) {
            return TagReadResult::missing(kind, ReadStatus::cancelled);
        }
        const auto* object = dynamic_cast<const TagLib::ID3v2::GeneralEncapsulatedObjectFrame*>(frame);
        if (object == nullptr || object->description() != expected) {
            continue;
        }
        result = TagReadResult::missing(kind, ReadStatus::invalid);
        if (kind != TagKind::overview && ++matchingRecords > MAX_TAG_RECORDS) {
            break;
        }
        auto parsed = parseId3Payload(kind, object->object(), legacy);
        if (parsed.value.has_value()) {
            return parsed;
        }
    }
    return result;
}

/// Prefers valid Markers2 over legacy fallback regardless of frame order,
/// preserving earlier invalid outcomes.
TagReadResult readId3Tag(
    const utils::OptionalRef<const TagLib::ID3v2::Tag> tag,
    const TagKind kind,
    const utils::CancellationCheck& isCancelled
)
{
    if (!tag) {
        return TagReadResult::missing(kind, ReadStatus::absent);
    }
    auto result = readId3Frames(tag->get(), kind, false, isCancelled);
    if (kind != TagKind::markers || result.status() == ReadStatus::present || result.status() == ReadStatus::cancelled)
    {
        return result;
    }
    const auto legacy = readId3Frames(tag->get(), kind, true, isCancelled);
    return legacy.status() == ReadStatus::absent ? result : legacy;
}

/// Decodes a documented FLAC wrapper with an exact MIME, filename and matching per-kind description.
TagReadResult decodeFlacTag(const TagKind kind, const TagLib::String& value, const bool legacy)
{
    const auto invalid = [kind] { return TagReadResult::missing(kind, ReadStatus::invalid); };
    // Base64 is ASCII, and to8Bit keeps only the low byte of every other character,
    // so for example U+0141 would pass as the Base64 letter 'A'.
    if (!value.isAscii() || value.size() > MAX_ENCODED_TAG_BYTES) {
        return invalid();
    }
    const auto names = getTagNames(kind, legacy);
    const auto text = value.to8Bit(false);
    const std::vector<std::uint8_t> encoded(text.begin(), text.end());
    const auto decoded = decodeNativeTagBase64(encoded);
    if (!names.has_value() || !decoded.has_value()) {
        return invalid();
    }
    const std::span bytes {static_cast<const std::uint8_t*>(decoded->getData()), decoded->getSize()};
    const auto payload = parseTagWrapper(bytes, names->description);
    return payload.has_value() ? parseTagPayload(kind, *payload, legacy) : invalid();
}

/// Reads native FLAC values with independent duplicate recovery and optional legacy markers fallback.
TagReadResult readFlacTag(
    const TagLib::PropertyMap& properties,
    const TagKind kind,
    const utils::CancellationCheck& isCancelled
)
{
    auto result = TagReadResult::missing(kind, ReadStatus::absent);
    for (const bool legacy : {false, true}) {
        if (legacy && kind != TagKind::markers) {
            break;
        }
        const auto names = getTagNames(kind, legacy);
        if (!names.has_value()) {
            break;
        }
        const auto entry = properties.find(TagLib::String(std::string(names->property)));
        if (entry == properties.end()) {
            continue;
        }
        result = TagReadResult::missing(kind, ReadStatus::invalid);
        if (kind != TagKind::overview && entry->second.size() > MAX_TAG_RECORDS) {
            continue;
        }
        for (const auto& value : entry->second) {
            if (utils::isCancellationRequested(isCancelled)) {
                return TagReadResult::missing(kind, ReadStatus::cancelled);
            }
            auto parsed = decodeFlacTag(kind, value, legacy);
            if (parsed.value.has_value()) {
                return parsed;
            }
        }
    }
    return result;
}

/// Returns the trimmed text of a bounded tag value, or an empty string when it is not valid UTF-8.
juce::String readTagText(const std::string& text)
{
    if (!juce::CharPointer_UTF8::isValidString(text.c_str(), static_cast<int>(text.size())) || text.contains('\0')) {
        return {};
    }
    return juce::String::fromUTF8(text.c_str(), static_cast<int>(text.size())).trim();
}

/// Returns the year a DATE value starts with, or the whole value when it does not start with four digits.
juce::String readYear(const juce::String& date)
{
    const auto year = date.substring(0, 4);
    return year.length() == 4 && year.containsOnly("0123456789") ? year : date;
}

/// Validates one bounded standard property and stores it as the first usable value of its field.
bool readTrackInfoValue(TrackInfo& info, const std::string_view name, const TagLib::String& value)
{
    if (value.size() > MAX_TAG_TEXT_BYTES) {
        return false;
    }
    const auto text = value.to8Bit(true);
    if (text.size() > MAX_TAG_TEXT_BYTES) {
        return false;
    }
    if (name == "BPM") {
        const auto bpm = parseTagNumber(text);
        if (bpm && *bpm > 0) {
            info.bpm = bpm;
            return true;
        }
        return false;
    }
    const auto string = readTagText(text);
    if (string.isEmpty()) {
        return false;
    }
    if (name == "INITIALKEY") {
        info.key = string;
    } else if (name == "KEY") {
        // KEY is the fallback for INITIALKEY, which is read first, so it never replaces a key.
        if (!info.key.isEmpty()) {
            return false;
        }
        info.key = string;
    } else if (name == "ALBUM") {
        info.album = string;
    } else if (name == "GENRE") {
        info.genre = string;
    } else if (name == "DATE") {
        info.year = readYear(string);
    } else if (name == "YEAR") {
        // YEAR is the fallback for DATE, which is read first, so it never replaces a year.
        if (!info.year.isEmpty()) {
            return false;
        }
        info.year = readYear(string);
    } else if (name == "COMMENT" || name == "DESCRIPTION") {
        // Vorbis comments may hold the comment as DESCRIPTION, as ffmpeg writes it, so that is the fallback.
        if (info.comment.isEmpty()) {
            info.comment = string;
        }
    } else {
        return false;
    }
    return true;
}

/// Reads the standard tempo, musical key, album, genre, date, and comment,
/// allowing a malformed value to coexist with independently valid ones.
/// INITIALKEY, DATE, and COMMENT win over their KEY, YEAR, and DESCRIPTION fallbacks whatever their order in the file.
TagReadResult readTrackInfo(const TagLib::PropertyMap& properties, const utils::CancellationCheck& isCancelled)
{
    auto result = TagReadResult::missing(TagKind::trackInfo, ReadStatus::absent);
    TrackInfo info;
    for (const auto* name : {"BPM", "INITIALKEY", "KEY", "ALBUM", "GENRE", "DATE", "YEAR", "COMMENT", "DESCRIPTION"}) {
        const auto entry = properties.find(name);
        if (entry == properties.end()) {
            continue;
        }
        result = TagReadResult::missing(TagKind::trackInfo, ReadStatus::invalid);
        if (entry->second.size() > MAX_TAG_RECORDS) {
            continue;
        }
        for (const auto& value : entry->second) {
            if (utils::isCancellationRequested(isCancelled)) {
                return TagReadResult::missing(TagKind::trackInfo, ReadStatus::cancelled);
            }
            if (readTrackInfoValue(info, name, value)) {
                break;
            }
        }
    }
    if (!info.isEmpty()) {
        return TagReadResult::present(std::move(info));
    }
    return result;
}

/// Dispatches one requested kind using properties and ID3 tags borrowed from an already open file.
TagReadResult readOpenedTag(
    const TagKind kind,
    const TagLib::PropertyMap& properties,
    const utils::OptionalRef<const TagLib::ID3v2::Tag> id3,
    const bool isFlac,
    const utils::CancellationCheck& isCancelled
)
{
    if (kind == TagKind::trackInfo) {
        return readTrackInfo(properties, isCancelled);
    }
    if (isFlac) {
        return readFlacTag(properties, kind, isCancelled);
    }
    return readId3Tag(id3, kind, isCancelled);
}

/// Returns true when the file is a container that can hold the requested kind.
/// Serato tags live only in the Serato containers, while track information is read from every format TagLib opens.
bool containerHoldsKind(const juce::File& file, const TagKind kind)
{
    if (file.hasFileExtension(juce::String(SERATO_CONTAINER_EXTENSIONS.data(), SERATO_CONTAINER_EXTENSIONS.size()))) {
        return true;
    }
    if (kind != TagKind::trackInfo) {
        return false;
    }
    const auto extension = file.getFileExtension().substring(1).toLowerCase();
    return extension.isNotEmpty()
        && TagLib::FileRef::defaultFileExtensions().contains(TagLib::String(extension.toStdString()));
}

/// Adds the annotations of an AIFF file without a filled ID3v2 tag as its comments, which TagLib does not read.
void addAiffAnnotations(TagLib::PropertyMap& properties, const juce::File& file, const TagLib::File& tagFile)
{
    if (dynamic_cast<const TagLib::RIFF::AIFF::File*>(&tagFile) == nullptr || !tagFile.tag()->isEmpty()) {
        return;
    }
    juce::FileInputStream input(file);
    if (input.failedToOpen()) {
        return;
    }
    for (const auto& annotation : utils::readAiffAnnotations(input)) {
        properties["COMMENT"].append(TagLib::String(annotation.toRawUTF8(), TagLib::String::UTF8));
    }
}

/// Replaces supported outcomes after a file-level failure while retaining unsupported requested kinds.
std::vector<TagReadResult> failedReads(std::vector<TagReadResult> results, const ReadStatus status)
{
    for (auto& result : results) {
        if (supportsTagKind(result.kind) && result.status() != ReadStatus::unsupported) {
            result = TagReadResult::missing(result.kind, status);
        }
    }
    return results;
}
}  // namespace

/// Opens a supported file once and returns independent outcomes in requested order, including duplicates.
/// Valid later duplicates recover invalid earlier ones. Markers2 takes precedence over legacy fallback.
/// Requests above maxTagRecords are rejected with an empty vector. Empty requests perform no I/O.
/// Cancellation never turns a transient failure into a stable negative result.
std::vector<TagReadResult> readTags(
    const juce::File& file,
    std::span<const TagKind> kinds,
    const utils::CancellationCheck& isCancelled
)
{
    if (kinds.empty() || kinds.size() > MAX_TAG_RECORDS) {
        return {};
    }
    auto results = kinds | std::views::transform([&file](const TagKind kind) {
                       const auto readable = supportsTagKind(kind) && containerHoldsKind(file, kind);
                       return TagReadResult::missing(kind, readable ? ReadStatus::absent : ReadStatus::unsupported);
                   })
        | std::ranges::to<std::vector>();
    if (utils::isCancellationRequested(isCancelled)) {
        return failedReads(std::move(results), ReadStatus::cancelled);
    }
    if (!file.existsAsFile()) {
        return failedReads(std::move(results), ReadStatus::ioError);
    }
    if (std::ranges::all_of(results, [](const auto& result) { return result.status() == ReadStatus::unsupported; })) {
        return results;
    }
    if (!hasValidContainerHeader(file)) {
        return failedReads(std::move(results), ReadStatus::ioError);
    }
    const auto& fullPath = file.getFullPathName();
    utils::TagReadStream stream(file);
    const TagLib::FileRef reference(&stream, false);
    if (utils::isCancellationRequested(isCancelled)) {
        return failedReads(std::move(results), ReadStatus::cancelled);
    }
    auto* tagFile = reference.file();
    if (reference.isNull() || tagFile == nullptr || !tagFile->isOpen() || !tagFile->isValid()) {
        return failedReads(std::move(results), ReadStatus::ioError);
    }
    const utils::OptionalRef<const TagLib::ID3v2::Tag> id3 = findId3Tag(*tagFile);
    const auto* flac = dynamic_cast<TagLib::FLAC::File*>(tagFile);
    TagLib::PropertyMap properties;
    if (flac != nullptr || std::ranges::find(kinds, TagKind::trackInfo) != kinds.end()) {
        properties = tagFile->properties();
        addAiffAnnotations(properties, file, *tagFile);
    }
    for (auto& result : results) {
        if (result.status() == ReadStatus::unsupported) {
            continue;
        }
        if (utils::isCancellationRequested(isCancelled)) {
            result = TagReadResult::missing(result.kind, ReadStatus::cancelled);
            continue;
        }
        result = readOpenedTag(result.kind, properties, id3, flac != nullptr, isCancelled);
        if (utils::isCancellationRequested(isCancelled)) {
            result = TagReadResult::missing(result.kind, ReadStatus::cancelled);
        }
        if (result.status() == ReadStatus::invalid) {
            utils::logDebug("Unusable Serato tag kind {} in {}", std::to_underlying(result.kind), fullPath.quoted());
        }
    }
    if (!tagFile->isValid() || !file.existsAsFile()) {
        return failedReads(std::move(results), ReadStatus::ioError);
    }
    return results;
}

/// Reads one requested kind from MPEG, AIFF or WAV ID3v2 GEOB, or native FLAC comments. The first valid duplicate wins.
/// Other containers support only the track information, which is read from every format TagLib opens.
/// Cancellation is checked around TagLib operations, which cannot be interrupted internally.
/// Missing/unreadable files return ioError, never a stable absent result.
TagReadResult readTag(const juce::File& file, const TagKind kind, const utils::CancellationCheck& isCancelled)
{
    const std::array kinds {kind};
    return readTags(file, kinds, isCancelled).front();
}
}  // namespace audiobatch::serato
