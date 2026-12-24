/// Exercises MS Control's real-time callback in an isolated, startup-linked RealtimeSanitizer executable.
/// Each process runs one scenario in minimum-phase or linear-phase mode:
/// neutral or active processing of one bus layout, or the transitions between band counts, recovery states,
/// Listen choices, the utility toggles, Bypass, crossover frequencies, slopes, and phase modes,
/// or the stereo scope tap with a drained and a full queue.
/// The active scenarios run every band count with recovery engaged and released.
/// Preparation, parameter changes, assertions, and thread lifecycle stay outside the marked region.

#include "MSControlProcessor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include <fmt/base.h>
#include <mach-o/dyld.h>
#include <string_view>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_events/juce_events.h>

#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <exception>
#include <functional>
#include <span>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

#if !__has_feature(realtime_sanitizer)
#error "MSControlRealtimeTests must be compiled and linked with -fsanitize=realtime"
#endif
#if !__has_attribute(nonblocking)
#error "MSControlRealtimeTests requires Clang's nonblocking attribute"
#endif

namespace esgrove::ms_control::realtime
{
namespace
{
/// Prepared callback rate, independent of physical audio hardware.
constexpr double SAMPLE_RATE {48'000.0};
/// Includes empty blocks, single samples, odd lengths, and the prepared maximum.
constexpr std::array BLOCK_SIZES {0, 1, 37, 255, 256, 511, 1023};
/// Prefix of every direct scenario name.
constexpr std::string_view DIRECT_PREFIX {"direct-"};
/// Prefix of the direct scenarios in linear-phase mode.
constexpr std::string_view LINEAR_PREFIX {"direct-linear-"};
/// Enough audio per phase for every parameter glide and topology crossfade to settle.
constexpr int PHASE_SAMPLES {8192};

/// The main bus layouts MS Control supports.
enum class Layout : std::uint8_t { mono, stereo, monoToStereo };

/// Fails outside the marked callback, including in release configurations where assertions are disabled.
void require(const bool condition, const std::string_view message)
{
    if (!condition) {
        throw std::runtime_error(std::string(message));
    }
}

/// Runs a scenario on a new thread without calling process on that thread first.
void onFreshThread(const std::function<void()>& work)
{
    std::exception_ptr failure;
    std::thread thread([&] {
        try {
            work();
        } catch (...) {
            failure = std::current_exception();
        }
    });
    thread.join();
    if (failure) {
        std::rethrow_exception(failure);
    }
}

/// Sets a processor parameter through the real host-facing API, never in a marked region.
void setPlain(MSControlProcessor& processor, const juce::String& identifier, const float value)
{
    auto* parameter = processor.getParameters().getParameter(identifier);
    require(parameter != nullptr, "Missing processor parameter");
    parameter->setValueNotifyingHost(parameter->convertTo0to1(value));
}

/// Sets the number of bands, from MIN_BANDS to MAX_BANDS, through the band count choice.
void setBandCount(MSControlProcessor& processor, const std::size_t bands)
{
    setPlain(processor, BAND_COUNT_ID, static_cast<float>(bands - MIN_BANDS));
}

/// Sets nonneutral Mid, Side, Pan, output, and band trims, and engages recovery when asked,
/// with Width below 1 so the recovery path runs, or above 1 so it stays released.
void activate(MSControlProcessor& processor, const bool recovery)
{
    setPlain(processor, MID_ID, 2.5F);
    setPlain(processor, SIDE_ID, -1.5F);
    setPlain(processor, WIDTH_ID, recovery ? 0.5F : 1.4F);
    setPlain(processor, RECOVER_ID, recovery ? 100.0F : 0.0F);
    setPlain(processor, PAN_ID, -30.0F);
    setPlain(processor, OUTPUT_GAIN_ID, -2.0F);
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        setPlain(processor, swapParameterId(band), 1.0F);
        setPlain(processor, invertLeftParameterId(band), 1.0F);
        setPlain(processor, invertRightParameterId(band), band == 0 ? 1.0F : 0.0F);
        setPlain(processor, bandMidParameterId(band), -1.0F + static_cast<float>(band));
        setPlain(processor, bandSideParameterId(band), 1.5F);
        setPlain(processor, bandWidthParameterId(band), 0.8F + 0.2F * static_cast<float>(band));
    }
}

/// Fills preallocated storage with deterministic broadband input. Mono input leaves the second channel silent.
void fillInput(juce::AudioBuffer<float>& buffer, const int inputChannels)
{
    for (int channel = 0; channel < buffer.getNumChannels(); ++channel) {
        for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
            const int phase = (sample * (channel + 3) + channel * 17) % 101;
            const float value = channel < inputChannels ? static_cast<float>(phase - 50) * 0.005F : 0.0F;
            buffer.setSample(channel, sample, value);
        }
    }
}

/// Marks only the production processor callback, including the host-bypass callback when selected.
[[clang::noinline]] void processDirect(
    MSControlProcessor& processor,
    juce::AudioBuffer<float>& buffer,
    juce::MidiBuffer& midi,
    const bool bypassed
) noexcept [[clang::nonblocking]]
{
    if (bypassed) {
        processor.processBlockBypassed(buffer, midi);
    } else {
        processor.processBlock(buffer, midi);
    }
}

/// Checks finite output after leaving the marked region, without permitting a silent no-op harness.
void checkOutput(const juce::AudioBuffer<float>& buffer)
{
    for (int channel = 0; channel < buffer.getNumChannels(); ++channel) {
        for (int sample = 0; sample < buffer.getNumSamples(); ++sample) {
            require(std::isfinite(buffer.getSample(channel, sample)), "Callback returned nonfinite audio");
        }
    }
}

/// Processes irregular blocks for long enough to settle the glides and crossfades of the last parameter change.
void directPhase(
    MSControlProcessor& processor,
    juce::AudioBuffer<float>& storage,
    const int inputChannels,
    const bool bypassed = false
)
{
    juce::MidiBuffer midi;
    int samples = 0;
    std::size_t index = 0;
    while (samples < PHASE_SAMPLES) {
        const int count = BLOCK_SIZES[index++ % BLOCK_SIZES.size()];
        fillInput(storage, inputChannels);
        juce::AudioBuffer<float> block(storage.getArrayOfWritePointers(), storage.getNumChannels(), count);
        processDirect(processor, block, midi, bypassed);
        checkOutput(block);
        samples += count;
    }
}

/// Runs the callback over every band count with recovery engaged and released.
void activePhases(MSControlProcessor& processor, juce::AudioBuffer<float>& storage, const int inputChannels)
{
    for (const bool recovery : {true, false}) {
        activate(processor, recovery);
        for (std::size_t bands = MIN_BANDS; bands <= MAX_BANDS; ++bands) {
            setBandCount(processor, bands);
            directPhase(processor, storage, inputChannels);
        }
    }
}

/// Runs the active callback with the scope tap into a drained queue, into a queue that fills up,
/// and after draining it again. Only stereo output reaches the queue.
/// Popping stays outside the marked region.
void scopePhases(MSControlProcessor& processor, juce::AudioBuffer<float>& storage, const int inputChannels)
{
    std::vector<float> left(plugin_shared::ANALYZER_FIFO_FRAMES);
    std::vector<float> right(plugin_shared::ANALYZER_FIFO_FRAMES);
    const bool stereo = storage.getNumChannels() > 1;
    auto& fifo = processor.getScopeFifo();
    activate(processor, true);
    directPhase(processor, storage, inputChannels);
    fifo.pop(left, right);
    for (int samples = 0; samples < plugin_shared::ANALYZER_FIFO_FRAMES; samples += PHASE_SAMPLES) {
        directPhase(processor, storage, inputChannels);
    }
    // The ring keeps one slot free to tell a full queue from an empty one.
    const int fullFrames = stereo ? plugin_shared::ANALYZER_FIFO_FRAMES - 1 : 0;
    require(fifo.pop(left, right) == fullFrames, "Scope queue did not fill up as expected");
    directPhase(processor, storage, inputChannels);
    require((fifo.pop(left, right) > 0) == stereo, "Scope queue did not resume as expected");
}

/// Returns the layout a scenario name ends with.
Layout layoutOf(const std::string_view scenario)
{
    if (scenario.ends_with("mono-to-stereo")) {
        return Layout::monoToStereo;
    }
    return scenario.ends_with("mono") ? Layout::mono : Layout::stereo;
}

/// Exercises one layout's callback in one phase mode, neutral, active over every band count and recovery state,
/// or through every transition, with the output meters enabled as an open editor enables them,
/// or active with the scope tap enabled as an open scope enables it.
void runDirect(const std::string_view scenario)
{
    const auto layout = layoutOf(scenario);
    const bool linear = scenario.starts_with(LINEAR_PREFIX);
    const auto kind = linear ? scenario.substr(LINEAR_PREFIX.size()) : scenario.substr(DIRECT_PREFIX.size());
    const bool active = kind.starts_with("active");
    const bool transitions = kind.starts_with("transitions");
    const bool scope = kind.starts_with("scope");
    const auto input = layout == Layout::stereo ? juce::AudioChannelSet::stereo() : juce::AudioChannelSet::mono();
    const auto output = layout == Layout::mono ? juce::AudioChannelSet::mono() : juce::AudioChannelSet::stereo();
    MSControlProcessor processor;
    require(
        processor.setBusesLayout({.inputBuses = {input}, .outputBuses = {output}}),
        "Processor rejected a supported layout"
    );
    processor.setNonRealtime(false);
    const auto ownMode = linear ? plugin_shared::PhaseMode::linear : plugin_shared::PhaseMode::minimum;
    const auto otherMode = linear ? plugin_shared::PhaseMode::minimum : plugin_shared::PhaseMode::linear;
    setPlain(processor, PHASE_ID, static_cast<float>(ownMode));
    processor.setMeteringEnabled(active || transitions);
    processor.setScopeTapEnabled(scope);
    processor.prepareToPlay(SAMPLE_RATE, BLOCK_SIZES.back());
    const int inputChannels = input.size();
    juce::AudioBuffer<float> storage(output.size(), BLOCK_SIZES.back());
    onFreshThread([&] {
        directPhase(processor, storage, inputChannels);
        if (active) {
            activePhases(processor, storage, inputChannels);
        }
        if (scope) {
            scopePhases(processor, storage, inputChannels);
        }
        if (transitions) {
            activate(processor, true);
            setBandCount(processor, MAX_BANDS);
            directPhase(processor, storage, inputChannels);
            setPlain(processor, WIDTH_ID, 1.2F);
            setBandCount(processor, 1);
            directPhase(processor, storage, inputChannels);
            setPlain(processor, WIDTH_ID, 0.3F);
            setBandCount(processor, 2);
            setPlain(processor, PAN_LAW_ID, static_cast<float>(PanLaw::balance));
            setPlain(processor, SWAP_ID, 1.0F);
            setPlain(processor, INVERT_LEFT_ID, 1.0F);
            directPhase(processor, storage, inputChannels);
            for (int listen = 1; listen < LISTEN_COUNT; ++listen) {
                setPlain(processor, LISTEN_ID, static_cast<float>(listen));
                directPhase(processor, storage, inputChannels);
            }
            setPlain(processor, LISTEN_ID, static_cast<float>(Listen::stereo));
            setPlain(processor, DELTA_ID, 1.0F);
            setPlain(processor, bandSoloParameterId(0), 1.0F);
            directPhase(processor, storage, inputChannels);
            setPlain(processor, MONO_ID, 1.0F);
            directPhase(processor, storage, inputChannels);
            setPlain(processor, DELTA_ID, 0.0F);
            setPlain(processor, bandSoloParameterId(0), 0.0F);
            setPlain(processor, MONO_ID, 0.0F);
            setPlain(processor, BYPASS_ID, 1.0F);
            directPhase(processor, storage, inputChannels);
            setPlain(processor, BYPASS_ID, 0.0F);
            directPhase(processor, storage, inputChannels, true);
            directPhase(processor, storage, inputChannels);
            setPlain(processor, crossoverParameterId(0), 450.0F);
            setPlain(processor, crossoverParameterId(1), 6000.0F);
            directPhase(processor, storage, inputChannels);
            setPlain(processor, SLOPE_ID, 1.0F);
            directPhase(processor, storage, inputChannels);
            for (const auto mode : {otherMode, ownMode}) {
                setPlain(processor, PHASE_ID, static_cast<float>(mode));
                directPhase(processor, storage, inputChannels);
            }
        }
    });
    if (active || transitions) {
        require(processor.takeOutputMeters().midPeak > 0.0F, "Enabled output meters did not publish");
    }
    processor.releaseResources();
}

/// Rejects an absent runtime or two independently loaded runtimes before trusting the callback results.
void checkSingleRuntime()
{
    std::size_t runtimes = 0;
    for (std::uint32_t index = 0; index < _dyld_image_count(); ++index) {
        const std::string_view path(_dyld_get_image_name(index));
        if (path.contains("libclang_rt.rtsan")) {
            ++runtimes;
        }
    }
    require(runtimes == 1, "Expected exactly one startup-linked RTSan runtime");
}

/// Returns whether a scenario name is one of the direct processing scenarios.
bool isDirectScenario(const std::string_view scenario)
{
    constexpr std::array<std::string_view, 8> kinds {
        "direct-neutral-",
        "direct-active-",
        "direct-transitions-",
        "direct-scope-",
        "direct-linear-neutral-",
        "direct-linear-active-",
        "direct-linear-transitions-",
        "direct-linear-scope-",
    };
    constexpr std::array<std::string_view, 3> layouts {"mono", "stereo", "mono-to-stereo"};
    for (const auto kind : kinds) {
        for (const auto layout : layouts) {
            if (scenario.size() == kind.size() + layout.size() && scenario.starts_with(kind)
                && scenario.ends_with(layout))
            {
                return true;
            }
        }
    }
    return false;
}

/// Dispatches one named scenario after GUI and runtime initialization, keeping all diagnostics process-isolated.
int run(const std::span<char*> arguments)
{
    std::string_view scenario;
    for (std::size_t index = 1; index < arguments.size(); ++index) {
        const std::string_view option(arguments[index]);
        require(index + 1 < arguments.size(), "Missing scenario argument value");
        if (option == "--case") {
            scenario = arguments[++index];
        } else {
            require(false, "Unknown scenario argument");
        }
    }
    require(isDirectScenario(scenario), "Expected --case with a known scenario name");
    checkSingleRuntime();
    {
        const juce::ScopedJuceInitialiser_GUI initializeJuce;
        runDirect(scenario);
    }
    fmt::print("MS Control RTSan scenario completed: {}\n", scenario);
    return 0;
}
}  // namespace
}  // namespace esgrove::ms_control::realtime

/// Converts unmarked setup and assertion failures into an ordinary nonzero exit, distinct from sanitizer findings.
int main(const int argc, char* argv[])
{
    try {
        return esgrove::ms_control::realtime::run(std::span(argv, static_cast<std::size_t>(argc)));
    } catch (const std::exception& error) {
        fmt::print(stderr, "MS Control RTSan setup/assertion failure: {}\n", error.what());
        return 2;
    }
}
