/// ImageControlParity hosts two explicit build-tree VST3 bundles without editors or audio hardware:
/// the C++ and the Rust plugin of ImageControl or of MS Control, which the names of the loaded plugins select.
/// Independent delayed-input and analytical expectations complement absolute full-scale null residual limits.
/// Neither implementation supplies expected PCM. DSP mismatches and unsupported common-domain values fail.
/// A baseline run instead compares two builds of the same plugin and requires bit-identical output,
/// which shows that a refactoring changed nothing.
/// A self run compares one bundle with itself, which checks the workloads against a single implementation,
/// and requires the comparison to notice a slightly detuned second render.
/// Recover is compared across the shared 0..200% domain, including its upper endpoint and automation ramps.

#include "tests/PluginParityScenarios.h"
#include <fmt/base.h>
#include <fmt/format.h>
#include <initializer_list>
#include <string_view>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_events/juce_events.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <exception>
#include <filesystem>
#include <functional>
#include <iterator>
#include <limits>
#include <memory>
#include <numbers>
#include <span>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{
/// Absolute residual limits use 1.0 as digital full scale, not output-relative error near a null.
constexpr double MAX_RESIDUAL_FS {1.0e-5};
constexpr double RMS_RESIDUAL_FS {1.0e-6};
/// Independent post-support silence is stricter than pairwise peak parity and permits only FFT roundoff.
constexpr double DRAIN_MAX_FS {1.0e-6};
/// Independent FIR/adapter timing constants, not copied from either loaded plugin's report.
constexpr int PARTITION_FRAMES {256};
/// Silence after the input for the recovery filters of minimum-phase mode, whose slowest pole is above 5 Hz.
/// It decays by more than 130 dB in this time, below the drain limit from any input here.
constexpr double RECOVERY_RINGING_SECONDS {0.5};
/// Sample rate that the kernel sizes are specified for, and the rate of a quick run.
constexpr double REFERENCE_RATE {48'000.0};
/// Length of every control glide of both plugins.
constexpr double GLIDE_SECONDS {0.02};
/// Output gain change of the detuned render in a self run, the smallest step of the parameter.
constexpr double DETUNE_DECIBELS {0.01};
/// Lowest output peak that the detuned render has to change by more than the residual limit.
constexpr double DETUNE_AUDIBLE_PEAK {0.02};
/// Frames of the test signal before the silence that captures the tail.
constexpr int INPUT_FRAMES {20'483};
/// Largest block that the host announces when it prepares a plugin.
constexpr int MAX_BLOCK_FRAMES {512};
/// Deterministic broadband sequence identity, with independent state for each channel.
constexpr std::uint32_t NOISE_SEED {0x243f6a88U};

/// What the two compared bundles are to each other:
/// the C++ and the Rust implementation, two builds of one implementation, or the same bundle twice.
enum class Comparison : std::uint8_t { implementations, builds, self };

/// Command-line paths are explicit. No installed plugin search or application storage is used.
struct Options {
    /// The C++ bundle, the earlier build in a baseline run, or the only bundle in a self run.
    juce::File reference;
    /// The Rust bundle under test, or the only bundle in a self run.
    juce::File candidate;
    /// Optional JSON report path.
    juce::File report;
    /// What the bundles are to each other. Anything but two implementations must produce identical bits.
    Comparison comparison {Comparison::implementations};
    /// Runs one sample rate with two block patterns.
    bool quick {false};
};
/// The only effect of one bundle, and whether it names its parameters like the Rust implementation.
struct Plugin {
    juce::PluginDescription description;
    bool rust {false};
};
/// Everything that every case of a run shares.
struct Session {
    std::unique_ptr<juce::AudioPluginFormatManager> formats {std::make_unique<juce::AudioPluginFormatManager>()};
    Product product;
    Plugin reference;
    Plugin candidate;
    Comparison comparison {Comparison::implementations};
};
/// The host conditions of a case: the buses, the sequence of block sizes with its index, and the sample rate.
struct Workload {
    BusLayout layout;
    std::vector<int> blocks;
    double rate {REFERENCE_RATE};
    int pattern {0};
};
/// Statistics retain absolute error for silence and near-zero Delta, where ratios are undefined.
struct Metrics {
    double maximum {0.0};
    double squared {0.0};
    std::uint64_t count {0};
    std::uint64_t nonFinite {0};
    std::uint64_t bitMismatches {0};
    int worstFrame {0};
    int worstChannel {0};
};
/// A render owns all captured samples, including initial latency silence and the complete FIR tail.
struct Render {
    juce::AudioBuffer<float> audio;
    juce::Array<juce::var> parameters;
    juce::Array<juce::var> errors;
    int latency {0};
    int warmup {0};
    double tail {0.0};
};
/// The instance owns the parameters observed by this non-null map until after the map is destroyed.
using ParameterMap = std::vector<std::reference_wrapper<juce::AudioProcessorParameter>>;

/// Rejects invalid setup before any result can accidentally be treated as a successful comparison.
void require(const bool condition, const std::string& message)
{
    if (!condition) {
        throw std::runtime_error(message);
    }
}

/// Transfers a JSON object's ownership directly to JUCE's reference-counted variant.
juce::var object(std::initializer_list<std::pair<juce::Identifier, juce::var>> properties)
{
    auto result = std::make_unique<juce::DynamicObject>();
    for (const auto& [name, value] : properties) {
        result->setProperty(name, value);
    }
    return {result.release()};
}

/// Compares canonical path components rather than string prefixes, rejecting sibling names and symlink escapes.
bool insideRoot(const std::filesystem::path& path, const std::filesystem::path& root)
{
    return std::ranges::mismatch(root, path).in1 == root.end();
}

/// Converts JUCE's Unicode path through the platform-native filesystem encoding without lossy narrow Windows paths.
std::filesystem::path filesystemPath(const juce::String& text)
{
#if JUCE_WINDOWS
    return {text.toWideCharPointer()};
#else
    return {text.toRawUTF8()};
#endif
}

/// Converts a canonical native filesystem path back to JUCE without depending on the process locale.
juce::File juceFile(const std::filesystem::path& path)
{
#if JUCE_WINDOWS
    return {juce::String(path.c_str())};
#else
    return {juce::String::fromUTF8(path.c_str())};
#endif
}

/// Authorizes only explicit repository artifacts or descendants of the caller's explicit Cargo target root.
/// Relative CARGO_TARGET_DIR follows the invocation directory, matching Rust's canonicalize contract.
juce::File checkedBundle(const juce::File& bundle)
{
    require(
        bundle.isDirectory() && bundle.hasFileExtension("vst3"), "Both explicit .vst3 bundle directories are required"
    );
    const auto path = std::filesystem::weakly_canonical(filesystemPath(bundle.getFullPathName()));
    const auto repository = std::filesystem::weakly_canonical(std::filesystem::path(IMAGE_CONTROL_PARITY_REPOSITORY));
    if (!insideRoot(path, repository)) {
        const auto target = juce::SystemStats::getEnvironmentVariable("CARGO_TARGET_DIR", {});
        require(target.isNotEmpty(), "External bundles require an explicit CARGO_TARGET_DIR build root");
        const auto root = std::filesystem::weakly_canonical(filesystemPath(target));
        require(
            std::filesystem::is_directory(root) && insideRoot(path, root),
            "Bundle must be inside the repository or the explicit CARGO_TARGET_DIR build root"
        );
    }
    return juceFile(path);
}

/// Selects the first bundle and what it is compared with, which only one option may do.
void selectReference(Options& options, const juce::String& path, const Comparison comparison)
{
    require(options.reference == juce::File {}, "Give one of --cpp, --baseline, and --self once");
    options.reference = juce::File(path);
    options.comparison = comparison;
}

/// Resolves the explicit paths only after --help has been handled, never scanning standard plugin locations.
Options parseOptions(const std::span<char*> arguments)
{
    Options result;
    for (std::size_t index = 1; index < arguments.size(); ++index) {
        const std::string_view argument(arguments[index]);
        if (argument == "--quick" || argument == "-q") {
            result.quick = true;
            continue;
        }
        require(index + 1 < arguments.size(), fmt::format("Missing value for {}", argument));
        const juce::String path(arguments[++index]);
        require(juce::File::isAbsolutePath(path), "Plugin and report paths must be absolute");
        if (argument == "--cpp" || argument == "-C" || argument == "-c") {
            selectReference(result, path, Comparison::implementations);
        } else if (argument == "--baseline" || argument == "-b") {
            selectReference(result, path, Comparison::builds);
        } else if (argument == "--self" || argument == "-s") {
            selectReference(result, path, Comparison::self);
        } else if (argument == "--rust" || argument == "-r") {
            result.candidate = juce::File(path);
        } else if (argument == "--report" || argument == "-o") {
            result.report = juce::File(path);
        } else {
            require(false, fmt::format("Unknown option {}", argument));
        }
    }
    result.reference = checkedBundle(result.reference);
    if (result.comparison == Comparison::self) {
        require(result.candidate == juce::File {}, "A self run takes no second bundle");
        result.candidate = result.reference;
        return result;
    }
    result.candidate = checkedBundle(result.candidate);
    require(result.reference != result.candidate, "The two plugin bundle paths must differ");
    return result;
}

/// Reads the only effect of one exact bundle through JUCE's actual VST3 format manager.
juce::PluginDescription describe(const juce::AudioPluginFormatManager& formats, const juce::File& bundle)
{
    juce::OwnedArray<juce::PluginDescription> descriptions;
    require(formats.getNumFormats() == 1, "Only VST3 may be registered");
    formats.getFormat(0)->findAllTypesForFile(descriptions, bundle.getFullPathName());
    require(descriptions.size() == 1, "Expected exactly one effect in the explicit bundle");
    return *descriptions[0];
}

/// Registers VST3, and selects the product and both effects by the names of the loaded plugins.
/// Two implementations must be the C++ and the Rust plugin of one product, and two builds the same plugin.
Session openSession(const Options& options)
{
    Session session;
    session.comparison = options.comparison;
    session.formats->addFormat(std::make_unique<juce::VST3PluginFormat>());
    session.reference.description = describe(*session.formats, options.reference);
    session.candidate.description = describe(*session.formats, options.candidate);
    const auto referenceName = session.reference.description.name.toStdString();
    const auto candidateName = session.candidate.description.name.toStdString();
    for (const auto& product : {imageControlProduct(), msControlProduct()}) {
        if (referenceName == product.cppName || referenceName == product.rustName) {
            session.product = product;
        }
    }
    const auto& product = session.product;
    require(!product.scenarios.empty(), fmt::format("Unknown plugin {}", referenceName));
    session.reference.rust = referenceName == product.rustName;
    session.candidate.rust = candidateName == product.rustName;
    if (options.comparison == Comparison::implementations) {
        require(
            referenceName == product.cppName && candidateName == product.rustName,
            fmt::format(
                "Expected the C++ and the Rust plugin of one product, not {} and {}", referenceName, candidateName
            )
        );
    } else {
        require(referenceName == candidateName, fmt::format("{} is no build of {}", candidateName, referenceName));
    }
    return session;
}

/// Creates an independent instance of one effect.
std::unique_ptr<juce::AudioPluginInstance> load(
    const juce::AudioPluginFormatManager& formats,
    const Plugin& plugin,
    const double rate
)
{
    juce::String error;
    auto instance = formats.createPluginInstance(plugin.description, rate, MAX_BLOCK_FRAMES, error);
    require(
        instance != nullptr,
        fmt::format("Cannot load {}: {}", plugin.description.fileOrIdentifier.toStdString(), error.toStdString())
    );
    return instance;
}

/// Parses the actual readback independently, including both implementations' units and muted gain spelling.
double readPlain(const juce::String& text, const ParameterSpec& spec)
{
    const auto kind = spec.kind;
    if (kind == Kind::choice) {
        const auto choice = std::ranges::find(spec.choices, text.trim().toStdString());
        require(choice != spec.choices.end(), fmt::format("Unknown choice {}", text.toStdString()));
        return static_cast<double>(std::ranges::distance(spec.choices.begin(), choice));
    }
    const auto value = text.trim().toLowerCase();
    if (kind == Kind::toggle) {
        require(value == "on" || value == "off", "Invalid boolean readback");
        return value == "on" ? 1.0 : 0.0;
    }
    if (value == "off" || value.contains("inf")) {
        return kind == Kind::gain ? -60.0 : 0.0;
    }
    if (value == "c") {
        return 0.0;
    }
    const auto number = value.retainCharacters("-+.0123456789");
    require(number.isNotEmpty(), fmt::format("Unreadable parameter text {}", text.toStdString()));
    auto result = number.getDoubleValue();
    if (kind == Kind::frequency && value.contains("khz")) {
        result *= 1000.0;
    }
    if (kind == Kind::pan && value.endsWith("l")) {
        result = -std::abs(result);
    }
    return result;
}

/// Discovers all names once per instance, asserts a one-to-one control map, and retains no nullable parameters.
ParameterMap mapParameters(
    const juce::AudioPluginInstance& instance,
    const std::vector<ParameterSpec>& specs,
    const bool rust
)
{
    require(
        instance.getParameters().size() == static_cast<int>(specs.size()),
        fmt::format("Expected exactly {} exposed parameters", specs.size())
    );
    ParameterMap result;
    for (const auto& spec : specs) {
        const auto& name = rust ? spec.rustName : spec.cppName;
        int matches = 0;
        for (auto* parameter : instance.getParameters()) {
            if (parameter->getName(100).toStdString() == name) {
                result.emplace_back(*parameter);
                ++matches;
            }
        }
        require(matches == 1, fmt::format("Expected one parameter named {}", name));
        // Only the appended routing triplets share their host positions across both implementations.
        const auto index = static_cast<int>(result.size()) - 1;
        if (index >= FIRST_BAND_ROUTING) {
            require(
                instance.getParameters()[index] == &result.back().get(),
                fmt::format("Expected {} at host index {}", name, index)
            );
        }
    }
    return result;
}

/// Produces unambiguous host text, avoiding any assumed normalized-to-plain range for hosted parameters.
juce::String targetText(const ParameterSpec& spec, const double value)
{
    if (spec.kind == Kind::toggle) {
        return value >= 0.5 ? "On" : "Off";
    }
    if (spec.kind == Kind::choice) {
        return {spec.choices.at(static_cast<std::size_t>(std::lround(value)))};
    }
    return {value, 6};
}

/// Applies a value through the real controller and records quantization/domain failures instead of silently clamping.
void apply(
    const Setting& setting,
    const ParameterMap& parameters,
    const std::vector<ParameterSpec>& specs,
    Render& render,
    const int frame
)
{
    const auto index = static_cast<std::size_t>(setting.parameter);
    auto& parameter = parameters.at(index).get();
    const auto& spec = specs.at(index);
    require(
        spec.kind != Kind::recover || (setting.value >= 0.0 && setting.value <= RECOVER_COMMON_MAX_PERCENT),
        "Recover parity targets must be inside the explicit shared 0..200% domain"
    );
    const auto text = targetText(spec, setting.value);
    const auto normalized = parameter.getValueForText(text);
    parameter.setValueNotifyingHost(normalized);
    const auto readback = parameter.getText(parameter.getValue(), 128);
    const auto plain = readPlain(readback, spec);
    // Host displays round frequencies. Test targets are exactly on the common display/parameter grid.
    const double tolerance = spec.kind == Kind::frequency ? 0.51 : 0.011;
    const bool accepted = std::isfinite(normalized) && std::abs(plain - setting.value) <= tolerance;
    render.parameters.add(object({
        {"parameter", juce::String(spec.rustName)},
        {"frame", frame},
        {"requested", setting.value},
        {"normalized", static_cast<double>(normalized)},
        {"readback", readback},
        {"accepted", accepted},
    }));
    if (!accepted) {
        render.errors.add(
            juce::String(
                fmt::format(
                    "{} at {}: requested {}, read back {}", spec.rustName, frame, setting.value, readback.toStdString()
                )
            )
        );
    }
}

/// Computes the independent kernel size from the documented power-of-two sample-rate scaling rule.
int halfLength(const double rate)
{
    int result = 4096;
    double reference = REFERENCE_RATE;
    while (rate > reference) {
        result *= 2;
        reference *= 2.0;
    }
    return result;
}

/// Returns whether a plain value of the Phase choice selects minimum-phase mode.
bool isMinimumPhase(const double phase)
{
    return phase > LINEAR_PHASE;
}

/// Computes the latency of a phase mode, the kernel half length and one partition, or none in minimum-phase mode.
int phaseLatency(const double phase, const double rate)
{
    return isMinimumPhase(phase) ? 0 : halfLength(rate) + PARTITION_FRAMES;
}

/// Returns the input frame where an event takes effect.
int eventFrame(const Event& event, const double rate)
{
    return event.frame + (event.afterGlide ? static_cast<int>(std::lround(rate * GLIDE_SECONDS)) : 0);
}

/// Returns the value that a list of settings leaves a parameter at, or the current one when they leave it alone.
double selectedValue(const std::vector<Setting>& settings, const int parameter, const double current)
{
    double result = current;
    for (const auto& setting : settings) {
        if (setting.parameter == parameter) {
            result = setting.value;
        }
    }
    return result;
}

/// Returns the value of a parameter before the first event of a scenario.
double initialValue(const Product& product, const Scenario& scenario, const int parameter)
{
    return selectedValue(
        scenario.settings, parameter, product.parameters.at(static_cast<std::size_t>(parameter)).neutral
    );
}

/// Counts the frames that hold the whole response to an input and two partitions of verified drain.
/// The bound comes from the filter designs, so it cannot shrink when a plugin under-reports its tail.
int renderedFrames(const Product& product, const Scenario& scenario, const int inputFrames, const double rate)
{
    double phase = initialValue(product, scenario, product.phaseParameter);
    for (const auto& event : scenario.events) {
        phase = selectedValue(event.settings, product.phaseParameter, phase);
    }
    const int ringing = isMinimumPhase(phase) ? static_cast<int>(std::ceil(rate * RECOVERY_RINGING_SECONDS)) : 0;
    return inputFrames + phaseLatency(LINEAR_PHASE, rate) + halfLength(rate) + ringing + 2 * PARTITION_FRAMES;
}

/// Records a reported latency that differs from the independent expectation for the selected phase mode.
/// This host processes on the message thread, where both plugins publish a Phase change before the block returns.
void checkLatency(const juce::AudioPluginInstance& instance, const int expectedLatency, const int frame, Render& render)
{
    const int latency = instance.getLatencySamples();
    if (latency != expectedLatency) {
        render.errors.add(
            juce::String(
                fmt::format("Latency {} at {} differs from independent expectation {}", latency, frame, expectedLatency)
            )
        );
    }
}

/// Applies source transforms independently of production processing, without assuming recovery channel symmetry.
std::array<float, 2> transformInput(std::array<float, 2> values, const Signal signal, const int frame, const int frames)
{
    switch (signal) {
        case Signal::ordinary:
            break;
        case Signal::antiPhase:
            values[1] = -values[0];
            break;
        case Signal::swapped:
            std::swap(values[0], values[1]);
            break;
        case Signal::inverted:
            values[0] = -values[0];
            values[1] = -values[1];
            break;
        case Signal::impulse:
            values = {frame == 0 ? 0.25F : 0.0F, frame == frames - 1 ? -0.125F : 0.0F};
            break;
        case Signal::silence:
            values = {};
            break;
    }
    return values;
}

/// Generates deterministic, sub-full-scale multitone/noise with endpoint impulses and explicit channel transforms.
juce::AudioBuffer<float> makeInput(const int channels, const int frames, const double rate, const Signal signal)
{
    if ((channels != 1 && channels != 2) || frames <= 0) {
        throw std::runtime_error("Independent source requires positive mono/stereo dimensions");
    }
    juce::AudioBuffer<float> result(channels, frames);
    std::uint32_t state = NOISE_SEED;
    constexpr std::array frequencies {37.0, 173.0, 997.0, 4321.0, 15'731.0};
    for (int frame = 0; frame < frames; ++frame) {
        std::array<float, 2> values {};
        for (int channel = 0; channel < 2; ++channel) {
            state ^= state << 13U;
            state ^= state >> 17U;
            state ^= state << 5U;
            // A 24-bit bounded uniform source avoids implementation-defined integer distributions.
            double value = (static_cast<double>(state >> 8U) / 16'777'216.0 - 0.5) * 0.04;
            for (std::size_t tone = 0; tone < frequencies.size(); ++tone) {
                const auto phase = 2.0 * std::numbers::pi * frequencies[tone] * static_cast<double>(frame) / rate
                    + static_cast<double>(channel) * (0.3 + static_cast<double>(tone) * 0.41);
                value += 0.035 * std::sin(phase);
            }
            if (frame == 0 || frame == frames - 1) {
                value += channel == 0 ? 0.125 : -0.09375;
            }
            values.at(static_cast<std::size_t>(channel)) = static_cast<float>(value);
        }
        values = transformInput(values, signal, frame, frames);
        for (int channel = 0; channel < channels; ++channel) {
            result.setSample(channel, frame, values.at(static_cast<std::size_t>(channel)));
        }
    }
    return result;
}

/// Uses an explicitly byte-ordered FNV-1a fingerprint, preserving signed zero and exact-neutral sample identity.
std::string checksum(const juce::AudioBuffer<float>& audio)
{
    std::uint64_t hash = 0xcbf29ce484222325ULL;
    for (int frame = 0; frame < audio.getNumSamples(); ++frame) {
        for (int channel = 0; channel < audio.getNumChannels(); ++channel) {
            const auto bits = std::bit_cast<std::uint32_t>(audio.getSample(channel, frame));
            for (unsigned shift = 0; shift < 32U; shift += 8U) {
                hash ^= (bits >> shift) & 0xffU;
                hash *= 0x100000001b3ULL;
            }
        }
    }
    return fmt::format("{:016x}", hash);
}

/// Performs a complete offline render after silent settling, with sample-identical automation boundaries and no editor.
/// The reported latency must follow the Phase parameter after the settling,
/// after every change, and in a new preparation.
Render render(
    const Session& session,
    const Plugin& plugin,
    const Scenario& scenario,
    const Workload& workload,
    const juce::AudioBuffer<float>& input
)
{
    Render result;
    const auto& product = session.product;
    const auto& specs = product.parameters;
    const auto& blocks = workload.blocks;
    const double rate = workload.rate;
    require(
        scenario.events.empty() || eventFrame(scenario.events.back(), rate) < input.getNumSamples(),
        "Automation must stop before the independent input endpoint"
    );
    const auto instancePointer = load(*session.formats, plugin, rate);
    auto& instance = *instancePointer;
    const auto parameters = mapParameters(instance, specs, plugin.rust);
    instance.releaseResources();
    const int inputs = workload.layout.inputs;
    const int outputs = workload.layout.outputs;
    const int channels = std::max(inputs, outputs);
    auto layout = instance.getBusesLayout();
    layout.inputBuses.set(0, juce::AudioChannelSet::canonicalChannelSet(inputs));
    layout.outputBuses.set(0, juce::AudioChannelSet::canonicalChannelSet(outputs));
    require(instance.setBusesLayout(layout), "Plugin rejected the bus layout");
    instance.setNonRealtime(true);
    instance.prepareToPlay(rate, MAX_BLOCK_FRAMES);
    for (std::size_t index = 0; index < specs.size(); ++index) {
        apply({.parameter = static_cast<int>(index), .value = specs[index].neutral}, parameters, specs, result, -1);
    }
    for (const auto& setting : scenario.settings) {
        apply(setting, parameters, specs, result, -1);
    }
    juce::MidiBuffer midi;
    juce::AudioBuffer<float> buffer(channels, MAX_BLOCK_FRAMES);
    // Text edits travel through VST3 parameter queues on process(), not prepare().
    // Warm zeros settle all 20 ms ramps and synchronous crossover replacements before recording the entire response.
    double phase = initialValue(product, scenario, product.phaseParameter);
    result.warmup = 2 * phaseLatency(LINEAR_PHASE, rate) + static_cast<int>(std::ceil(rate * 0.025));
    for (int offset = 0; offset < result.warmup; offset += MAX_BLOCK_FRAMES) {
        buffer.setSize(channels, std::min(MAX_BLOCK_FRAMES, result.warmup - offset), false, false, true);
        buffer.clear();
        instance.processBlock(buffer, midi);
    }
    result.latency = instance.getLatencySamples();
    result.tail = instance.getTailLengthSeconds();
    checkLatency(instance, phaseLatency(phase, rate), -1, result);
    const double expectedTail = isMinimumPhase(phase) ? 0.0 : static_cast<double>(halfLength(rate));
    if (!std::isfinite(result.tail) || std::abs(result.tail * rate - expectedTail) > 1.0) {
        result.errors.add("Tail report differs from independent FIR support");
    }
    const int total = renderedFrames(product, scenario, input.getNumSamples(), rate);
    result.audio.setSize(outputs, total);
    std::size_t blockIndex = 0;
    std::size_t eventIndex = 0;
    for (int offset = 0; offset < total;) {
        if (eventIndex < scenario.events.size() && eventFrame(scenario.events[eventIndex], rate) == offset) {
            for (const auto& setting : scenario.events[eventIndex].settings) {
                apply(setting, parameters, specs, result, offset);
            }
            phase = selectedValue(scenario.events[eventIndex].settings, product.phaseParameter, phase);
            ++eventIndex;
        }
        int count = std::min(blocks[blockIndex++ % blocks.size()], total - offset);
        if (eventIndex < scenario.events.size()) {
            count = std::min(count, eventFrame(scenario.events[eventIndex], rate) - offset);
        }
        require(count > 0, "Automation events must be strictly increasing");
        buffer.setSize(channels, count, false, false, true);
        buffer.clear();
        const int available = std::min(count, input.getNumSamples() - offset);
        if (available > 0) {
            for (int channel = 0; channel < inputs; ++channel) {
                buffer.copyFrom(channel, 0, input, channel, offset, available);
            }
        }
        midi.clear();
        instance.processBlock(buffer, midi);
        checkLatency(instance, phaseLatency(phase, rate), offset, result);
        for (int channel = 0; channel < outputs; ++channel) {
            result.audio.copyFrom(channel, offset, buffer, channel, 0, count);
        }
        offset += count;
    }
    instance.releaseResources();
    instance.prepareToPlay(rate, MAX_BLOCK_FRAMES);
    checkLatency(instance, phaseLatency(phase, rate), total, result);
    instance.releaseResources();
    return result;
}

/// Evaluates one independent global signal law without using production conversion or mixing helpers.
double expectedSample(
    const double source,
    const double left,
    const double right,
    const int channel,
    const int channels,
    const Oracle oracle
)
{
    switch (oracle) {
        case Oracle::none:
        case Oracle::delayed:
            return source;
        case Oracle::silence:
        case Oracle::null:
            return 0.0;
        case Oracle::gain:
            return source * std::pow(10.0, -6.0 / 20.0);
        case Oracle::panLeft:
            if (channels == 1) {
                return source;
            }
            return channel == 0 ? left + right : 0.0;
        case Oracle::panRight:
            if (channels == 1) {
                return source;
            }
            return channel == 1 ? left + right : 0.0;
        case Oracle::balanceLeft:
            return channels == 1 || channel == 0 ? source : 0.0;
        case Oracle::balanceRight:
            return channels == 1 || channel == 1 ? source : 0.0;
        case Oracle::mono:
            return (left + right) * 0.5;
        case Oracle::side:
            return (left - right) * 0.5;
        case Oracle::swapped:
        case Oracle::swappedBands:
            return channel == 0 ? right : left;
        case Oracle::inverted:
            return -source;
    }
    throw std::runtime_error("Unknown independent oracle");
}

/// Builds full-stream expected PCM from source samples and analytical fullband laws, not filtered plugin output.
/// A mono input feeds every output channel.
juce::AudioBuffer<float> expected(
    const juce::AudioBuffer<float>& input,
    const int channels,
    const int total,
    const int latency,
    const Oracle oracle
)
{
    juce::AudioBuffer<float> result(channels, total);
    result.clear();
    const int lastInput = input.getNumChannels() - 1;
    for (int frame = 0; frame < input.getNumSamples(); ++frame) {
        const auto left = static_cast<double>(input.getSample(0, frame));
        const auto right = static_cast<double>(input.getSample(lastInput, frame));
        for (int channel = 0; channel < channels; ++channel) {
            const auto source = static_cast<double>(input.getSample(std::min(channel, lastInput), frame));
            const auto value = expectedSample(source, left, right, channel, channels, oracle);
            result.setSample(channel, frame + latency, static_cast<float>(value));
        }
    }
    return result;
}

/// Counts every sample without latency fitting, residual trimming, RMS ratios, or ignored pre/tail regions.
Metrics compare(const juce::AudioBuffer<float>& first, const juce::AudioBuffer<float>& second)
{
    require(
        first.getNumChannels() == second.getNumChannels() && first.getNumSamples() == second.getNumSamples(),
        "Render dimensions differ"
    );
    Metrics result;
    for (int channel = 0; channel < first.getNumChannels(); ++channel) {
        for (int frame = 0; frame < first.getNumSamples(); ++frame) {
            const float firstValue = first.getSample(channel, frame);
            const float secondValue = second.getSample(channel, frame);
            ++result.count;
            if (std::bit_cast<std::uint32_t>(firstValue) != std::bit_cast<std::uint32_t>(secondValue)) {
                ++result.bitMismatches;
            }
            if (!std::isfinite(firstValue) || !std::isfinite(secondValue)) {
                ++result.nonFinite;
                continue;
            }
            const double difference = static_cast<double>(firstValue) - static_cast<double>(secondValue);
            result.squared += difference * difference;
            if (std::abs(difference) > result.maximum) {
                result.maximum = std::abs(difference);
                result.worstFrame = frame;
                result.worstChannel = channel;
            }
        }
    }
    return result;
}

/// Converts accumulated energy to full-scale RMS, well-defined even for a complete null.
double rms(const Metrics& metrics)
{
    return std::sqrt(metrics.squared / static_cast<double>(std::max(std::uint64_t {1}, metrics.count)));
}

/// Makes independent exact-neutral checks stricter than the deliberately non-bit-exact parity comparison.
bool passes(const Metrics& metrics, const bool exact = false)
{
    return metrics.nonFinite == 0 && metrics.maximum <= MAX_RESIDUAL_FS && rms(metrics) <= RMS_RESIDUAL_FS
        && (!exact || metrics.bitMismatches == 0);
}

/// Serializes null-safe absolute residuals and exact-identity diagnostics for artifact inspection.
juce::var metricJson(const Metrics& metrics)
{
    return object({
        {"max_residual_fs", metrics.maximum},
        {"rms_residual_fs", rms(metrics)},
        {"sample_count", static_cast<juce::int64>(metrics.count)},
        {"non_finite_samples", static_cast<juce::int64>(metrics.nonFinite)},
        {"bit_mismatches", static_cast<juce::int64>(metrics.bitMismatches)},
        {"worst_frame", metrics.worstFrame},
        {"worst_channel", metrics.worstChannel},
    });
}

/// Measures each implementation's final two partitions against independent silence, not against its counterpart.
Metrics measureDrain(const juce::AudioBuffer<float>& audio)
{
    constexpr int drainFrames = 2 * PARTITION_FRAMES;
    require(audio.getNumSamples() >= drainFrames, "Render must include both independent drain partitions");
    Metrics result;
    for (int channel = 0; channel < audio.getNumChannels(); ++channel) {
        for (int frame = audio.getNumSamples() - drainFrames; frame < audio.getNumSamples(); ++frame) {
            ++result.count;
            const auto value = static_cast<double>(audio.getSample(channel, frame));
            if (!std::isfinite(value)) {
                ++result.nonFinite;
                continue;
            }
            result.squared += value * value;
            if (std::abs(value) > result.maximum) {
                result.maximum = std::abs(value);
                result.worstFrame = frame;
                result.worstChannel = channel;
            }
        }
    }
    return result;
}

/// Requires the filter response to have ended even when both implementations share the same residual signal.
bool drainPasses(const Metrics& metrics)
{
    return metrics.nonFinite == 0 && metrics.maximum <= DRAIN_MAX_FS && rms(metrics) <= RMS_RESIDUAL_FS;
}

/// Proves the independent drain gate rejects matching ringing and non-finite output without changing the case matrix.
void verifyDrainGate()
{
    juce::AudioBuffer<float> first(2, 2 * PARTITION_FRAMES);
    first.clear();
    require(drainPasses(measureDrain(first)), "Drain gate rejected independent silence");
    first.setSample(1, PARTITION_FRAMES, static_cast<float>(DRAIN_MAX_FS * 0.25));
    require(drainPasses(measureDrain(first)), "Drain gate rejected bounded FFT residue");
    first.setSample(1, PARTITION_FRAMES, static_cast<float>(DRAIN_MAX_FS * 2.0));
    const auto second = first;
    require(
        passes(compare(first, second)) && !drainPasses(measureDrain(first)) && !drainPasses(measureDrain(second)),
        "Matching ringing must fail independent drain despite a perfect pairwise null"
    );
    first.setSample(1, PARTITION_FRAMES, std::numeric_limits<float>::quiet_NaN());
    require(!drainPasses(measureDrain(first)), "Drain gate accepted non-finite output");
}

/// Returns one implementation's lifecycle identity and every plain-unit controller readback.
juce::var renderJson(const Render& value)
{
    return object({
        {"latency_samples", value.latency},
        {"tail_seconds", value.tail},
        {"warmup_frames", value.warmup},
        {"checksum_fnv1a64_le", juce::String(checksum(value.audio))},
        {"parameters", value.parameters},
        {"errors", value.errors},
        {"drain", metricJson(measureDrain(value.audio))},
        {"drain_passed", drainPasses(measureDrain(value.audio))},
    });
}

/// Adds source-independent analytical expectations without trusting either plugin as the oracle.
bool checkIndependent(
    juce::DynamicObject& details,
    const juce::AudioBuffer<float>& input,
    const Render& first,
    const Render& second,
    const Oracle oracle,
    const int latency
)
{
    if (oracle == Oracle::none) {
        return true;
    }
    const auto reference = expected(input, first.audio.getNumChannels(), first.audio.getNumSamples(), latency, oracle);
    const auto cppExpected = compare(first.audio, reference);
    const auto rustExpected = compare(second.audio, reference);
    const bool exact = oracle == Oracle::delayed || oracle == Oracle::silence || oracle == Oracle::swapped;
    details.setProperty("expected_checksum_fnv1a64_le", juce::String(checksum(reference)));
    details.setProperty("cpp_independent", metricJson(cppExpected));
    details.setProperty("rust_independent", metricJson(rustExpected));
    details.setProperty("independent_exact", exact);
    return passes(cppExpected, exact) && passes(rustExpected, exact);
}

/// Lowers every output gain of a scenario by the smallest step of the parameter.
Scenario detuned(Scenario scenario, const Product& product)
{
    const int parameter = product.outputGainParameter;
    // The gain needs an explicit value to lower, which the settings of the scenario may replace.
    const double neutral = product.parameters.at(static_cast<std::size_t>(parameter)).neutral;
    scenario.settings.insert(scenario.settings.begin(), {.parameter = parameter, .value = neutral});
    const auto lower = [parameter](std::vector<Setting>& settings) {
        for (auto& setting : settings) {
            if (setting.parameter == parameter) {
                setting.value -= DETUNE_DECIBELS;
            }
        }
    };
    lower(scenario.settings);
    for (auto& event : scenario.events) {
        lower(event.settings);
    }
    return scenario;
}

/// Proves on a whole render that the comparison notices a deliberate difference.
/// Bypassed and almost silent outputs carry no output gain, so nothing is required of them.
bool checkDetuned(
    juce::DynamicObject& details,
    const Session& session,
    const Scenario& scenario,
    const Workload& workload,
    const juce::AudioBuffer<float>& input,
    const Render& tuned
)
{
    const auto& product = session.product;
    const auto changed = render(session, session.candidate, detuned(scenario, product), workload, input);
    const auto residual = compare(tuned.audio, changed.audio);
    const bool audible = initialValue(product, scenario, product.bypassParameter) < 0.5
        && static_cast<double>(tuned.audio.getMagnitude(0, tuned.audio.getNumSamples())) >= DETUNE_AUDIBLE_PEAK;
    details.setProperty("detuned_residual", metricJson(residual));
    details.setProperty("detuned_must_fail", audible);
    return changed.errors.isEmpty() && (!audible || !passes(residual));
}

/// Executes an isolated workload and records exceptions as failed cases rather than aborting remaining coverage.
juce::var runCase(const Session& session, const Scenario& scenario, const Workload& workload)
{
    const auto& product = session.product;
    const auto& layout = workload.layout;
    const auto identity
        = fmt::format("{}/{}/{}to{}/{}", scenario.name, workload.rate, layout.inputs, layout.outputs, workload.pattern);
    const auto entry = object({
        {"identity", juce::String(identity)},
        {"scenario", juce::String(scenario.name)},
        {"sample_rate", workload.rate},
        {"input_channels", layout.inputs},
        {"output_channels", layout.outputs},
        {"block_pattern_index", workload.pattern},
        {"exceptions", juce::Array<juce::var> {}},
    });
    auto& details = *entry.getDynamicObject();
    juce::Array<juce::var> blockPattern;
    for (const auto block : workload.blocks) {
        blockPattern.add(block);
    }
    details.setProperty("block_frames", blockPattern);
    try {
        const auto input = makeInput(layout.inputs, INPUT_FRAMES, workload.rate, scenario.signal);
        const auto first = render(session, session.reference, scenario, workload, input);
        const auto second = render(session, session.candidate, scenario, workload, input);
        const auto residual = compare(first.audio, second.audio);
        const int latency = phaseLatency(initialValue(product, scenario, product.phaseParameter), workload.rate);
        const bool independent = checkIndependent(details, input, first, second, scenario.oracle, latency);
        const bool detected = session.comparison != Comparison::self
            || checkDetuned(details, session, scenario, workload, input, first);
        const bool passed = passes(residual, session.comparison != Comparison::implementations)
            && first.errors.isEmpty() && second.errors.isEmpty() && independent && detected
            && drainPasses(measureDrain(first.audio)) && drainPasses(measureDrain(second.audio));
        details.setProperty("input_frames", INPUT_FRAMES);
        details.setProperty("rendered_frames", first.audio.getNumSamples());
        details.setProperty("independent_drain_start_frame", first.audio.getNumSamples() - 2 * PARTITION_FRAMES);
        details.setProperty("independent_drain_frames", 2 * PARTITION_FRAMES);
        details.setProperty("input_checksum_fnv1a64_le", juce::String(checksum(input)));
        details.setProperty("cpp", renderJson(first));
        details.setProperty("rust", renderJson(second));
        details.setProperty("residual", metricJson(residual));
        details.setProperty("passed", passed);
        fmt::print(
            "{} {} max={:.9g} rms={:.9g} parameter/lifecycle-errors={}/{}\n",
            passed ? "PASS" : "FAIL",
            identity,
            residual.maximum,
            rms(residual),
            first.errors.size(),
            second.errors.size()
        );
    } catch (const std::exception& error) {
        details.setProperty("passed", false);
        details.setProperty("error", juce::String(error.what()));
        fmt::print(stderr, "FAIL {}: {}\n", identity, error.what());
    }
    return entry;
}

/// Describes the acceptance rule of a run for its last line.
std::string_view acceptanceRule(const Comparison comparison)
{
    switch (comparison) {
        case Comparison::implementations:
            return "Absolute limits: max 1e-5 FS (-100 dBFS), RMS 1e-6 FS (-120 dBFS).";
        case Comparison::builds:
            return "Both builds must produce identical bits.";
        case Comparison::self:
            return "Both instances must produce identical bits, and a detuned one must exceed the absolute limits.";
    }
    throw std::runtime_error("Unknown comparison");
}

/// Exercises the common block/rate/layout matrix, then extended cases with a bounded irregular host workload.
int run(const Options& options)
{
    verifyDrainGate();
    const auto session = openSession(options);
    // Every case creates its own instances. These idle ones only keep both modules loaded between the cases,
    // because loading a module takes longer than most renders.
    const auto idleReference = load(*session.formats, session.reference, REFERENCE_RATE);
    const auto idleCandidate = load(*session.formats, session.candidate, REFERENCE_RATE);
    const auto& product = session.product;
    const std::vector<double> rates = options.quick ? std::vector<double> {REFERENCE_RATE}
                                                    : std::vector<double> {44'100.0, 48'000.0, 96'000.0, 192'000.0};
    const std::vector<std::vector<int>> patterns = options.quick
        ? std::vector<std::vector<int>> {{256}, {17, 511, 1, 73, 256}}
        : std::vector<std::vector<int>> {{32}, {256}, {512}, {17, 511, 1, 73, 256}};
    juce::Array<juce::var> results;
    for (const double rate : rates) {
        for (const auto& layout : product.layouts) {
            for (std::size_t pattern = 0; pattern < patterns.size(); ++pattern) {
                const Workload workload {
                    .layout = layout,
                    .blocks = patterns[pattern],
                    .rate = rate,
                    .pattern = static_cast<int>(pattern),
                };
                const bool extended = pattern + 1 == patterns.size();
                for (const auto& scenario : product.scenarios) {
                    if (extended || scenario.everyPattern) {
                        results.add(runCase(session, scenario, workload));
                    }
                }
            }
        }
    }
    const auto failed = static_cast<int>(std::ranges::count_if(results, [](const juce::var& entry) {
        return !static_cast<bool>(entry["passed"]);
    }));
    const auto report = object({
        {"schema_version", 1},
        {"cpp_bundle", options.reference.getFullPathName()},
        {"rust_bundle", options.candidate.getFullPathName()},
        {"product", juce::String(product.cppName)},
        {"quick", options.quick},
        {"baseline", options.comparison == Comparison::builds},
        {"self", options.comparison == Comparison::self},
        {"max_residual_fs_limit", MAX_RESIDUAL_FS},
        {"rms_residual_fs_limit", RMS_RESIDUAL_FS},
        {"drain_max_fs_limit", DRAIN_MAX_FS},
        {"drain_rms_fs_limit", RMS_RESIDUAL_FS},
        {"drain_gate_mutation_check_passed", true},
        {"recover_common_max_percent", RECOVER_COMMON_MAX_PERCENT},
        {"capability_differences", juce::Array<juce::var> {}},
        {"noise_seed", static_cast<juce::int64>(NOISE_SEED)},
        {"input_peak_bound_fs", 0.32},
        {"input_tone_amplitude_fs", 0.035},
        {"input_uniform_noise_peak_fs", 0.02},
        {"cases", results},
        {"failed", failed},
    });
    if (options.report != juce::File {}) {
        require(options.report.getParentDirectory().createDirectory().wasOk(), "Cannot create report directory");
        require(options.report.replaceWithText(juce::JSON::toString(report)), "Cannot write parity report");
    }
    fmt::print(
        "{} parity: {} cases, {} failed. {}\n",
        product.cppName,
        results.size(),
        failed,
        acceptanceRule(options.comparison)
    );
    return failed == 0 ? 0 : 1;
}
}  // namespace
}  // namespace esgrove::image_control::test

/// Handles help before initializing JUCE or inspecting bundles, then runs only explicit offline comparisons.
int main(const int argc, char* argv[])
{
    const std::span arguments(argv, static_cast<std::size_t>(argc));
    for (const auto* argument : arguments.subspan(1)) {
        const std::string_view value(argument);
        if (value == "--help" || value == "-h") {
            fmt::print(
                "Usage: ImageControlParity -C <absolute C++ .vst3> -r <absolute Rust .vst3> [options]\n"
                "Compares ImageControl or MS Control, selected by the names of the loaded plugins.\n"
                "  -C, --cpp PATH    Explicit build-tree C++ bundle (-c is a compatibility alias)\n"
                "  -b, --baseline PATH  Earlier build of the same plugin instead of --cpp,\n"
                "                    requiring bit-identical output\n"
                "  -s, --self PATH   One bundle against itself instead of --cpp and --rust, requiring bit-identical\n"
                "                    output and a detected difference when the second output gain is 0.01 dB lower\n"
                "  -r, --rust PATH   Explicit build-tree Rust bundle\n"
                "  -o, --report PATH Write per-case JSON diagnostics to this absolute path\n"
                "  -q, --quick       Use 48 kHz with fixed and irregular blocks (all extended scenarios)\n"
                "  -h, --help        Show help without loading plugins\n"
                "Full: 44.1/48/96/192 kHz, every bus layout, blocks 32/256/512/irregular. No editors or audio device.\n"
                "Recover common domain: 0..200%, including endpoint and automation comparisons.\n"
                "Bundles must be inside the repository or explicit CARGO_TARGET_DIR. No installed-plugin search.\n"
            );
            return 0;
        }
    }
    try {
        const auto options = esgrove::image_control::test::parseOptions(arguments);
        const juce::ScopedJuceInitialiser_GUI initializer;
        return esgrove::image_control::test::run(options);
    } catch (const std::exception& error) {
        fmt::print(stderr, "Plugin parity setup failed: {}\n", error.what());
        return 2;
    }
}
