/// Tests for the readers of damaged and unusual files.
/// Every file must report the audio that it holds, keep that audio at its original position,
/// and describe what is missing in the notice of the pass, the same way the Rust application does.

#include "analysis/AudioAnalysis.h"
#include "analysis/DecodeFailureTracker.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/AudioFormatUtils.h"
#include <initializer_list>

#include <JuceHeader.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <iterator>
#include <memory>
#include <span>
#include <thread>
#include <utility>
#include <vector>

namespace audiobatch::tests
{
namespace
{
/// Bytes of a file that a test edits.
using Bytes = std::vector<std::uint8_t>;

/// AIFF fixture with 44100 frames of two 16-bit channels.
constexpr auto* AIFF_FIXTURE {"sine_stereo_44100_16.aif"};
/// FLAC fixture with 44100 frames in blocks of FLAC_BLOCK_LENGTH.
constexpr auto* FLAC_FIXTURE {"sine_stereo_44100_16.flac"};
/// WAV fixture with 44100 frames of two 16-bit channels.
constexpr auto* WAV_FIXTURE {"sine_stereo_44100_16.wav"};
/// Samples in each block of the FLAC fixture except the last one.
constexpr juce::int64 FLAC_BLOCK_LENGTH {1024};
/// Frames in the lossless fixtures.
constexpr int FIXTURE_LENGTH {44'100};
/// Bytes without a frame that follow the audio of an MP3 file, several frames long.
constexpr std::size_t TRAILING_BYTES {8192};

/// Returns the contents of a committed fixture.
Bytes fixtureBytes(const char* name)
{
    juce::MemoryBlock data;
    if (!fixtureFile(name).loadFileAsData(data)) {
        return {};
    }
    const std::span contents(static_cast<const std::uint8_t*>(data.getData()), data.getSize());
    return {contents.begin(), contents.end()};
}

/// Returns the offset of the first occurrence of a pattern at or after the start.
std::size_t offsetOf(const Bytes& bytes, const std::span<const std::uint8_t> pattern, const std::size_t start = 0)
{
    const auto found = std::ranges::search(std::span(bytes).subspan(start), pattern);
    return found.empty() ? bytes.size() : static_cast<std::size_t>(found.data() - bytes.data());
}

/// Returns the offset of a chunk id, such as `data`.
std::size_t offsetOfChunk(const Bytes& bytes, const char* chunkId)
{
    std::array<std::uint8_t, 4> pattern {};
    std::memcpy(pattern.data(), chunkId, pattern.size());
    return offsetOf(bytes, pattern);
}

/// Returns the offset of a FLAC frame with a number below 128, which its header stores in one byte.
std::size_t offsetOfFlacFrame(const Bytes& bytes, const std::uint8_t number)
{
    constexpr std::array<std::uint8_t, 2> sync {0xff, 0xf8};
    const auto first = offsetOf(bytes, sync);
    for (auto offset = first; offset + 5 <= bytes.size(); offset = offsetOf(bytes, sync, offset + 1)) {
        if (bytes[offset + 2] == bytes[first + 2] && bytes[offset + 4] == number) {
            return offset;
        }
    }
    return bytes.size();
}

/// Overwrites a 32-bit number, in the byte order of the format.
void setNumber(Bytes& bytes, const std::size_t offset, const std::uint32_t value, const bool bigEndian)
{
    const auto stored
        = bigEndian ? juce::ByteOrder::swapIfLittleEndian(value) : juce::ByteOrder::swapIfBigEndian(value);
    std::memcpy(std::span(bytes).subspan(offset, sizeof(stored)).data(), &stored, sizeof(stored));
}

/// Reads one channel of a whole file in blocks of the given size, or returns nothing when a read fails.
std::vector<float> readChannel(juce::AudioFormatReader& reader, const int blockSize = 512)
{
    std::vector<float> samples(static_cast<std::size_t>(reader.lengthInSamples));
    juce::AudioBuffer<float> buffer(static_cast<int>(reader.numChannels), blockSize);
    for (juce::int64 position = 0; position < reader.lengthInSamples; position += blockSize) {
        const auto count = static_cast<int>(std::min<juce::int64>(blockSize, reader.lengthInSamples - position));
        if (!utils::readFloatSamples(reader, utils::writePointers(buffer), position, count)) {
            return {};
        }
        std::copy_n(
            buffer.getReadPointer(0), count, std::span(samples).subspan(static_cast<std::size_t>(position)).begin()
        );
    }
    return samples;
}

/// Returns true when a range of samples equals the same number of samples at another position of the other file.
bool samplesMatch(
    const std::vector<float>& actual,
    const std::size_t actualStart,
    const std::vector<float>& expected,
    const std::size_t expectedStart,
    const std::size_t count
)
{
    return actualStart + count <= actual.size() && expectedStart + count <= expected.size()
        && std::ranges::equal(
               std::span(actual).subspan(actualStart, count), std::span(expected).subspan(expectedStart, count)
        );
}

/// A sparse stream that stands in for an AIFF file above 2 GiB without storing its samples.
/// It serves the bytes of a header, and after them one byte value that depends on the position.
class HugeAiffStream final : public juce::InputStream
{
public:
    /// Builds the header of the file.
    HugeAiffStream()
    {
        constexpr std::uint32_t audioBytes {FRAMES * 4};
        header = fixtureBytes(AIFF_FIXTURE);
        const auto sound = offsetOfChunk(header, "SSND");
        header.resize(sound + 16);
        setNumber(header, sound + 4, audioBytes + 8, true);
        setNumber(header, offsetOfChunk(header, "COMM") + 10, FRAMES, true);
        setNumber(header, 4, static_cast<std::uint32_t>(header.size()) + audioBytes - 8, true);
        length = static_cast<juce::int64>(header.size()) + audioBytes;
    }

    /// Returns the byte that the stream serves for the samples at a position.
    static std::uint8_t sampleByte(const juce::int64 position)
    {
        return static_cast<std::uint8_t>((static_cast<std::uint64_t>(position) >> 20U) & 0x3fU);
    }

    /// Returns the number of bytes before the samples.
    [[nodiscard]] juce::int64 headerLength() const
    {
        return static_cast<juce::int64>(header.size());
    }

    juce::int64 getTotalLength() override
    {
        return length;
    }
    bool isExhausted() override
    {
        return position >= length;
    }
    juce::int64 getPosition() override
    {
        return position;
    }

    bool setPosition(const juce::int64 newPosition) override
    {
        position = juce::jlimit(juce::int64 {0}, length, newPosition);
        return true;
    }

    int read(void* destination, const int maximumBytes) override
    {
        const auto count = static_cast<int>(std::min<juce::int64>(maximumBytes, length - position));
        for (auto& byte : std::span(static_cast<std::uint8_t*>(destination), static_cast<std::size_t>(count))) {
            byte = position < headerLength() ? header[static_cast<std::size_t>(position)] : sampleByte(position);
            ++position;
        }
        return count;
    }

    /// Frames of the file, whose two 16-bit channels take 3 GiB.
    static constexpr std::uint32_t FRAMES {805'306'368};

private:
    /// Bytes before the samples, with the sizes of the full file.
    Bytes header;
    /// Length of the whole file in bytes.
    juce::int64 length {0};
    /// Next byte to read.
    juce::int64 position {0};
};
}  // namespace

/// Checks what the readers report for damaged and unusual files.
class AudioReaderTests final : public juce::UnitTest
{
public:
    AudioReaderTests() : juce::UnitTest("Audio readers", "AudioBatch") {}

    void runTest() override
    {
        runAiffTests();
        runFlacTests();
        runMp3Tests();
        runWavTests();
    }

private:
    void runAiffTests();
    void runFlacTests();
    void runMp3Tests();
    void runWavTests();

    /// Writes the bytes to a file of the test directory.
    juce::File write(const juce::String& fileName, const Bytes& bytes)
    {
        const auto file = directory.getChildFile(fileName);
        expect(file.replaceWithData(bytes.data(), bytes.size()), fileName);
        return file;
    }

    /// Requires the length and the notice of a full pass, and returns the first channel.
    std::vector<float> readFile(const juce::File& file, const juce::int64 length, const juce::String& notice)
    {
        const auto reader = utils::createAudioReader(file);
        expect(reader != nullptr, file.getFileName());
        if (reader == nullptr) {
            return {};
        }
        expectEquals(reader->lengthInSamples, length, file.getFileName());
        auto samples = readChannel(*reader);
        expect(!samples.empty(), file.getFileName());
        expectEquals(DecodeFailureTracker(*reader).getNotice(), notice, file.getFileName());

        const auto record = analyzeFile(file);
        expect(record.isReady() && !record.hasError(), record.errorMessage);
        expectEquals(static_cast<juce::int64>(record.lengthInSamples), length, file.getFileName());
        return samples;
    }

    TemporaryDirectory directory;
};

/// Checks AIFF files whose header and audio disagree, and files above 2 GiB.
void AudioReaderTests::runAiffTests()
{
    const auto original = fixtureBytes(AIFF_FIXTURE);
    const auto common = offsetOfChunk(original, "COMM") + 10;

    beginTest("An AIFF that ends inside its audio is refused");
    for (const auto missing : {std::size_t {2}, original.size() / 2}) {
        auto bytes = original;
        bytes.resize(bytes.size() - missing);
        const auto file = write("cut.aif", bytes);
        expect(utils::createAudioReader(file) == nullptr);
        expectEquals(analyzeFile(file).errorMessage, juce::String("Unsupported or unreadable audio file"));
        const auto validation
            = utils::validateWrittenAudio(utils::threadLocalFormatManager(), file, 2, FIXTURE_LENGTH, FIXTURE_LENGTH);
        expect(!validation.has_value());
    }

    beginTest("An AIFF without audio is empty");
    {
        auto bytes = original;
        const auto sound = offsetOfChunk(bytes, "SSND");
        bytes.resize(sound + 16);
        setNumber(bytes, sound + 4, 8, true);
        setNumber(bytes, common, 0, true);
        setNumber(bytes, 4, static_cast<std::uint32_t>(bytes.size()) - 8, true);
        const auto record = analyzeFile(write("empty.aif", bytes));
        expect(!record.hasError(), record.errorMessage);
        expectEquals(record.lengthInSamples, std::int64_t {0});
    }

    beginTest("The length of an AIFF is the shorter one of its header and its audio");
    {
        auto bytes = original;
        setNumber(bytes, common, FIXTURE_LENGTH / 2, true);
        readFile(write("half.aif", bytes), FIXTURE_LENGTH / 2, {});
        setNumber(bytes, common, FIXTURE_LENGTH * 2, true);
        readFile(write("double.aif", bytes), FIXTURE_LENGTH, {});
    }

    beginTest("An AIFF above 2 GiB is read to its end");
    {
        auto stream = std::make_unique<HugeAiffStream>();
        const auto audioStart = stream->headerLength();
        juce::AiffAudioFormat format;
        const std::unique_ptr<juce::AudioFormatReader> reader(format.createReaderFor(stream.release(), true));
        expect(reader != nullptr);
        if (reader != nullptr) {
            expectEquals(reader->lengthInSamples, juce::int64 {HugeAiffStream::FRAMES});
            const auto last = reader->lengthInSamples - 1;
            juce::AudioBuffer<float> buffer(2, 1);
            expect(utils::readFloatSamples(*reader, utils::writePointers(buffer), last, 1));
            const auto byte = HugeAiffStream::sampleByte(audioStart + last * 4);
            // Both bytes of a sample have the same value.
            expectWithinAbsoluteError(buffer.getSample(0, 0), static_cast<float>(byte * 0x101) / 32'768.0f, 0.0001f);
        }
    }
}

/// Checks FLAC files that lost audio at different places.
void AudioReaderTests::runFlacTests()
{
    const auto original = fixtureBytes(FLAC_FIXTURE);
    const auto intact = readFile(fixtureFile(FLAC_FIXTURE), FIXTURE_LENGTH, {});
    if (intact.empty()) {
        return;
    }

    beginTest("A damaged FLAC frame becomes silence in its place");
    {
        auto bytes = original;
        std::ranges::fill(std::span(bytes).subspan(offsetOfFlacFrame(bytes, 5) + 100, 100), std::uint8_t {0});
        const auto file = write("damaged.flac", bytes);
        const auto samples
            = readFile(file, FIXTURE_LENGTH, "1 audio section(s) failed to decode, first at sample 5120");
        constexpr std::size_t gapStart {5 * FLAC_BLOCK_LENGTH};
        constexpr std::size_t gapEnd {6 * FLAC_BLOCK_LENGTH};
        expect(samplesMatch(samples, 0, intact, 0, gapStart));
        expect(std::ranges::all_of(std::span(samples).subspan(gapStart, FLAC_BLOCK_LENGTH), [](const float sample) {
            return juce::exactlyEqual(sample, 0.0f);
        }));
        expect(samplesMatch(samples, gapEnd, intact, gapEnd, FIXTURE_LENGTH - gapEnd));

        // Seeking backwards ends up at the same audio as reading forwards.
        const auto reader = utils::createAudioReader(file);
        juce::AudioBuffer<float> buffer(2, 100);
        for (const auto position : {40'000, 5500, 5000, 6100, 0}) {
            expect(utils::readFloatSamples(*reader, utils::writePointers(buffer), position, 100));
            const std::vector<float> block(buffer.getReadPointer(0), std::next(buffer.getReadPointer(0), 100));
            expect(samplesMatch(block, 0, samples, static_cast<std::size_t>(position), 100), juce::String(position));
        }
    }

    beginTest("A FLAC that is cut short ends at its last complete frame");
    {
        auto bytes = original;
        bytes.resize(offsetOfFlacFrame(bytes, 20) + 50);
        const auto samples = readFile(
            write("cut.flac", bytes),
            20 * FLAC_BLOCK_LENGTH,
            "The audio ended at sample 20480 of the 44100 the file states"
        );
        expect(samplesMatch(samples, 0, intact, 0, samples.size()));
    }

    beginTest("A FLAC cut out of a longer file starts at its first frame");
    {
        auto bytes = original;
        const auto first = bytes.begin() + static_cast<std::ptrdiff_t>(offsetOfFlacFrame(bytes, 0));
        const auto kept = bytes.begin() + static_cast<std::ptrdiff_t>(offsetOfFlacFrame(bytes, 10));
        bytes.erase(first, kept);
        const auto samples = readFile(
            write("copied.flac", bytes),
            FIXTURE_LENGTH - (10 * FLAC_BLOCK_LENGTH),
            "The audio ended at sample 33860 of the 44100 the file states"
        );
        expect(samplesMatch(samples, 0, intact, 10 * FLAC_BLOCK_LENGTH, samples.size()));
    }
}

/// Checks the length of MP3 files that are cut short, and seeking at every frame length.
void AudioReaderTests::runMp3Tests()
{
    beginTest("An MP3 that is cut short ends at its last complete frame");
    {
        auto bytes = fixtureBytes("sine_stereo_44100_320k.mp3");
        bytes.resize(bytes.size() / 2);
        // A frame at 320 kbit/s takes 1044 or 1045 bytes, the first one holds the tag,
        // and the leading 1105 samples are the encoder and decoder delay.
        const auto length = (((static_cast<juce::int64>(bytes.size()) / 1045) - 1) * 1152) - 1105;
        // The audio does not always start right after the first tag, here because of a second one.
        const Bytes emptyTag {'I', 'D', '3', 4, 0, 0, 0, 0, 0, 0};
        auto taggedTwice = emptyTag;
        taggedTwice.insert(taggedTwice.end(), bytes.begin(), bytes.end());
        for (const auto& contents : {bytes, taggedTwice}) {
            const auto reader = utils::createAudioReader(write("cut.mp3", contents));
            expect(reader != nullptr);
            if (reader != nullptr) {
                expectEquals(reader->lengthInSamples, length);
                expect(!readChannel(*reader).empty());
                expectEquals(reader->damage.statedLengthInSamples, juce::int64 {FIXTURE_LENGTH});
            }
        }
    }

    beginTest("Readers opened at the same time all count the frames of an MP3 file without a length header");
    {
        // Windows lets a file be opened for writing once, so every reader has to count the frames read-only.
        // The readers share one file object, whose path each of them converts for the tag library.
        // The bytes after the audio make the length estimated from the file size differ from the counted one.
        auto tagged = fixtureBytes("sine_stereo_44100_192k_no_xing.mp3");
        tagged.insert(tagged.end(), TRAILING_BYTES, 0);
        const auto file = write("concurrent.mp3", tagged);
        const auto single = utils::createAudioReader(file);
        const std::unique_ptr<juce::AudioFormatReader> estimated(
            utils::threadLocalFormatManager().createReaderFor(file)
        );
        expect(single != nullptr && estimated != nullptr);
        const auto countedLength = single != nullptr ? single->lengthInSamples : juce::int64 {0};
        expectEquals(countedLength, juce::int64 {NO_XING_FIXTURE_LENGTH});
        expect(estimated != nullptr && estimated->lengthInSamples != countedLength);
        constexpr int threadCount = 8;
        constexpr int readsPerThread = 50;
        std::atomic<int> differingReads {0};
        std::vector<std::thread> threads;
        threads.reserve(threadCount);
        for (int index = 0; index < threadCount; ++index) {
            threads.emplace_back([&file, &differingReads, countedLength] {
                for (int read = 0; read < readsPerThread; ++read) {
                    const auto reader = utils::createAudioReader(file);
                    if (reader == nullptr || reader->lengthInSamples != countedLength) {
                        ++differingReads;
                    }
                }
            });
        }
        for (auto& thread : threads) {
            thread.join();
        }
        expectEquals(differingReads.load(), 0);
    }

    for (const auto& [fixtureName, frameLength] :
         {
             std::pair {"sine_stereo_44100_320k.mp3", 1152},
             std::pair {"sine_stereo_22050_64k.mp3", 576},
             std::pair {"sine_stereo_22050_64k_no_xing.mp3", 576},
             std::pair {"sine_mono_11025_32k.mp3", 576},
         })
    {
        beginTest("Seeking in " + juce::String(fixtureName) + " ends up at the same audio as reading through it");
        const auto reader = utils::createAudioReader(fixtureFile(fixtureName));
        expect(reader != nullptr);
        if (reader == nullptr) {
            continue;
        }
        const auto samples = readChannel(*reader);
        juce::AudioBuffer<float> buffer(static_cast<int>(reader->numChannels), frameLength);
        // The delay is left out of the positions, so this covers starts on both sides of every frame boundary.
        for (auto position = reader->lengthInSamples - frameLength; position >= 0; position -= frameLength / 4) {
            expect(utils::readFloatSamples(*reader, utils::writePointers(buffer), position, frameLength));
            auto largestDifference = 0.0f;
            for (int index = 0; index < frameLength; ++index) {
                largestDifference = std::max(
                    largestDifference,
                    std::abs(buffer.getSample(0, index) - samples[static_cast<std::size_t>(position + index)])
                );
            }
            expectLessThan(largestDifference, 0.00001f, juce::String(position));
        }
    }
}

/// Checks WAV files whose header states more audio than the file holds, and samples in a larger container.
void AudioReaderTests::runWavTests()
{
    const auto original = fixtureBytes(WAV_FIXTURE);
    const auto data = offsetOfChunk(original, "data");
    const auto intact = readFile(fixtureFile(WAV_FIXTURE), FIXTURE_LENGTH, {});

    beginTest("A WAV that was written to a pipe has all of its audio");
    {
        auto bytes = original;
        setNumber(bytes, 4, 0xffffffff, false);
        setNumber(bytes, data + 4, 0xffffffff, false);
        expect(readFile(write("streamed.wav", bytes), FIXTURE_LENGTH, {}) == intact);
    }

    beginTest("A WAV that states slightly more audio than it has is complete");
    {
        auto bytes = original;
        setNumber(bytes, data + 4, (FIXTURE_LENGTH * 4) + 4, false);
        expect(readFile(write("overstated.wav", bytes), FIXTURE_LENGTH, {}) == intact);
    }

    beginTest("A WAV that is cut short keeps the audio that it has");
    {
        auto bytes = original;
        bytes.resize(data + 8 + (std::size_t {20'000} * 4) + 1);
        const auto samples
            = readFile(write("cut.wav", bytes), 20'000, "The audio ended at sample 20000 of the 44100 the file states");
        expect(samplesMatch(samples, 0, intact, 0, samples.size()));
    }

    beginTest("An extensible WAV reports the bits that its samples use");
    {
        constexpr std::array<std::uint8_t, 68> header {
            'R', 'I',  'F', 'F',  68,   0, 0,    0,    'W',  'A', 'V', 'E',  'f',  'm', 't', ' ', 40,
            0,   0,    0,   0xfe, 0xff, 1, 0,    0x44, 0xac, 0,   0,   0x10, 0xb1, 2,   0,   4,   0,
            32,  0,    22,  0,    24,   0, 4,    0,    0,    0,   1,   0,    0,    0,   0,   0,   0x10,
            0,   0x80, 0,   0,    0xaa, 0, 0x38, 0x9b, 0x71, 'd', 'a', 't',  'a',  8,   0,   0,   0,
        };
        Bytes bytes(header.begin(), header.end());
        bytes.insert(bytes.end(), 8, 0);
        const auto record = analyzeFile(write("valid_bits.wav", bytes));
        expect(!record.hasError(), record.errorMessage);
        expectEquals(record.lengthInSamples, std::int64_t {2});
        expectEquals(record.bitsPerSample, 24);
    }
}

std::unique_ptr<juce::UnitTest> createAudioReaderTests()
{
    return std::make_unique<AudioReaderTests>();
}
}  // namespace audiobatch::tests
