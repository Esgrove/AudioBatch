/// Portable Serato container tests write synthetic tags only to temporary fixture copies.
/// Reader coverage depends only on committed fixtures and generated payloads.

#include "serato/SeratoOverview.h"
#include "serato/SeratoTagReader.h"
#include "serato/SeratoTags.h"
#include "serato/SeratoTagTypes.h"
#include "serato/SeratoWaveformColouring.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/AudioFormatUtils.h"
#include "utils/OptionalRef.h"
#include "utils/StringFormat.h"

#include <aifffile.h>
#include <algorithm>
#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <fileref.h>
#include <flacfile.h>
#include <generalencapsulatedobjectframe.h>
#include <id3v2tag.h>
#include <memory>
#include <mpegfile.h>
#include <optional>
#include <span>
#include <tpropertymap.h>
#include <unknownframe.h>
#include <vector>
#include <wavfile.h>

namespace audiobatch::tests
{
namespace
{
/// Returns a nonstandard three-slice synthetic payload, not derived from any music file.
std::vector<std::uint8_t> readerPayload()
{
    std::vector<std::uint8_t> bytes(2 + 3 * serato::Overview::BAND_COUNT, 37);
    bytes[0] = 1;
    bytes[1] = 5;
    bytes.back() = 127;
    return bytes;
}

/// Transfers a synthetic GEOB frame to the tag, which takes ownership of it.
void addGeob(
    TagLib::ID3v2::Tag& tag,
    const TagLib::String& description,
    std::span<const std::uint8_t> bytes,
    TagLib::String::Type encoding
)
{
    auto frame = std::make_unique<TagLib::ID3v2::GeneralEncapsulatedObjectFrame>();
    frame->setTextEncoding(encoding);
    frame->setMimeType("application/octet-stream");
    frame->setDescription(description);
    TagLib::ByteVector object(static_cast<unsigned int>(bytes.size()), 0);
    std::ranges::transform(bytes, object.begin(), [](std::uint8_t byte) { return std::bit_cast<char>(byte); });
    frame->setObject(object);
    tag.addFrame(frame.release());
}

/// Writes existing ID3v2 containers on temporary copies, including an unrelated
/// Unicode description.
bool writeGeob(
    const juce::File& file,
    std::span<const std::uint8_t> bytes,
    bool invalidDuplicate = false,
    TagLib::String::Type encoding = TagLib::String::Latin1,
    TagLib::ID3v2::Version version = TagLib::ID3v2::v4,
    bool includeOverview = true
)
{
    const auto& fullPath = file.getFullPathName();
    const TagLib::FileRef reference(utils::tagLibFileName(fullPath), false);
    if (reference.isNull()) {
        return false;
    }
    auto* mpeg = dynamic_cast<TagLib::MPEG::File*>(reference.file());
    auto* aiff = dynamic_cast<TagLib::RIFF::AIFF::File*>(reference.file());
    auto* wav = dynamic_cast<TagLib::RIFF::WAV::File*>(reference.file());
    TagLib::ID3v2::Tag* tag = nullptr;
    if (mpeg != nullptr) {
        tag = mpeg->ID3v2Tag(true);
    } else if (aiff != nullptr) {
        tag = aiff->tag();
    } else if (wav != nullptr) {
        tag = wav->ID3v2Tag();
    }
    if (tag == nullptr) {
        return false;
    }
    tag->removeFrames("GEOB");
    addGeob(*tag, TagLib::String("Other \xc3\xa4 description", TagLib::String::UTF8), bytes, encoding);
    if (includeOverview) {
        if (invalidDuplicate) {
            const std::array<std::uint8_t, 3> invalid {1, 5, 0};
            addGeob(*tag, "Serato Overview", invalid, encoding);
        }
        addGeob(*tag, "Serato Overview", bytes, encoding);
    }
    if (mpeg != nullptr) {
        return mpeg->save(TagLib::MPEG::File::AllTags, TagLib::File::StripNone, version);
    }
    if (aiff != nullptr) {
        return aiff->save(version);
    }
    return wav->save(TagLib::RIFF::WAV::File::AllTags, TagLib::File::StripNone, version);
}

/// Constructs the documented null-terminated MIME, empty filename and description wrapper.
juce::MemoryBlock flacWrapper(std::span<const std::uint8_t> bytes)
{
    static constexpr auto prefix = std::to_array("application/octet-stream\0\0Serato Overview");
    juce::MemoryBlock wrapper(prefix.data(), prefix.size());
    wrapper.append(bytes.data(), bytes.size());
    return wrapper;
}

/// Creates silence containers or generated MPEG frame headers without borrowing external audio bytes.
bool createSyntheticContainer(const juce::File& file)
{
    if (file.hasFileExtension("mp3")) {
        juce::MemoryOutputStream output;
        std::array<std::uint8_t, 417> frame {};
        frame[0] = 255;
        frame[1] = 251;
        frame[2] = 144;
        frame[3] = 100;
        for (int index = 0; index < 4; ++index) {
            output.write(frame.data(), frame.size());
        }
        return file.replaceWithData(output.getData(), output.getDataSize());
    }
    juce::WavAudioFormat wav;
    juce::AiffAudioFormat aiff;
    juce::FlacAudioFormat flac;
    juce::AudioFormat* format = &wav;
    if (file.hasFileExtension("flac")) {
        format = &flac;
    } else if (file.hasFileExtension("aif")) {
        format = &aiff;
    }
    std::unique_ptr<juce::OutputStream> output = file.createOutputStream();
    if (!output) {
        return false;
    }
    const auto writer = format->createWriterFor(
        output, juce::AudioFormatWriterOptions().withSampleRate(44'100).withNumChannels(1).withBitsPerSample(16)
    );
    juce::AudioBuffer<float> silence(1, 64);
    silence.clear();
    return writer != nullptr && writer->writeFromAudioSampleBuffer(silence, 0, silence.getNumSamples());
}

/// Generates one supported payload for each nonstandard kind in stable kind order.
std::array<std::vector<std::uint8_t>, 5> syntheticPayloads()
{
    const auto autotags = std::to_array(
        "\x01\x01"
        "129.50\0-3.257\0"
        "0.000"
    );
    const std::vector<std::uint8_t> grid {1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 67, 0, 0, 0, 37};
    juce::MemoryOutputStream body;
    body.writeByte(1);
    body.writeByte(1);
    body.writeString("CUE");
    const std::array<std::uint8_t, 13> cue {0, 2, 0, 0, 4, 210, 0, 204, 0, 0, 0, 0, 0};
    body.writeIntBigEndian(static_cast<int>(cue.size()));
    body.write(cue.data(), cue.size());
    body.writeByte(0);
    juce::MemoryOutputStream envelope;
    envelope.writeByte(1);
    envelope.writeByte(1);
    envelope.writeString(juce::Base64::toBase64(body.getData(), body.getDataSize()));
    const std::span markerBytes {static_cast<const std::uint8_t*>(envelope.getData()), envelope.getDataSize()};
    return {
        readerPayload(),
        std::vector<std::uint8_t> {2, 1},
        std::vector<std::uint8_t>(autotags.begin(), autotags.end()),
        grid,
        std::vector<std::uint8_t>(markerBytes.begin(), markerBytes.end()),
    };
}

/// Creates a legacy fourteen-slot fallback with one cue at 100 milliseconds.
std::vector<std::uint8_t> syntheticLegacyMarkers()
{
    std::vector<std::uint8_t> bytes(6 + 14 * 22 + 4, 0);
    bytes[0] = 2;
    bytes[1] = 5;
    bytes[5] = 14;
    for (std::size_t index = 0; index < 14; ++index) {
        bytes[6 + index * 22] = 127;
        bytes[6 + index * 22 + 20] = index < 5 ? 1 : 3;
    }
    bytes[6] = 0;
    bytes[10] = 100;
    return bytes;
}

/// Writes all synthetic kinds, invalid earlier duplicates and standard BPM/key into scratch containers.
bool writeSyntheticTags(
    const juce::File& file,
    bool invalidAutotags = false,
    bool legacyOnly = false,
    bool manyUnrelated = false
)
{
    const auto& fullPath = file.getFullPathName();
    const TagLib::FileRef reference(utils::tagLibFileName(fullPath), false);
    if (reference.isNull()) {
        return false;
    }
    auto properties = reference.file()->properties();
    TagLib::StringList bpm;
    bpm.append("not a number");
    bpm.append("129.50");
    properties.replace("BPM", bpm);
    properties.replace("INITIALKEY", TagLib::StringList("Gm"));
    const auto payloads = syntheticPayloads();
    const std::array<const char*, 5> descriptions {
        "Serato Overview",
        "Serato Analysis",
        "Serato Autotags",
        "Serato BeatGrid",
        "Serato Markers2",
    };
    const std::array<const char*, 5> names {
        "SERATO_OVERVIEW",
        "SERATO_ANALYSIS",
        "SERATO_AUTOGAIN",
        "SERATO_BEATGRID",
        "SERATO_MARKERS_V2",
    };
    auto* flac = dynamic_cast<TagLib::FLAC::File*>(reference.file());
    if (flac != nullptr) {
        for (std::size_t index = 0; index < payloads.size(); ++index) {
            juce::MemoryOutputStream wrapper;
            wrapper.writeString("application/octet-stream");
            wrapper.writeByte(0);
            wrapper.writeString(descriptions[index]);
            wrapper.write(payloads[index].data(), payloads[index].size());
            TagLib::StringList values("!invalid!");
            if (!invalidAutotags || index != 2) {
                const auto encoded
                    = juce::Base64::toBase64(wrapper.getData(), wrapper.getDataSize()).trimCharactersAtEnd("=");
                const auto spaced = juce::String(" \n") + encoded.substring(0, 12) + "\n" + encoded.substring(12);
                values.append(TagLib::String(spaced.toRawUTF8(), TagLib::String::UTF8));
            }
            properties.replace(names[index], values);
        }
        flac->setProperties(properties);
        return flac->save();
    }
    auto* mpeg = dynamic_cast<TagLib::MPEG::File*>(reference.file());
    const auto* aiff = dynamic_cast<TagLib::RIFF::AIFF::File*>(reference.file());
    const auto* wav = dynamic_cast<TagLib::RIFF::WAV::File*>(reference.file());
    TagLib::ID3v2::Tag* tag = nullptr;
    if (mpeg != nullptr) {
        tag = mpeg->ID3v2Tag(true);
    } else if (aiff != nullptr) {
        tag = aiff->tag();
    } else if (wav != nullptr) {
        tag = wav->ID3v2Tag();
    }
    if (tag == nullptr) {
        return false;
    }
    tag->setProperties(properties);
    tag->removeFrames("GEOB");
    if (manyUnrelated) {
        const std::array<std::uint8_t, 1> unrelated {0};
        for (std::size_t index = 0; index <= serato::MAX_TAG_RECORDS; ++index) {
            addGeob(*tag, "Unrelated", unrelated, TagLib::String::Latin1);
        }
    }
    for (std::size_t index = 0; index < payloads.size(); ++index) {
        const std::array<std::uint8_t, 1> invalid {0};
        addGeob(*tag, descriptions[index], invalid, TagLib::String::UTF16);
        if ((!invalidAutotags || index != 2) && (!legacyOnly || index != 4)) {
            addGeob(*tag, descriptions[index], payloads[index], TagLib::String::UTF16);
        }
    }
    addGeob(*tag, "Serato Markers_", syntheticLegacyMarkers(), TagLib::String::Latin1);
    return reference.file()->save();
}

/// Replaces the native FLAC property on a temporary fixture copy with supplied duplicate values.
bool writeFlacValues(const juce::File& file, const juce::StringArray& values)
{
    const auto& fullPath = file.getFullPathName();
    TagLib::FLAC::File flac(utils::tagLibFileName(fullPath), false);
    if (!flac.isValid()) {
        return false;
    }
    auto properties = flac.properties();
    TagLib::StringList entries;
    for (const auto& value : values) {
        entries.append(TagLib::String(value.toRawUTF8(), TagLib::String::UTF8));
    }
    properties.replace("SERATO_OVERVIEW", entries);
    flac.setProperties(properties);
    return flac.save();
}

/// Writes literal GEOB framing without TagLib's writer so source duplicate order is independently specified.
bool writeRawOverviewFrames(
    const juce::File& file,
    const std::span<const std::vector<std::uint8_t>> payloads,
    const int version
)
{
    juce::MemoryOutputStream frames;
    for (const auto& payload : payloads) {
        juce::MemoryOutputStream body;
        body.writeByte(0);
        body.writeString("application/octet-stream");
        body.writeByte(0);
        body.writeString("Serato Overview");
        body.write(payload.data(), payload.size());
        frames.write("GEOB", 4);
        const auto size = static_cast<std::uint32_t>(body.getDataSize());
        if (version == 3) {
            frames.writeIntBigEndian(static_cast<int>(size));
        } else {
            for (const unsigned int shift : {21U, 14U, 7U, 0U}) {
                frames.writeByte(static_cast<char>((size >> shift) & 127U));
            }
        }
        frames.writeShort(0);
        frames.write(body.getData(), body.getDataSize());
    }
    juce::MemoryOutputStream tag;
    tag.write("ID3", 3);
    tag.writeByte(static_cast<char>(version));
    tag.writeShort(0);
    const auto size = static_cast<std::uint32_t>(frames.getDataSize());
    for (const unsigned int shift : {21U, 14U, 7U, 0U}) {
        tag.writeByte(static_cast<char>((size >> shift) & 127U));
    }
    tag.write(frames.getData(), frames.getDataSize());
    juce::MemoryBlock source;
    if (!file.loadFileAsData(source)) {
        return false;
    }
    const std::span bytes {static_cast<const std::uint8_t*>(source.getData()), source.getSize()};
    juce::MemoryOutputStream output;
    if (file.hasFileExtension("mp3")) {
        std::size_t skip = 0;
        if (bytes.size() >= 10 && std::ranges::equal(bytes.first(3), std::to_array<std::uint8_t>({'I', 'D', '3'}))) {
            skip = 10;
            std::size_t length = 0;
            for (const auto byte : bytes.subspan(6, 4)) {
                length = (length << 7U) | byte;
            }
            skip += length;
        }
        output.write(tag.getData(), tag.getDataSize());
        const auto audio = bytes.subspan(skip);
        output.write(audio.data(), audio.size());
    } else {
        output.write(bytes.data(), bytes.size());
        output.write("ID3 ", 4);
        const auto length = static_cast<int>(tag.getDataSize());
        if (file.hasFileExtension("wav")) {
            output.writeInt(length);
        } else {
            output.writeIntBigEndian(length);
        }
        output.write(tag.getData(), tag.getDataSize());
        if (tag.getDataSize() % 2 != 0) {
            output.writeByte(0);
        }
        const auto containerSize = static_cast<std::uint32_t>(output.getDataSize() - 8);
        const auto encoded = file.hasFileExtension("wav") ? juce::ByteOrder::swapIfBigEndian(containerSize)
                                                          : juce::ByteOrder::swapIfLittleEndian(containerSize);
        output.setPosition(4);
        output.write(&encoded, sizeof(encoded));
    }
    return file.replaceWithData(output.getData(), output.getDataSize());
}

/// Adds one raw ID3v2.4 frame, header included, to the tag of an MP3 file without TagLib re-encoding its body.
bool addRawMp3Frame(const juce::File& file, const TagLib::ByteVector& frame)
{
    TagLib::MPEG::File mpeg(utils::tagLibFileName(file.getFullPathName()), false);
    if (!mpeg.isValid()) {
        return false;
    }
    auto unknown = std::make_unique<TagLib::ID3v2::UnknownFrame>(frame);
    mpeg.ID3v2Tag(true)->addFrame(unknown.release());
    return mpeg.save(TagLib::MPEG::File::ID3v2, TagLib::File::StripNone, TagLib::ID3v2::v4);
}

/// Encodes an ID3v2.4 GEOB frame from a raw body, which may hold fields a tag writer would refuse.
TagLib::ByteVector rawGeobFrame(const TagLib::ByteVector& body)
{
    TagLib::ByteVector frame("GEOB", 4);
    for (const unsigned int shift : {21U, 14U, 7U, 0U}) {
        frame.append(static_cast<char>((body.size() >> shift) & 127U));
    }
    frame.append(TagLib::ByteVector(2, 0));
    frame.append(body);
    return frame;
}

/// Computes a streaming FNV-1a checksum to verify extraction does not alter temporary fixtures.
std::optional<std::uint64_t> fileChecksum(const juce::File& file)
{
    const auto input = file.createInputStream();
    if (input == nullptr) {
        return std::nullopt;
    }
    std::uint64_t checksum = 14'695'981'039'346'656'037ULL;
    std::array<std::uint8_t, 8192> buffer {};
    while (!input->isExhausted()) {
        const auto count = input->read(buffer.data(), static_cast<int>(buffer.size()));
        if (count <= 0) {
            return std::nullopt;
        }
        for (const auto byte : std::span(buffer).first(static_cast<std::size_t>(count))) {
            checksum ^= byte;
            checksum *= 1'099'511'628'211ULL;
        }
    }
    return checksum;
}
}  // namespace

/// Exercises extraction and outcome distinctions without requiring proprietary local inputs.
class SeratoTagReaderTests final : public juce::UnitTest
{
public:
    /// Registers the reader suite with the explicit JUCE runner.
    SeratoTagReaderTests() : juce::UnitTest("Serato tag reader", "AudioBatch") {}

    void runTest() override;

private:
    void expectOverview(
        const serato::TagReadResult& result,
        const std::optional<serato::Overview>& expected,
        const juce::String& context
    );
    void expectRainbowBands(const serato::Overview& overview, const juce::String& fixtureName);
    void expectStatus(const serato::TagReadResult& result, serato::ReadStatus status);
    void expectSyntheticValues(const std::vector<serato::TagReadResult>& results, const juce::String& extension);

    void testIndependentOverviewContract();
    void testMetadata();
    void testOverview();
    void testRainbowFixtures();
    void testTrackInfoFields();
};

/// Writes synthetic metadata only on temporary copies and verifies extraction is read-only.
void SeratoTagReaderTests::runTest()
{
    testOverview();
    testRainbowFixtures();
    testIndependentOverviewContract();
    testMetadata();
    testTrackInfoFields();
}

/// Requires a present result to hold an Overview with the same slices as the expected payload,
/// and fails with the context instead of skipping the comparison when either one is missing.
void SeratoTagReaderTests::expectOverview(
    const serato::TagReadResult& result,
    const std::optional<serato::Overview>& expected,
    const juce::String& context
)
{
    const auto overview = tagValue<serato::Overview>(result);
    expect(expected.has_value(), utils::format("{}: the synthetic payload must parse", context));
    expect(overview.has_value(), utils::format("{}: the result must hold an Overview", context));
    if (overview && expected) {
        expect(overview->slices == expected->slices, utils::format("{}: the overview slices differ", context));
    }
}

/// Checks both the outcome and that a present result owns an Overview.
void SeratoTagReaderTests::expectStatus(const serato::TagReadResult& result, serato::ReadStatus status)
{
    expectEquals(static_cast<int>(result.status()), static_cast<int>(status));
    expect(tagValue<serato::Overview>(result).has_value() == (status == serato::ReadStatus::present));
}

/// Checks the track information and the Markers2 cue that writeSyntheticTags stores,
/// in the results of reading every tag kind, failing with the container instead of skipping a missing value.
void SeratoTagReaderTests::expectSyntheticValues(
    const std::vector<serato::TagReadResult>& results,
    const juce::String& extension
)
{
    const auto info = tagValue<serato::TrackInfo>(results[5]);
    expect(info.has_value(), utils::format("{} must have track information", extension));
    if (info) {
        expectEquals(info->bpm.value_or(0), 129.5);
        expectEquals(info->key, juce::String("Gm"));
    }

    const auto markers = tagValue<serato::Markers>(results[4]);
    expect(markers.has_value(), utils::format("{} must have Markers2", extension));
    if (markers) {
        expectEquals(static_cast<int>(markers->cues.size()), 1, extension);
    }
    if (markers && !markers->cues.empty()) {
        expectEquals(static_cast<int>(markers->cues.front().positionMilliseconds), 1234);
    }
}

/// Reads the committed rainbow fixtures, which the Rust tests read too.
/// The MP3 and AIFF files hold the overview in a GEOB frame, and the FLAC file in a native comment.
void SeratoTagReaderTests::testRainbowFixtures()
{
    beginTest("The committed rainbow fixtures have 240 overview slices in six colour bands in every container");
    for (const auto* fixtureName :
         {
             "serato_rainbow_stereo_44100_128k.mp3",
             "serato_rainbow_stereo_44100_16.aif",
             "serato_rainbow_stereo_44100_16.flac",
         })
    {
        const auto result = serato::readTag(fixtureFile(fixtureName));
        expectStatus(result, serato::ReadStatus::present);
        const auto overview = tagValue<serato::Overview>(result);
        expect(overview.has_value(), fixtureName);
        if (overview) {
            expectRainbowBands(*overview, fixtureName);
        }
    }
}

/// Checks the slice count and the colour of the first and last slice of every band of a rainbow overview.
void SeratoTagReaderTests::expectRainbowBands(const serato::Overview& overview, const juce::String& fixtureName)
{
    constexpr std::size_t sliceCount {240};
    expectEquals(overview.slices.size(), sliceCount, fixtureName);
    if (overview.slices.size() != sliceCount) {
        return;
    }
    const std::array<juce::uint32, 6> bands {
        0xffff0000,
        0xffffff00,
        0xff00ff00,
        0xff00ffff,
        0xff0000ff,
        0xffff00ff,
    };
    const auto slicesPerBand = sliceCount / bands.size();
    for (std::size_t band = 0; band < bands.size(); ++band) {
        for (const auto slice : {band * slicesPerBand, ((band + 1) * slicesPerBand) - 1}) {
            const auto colour = serato::colourForOverviewSlice(overview.slices[slice], juce::Colours::black);
            expect(
                colour.getARGB() == bands[band],
                utils::format("{} slice {} is {} instead of {:08x}", fixtureName, slice, colour.toString(), bands[band])
            );
        }
    }
}

/// Uses the same literal one-slice values and source order as the Rust extraction contract tests.
void SeratoTagReaderTests::testIndependentOverviewContract()
{
    beginTest("Physical GEOB A B A duplicates retain the first valid slice across containers and ID3 versions");
    const TemporaryDirectory directory;
    std::vector<std::uint8_t> first(18, 37);
    first[0] = 1;
    first[1] = 5;
    auto second = first;
    second[2] = 180;
    const std::vector<std::uint8_t> invalid {1, 5, 0};
    const std::array cases {
        std::vector {first, second, first},
        std::vector {invalid, first, second, first},
        std::vector {first, invalid, second},
    };
    for (const auto* fixture : {"sine_stereo_44100_320k.mp3", "sine_stereo_44100_16.aif", "sine_stereo_44100_16.wav"}) {
        for (const auto version : {3, 4}) {
            for (const auto& payloads : cases) {
                const auto file = directory.copyFixture(fixture);
                expect(writeRawOverviewFrames(file, payloads, version));
                const auto result = serato::readTag(file);
                expectStatus(result, serato::ReadStatus::present);
                const auto overview = tagValue<serato::Overview>(result);
                if (overview) {
                    expectEquals(overview->slices.size(), std::size_t {1});
                    expect(
                        overview->slices.front()
                        == std::to_array<std::uint8_t>({37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37})
                    );
                }
            }
        }
    }
    beginTest("Native duplicate recovery uses the first valid value with strict padding and independent bytes");
    const auto file = directory.copyFixture("sine_stereo_44100_16.flac");
    const auto firstWrapper = flacWrapper(first);
    const auto secondWrapper = flacWrapper(second);
    const auto firstEncoded = juce::Base64::toBase64(firstWrapper.getData(), firstWrapper.getSize());
    const auto secondEncoded = juce::Base64::toBase64(secondWrapper.getData(), secondWrapper.getSize());
    for (const auto& values :
         {
             juce::StringArray {firstEncoded, secondEncoded, firstEncoded},
             juce::StringArray {"!invalid!", firstEncoded, secondEncoded, firstEncoded},
             juce::StringArray {firstEncoded, "!invalid!", secondEncoded},
         })
    {
        expect(writeFlacValues(file, values));
        const auto result = serato::readTag(file);
        expectStatus(result, serato::ReadStatus::present);
        const auto overview = tagValue<serato::Overview>(result);
        if (overview) {
            expectEquals(overview->slices.size(), std::size_t {1});
            expect(std::ranges::all_of(overview->slices.front(), [](auto cell) { return cell == 37; }));
        }
    }
    auto padded = firstWrapper;
    const std::uint8_t zero = 0;
    padded.append(&zero, 1);
    expect(writeFlacValues(file, {juce::Base64::toBase64(padded.getData(), padded.getSize())}));
    expectStatus(serato::readTag(file), serato::ReadStatus::present);
    expect(writeFlacValues(file, {juce::Base64::toBase64(padded.getData(), padded.getSize()) + "A"}));
    expectStatus(serato::readTag(file), serato::ReadStatus::invalid);
    const auto alias = directory.copyFixture("sine_stereo_44100_16.aif", "alias.aifc");
    const std::array payloads {first};
    expect(writeRawOverviewFrames(alias, payloads, 4));
    expectStatus(serato::readTag(alias), serato::ReadStatus::present);
}

/// Checks the Overview tag lookups in each container and the distinct read outcomes.
void SeratoTagReaderTests::testOverview()
{
    const auto payload = readerPayload();
    const auto expected = serato::Overview::parse(payload);
    const TemporaryDirectory directory;

    beginTest("ID3 lookups borrow file-owned tags without creating absent tags during reads");
    for (const auto* extension : {"mp3", "aif", "wav", "flac"}) {
        const auto file = directory.getChildFile(utils::format("lookup.{}", extension));
        expect(createSyntheticContainer(file));
        const auto before = fileChecksum(file);
        {
            const TagLib::FileRef reference(utils::tagLibFileName(file.getFullPathName()), false);
            expect(!reference.isNull());
            if (reference.isNull()) {
                continue;
            }
            // TagLib eagerly creates an in-memory empty ID3 tag when opening MPEG files, even without a disk tag.
            // The lookup preserves that native behavior without saving or modifying the source file.
            const auto existingTag = serato::findId3Tag(*reference.file());
            expect(existingTag.has_value() == file.hasFileExtension("mp3"), extension);
            const auto tag = serato::findId3Tag(*reference.file(), true);
            expect(tag.has_value(), extension);
            const utils::OptionalRef<const TagLib::ID3v2::Tag> borrowedTag
                = serato::findId3Tag(*reference.file(), true);
            expect(borrowedTag.has_value(), extension);
            if (tag && borrowedTag) {
                expect(&tag->get() == &borrowedTag->get(), extension);
            }
        }
        expect(before.has_value() && before == fileChecksum(file), extension);
    }

    beginTest(
        "GEOB extraction supports MP3, AIFF, WAV, ID3v2.3/v2.4 and text "
        "encodings"
    );
    for (const auto* fixture : {"sine_stereo_44100_320k.mp3", "sine_stereo_44100_16.aif", "sine_stereo_44100_16.wav"}) {
        for (const auto version : {TagLib::ID3v2::v3, TagLib::ID3v2::v4}) {
            for (const auto encoding : {TagLib::String::Latin1, TagLib::String::UTF16, TagLib::String::UTF8}) {
                const auto file = directory.copyFixture(
                    fixture,
                    utils::format(
                        "{}-test.{}",
                        juce::String::fromUTF8("\xc3\xa4"),
                        juce::String(fixture).fromLastOccurrenceOf(".", false, false)
                    )
                );
                expect(writeGeob(file, payload, true, encoding, version));
                const auto before = fileChecksum(file);
                const auto result = serato::readTag(file);
                expectStatus(result, serato::ReadStatus::present);
                expectOverview(result, expected, fixture);
                expect(before.has_value() && before == fileChecksum(file));
            }
        }
    }

    beginTest("Unrelated GEOB is absent and only malformed matching GEOB is invalid");
    {
        const auto file = directory.copyFixture("sine_stereo_44100_16.aif");
        expect(writeGeob(file, payload, false, TagLib::String::UTF16, TagLib::ID3v2::v4, false));
        expectStatus(serato::readTag(file), serato::ReadStatus::absent);
        auto malformed = payload;
        malformed.pop_back();
        expect(writeGeob(file, malformed));
        expectStatus(serato::readTag(file), serato::ReadStatus::invalid);
        malformed = payload;
        malformed[1] = 6;
        expect(writeGeob(file, malformed));
        expectStatus(serato::readTag(file), serato::ReadStatus::invalid);
    }

    beginTest("Oversized and undecodable unrelated GEOB frames do not hide the Serato tags");
    {
        // Larger than any Serato payload, so only the description can tell that it is unrelated.
        constexpr std::size_t foreignBlobBytes {std::size_t {2} * 1024 * 1024};
        TagLib::ByteVector oversized("\0application/octet-stream\0\0Other App Blob\0", 42);
        oversized.append(TagLib::ByteVector(static_cast<unsigned int>(foreignBlobBytes), 7));
        // A UTF-16 description of an odd byte length, which a strict GEOB parser rejects.
        TagLib::ByteVector undecodable("\1application/octet-stream\0\xff\xfe\0\0\xff\xfeO\0t\0h\0e\0r\0x\0\0", 45);
        undecodable.append(TagLib::ByteVector(64, 9));
        for (const auto& body : {oversized, undecodable}) {
            const auto file = directory.copyFixture("serato_rainbow_stereo_44100_128k.mp3");
            expect(addRawMp3Frame(file, rawGeobFrame(body)));
            const auto result = serato::readTag(file);
            expectStatus(result, serato::ReadStatus::present);
            const auto overview = tagValue<serato::Overview>(result);
            expect(overview.has_value());
            if (overview) {
                expectRainbowBands(*overview, "rainbow MP3 with an unrelated GEOB");
            }
        }
    }

    beginTest(
        "FLAC comments support padding, whitespace, omitted padding and "
        "valid later duplicates"
    );
    const auto flacFile = directory.copyFixture("sine_stereo_44100_16.flac");
    const auto wrapper = flacWrapper(payload);
    const auto encoded = juce::Base64::toBase64(wrapper.getData(), wrapper.getSize());
    for (const auto& value :
         {
             encoded,
             encoded.trimCharactersAtEnd("="),
             juce::String(" \t\r\n") + encoded.substring(0, 20) + "\n" + encoded.substring(20),
         })
    {
        expect(writeFlacValues(flacFile, {"!invalid!", value}));
        const auto before = fileChecksum(flacFile);
        const auto result = serato::readTag(flacFile);
        expectStatus(result, serato::ReadStatus::present);
        expectOverview(result, expected, "FLAC comment");
        expect(before.has_value() && before == fileChecksum(flacFile));
    }

    beginTest(
        "FLAC rejects missing wrapper fields, wrong descriptions, "
        "invalid padding and oversized values"
    );
    {
        std::vector<juce::String> invalidValues {"A", "AAAA=AAA", "AA===", encoded + "!"};
        const juce::MemoryBlock missingTerminator("application/octet-stream", 24);
        invalidValues.push_back(juce::Base64::toBase64(missingTerminator.getData(), missingTerminator.getSize()));
        invalidValues.push_back(juce::Base64::toBase64(payload.data(), payload.size()));
        for (const std::size_t offset : {0U, 25U, 26U, 41U}) {
            auto corrupt = wrapper;
            const std::uint8_t changed = 'X';
            corrupt.copyFrom(&changed, static_cast<int>(offset), 1);
            invalidValues.push_back(juce::Base64::toBase64(corrupt.getData(), corrupt.getSize()));
        }
        invalidValues.push_back(juce::String::repeatedString("A", 1'500'000));
        // The first character moved up by 0x100 has the same low byte, which a Latin-1 conversion would keep.
        juce::String nonAscii;
        nonAscii << juce::String::charToString(static_cast<juce::juce_wchar>(0x100 + encoded[0]))
                 << encoded.substring(1);
        invalidValues.push_back(nonAscii);
        for (const auto& value : invalidValues) {
            expect(writeFlacValues(flacFile, {value}));
            expectStatus(serato::readTag(flacFile), serato::ReadStatus::invalid);
        }
    }

    beginTest("Absent, unsupported, I/O failure and cancellation remain distinct");
    {
        expectStatus(serato::readTag(fixtureFile("sine_stereo_44100_16.flac")), serato::ReadStatus::absent);
        expectStatus(serato::readTag(fixtureFile("sine_stereo_44100_16.wav")), serato::ReadStatus::absent);
        expectStatus(serato::readTag(fixtureFile("sine_stereo_44100_aac.m4a")), serato::ReadStatus::unsupported);
        expectStatus(serato::readTag(fixtureFile("broken.wav")), serato::ReadStatus::ioError);
        expectStatus(serato::readTag(directory.getChildFile("missing.mp3")), serato::ReadStatus::ioError);
        expectStatus(
            serato::readTag(flacFile, serato::TagKind::overview, [] { return true; }), serato::ReadStatus::cancelled
        );
        int checks = 0;
        expectStatus(
            serato::readTag(flacFile, serato::TagKind::overview, [&checks] { return ++checks >= 2; }),
            serato::ReadStatus::cancelled
        );
    }
}

/// Checks multi-kind extraction on generated containers and independent track properties.
void SeratoTagReaderTests::testMetadata()
{
    const TemporaryDirectory directory;
    beginTest(
        "Synthetic containers return all kinds independently and recover "
        "later valid duplicates"
    );
    for (const auto* extension : {"mp3", "aif", "wav", "flac"}) {
        const auto file = directory.getChildFile(utils::format("synthetic.{}", extension));
        expect(createSyntheticContainer(file));
        expect(writeSyntheticTags(file));
        const auto before = fileChecksum(file);
        const auto results = serato::readTags(file, serato::ALL_TAG_KINDS);
        expectEquals(static_cast<int>(results.size()), 6, extension);
        for (std::size_t index = 0; index < results.size(); ++index) {
            expectEquals(static_cast<int>(results[index].kind), static_cast<int>(index + 1));
            expectEquals(static_cast<int>(results[index].status()), static_cast<int>(serato::ReadStatus::present));
            expect(serato::serializeTag(results[index]).getSize() > 0);
        }
        if (results.size() == 6) {
            expectSyntheticValues(results, extension);
        }
        expect(before.has_value() && before == fileChecksum(file));
        expect(writeSyntheticTags(file, true));
        const auto mixed = serato::readTags(file, serato::ALL_TAG_KINDS);
        expectEquals(static_cast<int>(mixed.size()), 6, extension);
        for (std::size_t index = 0; index < mixed.size(); ++index) {
            expectEquals(
                static_cast<int>(mixed[index].status()),
                static_cast<int>(index == 2 ? serato::ReadStatus::invalid : serato::ReadStatus::present)
            );
        }
        const auto cancelled = serato::readTags(file, serato::ALL_TAG_KINDS, [] { return true; });
        expectEquals(static_cast<int>(cancelled.size()), 6, extension);
        for (const auto& result : cancelled) {
            expectEquals(static_cast<int>(result.status()), static_cast<int>(serato::ReadStatus::cancelled));
            expect(serato::serializeTag(result).getSize() == 0);
        }
    }

    beginTest(
        "Legacy marker fallback, unrelated frame count and repeated "
        "requested kinds remain independent"
    );
    {
        const auto file = directory.getChildFile("fallback.wav");
        expect(createSyntheticContainer(file));
        expect(writeSyntheticTags(file, false, true, true));
        const auto markers = serato::readTag(file, serato::TagKind::markers);
        expectEquals(static_cast<int>(markers.status()), static_cast<int>(serato::ReadStatus::present));
        const auto value = tagValue<serato::Markers>(markers);
        expect(value.has_value(), "the legacy fallback must supply markers");
        if (value) {
            expectEquals(static_cast<int>(value->cues.size()), 1, "the legacy fallback must have one cue");
        }
        if (value && !value->cues.empty()) {
            expectEquals(static_cast<int>(value->cues.front().positionMilliseconds), 100);
        }
        expectStatus(serato::readTag(file), serato::ReadStatus::present);
        const std::array kinds {
            serato::TagKind::analysis,
            std::bit_cast<serato::TagKind>(std::uint8_t {99}),
            serato::TagKind::analysis,
        };
        const auto results = serato::readTags(file, kinds);
        expectEquals(static_cast<int>(results.size()), 3);
        if (results.size() == 3) {
            expectEquals(static_cast<int>(results[0].status()), static_cast<int>(serato::ReadStatus::present));
            expectEquals(static_cast<int>(results[1].status()), static_cast<int>(serato::ReadStatus::unsupported));
            expectEquals(static_cast<int>(results[2].status()), static_cast<int>(serato::ReadStatus::present));
        }
        expect(serato::readTags(file, {}).empty());
    }

    beginTest(
        "Standard key survives invalid BPM and Analysis alone never "
        "supplies musical key"
    );
    {
        const auto file = directory.getChildFile("properties.wav");
        expect(createSyntheticContainer(file));
        expect(writeSyntheticTags(file));
        const auto& fullPath = file.getFullPathName();
        {
            TagLib::RIFF::WAV::File wav(utils::tagLibFileName(fullPath), false);
            auto properties = wav.properties();
            properties.replace("BPM", TagLib::StringList("nan"));
            wav.setProperties(properties);
            expect(wav.save());
        }
        const auto keyOnly = serato::readTag(file, serato::TagKind::trackInfo);
        expectEquals(static_cast<int>(keyOnly.status()), static_cast<int>(serato::ReadStatus::present));
        const auto info = tagValue<serato::TrackInfo>(keyOnly);
        expect(info.has_value(), "the key alone must supply track information");
        if (info) {
            expect(!info->bpm);
            expectEquals(info->key, juce::String("Gm"));
        }
        {
            TagLib::RIFF::WAV::File wav(utils::tagLibFileName(fullPath), false);
            auto properties = wav.properties();
            properties.erase("BPM");
            properties.erase("INITIALKEY");
            wav.setProperties(properties);
            expect(wav.save());
        }
        expectEquals(
            static_cast<int>(serato::readTag(file, serato::TagKind::analysis).status()),
            static_cast<int>(serato::ReadStatus::present)
        );
        expectEquals(
            static_cast<int>(serato::readTag(file, serato::TagKind::trackInfo).status()),
            static_cast<int>(serato::ReadStatus::absent)
        );
    }
}

/// Checks that track information also carries the album, genre, year, and comment of the standard tags.
void SeratoTagReaderTests::testTrackInfoFields()
{
    const TemporaryDirectory directory;
    beginTest("Track information carries the album, genre, year, and comment of the standard tags");
    {
        const auto tagged = tagValue<serato::TrackInfo>(
            serato::readTag(fixtureFile("tagged_stereo_44100_16.flac"), serato::TagKind::trackInfo)
        );
        expect(tagged.has_value());
        if (tagged) {
            expectEquals(tagged->album, juce::String("Fixtures"));
            expectEquals(tagged->comment, juce::String("Custom comment"));
        }

        const auto file = directory.getChildFile("dates.wav");
        expect(createSyntheticContainer(file));
        expect(writeSyntheticTags(file));
        {
            TagLib::RIFF::WAV::File wav(utils::tagLibFileName(file.getFullPathName()), false);
            auto properties = wav.properties();
            properties.replace("DATE", TagLib::StringList("2024-05-01"));
            properties.replace("GENRE", TagLib::StringList("Techno"));
            wav.setProperties(properties);
            expect(wav.save());
        }
        const auto dated = tagValue<serato::TrackInfo>(serato::readTag(file, serato::TagKind::trackInfo));
        expect(dated.has_value());
        if (dated) {
            expectEquals(dated->year, juce::String("2024"));
            expectEquals(dated->genre, juce::String("Techno"));
        }
    }

    beginTest("Track information of every format matches the shared independent table");
    {
        const auto table = fixtureFile("track_info_expected.tsv");
        expect(table.existsAsFile());
        int cases = 0;
        for (const auto& line : juce::StringArray::fromLines(table.loadFileAsString())) {
            if (line.isEmpty() || line.startsWith("#")) {
                continue;
            }
            const auto fields = juce::StringArray::fromTokens(line, "\t", {});
            expectEquals(fields.size(), 7, line);
            if (fields.size() != 7) {
                continue;
            }
            const auto& fileName = fields[0];
            const auto info
                = tagValue<serato::TrackInfo>(serato::readTag(fixtureFile(fileName), serato::TagKind::trackInfo));
            const auto shown = [](const juce::String& value) { return value.isEmpty() ? juce::String("-") : value; };
            const auto bpm = info && info->bpm ? juce::String(*info->bpm, 2) : juce::String("-");
            expectEquals(bpm, fields[1], fileName + " BPM");
            expectEquals(info ? shown(info->key) : "-", fields[2], fileName + " key");
            expectEquals(info ? shown(info->year) : "-", fields[3], fileName + " year");
            expectEquals(info ? shown(info->genre) : "-", fields[4], fileName + " genre");
            expectEquals(info ? shown(info->album) : "-", fields[5], fileName + " album");
            expectEquals(info ? shown(info->comment) : "-", fields[6], fileName + " comment");
            ++cases;
        }
        expect(cases >= 28);
    }
}

std::unique_ptr<juce::UnitTest> createSeratoTagReaderTests()
{
    return std::make_unique<SeratoTagReaderTests>();
}
}  // namespace audiobatch::tests
