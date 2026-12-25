/// Tests for the metadata functions on the committed tagged fixture.
/// Covers cross-format text, artwork and opaque ID3v2 preservation, the copy of descriptive AIFF chunks,
/// and processing without stale Serato overviews.

#include "analysis/AudioAnalysis.h"
#include "metadata/AudioMetadata.h"
#include "normalization/AudioNormalization.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/AiffChunks.h"
#include "utils/AudioFormatUtils.h"
#include "utils/FileUtils.h"
#include <initializer_list>
#include <string_view>

#include <aifffile.h>
#include <algorithm>
#include <array>
#include <attachedpictureframe.h>
#include <cstddef>
#include <fileref.h>
#include <flacfile.h>
#include <flacpicture.h>
#include <generalencapsulatedobjectframe.h>
#include <id3v2tag.h>
#include <memory>
#include <mp4file.h>
#include <mpegfile.h>
#include <privateframe.h>
#include <span>
#include <string>
#include <textidentificationframe.h>
#include <tpropertymap.h>
#include <unknownframe.h>
#include <utility>
#include <wavfile.h>

namespace audiobatch::tests
{
namespace
{
/// Returns the first value of a property, or an empty string when the metadata does not have it.
juce::String firstPropertyValue(const AudioMetadata& metadata, const juce::String& key)
{
    for (const auto& property : metadata.properties) {
        if (property.key == key && !property.values.isEmpty()) {
            return property.values[0];
        }
    }

    return {};
}

/// Returns text as the body of a chunk.
juce::MemoryBlock textBody(const std::string_view text)
{
    return {text.data(), text.size()};
}

/// Returns the blocks one after another.
juce::MemoryBlock joinBlocks(const std::initializer_list<juce::MemoryBlock> blocks)
{
    juce::MemoryBlock joined;
    for (const auto& block : blocks) {
        joined.append(block.getData(), block.getSize());
    }
    return joined;
}

/// Returns the descriptive chunks that are copied from a file in memory.
juce::MemoryBlock readChunks(const juce::MemoryBlock& file)
{
    juce::MemoryInputStream input(file, false);
    return utils::readDescriptiveAiffChunks(input).value_or(textBody("unreadable"));
}
}  // namespace

/// Checks that tags survive reading and writing across formats.
class MetadataTests final : public juce::UnitTest
{
public:
    /// Registers metadata preservation checks with the shared test runner.
    MetadataTests() : juce::UnitTest("Metadata", "AudioBatch") {}

    void runTest() override;

private:
    static juce::String onlyFrameText(const TagLib::ID3v2::Tag& tag, const char* frameId);

    static bool hasFrameWithId(const AudioMetadata& metadata, std::string_view frameId);

    void checkAiffChunks();
    void checkCompressedFrames();
    void checkFlacFrames();
    void checkLegacyFrames();

    void checkMappedTextFrames();
    void checkMixedFlacFrames();
    void checkMp4Fields();
    void checkProcessingFrames();
    void checkUnsupportedFrames();
    void checkVorbisConventions();
};

/// Runs the metadata checks.
void MetadataTests::runTest()
{
    AudioMetadata metadata;

    beginTest("Tags are read from a FLAC file");
    {
        expect(readMetadata(fixtureFile("tagged_stereo_44100_16.flac"), metadata));
        expectEquals(firstPropertyValue(metadata, "TITLE"), juce::String("Test Tone"));
        expectEquals(firstPropertyValue(metadata, "ARTIST"), juce::String("AudioBatch"));
        expectEquals(firstPropertyValue(metadata, "ALBUM"), juce::String("Fixtures"));
    }

    beginTest("Tags written to an AIFF file read back unchanged");
    {
        const TemporaryDirectory directory;
        const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
        expect(writeMetadata(output, metadata));

        AudioMetadata written;
        expect(readMetadata(output, written));
        expectEquals(firstPropertyValue(written, "TITLE"), juce::String("Test Tone"));
        expectEquals(firstPropertyValue(written, "ARTIST"), juce::String("AudioBatch"));
        // ffmpeg stores the comment of the fixture as the Vorbis DESCRIPTION field,
        // which is written to the AIFF file as a custom ID3v2 frame.
        expectEquals(firstPropertyValue(written, "DESCRIPTION"), juce::String("Custom comment"));
    }

    checkProcessingFrames();
    checkLegacyFrames();
    checkFlacFrames();
    checkMixedFlacFrames();
    checkUnsupportedFrames();
    checkCompressedFrames();
    checkVorbisConventions();
    checkMappedTextFrames();
    checkMp4Fields();
    checkAiffChunks();

    beginTest("Metadata and artwork reads preserve the source identity");
    {
        const TemporaryDirectory directory;
        for (const auto* fileName :
             {
                 "sine_stereo_44100_16.wav",
                 "sine_stereo_44100_16.aif",
                 "tagged_stereo_44100_16.flac",
                 "sine_stereo_44100_320k.mp3",
             })
        {
            const auto source = directory.copyFixture(fileName);
            const utils::FileIdentity identity(source);
            AudioMetadata read;
            expect(readMetadata(source, read), fileName);
            expect(identity.matches(source), fileName);
            static_cast<void>(readArtworkCandidates(source));
            expect(identity.matches(source), fileName);
        }
    }

    beginTest("An untagged file has no metadata");
    {
        AudioMetadata untagged;
        readMetadata(fixtureFile("sine_stereo_44100_16.wav"), untagged);
        expect(untagged.isEmpty());
    }
}

/// Returns the text of the only frame with the given ID, or an empty string when there is not exactly one.
juce::String MetadataTests::onlyFrameText(const TagLib::ID3v2::Tag& tag, const char* frameId)
{
    const auto frames = tag.frameList(frameId);
    return frames.size() == 1 ? juce::String::fromUTF8(frames.front()->toString().toCString(true)) : juce::String();
}

/// Returns true when one of the opaque ID3v2 frames of the metadata starts with the given four character frame ID.
bool MetadataTests::hasFrameWithId(const AudioMetadata& metadata, const std::string_view frameId)
{
    return std::ranges::any_of(metadata.id3v2Frames, [frameId](const juce::MemoryBlock& frame) {
        return frame.getSize() >= frameId.size()
            && std::string_view(static_cast<const char*>(frame.getData()), frameId.size()) == frameId;
    });
}

/// Checks Vorbis totals join their numbers and the encoder field becomes TSSE, as the Rust application writes them.
void MetadataTests::checkVorbisConventions()
{
    beginTest("Vorbis track and disc totals join their numbers, and the encoder becomes TSSE");
    const TemporaryDirectory directory;
    const auto source = directory.copyFixture("tagged_stereo_44100_16.flac");
    const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
    {
        const auto& path = source.getFullPathName();
        TagLib::FLAC::File tagged(utils::tagLibFileName(path), false);
        auto properties = tagged.properties();
        properties.insert("TRACKNUMBER", TagLib::StringList("3"));
        properties.insert("TRACKTOTAL", TagLib::StringList("12"));
        properties.insert("DISCNUMBER", TagLib::StringList("1"));
        properties.insert("TOTALDISCS", TagLib::StringList("2"));
        properties.insert("ENCODER", TagLib::StringList("Lavc vorbis"));
        // A native Serato field becomes a GEOB frame, which must not stop the Vorbis mapping.
        juce::MemoryOutputStream wrapper;
        wrapper.writeString("application/octet-stream");
        wrapper.writeString("");
        wrapper.writeString("Serato Autotags");
        wrapper.write("\1\1", 2);
        const auto encoded = juce::Base64::toBase64(wrapper.getData(), wrapper.getDataSize());
        properties.insert(
            "SERATO_AUTOGAIN", TagLib::StringList(TagLib::String(encoded.toRawUTF8(), TagLib::String::UTF8))
        );
        tagged.setProperties(properties);
        expect(tagged.save());
    }
    expect(copyMetadata(source, output));
    const auto& path = output.getFullPathName();
    const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
    const auto& tag = *tagged.tag();
    expectEquals(static_cast<int>(tag.frameList("GEOB").size()), 1);
    expectEquals(onlyFrameText(tag, "TRCK"), juce::String("3/12"));
    expectEquals(onlyFrameText(tag, "TPOS"), juce::String("1/2"));
    expectEquals(onlyFrameText(tag, "TSSE"), juce::String("Lavc vorbis"));
    for (const auto* frame : tag.frameList("TXXX")) {
        const auto* text = dynamic_cast<const TagLib::ID3v2::UserTextIdentificationFrame*>(frame);
        expect(text != nullptr);
        if (text != nullptr) {
            for (const auto* key : {"TRACKTOTAL", "TOTALDISCS", "ENCODER"}) {
                expect(text->description().upper() != key, key);
            }
        }
    }
}

/// Checks a copied TXXX frame is not duplicated by the standard frame TagLib maps its property to.
void MetadataTests::checkMappedTextFrames()
{
    beginTest("A copied TXXX frame replaces the standard frame generated for the same property");
    const TemporaryDirectory directory;
    const auto source = directory.copyFixture("sine_stereo_44100_16.aif", "source.aif");
    const auto output = directory.copyFixture("sine_stereo_44100_16.aif", "output.aif");
    {
        const auto& path = source.getFullPathName();
        TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        auto mood = std::make_unique<TagLib::ID3v2::UserTextIdentificationFrame>();
        mood->setDescription("MOOD");
        mood->setText("Energetic");
        tagged.tag()->addFrame(mood.release());
        auto key = std::make_unique<TagLib::ID3v2::TextIdentificationFrame>("TKEY", TagLib::String::UTF8);
        key->setText("F#m");
        tagged.tag()->addFrame(key.release());
        auto customKey = std::make_unique<TagLib::ID3v2::UserTextIdentificationFrame>();
        customKey->setDescription("INITIALKEY");
        customKey->setText("F#m");
        tagged.tag()->addFrame(customKey.release());
        tagged.tag()->setTitle("Mood Test");
        expect(tagged.save(TagLib::ID3v2::v4));
    }
    expect(copyMetadata(source, output));
    {
        // The handle closes before the reads below,
        // because Windows refuses to open a file that is held open for writing.
        const auto& path = output.getFullPathName();
        const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        const auto& tag = *tagged.tag();
        expect(tag.frameList("TMOO").isEmpty());
        expectEquals(static_cast<int>(tag.frameList("TXXX").size()), 2);
        expectEquals(onlyFrameText(tag, "TKEY"), juce::String("F#m"));
        expectEquals(onlyFrameText(tag, "TIT2"), juce::String("Mood Test"));
    }
    AudioMetadata original;
    AudioMetadata copied;
    expect(readMetadata(source, original));
    expect(readMetadata(output, copied));
    expect(original.id3v2Frames == copied.id3v2Frames, "Every physical text frame retains its original payload");
}

/// Checks unknown custom frame IDs survive and encrypted known frames stop processing before source replacement.
void MetadataTests::checkUnsupportedFrames()
{
    beginTest("Unknown custom frame IDs survive normalization");
    const TemporaryDirectory directory;
    const auto source = directory.copyFixture("sine_stereo_44100_16.aif");
    {
        const auto& path = source.getFullPathName();
        TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        const TagLib::ByteVector bytes("XABC\0\0\0\4\0\0data", 14);
        auto frame = std::make_unique<TagLib::ID3v2::UnknownFrame>(bytes);
        tagged.tag()->addFrame(frame.release());
        expect(tagged.save(TagLib::ID3v2::v4));
    }
    AudioMetadata before;
    expect(readMetadata(source, before));
    expect(!before.hasUnsupportedId3Frames);
    expect(hasFrameWithId(before, "XABC"), "the custom XABC frame must be read before normalization");
    const auto normalized = normalizeFile(analyzeFile(source), testNormalizationOptions());
    expect(!normalized.hasError(), outcomeError(normalized.outcome));
    AudioMetadata after;
    expect(readMetadata(source, after));
    expect(hasFrameWithId(after, "XABC"), "the custom XABC frame must survive normalization");
    expect(after.id3v2Frames == before.id3v2Frames);

    beginTest("Encrypted known frames keep the original file intact rather than risk tag loss");
    {
        const auto& path = source.getFullPathName();
        TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        auto frame = std::make_unique<TagLib::ID3v2::GeneralEncapsulatedObjectFrame>();
        frame->setDescription("Serato Markers2");
        frame->setObject("opaque encrypted data");
        tagged.tag()->addFrame(frame.release());
        expect(tagged.save(TagLib::ID3v2::v4));
    }
    juce::MemoryBlock original;
    expect(source.loadFileAsData(original));
    const auto bytes = std::span(static_cast<char*>(original.getData()), original.getSize());
    constexpr std::array frameId {'G', 'E', 'O', 'B'};
    const auto frame = std::ranges::search(bytes, frameId);
    expect(!frame.empty());
    if (frame.empty()) {
        return;
    }
    constexpr std::size_t flagsOffset = 9;
    constexpr char encryptionFlag = 4;
    bytes.subspan(static_cast<std::size_t>(frame.begin() - bytes.begin()))[flagsOffset] = encryptionFlag;
    expect(source.replaceWithData(original.getData(), original.getSize()));
    auto options = testNormalizationOptions();
    options.targetPeakDbfs = -12.0;
    const auto result = normalizeFile(analyzeFile(source), options);
    expect(result.hasError());
    juce::MemoryBlock unchanged;
    expect(source.loadFileAsData(unchanged));
    expect(original == unchanged);
}

/// Checks compressed ID3v2.4 frames are decoded and copied, which needs a TagLib that was built with zlib.
void MetadataTests::checkCompressedFrames()
{
    beginTest("A compressed text frame is read and survives conversion to AIFF");
    const TemporaryDirectory directory;
    const auto source = directory.copyFixture("sine_stereo_44100_320k.mp3");
    juce::MemoryBlock audio;
    expect(source.loadFileAsData(audio));

    // UTF-8 text encoding, the description, its terminator, and the value.
    constexpr std::string_view text {"\3Packed\0Kept value", 18};
    juce::MemoryOutputStream compressed;
    {
        juce::GZIPCompressorOutputStream compressor(compressed);
        expect(compressor.write(text.data(), text.size()));
    }

    // Every size is below 128, so a synchsafe integer equals the plain big-endian one.
    constexpr int frameHeaderSize = 10;
    constexpr int dataLengthSize = 4;
    constexpr char compressionAndDataLengthFlags = 0x09;
    const auto frameSize = dataLengthSize + static_cast<int>(compressed.getDataSize());
    expect(frameHeaderSize + frameSize < 128);
    juce::MemoryOutputStream tagged;
    tagged.write("ID3\4\0\0", 6);
    tagged.writeIntBigEndian(frameHeaderSize + frameSize);
    tagged.write("TXXX", 4);
    tagged.writeIntBigEndian(frameSize);
    tagged.writeByte(0);
    tagged.writeByte(compressionAndDataLengthFlags);
    tagged.writeIntBigEndian(static_cast<int>(text.size()));
    tagged.write(compressed.getData(), compressed.getDataSize());
    tagged.write(audio.getData(), audio.getSize());
    expect(source.replaceWithData(tagged.getData(), tagged.getDataSize()));

    AudioMetadata metadata;
    expect(readMetadata(source, metadata));
    expect(!metadata.hasUnsupportedId3Frames);
    expectEquals(firstPropertyValue(metadata, "PACKED"), juce::String("Kept value"));

    const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
    expect(copyMetadata(source, output));
    AudioMetadata copied;
    expect(readMetadata(output, copied));
    expectEquals(firstPropertyValue(copied, "PACKED"), juce::String("Kept value"));
}

/// Checks optional FLAC ID3 tags neither replace native custom values nor accumulate translated objects.
void MetadataTests::checkMixedFlacFrames()
{
    beginTest("Mixed native and ID3 FLAC tags retain custom fields, artwork and stable Serato frame counts");
    const TemporaryDirectory directory;
    const auto source = directory.copyFixture("tagged_stereo_44100_16.flac");
    const auto output = directory.copyFixture("sine_stereo_44100_16.aif", "mixed.aif");
    const auto second = directory.copyFixture("sine_stereo_44100_16.aif", "second.aif");
    const TagLib::ByteVector payload("\0\1\2\xff", 4);
    {
        const auto& path = source.getFullPathName();
        TagLib::FLAC::File tagged(utils::tagLibFileName(path), false);
        auto properties = tagged.properties();
        properties.insert("NATIVE_CUSTOM", TagLib::StringList("native value"));
        juce::MemoryOutputStream wrapper;
        wrapper.writeString("application/octet-stream");
        wrapper.writeString("");
        wrapper.writeString("Serato BeatGrid");
        wrapper.write(payload.data(), payload.size());
        const auto encoded = juce::Base64::toBase64(wrapper.getData(), wrapper.getDataSize());
        properties.insert(
            "SERATO_BEATGRID", TagLib::StringList(TagLib::String(encoded.toRawUTF8(), TagLib::String::UTF8))
        );
        tagged.setProperties(properties);
        auto picture = std::make_unique<TagLib::FLAC::Picture>();
        picture->setMimeType("image/jpeg");
        picture->setType(TagLib::FLAC::Picture::FrontCover);
        picture->setData("native picture");
        tagged.addPicture(picture.release());
        auto text = std::make_unique<TagLib::ID3v2::UserTextIdentificationFrame>();
        text->setDescription("ID3_CUSTOM");
        text->setText("ID3 value");
        auto* tag = tagged.ID3v2Tag(true);
        tag->addFrame(text.release());
        auto object = std::make_unique<TagLib::ID3v2::GeneralEncapsulatedObjectFrame>();
        object->setDescription("Serato BeatGrid");
        object->setMimeType("application/octet-stream");
        object->setObject(payload);
        tag->addFrame(object.release());
        auto id3Picture = std::make_unique<TagLib::ID3v2::AttachedPictureFrame>();
        id3Picture->setMimeType("image/jpeg");
        id3Picture->setType(TagLib::ID3v2::AttachedPictureFrame::BackCover);
        id3Picture->setPicture("ID3 picture");
        tag->addFrame(id3Picture.release());
        expect(tagged.save());
    }
    AudioMetadata metadata;
    expect(readMetadata(source, metadata));
    const auto frameCount = metadata.id3v2Frames.size();
    expect(writeMetadata(source, metadata));
    expect(readMetadata(source, metadata));
    expect(metadata.id3v2Frames.size() == frameCount);
    expect(copyMetadata(source, output));
    expect(copyMetadata(output, second));
    for (const auto& file : {output, second}) {
        AudioMetadata written;
        expect(readMetadata(file, written));
        expectEquals(firstPropertyValue(written, "NATIVE_CUSTOM"), juce::String("native value"));
        expectEquals(firstPropertyValue(written, "ID3_CUSTOM"), juce::String("ID3 value"));
        expectEquals(static_cast<int>(written.pictures.size()), 2);
        const auto& path = file.getFullPathName();
        const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        expectEquals(static_cast<int>(tagged.tag()->frameList("GEOB").size()), 1);
    }
}

/// Checks lossless binary copying and overview removal through in-place normalization.
void MetadataTests::checkProcessingFrames()
{
    beginTest("Processing copies opaque custom frames but drops the Serato overview");
    {
        const TemporaryDirectory directory;
        const auto source = directory.copyFixture("sine_stereo_44100_16.aif", "source.aif");
        const auto output = directory.copyFixture("sine_stereo_44100_16.aif", "output.aif");
        const TagLib::ByteVector payload("\0\1\2\xff", 4);
        {
            const auto& path = source.getFullPathName();
            TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
            TagLib::PropertyMap properties;
            properties.insert("SERATO_OVERVIEW", TagLib::StringList("stale overview"));
            tagged.setProperties(properties);
            for (const auto* description :
                 {
                     "Serato Markers2",
                     "Serato Markers_",
                     "Serato BeatGrid",
                     "Serato Analysis",
                     "Serato Autotags",
                     "Custom Object",
                     "Serato Overview",
                 })
            {
                auto frame = std::make_unique<TagLib::ID3v2::GeneralEncapsulatedObjectFrame>();
                frame->setDescription(description);
                frame->setMimeType("application/octet-stream");
                frame->setFileName("custom.bin");
                frame->setObject(payload);
                tagged.tag()->addFrame(frame.release());
            }
            auto privateFrame = std::make_unique<TagLib::ID3v2::PrivateFrame>();
            privateFrame->setOwner("custom-owner");
            privateFrame->setData(payload);
            tagged.tag()->addFrame(privateFrame.release());
            expect(tagged.save(TagLib::ID3v2::v4));
        }

        expect(copyMetadata(source, output));
        {
            const auto& path = output.getFullPathName();
            const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
            expectEquals(static_cast<int>(tagged.tag()->frameList("GEOB").size()), 6);
            for (const auto* frame : tagged.tag()->frameList("GEOB")) {
                const auto* object = dynamic_cast<const TagLib::ID3v2::GeneralEncapsulatedObjectFrame*>(frame);
                expect(object != nullptr);
                if (object != nullptr) {
                    expect(object->description() != "Serato Overview");
                    expect(object->object() == payload);
                    expect(object->fileName() == "custom.bin");
                    expect(object->mimeType() == "application/octet-stream");
                }
            }
            const auto privateFrames = tagged.tag()->frameList("PRIV");
            expectEquals(static_cast<int>(privateFrames.size()), 1);
            if (!privateFrames.isEmpty()) {
                const auto* privateFrame = dynamic_cast<const TagLib::ID3v2::PrivateFrame*>(privateFrames.front());
                expect(privateFrame != nullptr);
                if (privateFrame != nullptr) {
                    expect(privateFrame->owner() == "custom-owner");
                    expect(privateFrame->data() == payload);
                }
            }
        }

        AudioMetadata expected;
        expect(readMetadata(output, expected));
        expect(firstPropertyValue(expected, "SERATO_OVERVIEW").isEmpty());
        const auto result = normalizeFile(analyzeFile(source), testNormalizationOptions());
        expect(!result.hasError(), outcomeError(result.outcome));
        AudioMetadata normalized;
        expect(readMetadata(source, normalized));
        expect(normalized.id3v2Frames == expected.id3v2Frames);
    }
}

/// Checks opaque data in older ID3v2 versions and non-AIFF source containers.
void MetadataTests::checkLegacyFrames()
{
    beginTest("ID3v2.3 MP3 and WAV custom frames survive conversion to AIFF");
    for (const auto* fixture : {"sine_stereo_44100_320k.mp3", "sine_stereo_44100_16.wav"}) {
        const TemporaryDirectory directory;
        const auto source = directory.copyFixture(fixture);
        const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
        const TagLib::ByteVector payload(256, '\xff');
        {
            const auto& path = source.getFullPathName();
            const TagLib::FileRef reference(utils::tagLibFileName(path), false);
            auto* mpeg = dynamic_cast<TagLib::MPEG::File*>(reference.file());
            auto* wav = dynamic_cast<TagLib::RIFF::WAV::File*>(reference.file());
            expect(mpeg != nullptr || wav != nullptr);
            if (mpeg == nullptr && wav == nullptr) {
                continue;
            }
            auto* tag = mpeg != nullptr ? mpeg->ID3v2Tag(true) : wav->ID3v2Tag();
            for (const auto* description : {"Serato Markers2", "Serato Overview"}) {
                auto frame = std::make_unique<TagLib::ID3v2::GeneralEncapsulatedObjectFrame>();
                frame->setDescription(description);
                frame->setObject(payload);
                tag->addFrame(frame.release());
            }
            if (mpeg != nullptr) {
                expect(mpeg->save(TagLib::MPEG::File::AllTags, TagLib::File::StripNone, TagLib::ID3v2::v3));
            } else {
                expect(wav->save(TagLib::RIFF::WAV::File::AllTags, TagLib::File::StripNone, TagLib::ID3v2::v3));
            }
        }
        expect(copyMetadata(source, output));
        const auto& path = output.getFullPathName();
        const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        const auto frames = tagged.tag()->frameList("GEOB");
        expectEquals(static_cast<int>(frames.size()), 1);
        if (!frames.isEmpty()) {
            const auto* object = dynamic_cast<const TagLib::ID3v2::GeneralEncapsulatedObjectFrame*>(frames.front());
            expect(object != nullptr);
            if (object != nullptr) {
                expect(object->description() == "Serato Markers2");
                expect(object->object() == payload);
            }
        }
    }

    beginTest("An ID3v2.3 date split over TYER, TDAT and TIME survives as one TDRC frame");
    {
        const TemporaryDirectory directory;
        const auto source = directory.copyFixture("sine_stereo_44100_320k.mp3");
        const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
        {
            const auto& path = source.getFullPathName();
            TagLib::MPEG::File mpeg(utils::tagLibFileName(path), false);
            auto properties = mpeg.properties();
            properties.replace("DATE", TagLib::StringList("2024-05-17T10:30"));
            mpeg.setProperties(properties);
            expect(mpeg.save(TagLib::MPEG::File::AllTags, TagLib::File::StripNone, TagLib::ID3v2::v3));
        }
        {
            const auto& path = source.getFullPathName();
            TagLib::MPEG::File mpeg(utils::tagLibFileName(path), false);
            expect(!mpeg.ID3v2Tag()->frameList("TDAT").isEmpty());
        }
        expect(copyMetadata(source, output));
        const auto& path = output.getFullPathName();
        const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        expectEquals(onlyFrameText(*tagged.tag(), "TDRC"), juce::String("2024-05-17T10:30"));
        expect(tagged.tag()->frameList("TDAT").isEmpty());
    }

    beginTest("Frames that ID3v2.4 dropped are not copied from an ID3v2.3 tag");
    {
        const TemporaryDirectory directory;
        const std::array frames {
            RawId3Frame {.id = "TIT2", .body = id3Latin1TextBody("Dated")},
            RawId3Frame {.id = "TYER", .body = id3Latin1TextBody("2001")},
            RawId3Frame {.id = "EQUA", .body = std::string("\x10\x80\x64\0\x03", 5)},
            RawId3Frame {.id = "RVAD", .body = std::string("\x03\x10\0\x01\0\x01\0\x02\0\x02", 10)},
            RawId3Frame {.id = "TDAT", .body = id3Latin1TextBody("1503")},
            RawId3Frame {.id = "TIME", .body = id3Latin1TextBody("1245")},
            RawId3Frame {.id = "TRDA", .body = id3Latin1TextBody("15th March")},
            RawId3Frame {.id = "TSIZ", .body = id3Latin1TextBody("1234")},
        };
        const auto source = mp3WithId3v23Frames(directory, "legacy.mp3", frames);
        const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
        expect(copyMetadata(source, output));
        const auto& path = output.getFullPathName();
        const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        juce::StringArray frameIds;
        for (const auto* frame : tagged.tag()->frameList()) {
            frameIds.add(juce::String::fromUTF8(frame->frameID().data(), static_cast<int>(frame->frameID().size())));
        }
        frameIds.sort(false);
        expectEquals(frameIds.joinIntoString(" "), juce::String("TDRC TIT2"));
        expectEquals(onlyFrameText(*tagged.tag(), "TDRC"), juce::String("2001-03-15T12:45"));
    }
}

/// Checks native FLAC wrappers are translated without losing their original custom text values.
void MetadataTests::checkFlacFrames()
{
    beginTest("Native FLAC Serato fields become usable AIFF objects without the overview");
    {
        const TemporaryDirectory directory;
        const auto source = directory.copyFixture("tagged_stereo_44100_16.flac");
        const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
        const TagLib::ByteVector payload("\0\1\2\xff", 4);
        {
            const auto& path = source.getFullPathName();
            TagLib::FLAC::File tagged(utils::tagLibFileName(path), false);
            auto properties = tagged.properties();
            for (const auto& [key, description] :
                 {
                     std::pair {"SERATO_MARKERS_V2", "Serato Markers2"},
                     std::pair {"SERATO_MARKERS", "Serato Markers_"},
                     std::pair {"SERATO_BEATGRID", "Serato BeatGrid"},
                     std::pair {"SERATO_ANALYSIS", "Serato Analysis"},
                     std::pair {"SERATO_AUTOGAIN", "Serato Autotags"},
                     std::pair {"SERATO_OVERVIEW", "Serato Overview"},
                 })
            {
                juce::MemoryOutputStream wrapper;
                wrapper.writeString("application/octet-stream");
                wrapper.writeString("");
                wrapper.writeString(description);
                wrapper.write(payload.data(), payload.size());
                const auto encoded = juce::Base64::toBase64(wrapper.getData(), wrapper.getDataSize());
                properties.insert(key, TagLib::StringList(TagLib::String(encoded.toRawUTF8(), TagLib::String::UTF8)));
            }
            properties.insert("CUSTOM_DATA", TagLib::StringList("opaque custom value"));
            tagged.setProperties(properties);
            expect(tagged.save());
        }
        expect(copyMetadata(source, output));
        AudioMetadata written;
        expect(readMetadata(output, written));
        expectEquals(firstPropertyValue(written, "CUSTOM_DATA"), juce::String("opaque custom value"));
        expect(firstPropertyValue(written, "SERATO_MARKERS_V2").isNotEmpty());
        expect(firstPropertyValue(written, "SERATO_OVERVIEW").isEmpty());
        const auto& path = output.getFullPathName();
        const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
        expectEquals(static_cast<int>(tagged.tag()->frameList("GEOB").size()), 5);
        for (const auto* frame : tagged.tag()->frameList("GEOB")) {
            const auto* object = dynamic_cast<const TagLib::ID3v2::GeneralEncapsulatedObjectFrame*>(frame);
            expect(object != nullptr);
            if (object != nullptr) {
                expect(object->description() != "Serato Overview");
                expect(object->object() == payload);
            }
        }
    }
}

/// Checks the text frames that the custom fields of an MP4 file become, which the Rust tests expect the same way.
void MetadataTests::checkMp4Fields()
{
    beginTest("Custom iTunes fields of an MP4 file become TXXX frames named in uppercase");
    const TemporaryDirectory directory;
    const auto source = directory.copyFixture("sine_stereo_44100_aac.m4a", "source.m4a");
    const auto output = directory.copyFixture("sine_stereo_44100_16.aif", "output.aif");
    {
        const auto& path = source.getFullPathName();
        TagLib::MP4::File tagged(utils::tagLibFileName(path), false);
        auto& tag = *tagged.tag();
        expect(tag.strip());
        tag.setItem("----:com.apple.iTunes:Crate Names", TagLib::StringList({"Warm Up", "Peak"}));
        tag.setItem("----:com.apple.iTunes:MusicBrainz Album Status", TagLib::StringList("Official"));
        tag.setItem("----:com.apple.iTunes:MOOD", TagLib::StringList("Energetic"));
        tag.setItem("----:com.apple.iTunes:Encoding Params", TagLib::ByteVectorList({"binary"}));
        tag.setItem("----:org.example:Private", TagLib::StringList("Not an iTunes field"));
        expect(tagged.save());
    }
    expect(copyMetadata(source, output));
    const auto& path = output.getFullPathName();
    const TagLib::RIFF::AIFF::File tagged(utils::tagLibFileName(path), false);
    const auto& tag = *tagged.tag();
    const auto userText = [&tag](const char* description) {
        const auto* frame = TagLib::ID3v2::UserTextIdentificationFrame::find(&tag, description);
        return frame != nullptr ? frame->fieldList() : TagLib::StringList();
    };
    expect(userText("CRATE NAMES") == TagLib::StringList({"CRATE NAMES", "Warm Up", "Peak"}));
    expect(userText("MUSICBRAINZ ALBUM STATUS") == TagLib::StringList({"MUSICBRAINZ ALBUM STATUS", "Official"}));
    expectEquals(onlyFrameText(tag, "TMOO"), juce::String("Energetic"));
    expectEquals(static_cast<int>(tag.frameList().size()), 3);
}

/// Checks which chunks are copied, their size limit, and the outputs they are refused for.
void MetadataTests::checkAiffChunks()
{
    const auto title = aiffChunk("NAME", textBody("Odd"));
    const auto note = aiffChunk("ANNO", textBody("Note"));
    const auto empty = aiffChunk("ANNO", {});
    const auto formType = textBody("AIFF");

    beginTest("Descriptive AIFF chunks keep their order and bytes");
    {
        const auto chunks = joinBlocks({
            aiffChunk("COMM", juce::MemoryBlock(18, true)),
            title,
            aiffChunk("APPL", textBody("stoc")),
            aiffChunk("SSND", juce::MemoryBlock(9, true)),
            note,
            empty,
        });
        for (const auto* type : {"AIFF", "AIFC"}) {
            const auto file = aiffChunk("FORM", joinBlocks({textBody(type), chunks}));
            expect(readChunks(file) == joinBlocks({title, note, empty}), type);
        }
        expect(readChunks(aiffChunk("FORM", joinBlocks({textBody("8SVX"), chunks}))).isEmpty());
        expect(readChunks(textBody("RIFF")).isEmpty());
    }

    beginTest("An AIFF chunk past the end of the file or its form is left out");
    {
        const auto complete = aiffChunk("FORM", joinBlocks({formType, title, note}));
        auto cut = complete;
        cut.setSize(cut.getSize() - 1);
        expect(readChunks(cut) == title);
        expect(readChunks(joinBlocks({complete, aiffChunk("AUTH", textBody("Outside"))})) == joinBlocks({title, note}));
    }

    beginTest("AIFF chunks past the size limit are skipped");
    {
        constexpr std::size_t limit {std::size_t {16} * 1024 * 1024};
        const juce::MemoryBlock large(limit - title.getSize() - 8, true);
        const auto exact = joinBlocks({title, aiffChunk("ANNO", large)});
        expectEquals(static_cast<int>(exact.getSize()), static_cast<int>(limit));
        expect(readChunks(aiffChunk("FORM", joinBlocks({formType, exact, empty}))) == exact);
        const auto tooLarge = aiffChunk("ANNO", joinBlocks({large, textBody("0")}));
        const auto file = aiffChunk("FORM", joinBlocks({formType, title, tooLarge, note}));
        expect(readChunks(file) == joinBlocks({title, note}));
    }

    beginTest("AIFF chunks are only added to a complete AIFF file");
    {
        const TemporaryDirectory directory;
        const auto source = directory.getChildFile("source.aif");
        const auto withChunks = aiffChunk("FORM", joinBlocks({formType, title}));
        expect(source.replaceWithData(withChunks.getData(), withChunks.getSize()));
        const auto output = directory.getChildFile("output.aif");
        const auto emptyForm = aiffChunk("FORM", formType);
        for (const auto& contents :
             {
                 textBody("RIFF"),
                 aiffChunk("FORM", textBody("WAVE")),
                 joinBlocks({emptyForm, textBody("0")}),
             })
        {
            expect(output.replaceWithData(contents.getData(), contents.getSize()));
            expect(!utils::copyAiffChunks(source, output));
            juce::MemoryBlock kept;
            expect(output.loadFileAsData(kept));
            expect(kept == contents);
        }
        expect(output.replaceWithData(emptyForm.getData(), emptyForm.getSize()));
        expect(utils::copyAiffChunks(source, output));
        juce::MemoryBlock written;
        expect(output.loadFileAsData(written));
        expect(written == withChunks);
        expect(!utils::copyAiffChunks(directory.getChildFile("missing.aif"), output));
    }
}

/// Creates the metadata suite for registration with the shared runner.
std::unique_ptr<juce::UnitTest> createMetadataTests()
{
    return std::make_unique<MetadataTests>();
}
}  // namespace audiobatch::tests
