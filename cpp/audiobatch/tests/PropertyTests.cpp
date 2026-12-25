/// Property checks with RapidCheck for the formats and rules that the C++ and Rust applications share:
/// the Serato tag parsers and codecs, the spectrogram codec, the copied AIFF chunks, peak-mode normalization gain,
/// the results sort order, strict tag numbers, and the machine-readable number text of the CLI.
/// Each property runs through rc::check inside this juce::UnitTest suite and reports its result with expect.
/// RC_PARAMS="max_success=10000" runs the deep sweep, and a shrunk failure becomes a named example case.

#include "analysis/AudioAnalysisTypes.h"
#include "analysis/SpectrogramData.h"
#include "cli/AudioAnalysisCliOutput.h"
#include "gui/AudioBatchComponentConstants.h"
#include "gui/ResultsSorting.h"
#include "metadata/AudioMetadata.h"
#include "normalization/AudioNormalization.h"
#include "serato/SeratoOverview.h"
#include "serato/SeratoTags.h"
#include "serato/SeratoTagTypes.h"
#include "TestHelpers.h"
#include "TestSuites.h"
#include "utils/AiffChunks.h"
#include "utils/AudioFormatUtils.h"
#include "utils/StringFormat.h"
#include <string_view>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <iterator>
#include <limits>
#include <memory>
#include <random>
#include <rapidcheck.h>
#include <span>
#include <string>
#include <tuple>
#include <vector>

namespace audiobatch::tests
{
namespace
{
/// Characters of the standard Base64 alphabet, indexed by sextet.
constexpr std::string_view BASE64_ALPHABET {"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"};
/// Generated decimal values are drawn as integers and divided by this scale.
constexpr int DECIMAL_SCALE {1'000'000};
/// Length of the id that starts every ID3v2.3 and ID3v2.4 frame.
constexpr int ID3_FRAME_ID_BYTES {4};

/// Encodes bytes as standard Base64 with padding, independently of the decoder under test.
std::string encodeBase64(std::span<const std::uint8_t> bytes)
{
    std::string text;
    for (std::size_t index = 0; index < bytes.size(); index += 3) {
        const auto remaining = bytes.size() - index;
        const std::uint32_t group = (static_cast<std::uint32_t>(bytes[index]) << 16U)
            | (remaining > 1 ? static_cast<std::uint32_t>(bytes[index + 1]) << 8U : 0U)
            | (remaining > 2 ? static_cast<std::uint32_t>(bytes[index + 2]) : 0U);
        text += BASE64_ALPHABET[(group >> 18U) & 63U];
        text += BASE64_ALPHABET[(group >> 12U) & 63U];
        text += remaining > 1 ? BASE64_ALPHABET[(group >> 6U) & 63U] : '=';
        text += remaining > 2 ? BASE64_ALPHABET[group & 63U] : '=';
    }
    return text;
}

/// Returns one frame of each kind that ID3v2.3 has and ID3v2.4 dropped.
std::vector<RawId3Frame> obsoleteId3Frames()
{
    return {
        {.id = "EQUA", .body = std::string("\x10\x80\x64\0\x03", 5)},
        {.id = "RVAD", .body = std::string("\x03\x10\0\x01\0\x01\0\x02\0\x02", 10)},
        {.id = "TDAT", .body = id3Latin1TextBody("1503")},
        {.id = "TIME", .body = id3Latin1TextBody("1245")},
        {.id = "TRDA", .body = id3Latin1TextBody("15th March")},
        {.id = "TSIZ", .body = id3Latin1TextBody("1234")},
    };
}

/// Returns the bytes of text for the span-based decoders.
std::vector<std::uint8_t> textBytes(const std::string& text)
{
    return {text.begin(), text.end()};
}

/// Returns the bytes of a memory block.
std::vector<std::uint8_t> blockBytes(const juce::MemoryBlock& block)
{
    const std::span bytes(static_cast<const std::uint8_t*>(block.getData()), block.getSize());
    return {bytes.begin(), bytes.end()};
}

/// Generates a value in [minimum, maximum] in steps of one millionth.
rc::Gen<double> decimalInRange(const double minimum, const double maximum)
{
    const auto steps = static_cast<int>(std::lround((maximum - minimum) * DECIMAL_SCALE));
    return rc::gen::map(rc::gen::inRange(0, steps + 1), [minimum](const int step) {
        return minimum + static_cast<double>(step) / DECIMAL_SCALE;
    });
}

/// Generates up to eight records with tied and differing names, folders, levels, and analysis outcomes.
/// The folder of each record holds its position, so every path is unique, as in the results table.
std::vector<AudioAnalysisRecord> generateRecords()
{
    const auto count = *rc::gen::inRange(1, 9);
    std::vector<AudioAnalysisRecord> records;
    records.reserve(static_cast<std::size_t>(count));
    for (int index = 0; index < count; ++index) {
        AudioAnalysisRecord record;
        record.fileName = *rc::gen::element<juce::String>(
            "a",
            "A",
            "track 2",
            "track 10",
            "Track 02",
            "track 002",
            "track 020",
            "track-2",
            "track_2",
            "track2",
            "b1",
            "i",
            "I",
            juce::String::fromUTF8("\xc4\xb0"),
            juce::String::fromUTF8("\xc4\xb0 2"),
            "i 10"
        );
        const auto folder = *rc::gen::element<juce::String>("/x", "/X", "/x/", "/x 0", "/x-", "/x0");
        record.fullPath = utils::format("{}{}/{}", folder, index, record.fileName);
        record.overallPeak = static_cast<float>(*decimalInRange(-1.0, 1.0));
        record.integratedLufs = *rc::gen::element(-14.0, -70.0, -23.5);
        record.status = *rc::gen::element(AudioAnalysisStatus::analyzed, AudioAnalysisStatus::failed);
        records.push_back(record);
    }
    return records;
}

/// Returns the paths of the records in their current order.
std::vector<juce::String> recordPaths(const std::vector<AudioAnalysisRecord>& records)
{
    std::vector<juce::String> paths;
    paths.reserve(records.size());
    for (const auto& record : records) {
        paths.push_back(record.fullPath);
    }
    return paths;
}

/// Requires the column comparison to be reflexive, antisymmetric, and transitive over the records.
void checkTotalOrder(const std::vector<AudioAnalysisRecord>& records, const AudioFileTableColumn column)
{
    for (const auto& first : records) {
        RC_ASSERT(results_sorting::compareRecordsByColumn(first, first, column) == 0);
        for (const auto& second : records) {
            const auto forward = results_sorting::compareRecordsByColumn(first, second, column);
            RC_ASSERT((forward < 0) == (results_sorting::compareRecordsByColumn(second, first, column) > 0));
            for (const auto& third : records) {
                if (forward <= 0 && results_sorting::compareRecordsByColumn(second, third, column) <= 0) {
                    RC_ASSERT(results_sorting::compareRecordsByColumn(first, third, column) <= 0);
                }
            }
        }
    }
}
}  // namespace

/// Runs the property checks of the shared formats and rules.
class PropertyTests final : public juce::UnitTest
{
public:
    PropertyTests() : juce::UnitTest("Property checks", "AudioBatch") {}

    /// Runs every property group.
    void runTest() override
    {
        testSeratoCodecs();
        testSpectrogramCodec();
        testAiffChunks();
        testPeakGain();
        testSortOrder();
        testTagNumbers();
        testMachineNumbers();
        testObsoleteFrames();
    }

private:
    /// Checks the Serato Overview cache, the parsers on arbitrary bytes, and canonical Base64.
    void testSeratoCodecs()
    {
        beginTest("The Overview cache representation round-trips with the same bytes");
        expect(rc::check([] {
            const auto sliceCount = *rc::gen::inRange<std::size_t>(1, 300);
            serato::Overview overview;
            overview.slices = *rc::gen::container<std::vector<std::array<std::uint8_t, serato::Overview::BAND_COUNT>>>(
                sliceCount, rc::gen::arbitrary<std::array<std::uint8_t, serato::Overview::BAND_COUNT>>()
            );
            const auto bytes = blockBytes(overview.serialize());
            const auto restored = serato::Overview::deserialize(bytes);
            RC_ASSERT(restored.has_value());
            RC_ASSERT(restored->slices == overview.slices);
            RC_ASSERT(blockBytes(restored->serialize()) == bytes);
        }));

        beginTest("Every Serato parser returns for arbitrary bytes");
        expect(rc::check([](const std::vector<std::uint8_t>& bytes) {
            for (const auto kind : serato::ALL_TAG_KINDS) {
                std::ignore = serato::parseTagPayload(kind, bytes);
                std::ignore = serato::deserializeTag(kind, juce::MemoryBlock(bytes.data(), bytes.size()));
            }
            std::ignore = serato::parseTagPayload(serato::TagKind::markers, bytes, true);
            std::ignore = serato::decodeTagBase64(bytes);
            std::ignore = serato::decodeTagBase64(bytes, true);
            std::ignore = serato::decodeNativeTagBase64(bytes);
        }));

        beginTest("Base64 decodes every canonical encoding and rejects padding that does not complete a group");
        expect(rc::check([] {
            const auto bytes = *rc::gen::nonEmpty<std::vector<std::uint8_t>>();
            const auto padded = encodeBase64(bytes);
            auto unpadded = padded;
            while (unpadded.ends_with('=')) {
                unpadded.pop_back();
            }
            for (const auto& text : {padded, unpadded}) {
                const auto decoded = serato::decodeTagBase64(textBytes(text));
                RC_ASSERT(decoded.has_value());
                RC_ASSERT(blockBytes(*decoded) == bytes);
            }
            if (padded.ends_with("==")) {
                RC_ASSERT(!serato::decodeTagBase64(textBytes(padded.substr(0, padded.size() - 1))).has_value());
            }
        }));
    }

    /// Checks that the shared SPEC codec round-trips and rejects changed lengths.
    void testSpectrogramCodec()
    {
        beginTest("SPEC blobs round-trip with the same bytes, and truncated or extended blobs are rejected");
        expect(rc::check([] {
            SpectrogramData data;
            data.sampleRate = *rc::gen::inRange(1, std::numeric_limits<int>::max());
            data.channelCount = *rc::gen::inRange(1, 3);
            data.lengthInSamples = *rc::gen::inRange<std::int64_t>(1, 16 * SpectrogramData::HOP_SIZE + 1);
            data.samplesPerColumn = SpectrogramData::HOP_SIZE;
            const auto columns = static_cast<std::size_t>(1 + (data.lengthInSamples - 1) / SpectrogramData::HOP_SIZE);
            data.intensities = *rc::gen::container<std::vector<std::uint8_t>>(
                columns * SpectrogramData::FREQUENCY_ROWS, rc::gen::arbitrary<std::uint8_t>()
            );
            RC_ASSERT(isValidSpectrogramData(data));
            const auto block = serializeSpectrogram(data);
            const std::span bytes(static_cast<const std::byte*>(block.getData()), block.getSize());
            const auto restored = deserializeSpectrogram(bytes);
            RC_ASSERT(restored != nullptr);
            RC_ASSERT(restored->intensities == data.intensities);
            RC_ASSERT(serializeSpectrogram(*restored) == block);

            const auto cut = *rc::gen::inRange<std::size_t>(1, 64);
            RC_ASSERT(deserializeSpectrogram(bytes.first(bytes.size() - cut)) == nullptr);
            auto extended = std::vector<std::byte>(bytes.begin(), bytes.end());
            extended.resize(extended.size() + *rc::gen::inRange<std::size_t>(1, 64));
            RC_ASSERT(deserializeSpectrogram(extended) == nullptr);
        }));
    }

    /// Checks that the descriptive AIFF chunks are collected unchanged from generated and arbitrary files.
    void testAiffChunks()
    {
        beginTest("Descriptive AIFF chunks are collected byte for byte between other chunks");
        expect(rc::check([] {
            juce::MemoryBlock file("AIFF", 4);
            juce::MemoryBlock expected;
            const auto count = *rc::gen::inRange(0, 8);
            for (int index = 0; index < count; ++index) {
                const auto chunkId
                    = *rc::gen::element<std::string>("NAME", "(c) ", "MARK", "COMT", "INST", "APPL", "SSND");
                const auto body = *rc::gen::arbitrary<std::vector<std::uint8_t>>();
                const auto chunk = aiffChunk(chunkId, juce::MemoryBlock(body.data(), body.size()));
                file.append(chunk.getData(), chunk.getSize());
                if (chunkId != "APPL" && chunkId != "SSND") {
                    expected.append(chunk.getData(), chunk.getSize());
                }
            }
            juce::MemoryInputStream input(aiffChunk("FORM", file), true);
            RC_ASSERT(utils::readDescriptiveAiffChunks(input) == expected);
        }));

        beginTest("AIFF annotations are read in their order between other chunks");
        expect(rc::check([](const std::vector<std::vector<std::uint8_t>>& annotations) {
            juce::MemoryBlock file("AIFF", 4);
            juce::StringArray expected;
            for (const auto& annotation : annotations) {
                // Printable ASCII, so that the expected text is the same in every encoding.
                std::string text;
                std::ranges::transform(annotation, std::back_inserter(text), [](const std::uint8_t byte) {
                    return static_cast<char>(' ' + (byte % 95));
                });
                const auto annotationChunk = aiffChunk("ANNO", juce::MemoryBlock(text.data(), text.size()));
                const auto otherChunk = aiffChunk("NAME", juce::MemoryBlock(text.data(), text.size()));
                file.append(otherChunk.getData(), otherChunk.getSize());
                file.append(annotationChunk.getData(), annotationChunk.getSize());
                expected.add(juce::String(text));
            }
            juce::MemoryInputStream input(aiffChunk("FORM", file), true);
            RC_ASSERT(utils::readAiffAnnotations(input) == expected);
        }));

        beginTest("Arbitrary AIFF contents never yield more bytes than the file has");
        expect(rc::check([](const std::vector<std::uint8_t>& bytes) {
            juce::MemoryBlock body("AIFF", 4);
            body.append(bytes.data(), bytes.size());
            const auto file = aiffChunk("FORM", body);
            juce::MemoryInputStream input(file, false);
            const auto chunks = utils::readDescriptiveAiffChunks(input);
            RC_ASSERT(chunks.has_value());
            RC_ASSERT(chunks->getSize() <= file.getSize());
            RC_ASSERT(utils::readAiffAnnotations(input).size() * 8 <= static_cast<int>(file.getSize()));
        }));
    }

    /// Checks that peak-mode gain reaches the target within the rounding of the written samples.
    void testPeakGain()
    {
        // The gain and its product are rounded to single precision, at most FLT_EPSILON of full scale together.
        // Writing drops the low bits with the sign kept, so a negative peak can also land one more step beyond.
        // Peaks start above -40 dBFS, so the gain stays within its limit at every target.
        beginTest("Peak-mode gain keeps the written peak within its rounding of the target");
        expect(rc::check([] {
            const auto peak = static_cast<float>(*decimalInRange(0.011, 1.0));
            const auto negative = *rc::gen::arbitrary<bool>();
            const auto bits = *rc::gen::element(16, 24);
            AudioAnalysisRecord record;
            record.overallPeak = negative ? -peak : peak;
            record.status = AudioAnalysisStatus::analyzed;
            AudioNormalizationOptions options;
            options.mode = AudioNormalizationMode::peak;
            options.targetPeakDbfs = *decimalInRange(
                AudioNormalizationOptions::MINIMUM_TARGET_PEAK_DBFS, AudioNormalizationOptions::MAXIMUM_TARGET_PEAK_DBFS
            );
            const auto gain = getNormalizationGain(record, options);
            RC_ASSERT(gain.has_value());
            const std::array input {record.overallPeak};
            std::array<int, 1> pcm {};
            std::array<float, 1> observed {};
            RC_ASSERT(utils::quantizeNormalizedSamples(input, pcm, observed, gain->value, bits).has_value());
            const auto step = std::ldexp(1.0, 1 - bits);
            const auto allowance = static_cast<double>(std::numeric_limits<float>::epsilon()) + (negative ? step : 0.0);
            const auto target = juce::Decibels::decibelsToGain(options.targetPeakDbfs, -1000.0);
            RC_ASSERT(std::abs(static_cast<double>(observed[0])) <= target + allowance);
        }));
    }

    /// Checks that every results table column compares records in a total order.
    void testSortOrder()
    {
        beginTest("Every results table column compares records in a total order");
        expect(rc::check([] {
            const auto records = generateRecords();
            for (const auto column :
                 {
                     AudioFileTableColumn::name,
                     AudioFileTableColumn::path,
                     AudioFileTableColumn::overallPeak,
                     AudioFileTableColumn::integratedLufs,
                     AudioFileTableColumn::status,
                 })
            {
                checkTotalOrder(records, column);
            }
        }));

        beginTest("Sorting gives the same order whatever order the records arrive in");
        expect(rc::check([] {
            const auto records = generateRecords();
            const auto column = *rc::gen::element(
                AudioFileTableColumn::name,
                AudioFileTableColumn::path,
                AudioFileTableColumn::overallPeak,
                AudioFileTableColumn::integratedLufs,
                AudioFileTableColumn::status
            );
            results_sorting::SortState state;
            results_sorting::setPrimarySort(state, column, *rc::gen::arbitrary<bool>());
            auto sorted = records;
            results_sorting::sortRecords(sorted, state);
            auto shuffled = records;
            std::mt19937 random(*rc::gen::arbitrary<std::uint32_t>());
            std::ranges::shuffle(shuffled, random);
            results_sorting::sortRecords(shuffled, state);
            RC_ASSERT(recordPaths(shuffled) == recordPaths(sorted));
            for (std::size_t index = 1; index < sorted.size(); ++index) {
                RC_ASSERT(sorted[index - 1].hasError() <= sorted[index].hasError());
            }
        }));
    }

    /// Checks that strict tag numbers accept plain padded decimals and reject everything else.
    void testTagNumbers()
    {
        beginTest(
            "Plain decimals with space or tab padding parse exactly, and signs or foreign characters are rejected"
        );
        expect(rc::check([] {
            const auto whole = *rc::gen::inRange(0, 1'000'000);
            const auto fraction = *rc::gen::inRange(0, DECIMAL_SCALE);
            const auto number = std::to_string(whole) + "." + std::to_string(fraction);
            const auto padding = *rc::gen::element<std::string>("", " ", "\t", " \t ");
            const auto parsed = serato::parseTagNumber(padding + number + padding);
            RC_ASSERT(parsed.has_value());
            RC_ASSERT(std::bit_cast<std::uint64_t>(*parsed) == std::bit_cast<std::uint64_t>(std::stod(number)));

            const auto foreign = *rc::gen::element('+', '\n', '\r', 'a', ',', '_', '/');
            auto rejected = number;
            rejected.insert(foreign == '+' ? 0 : *rc::gen::inRange<std::size_t>(0, number.size() + 1), 1, foreign);
            RC_ASSERT(!serato::parseTagNumber(rejected).has_value());
        }));
    }

    /// Checks that machine-readable numbers read back exactly in the notation serde_json writes.
    void testMachineNumbers()
    {
        beginTest("Machine-readable numbers read back exactly in serde_json notation");
        expect(rc::check([](const double value) {
            RC_PRE(std::isfinite(value));
            const auto text = cli::formatMachineNumber(value).toStdString();
            RC_ASSERT(std::bit_cast<std::uint64_t>(std::stod(text)) == std::bit_cast<std::uint64_t>(value));
            const auto exponent = text.find('e');
            if (exponent == std::string::npos) {
                RC_ASSERT(text.find('.') != std::string::npos);
                return;
            }
            const auto exponentText = text.substr(exponent + 1);
            const auto digits
                = exponentText.substr(exponentText.starts_with('-') || exponentText.starts_with('+') ? 1 : 0);
            RC_ASSERT(!digits.starts_with('0'));
            RC_ASSERT(exponentText.starts_with('-') || exponentText.starts_with('+'));
            const auto magnitude = std::abs(value);
            RC_ASSERT(magnitude < 1e-5 || magnitude >= 1e16);
        }));
    }

    /// Checks that no frame ID3v2.4 dropped is copied from an ID3v2.3 tag, whichever of them the tag holds.
    void testObsoleteFrames()
    {
        beginTest("No frame that ID3v2.4 dropped survives the copy of any ID3v2.3 tag");
        const TemporaryDirectory directory;
        expect(rc::check([&directory] {
            const auto withYear = *rc::gen::arbitrary<bool>();
            std::vector<RawId3Frame> frames {RawId3Frame {.id = "TIT2", .body = id3Latin1TextBody("Kept")}};
            if (withYear) {
                frames.push_back({.id = "TYER", .body = id3Latin1TextBody("1999")});
            }
            for (const auto& frame : obsoleteId3Frames()) {
                if (*rc::gen::arbitrary<bool>()) {
                    frames.push_back(frame);
                }
            }
            const auto source = mp3WithId3v23Frames(directory, "legacy.mp3", frames);
            const auto output = directory.copyFixture("sine_stereo_44100_16.aif");
            RC_ASSERT(copyMetadata(source, output));
            AudioMetadata metadata;
            RC_ASSERT(readMetadata(output, metadata));
            juce::StringArray frameIds;
            for (const auto& frame : metadata.id3v2Frames) {
                RC_ASSERT(frame.getSize() >= ID3_FRAME_ID_BYTES);
                frameIds.add(juce::String::fromUTF8(static_cast<const char*>(frame.getData()), ID3_FRAME_ID_BYTES));
            }
            frameIds.sort(false);
            RC_ASSERT(frameIds.joinIntoString(" ") == juce::String(withYear ? "TDRC TIT2" : "TIT2"));
        }));
    }
};

std::unique_ptr<juce::UnitTest> createPropertyTests()
{
    return std::make_unique<PropertyTests>();
}
}  // namespace audiobatch::tests
