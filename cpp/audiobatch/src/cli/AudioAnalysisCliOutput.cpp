/// Implementation of the CLI result output:
/// the aligned peak, true peak, and loudness table, and the CSV and JSON records with null for silence.
/// The JSON text and the numbers in both machine-readable formats follow serde_json,
/// so the C++ and Rust CLIs write the same text for the same values.

#include "cli/AudioAnalysisCliOutput.h"

#include "analysis/AudioAnalysisFormatting.h"
#include "analysis/AudioAnalysisTypes.h"
#include "cli/AudioAnalysisCli.h"
#include "utils/ConsolePrint.h"
#include "utils/StringFormat.h"
#include "utils/ThreadUtils.h"
#include <fmt/base.h>
#include <string_view>
#include <system_error>

#include <array>
#include <charconv>
#include <cmath>
#include <cstddef>
#include <iterator>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#if JUCE_WINDOWS
#include <cstdio>
#include <fcntl.h>
#include <io.h>
#endif

namespace audiobatch::cli
{
namespace
{
/// Width in characters of the dBFS sample peak column of the results table.
constexpr int CLI_PEAK_COLUMN_WIDTH {7};
/// Width in characters of the dBTP true peak column of the results table.
constexpr int CLI_TRUE_PEAK_COLUMN_WIDTH {7};
/// Width in characters of the LUFS integrated loudness column of the results table.
constexpr int CLI_LOUDNESS_COLUMN_WIDTH {8};
/// Precision used for signed channel means and correlation in machine-readable output.
constexpr double SOURCE_STATISTIC_SCALE {1'000'000.0};
/// Largest decimal exponent of a number that serde_json writes without an exponent.
constexpr int MAXIMUM_PLAIN_DECIMAL_EXPONENT {16};
/// Smallest decimal exponent, exclusive, of a fraction that serde_json writes without an exponent.
constexpr int MINIMUM_PLAIN_DECIMAL_EXPONENT {-5};
/// Spaces per nesting level of the pretty JSON output, as serde_json's pretty writer indents.
constexpr std::size_t JSON_INDENT_SPACES {2};
/// First character code that JSON strings may hold without an escape.
constexpr unsigned JSON_FIRST_PLAIN_CHARACTER {0x20};
/// Base of the decimal exponent digits that std::to_chars writes.
constexpr int DECIMAL_BASE {10};
/// Base of the hexadecimal digits of a JSON Unicode escape.
constexpr unsigned JSON_HEX_BASE {16};

/// Appends a JSON string literal with the escapes serde_json writes, leaving other characters as UTF-8.
void appendJsonString(std::string& output, const juce::String& text)
{
    constexpr std::string_view hexDigits {"0123456789abcdef"};
    output += '"';
    for (const auto character : std::string_view(text.toRawUTF8())) {
        const auto code = static_cast<unsigned>(static_cast<unsigned char>(character));
        switch (character) {
            case '"':
                output += "\\\"";
                break;
            case '\\':
                output += "\\\\";
                break;
            case '\b':
                output += "\\b";
                break;
            case '\f':
                output += "\\f";
                break;
            case '\n':
                output += "\\n";
                break;
            case '\r':
                output += "\\r";
                break;
            case '\t':
                output += "\\t";
                break;
            default:
                if (code < JSON_FIRST_PLAIN_CHARACTER) {
                    output += "\\u00";
                    output += hexDigits[code / JSON_HEX_BASE];
                    output += hexDigits[code % JSON_HEX_BASE];
                } else {
                    output += character;
                }
        }
    }
    output += '"';
}

/// Appends a line break and the indentation of a nesting level to pretty output.
void appendNewLine(std::string& output, const bool pretty, const std::size_t level)
{
    if (pretty) {
        output += '\n';
        output.append(level * JSON_INDENT_SPACES, ' ');
    }
}

/// Appends a value that is not an array or an object as JSON.
void appendJsonScalar(std::string& output, const juce::var& value)
{
    if (value.isVoid() || value.isUndefined()) {
        output += "null";
    } else if (value.isBool()) {
        output += static_cast<bool>(value) ? "true" : "false";
    } else if (value.isDouble()) {
        output += formatMachineNumber(static_cast<double>(value)).toStdString();
    } else if (value.isInt() || value.isInt64()) {
        output += std::to_string(static_cast<juce::int64>(value));
    } else {
        appendJsonString(output, value.toString());
    }
}

/// Appends a value that is a scalar or an array of scalars as JSON at a nesting level.
/// The machine-readable records nest no deeper than that.
void appendJsonField(std::string& output, const juce::var& value, const bool pretty, const std::size_t level)
{
    const auto* array = value.getArray();
    if (array == nullptr) {
        appendJsonScalar(output, value);
        return;
    }
    if (array->isEmpty()) {
        output += "[]";
        return;
    }
    output += '[';
    for (int index = 0; index < array->size(); ++index) {
        if (index > 0) {
            output += ',';
        }
        appendNewLine(output, pretty, level + 1);
        appendJsonScalar(output, array->getReference(index));
    }
    appendNewLine(output, pretty, level);
    output += ']';
}

/// Appends one record object as JSON at a nesting level, with its keys in insertion order.
void appendJsonObject(
    std::string& output,
    const juce::DynamicObject& object,
    const bool pretty,
    const std::size_t level
)
{
    const auto& properties = object.getProperties();
    if (properties.isEmpty()) {
        output += "{}";
        return;
    }
    output += '{';
    bool first = true;
    for (const auto& [name, property] : properties) {
        if (!first) {
            output += ',';
        }
        first = false;
        appendNewLine(output, pretty, level + 1);
        appendJsonString(output, name.toString());
        output += pretty ? ": " : ":";
        appendJsonField(output, property, pretty, level + 1);
    }
    appendNewLine(output, pretty, level);
    output += '}';
}

/// Converts UTF-8 JSON text to a string.
juce::String jsonString(const std::string& output)
{
    return juce::String::fromUTF8(output.data(), static_cast<int>(output.size()));
}

/// Returns the CSV text of one field value, writing numbers and arrays the same way as the JSON output does.
juce::String csvFieldText(const juce::var& value)
{
    if (!value.isDouble() && !value.isArray()) {
        return value.toString();
    }
    std::string output;
    appendJsonField(output, value, false, 0);
    return jsonString(output);
}

/// Formats the sample peak value right-aligned to the fixed dBFS column width.
juce::String formattedPeakColumn(const AudioAnalysisRecord& record)
{
    return formatPeakCompact(static_cast<double>(record.overallPeak)).paddedLeft(' ', CLI_PEAK_COLUMN_WIDTH);
}

/// Formats the true peak value right-aligned to the fixed dBTP column width.
juce::String formattedTruePeakColumn(const AudioAnalysisRecord& record)
{
    return formatTruePeakCompact(record.overallTruePeak).paddedLeft(' ', CLI_TRUE_PEAK_COLUMN_WIDTH);
}

/// Formats the integrated loudness value right-aligned to the fixed LUFS column width.
juce::String formattedIntegratedLoudnessColumn(const AudioAnalysisRecord& record)
{
    return formatLoudnessCompact(record.integratedLufs).paddedLeft(' ', CLI_LOUDNESS_COLUMN_WIDTH);
}

/// Prints the bold column header line to stdout, matching the widths used by the result rows.
void printHeaderRow()
{
    console::printBold(
        "{:>{}}  {:>{}}  {:>{}}  TRACK\n",
        "dBFS",
        CLI_PEAK_COLUMN_WIDTH,
        "dBTP",
        CLI_TRUE_PEAK_COLUMN_WIDTH,
        "LUFS-I",
        CLI_LOUDNESS_COLUMN_WIDTH
    );
}

/// Prints one aligned result line to stdout.
/// The caller chooses the track label so plain analysis can show file names
/// while normalization output can show full output paths.
void printResultRow(const AudioAnalysisRecord& record, const juce::String& trackLabel)
{
    fmt::print(
        "{}  {}  {}  {}\n",
        formattedPeakColumn(record),
        formattedTruePeakColumn(record),
        formattedIntegratedLoudnessColumn(record),
        trackLabel
    );
}

/// Prints JSON or CSV to stdout with the same bytes on every platform.
void printMachineReadable(const juce::String& text)
{
#if JUCE_WINDOWS
    // Text mode would turn the line feeds of redirected output into carriage return and line feed pairs.
    std::fflush(stdout);
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    fmt::print("{}", text);
}

/// Picks the most informative path available for a normalized record,
/// falling back from the cached full path to the file object and finally the bare file name.
juce::String reportedOutputPath(const AudioAnalysisRecord& record)
{
    if (record.fullPath.isNotEmpty()) {
        return record.fullPath;
    }

    if (record.file != juce::File()) {
        return record.file.getFullPathName();
    }

    return record.fileName;
}

/// Converts a linear amplitude to dB rounded to two decimals,
/// or returns a void var, which JSON writes as null, for silence.
juce::var decibelsOrNull(const double amplitude)
{
    if (amplitude <= 0.0) {
        return {};
    }

    return std::round(
               juce::Decibels::gainToDecibels(amplitude, AudioAnalysisRecord::NEGATIVE_INFINITY_LOUDNESS) * 100.0
           )
        / 100.0;
}

/// Rounds a loudness value to two decimals,
/// or returns a void var, which JSON writes as null, for the negative infinity sentinel.
juce::var loudnessOrNull(const double loudness)
{
    if (loudness <= AudioAnalysisRecord::NEGATIVE_INFINITY_LOUDNESS) {
        return {};
    }

    return std::round(loudness * 100.0) / 100.0;
}

/// Builds the machine-readable fields of one record, shared by the CSV and JSON output.
/// The keys keep their insertion order, which is also the CSV column order.
juce::DynamicObject::Ptr buildRecordObject(const AudioAnalysisRecord& record)
{
    juce::DynamicObject::Ptr object = new juce::DynamicObject();
    object->setProperty("path", reportedOutputPath(record));
    object->setProperty("name", record.fileName);
    object->setProperty("format", record.formatName);
    object->setProperty("sampleRate", record.sampleRate);
    object->setProperty("channels", record.channels);
    object->setProperty("bitsPerSample", record.bitsPerSample);
    object->setProperty(
        "durationSeconds",
        std::round(record.durationSeconds * utils::MILLISECONDS_PER_SECOND) / utils::MILLISECONDS_PER_SECOND
    );
    object->setProperty("peakDbfs", decibelsOrNull(std::abs(static_cast<double>(record.overallPeak))));
    object->setProperty("truePeakDbtp", decibelsOrNull(record.overallTruePeak));
    object->setProperty("integratedLufs", loudnessOrNull(record.integratedLufs));
    object->setProperty("maxShortTermLufs", loudnessOrNull(record.maxShortTermLufs));
    const auto rounded = [](const std::optional<double> value, const double scale) -> juce::var {
        return value && std::isfinite(*value) ? juce::var(std::round(*value * scale) / scale) : juce::var();
    };
    const auto& metrics = record.signalMetrics;
    object->setProperty("plrDb", rounded(metrics.plrDb, 100.0));
    object->setProperty("psrDb", rounded(metrics.psrDb, 100.0));
    object->setProperty("crestFactorDb", rounded(metrics.crestFactorDb, 100.0));
    juce::Array<juce::var> offsets;
    for (const auto value : metrics.dcOffsets) {
        offsets.add(rounded(value, SOURCE_STATISTIC_SCALE));
    }
    juce::Array<juce::var> counts;
    for (const auto value : metrics.clipCounts) {
        counts.add(juce::var(static_cast<juce::int64>(value)));
    }
    object->setProperty("dcOffsets", offsets);
    object->setProperty("clipCounts", counts);
    object->setProperty(
        "clipsTotal", record.isReady() ? juce::var(static_cast<juce::int64>(metrics.totalClips())) : juce::var()
    );
    object->setProperty("stereoCorrelation", rounded(metrics.stereoCorrelation, SOURCE_STATISTIC_SCALE));
    object->setProperty("status", formatStatus(record).toLowerCase());
    object->setProperty("error", record.errorMessage);
    return object;
}
}  // namespace

/// Returns the records as CSV text with a header line, one line per record, and a trailing newline.
/// The header is written even when there are no records, so scripts can always parse the columns.
juce::String formatRecordsAsCsv(const std::vector<AudioAnalysisRecord>& records)
{
    juce::StringArray lines;
    juce::StringArray headerFields;

    for (const auto& [name, value] : buildRecordObject(AudioAnalysisRecord {})->getProperties()) {
        headerFields.add(name.toString());
    }
    lines.add(headerFields.joinIntoString(","));

    for (const auto& record : records) {
        const auto object = buildRecordObject(record);
        juce::StringArray fields;

        for (const auto& [name, value] : object->getProperties()) {
            fields.add(utils::escapeCsvField(csvFieldText(value)));
        }
        lines.add(fields.joinIntoString(","));
    }

    return lines.joinIntoString("\n") + "\n";
}

/// Returns the records as a JSON array with LF line endings and a trailing newline, with null for silent levels.
juce::String formatRecordsAsJson(const std::vector<AudioAnalysisRecord>& records)
{
    if (records.empty()) {
        return "[]\n";
    }
    std::string output {"["};
    for (std::size_t index = 0; index < records.size(); ++index) {
        if (index > 0) {
            output += ',';
        }
        appendNewLine(output, true, 1);
        appendJsonObject(output, *buildRecordObject(records[index]), true, 1);
    }
    output += "\n]\n";
    return jsonString(output);
}

/// Returns a finite number as serde_json writes it, or "null" for a value that is not finite.
/// The digits are the shortest that read back to the same double.
/// A number from 1e-5 up to below 1e16 is written without an exponent, with ".0" on a whole number,
/// and others with an exponent such as "1e-6" or "1.25e+20", with a sign on a positive exponent and no zero padding.
juce::String formatMachineNumber(const double value)
{
    if (!std::isfinite(value)) {
        return "null";
    }
    std::array<char, 32> buffer {};
    const auto [end, error]
        = std::to_chars(buffer.data(), std::to_address(buffer.end()), value, std::chars_format::scientific);
    if (error != std::errc {}) {
        return "null";
    }
    std::string_view text(buffer.data(), static_cast<std::size_t>(std::distance(buffer.data(), end)));
    std::string output;
    if (text.starts_with('-')) {
        output += '-';
        text.remove_prefix(1);
    }
    const auto exponentStart = text.find('e');
    std::string digits;
    for (const auto character : text.substr(0, exponentStart)) {
        if (character != '.') {
            digits += character;
        }
    }
    // std::to_chars writes the exponent as a sign and at least two decimal digits.
    const auto exponentText = text.substr(exponentStart + 1);
    int exponent = 0;
    for (const auto character : exponentText.substr(1)) {
        exponent = exponent * DECIMAL_BASE + (character - '0');
    }
    if (exponentText.starts_with('-')) {
        exponent = -exponent;
    }
    const auto length = static_cast<int>(digits.size());
    // The number is 0.digits times ten to the power of pointPosition.
    const auto pointPosition = exponent + 1;
    const auto trailingZeros = pointPosition - length;
    if (trailingZeros >= 0 && pointPosition <= MAXIMUM_PLAIN_DECIMAL_EXPONENT) {
        output += digits;
        output.append(static_cast<std::size_t>(trailingZeros), '0');
        output += ".0";
    } else if (pointPosition > 0 && pointPosition <= MAXIMUM_PLAIN_DECIMAL_EXPONENT) {
        output += std::string_view(digits).substr(0, static_cast<std::size_t>(pointPosition));
        output += '.';
        output += std::string_view(digits).substr(static_cast<std::size_t>(pointPosition));
    } else if (pointPosition > MINIMUM_PLAIN_DECIMAL_EXPONENT && pointPosition <= 0) {
        output += "0.";
        output.append(static_cast<std::size_t>(-pointPosition), '0');
        output += digits;
    } else {
        output += digits.front();
        if (length > 1) {
            output += '.';
            output += std::string_view(digits).substr(1);
        }
        output += pointPosition > 0 ? "e+" : "e";
        output += std::to_string(pointPosition - 1);
    }
    return {output};
}

/// Prints the records in the requested format to stdout.
/// The table shows file names, or full paths when showFullPaths is set, as for normalization output.
/// The table shows only successful records, since failures are already logged to stderr,
/// while CSV and JSON include every record with its status and error.
void printRecords(
    const std::vector<AudioAnalysisRecord>& records,
    const AudioAnalysisOutputFormat format,
    const bool showFullPaths
)
{
    switch (format) {
        case AudioAnalysisOutputFormat::table:
            printHeaderRow();

            for (const auto& record : records) {
                if (!record.hasError()) {
                    printResultRow(record, showFullPaths ? reportedOutputPath(record) : record.fileName);
                }
            }
            break;

        case AudioAnalysisOutputFormat::csv:
            printMachineReadable(formatRecordsAsCsv(records));
            break;

        case AudioAnalysisOutputFormat::json:
            printMachineReadable(formatRecordsAsJson(records));
            break;
    }
}
}  // namespace audiobatch::cli
