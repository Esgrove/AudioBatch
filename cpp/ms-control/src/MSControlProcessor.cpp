/// Implements the MS Control processor and the JUCE plugin entry point:
/// the bus layouts, the host metadata, and the processing callback in either phase mode.

#include "MSControlProcessor.h"

#include "dsp/LinearPhaseStrip.h"
#include "dsp/MidSideStrip.h"
#include "dsp/StripControls.h"
#include "MSControlEditor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/dsp/PhaseSwitch.h"
#include "plugin-shared/dsp/StereoMoments.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/state/EditableProcessor.h"
#include "plugin-shared/ui/MeterRange.h"

#include <juce_audio_processors/juce_audio_processors.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <functional>
#include <limits>
#include <span>

namespace esgrove::ms_control
{
namespace
{
/// Tag of the parameter tree, and the root element of the saved state.
constexpr auto STATE_TAG {"MSControl"};

/// Frames that the scope tap turns at a time while Side is soloed.
constexpr std::size_t SCOPE_CHUNK_SAMPLES {256};

/// Builds the fixed editor defaults, which a state restore starts from before applying the saved settings.
juce::ValueTree defaultEditorState()
{
    juce::ValueTree defaults(plugin_shared::EDITOR_STATE_TAG);
    defaults.setProperty(EDITOR_SCALE_PROPERTY, DEFAULT_EDITOR_SCALE, nullptr);
    storeWindowSize(defaults, WindowSize {});
    plugin_shared::storeMeterRange(defaults, plugin_shared::MeterRange {});
    storeScopeDefaults(defaults);
    return defaults;
}

/// Returns the raw value of a parameter, which the parameter tree owns for the processor's lifetime.
std::atomic<float>& rawValue(const juce::AudioProcessorValueTreeState& parameters, const char* parameterId)
{
    auto* value = parameters.getRawParameterValue(parameterId);
    jassert(value != nullptr);
    return *value;
}

/// Returns the raw values of one per-band parameter for every band, from the lowest band to the highest.
std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandValues(
    const juce::AudioProcessorValueTreeState& parameters,
    juce::String (*parameterId)(std::size_t)
)
{
    return {
        std::ref(rawValue(parameters, parameterId(0).toRawUTF8())),
        std::ref(rawValue(parameters, parameterId(1).toRawUTF8())),
        std::ref(rawValue(parameters, parameterId(2).toRawUTF8())),
        std::ref(rawValue(parameters, parameterId(3).toRawUTF8())),
    };
}

/// Returns the share of Listen Side in the output that some targets end at. Bypass plays the input instead.
float sideSoloTarget(const StripTargets& targets)
{
    return targets.listen == Listen::side && !targets.bypassed ? 1.0F : 0.0F;
}

/// Reads a switch parameter, which is on from half its range.
bool isOn(const std::atomic<float>& value)
{
    return value.load(std::memory_order_relaxed) >= 0.5F;
}

/// Reads the index of a choice parameter, clamped to its choices.
int choiceIndex(const std::atomic<float>& value, const int choiceCount)
{
    return std::clamp(static_cast<int>(std::lround(value.load(std::memory_order_relaxed))), 0, choiceCount - 1);
}

/// Converts the Mid, Side, and band gains from dB to linear gains, with the lowest gain turning the signal off.
float trimGainFromDecibels(const float decibels)
{
    return plugin_shared::gainFromDecibels(decibels, plugin_shared::GAIN_OFF_DB);
}

/// Converts the output gain from dB to a linear gain. The lowest output gain stays audible.
float outputGainFromDecibels(const float decibels)
{
    return plugin_shared::gainFromDecibels(decibels, OUTPUT_GAIN_MIN_DB - 1.0F);
}
}  // namespace

/// Creates the processor with a stereo main bus, the default parameters, and default editor settings.
MSControlProcessor::MSControlProcessor() :
    EditableProcessor(
        BusesProperties()
            .withInput("Input", juce::AudioChannelSet::stereo(), true)
            .withOutput("Output", juce::AudioChannelSet::stereo(), true),
        STATE_TAG,
        createParameterLayout(),
        defaultEditorState(),
        msControlSoundSchema()
    ),
    midValue(rawValue(getParameters(), MID_ID)),
    sideValue(rawValue(getParameters(), SIDE_ID)),
    widthValue(rawValue(getParameters(), WIDTH_ID)),
    recoverValue(rawValue(getParameters(), RECOVER_ID)),
    panValue(rawValue(getParameters(), PAN_ID)),
    panLawValue(rawValue(getParameters(), PAN_LAW_ID)),
    swapValue(rawValue(getParameters(), SWAP_ID)),
    invertLeftValue(rawValue(getParameters(), INVERT_LEFT_ID)),
    invertRightValue(rawValue(getParameters(), INVERT_RIGHT_ID)),
    outputGainValue(rawValue(getParameters(), OUTPUT_GAIN_ID)),
    listenValue(rawValue(getParameters(), LISTEN_ID)),
    bypassValue(rawValue(getParameters(), BYPASS_ID)),
    deltaValue(rawValue(getParameters(), DELTA_ID)),
    monoValue(rawValue(getParameters(), MONO_ID)),
    bandCountValue(rawValue(getParameters(), BAND_COUNT_ID)),
    phaseValue(rawValue(getParameters(), PHASE_ID)),
    slopeValue(rawValue(getParameters(), SLOPE_ID)),
    crossoverValues({
        std::ref(rawValue(getParameters(), crossoverParameterId(0).toRawUTF8())),
        std::ref(rawValue(getParameters(), crossoverParameterId(1).toRawUTF8())),
        std::ref(rawValue(getParameters(), crossoverParameterId(2).toRawUTF8())),
    }),
    bandMidValues(bandValues(getParameters(), bandMidParameterId)),
    bandSideValues(bandValues(getParameters(), bandSideParameterId)),
    bandWidthValues(bandValues(getParameters(), bandWidthParameterId)),
    bandSoloValues(bandValues(getParameters(), bandSoloParameterId)),
    bandSwapValues(bandValues(getParameters(), swapParameterId)),
    bandInvertLeftValues(bandValues(getParameters(), invertLeftParameterId)),
    bandInvertRightValues(bandValues(getParameters(), invertRightParameterId))
{}

/// Releases the processing state. The shared base stops listening to the editor settings afterwards.
MSControlProcessor::~MSControlProcessor() = default;

/// Returns the plugin name that the host shows.
const juce::String MSControlProcessor::getName() const
{
    return JucePlugin_Name;
}

/// The single program is called Default, since the VST3 validator rejects a program without a name.
const juce::String MSControlProcessor::getProgramName(int /*index*/)
{
    return "Default";
}

/// Exposes the Bypass parameter as the host bypass, so hosts bypass through it without a jump in latency.
juce::AudioProcessorParameter* MSControlProcessor::getBypassParameter() const
{
    return getParameters().getParameter(BYPASS_ID);
}

/// MS Control processes audio only.
bool MSControlProcessor::acceptsMidi() const
{
    return false;
}

/// MS Control has an editor.
bool MSControlProcessor::hasEditor() const
{
    return true;
}

/// MS Control is an audio effect, not a MIDI effect.
bool MSControlProcessor::isMidiEffect() const
{
    return false;
}

/// MS Control produces no MIDI.
bool MSControlProcessor::producesMidi() const
{
    return false;
}

/// Returns the tail of the selected phase mode.
/// Minimum-phase paths are per-sample matrices or low-order IIR filters that ring for only milliseconds,
/// so the output ends with the input and there is no tail to report.
/// Linear-phase crossovers ring for their kernel half length beyond the latency-compensated output.
double MSControlProcessor::getTailLengthSeconds() const
{
    return requestedMode() == plugin_shared::PhaseMode::linear ? linearStrip.getTailLengthSeconds() : 0.0;
}

/// The single program is always current.
int MSControlProcessor::getCurrentProgram()
{
    return 0;
}

/// MS Control has one program. Sounds are recalled through its user presets.
int MSControlProcessor::getNumPrograms()
{
    return 1;
}

/// The single program cannot be renamed.
void MSControlProcessor::changeProgramName(int /*index*/, const juce::String& /*newName*/) {}

/// Prepares both phase paths for the sample rate and the bus layout,
/// and reports the latency of the selected phase mode to the host.
/// Every control starts at its current parameter value without a glide, in the selected mode without a fade.
/// A zero, negative, or non-finite host rate falls back to the reference rate, as in ImageControl.
void MSControlProcessor::prepareToPlay(const double hostSampleRate, int /*maximumBlockSize*/)
{
    const double sampleRate
        = std::isfinite(hostSampleRate) && hostSampleRate > 0.0 ? hostSampleRate : plugin_shared::REFERENCE_SAMPLE_RATE;
    inputChannels = getMainBusNumInputChannels();
    momentWeight = plugin_shared::correlationSampleWeight(sampleRate);
    scopeFifo.setSampleRate(sampleRate);
    meteredPreviousBlock = false;
    sideSoloShare.reset(sampleRate, SMOOTHING_SECONDS);
    phaseSwitch.prepare(sampleRate, requestedMode(), requestedSlope());
    strip.setSlope(phaseSwitch.getActiveSlope());
    const auto targets = currentTargets(isOn(bypassValue));
    sideSoloShare.setCurrentAndTargetValue(sideSoloTarget(targets));
    strip.setTargets(targets);
    strip.prepare(sampleRate);
    linearStrip.setTargets(targets);
    linearStrip.prepare(sampleRate, getMainBusNumOutputChannels());
    setLatencySamples(latencySamplesFor(phaseSwitch.getActiveMode()));
    republishPreparedLatency();
}

/// Processes one block, following the Bypass parameter.
void MSControlProcessor::processBlock(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& /*midiMessages*/)
{
    process(buffer, isOn(bypassValue));
}

/// Processes one block while the host bypasses the plugin without the Bypass parameter.
/// The output glides to the unprocessed input, so the bypass does not click.
void MSControlProcessor::processBlockBypassed(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& /*midiMessages*/)
{
    process(buffer, true);
}

/// Stops the linear-phase bank's design thread. Its buffers stay allocated until the next preparation.
void MSControlProcessor::releaseResources()
{
    linearStrip.release();
}

/// Jumps every control to its current value, completes a pending phase mode or slope change without a fade,
/// and clears the history of both paths when the host resets the processing, such as after a seek.
void MSControlProcessor::reset()
{
    meteredPreviousBlock = false;
    phaseSwitch.request(requestedMode(), requestedSlope());
    phaseSwitch.settle();
    const auto targets = currentTargets(isOn(bypassValue));
    strip.setTargets(targets);
    linearStrip.setTargets(targets);
    switchPath();
}

/// Returns the latency of a phase mode in samples:
/// the linear-phase bank's kernel half length and one partition, and none in minimum-phase mode.
/// Reads only what preparation sets, so the message thread may call it while processing runs.
int MSControlProcessor::latencySamplesFor(const plugin_shared::PhaseMode mode) const
{
    return mode == plugin_shared::PhaseMode::linear ? linearStrip.getLatencySamples() : 0;
}

/// Turns the size that older versions save into the window size.
void MSControlProcessor::migrateRestoredEditorSettings(juce::ValueTree& settings)
{
    migrateWindowSize(settings);
}

/// The single program is always current.
void MSControlProcessor::setCurrentProgram(int /*index*/) {}

/// Accepts mono to mono, stereo to stereo, and mono to stereo main buses.
/// Mono to stereo lets Pan place a mono track and gives later stereo processing a stereo signal.
bool MSControlProcessor::isBusesLayoutSupported(const BusesLayout& layouts) const
{
    const auto input = layouts.getMainInputChannelSet();
    const auto output = layouts.getMainOutputChannelSet();
    if (output == juce::AudioChannelSet::mono()) {
        return input == juce::AudioChannelSet::mono();
    }
    return output == juce::AudioChannelSet::stereo()
        && (input == juce::AudioChannelSet::mono() || input == juce::AudioChannelSet::stereo());
}

/// Returns the Mid and Side peaks since the previous read, and the latest correlation and width of the output.
/// Runs on the message thread and starts the next peak interval at zero.
/// A raise racing the exchange can drop that one block's peak, which a display refreshed every frame tolerates.
OutputMeters MSControlProcessor::takeOutputMeters() noexcept
{
    return {
        .midPeak = midPeak.exchange(0.0F, std::memory_order_relaxed),
        .sidePeak = sidePeak.exchange(0.0F, std::memory_order_relaxed),
        .stereo = {
            .correlation = outputCorrelation.load(std::memory_order_relaxed),
            .width = outputWidth.load(std::memory_order_relaxed),
        },
    };
}

/// Returns the queue of the final stereo output, which only the message thread may pop.
/// It carries the prepared sample rate, and only frames of its current epoch belong to the open scope.
plugin_shared::StereoSampleFifo& MSControlProcessor::getScopeFifo() noexcept
{
    return scopeFifo;
}

/// Returns whether the audio thread copies the output into the scope queue.
bool MSControlProcessor::isScopeTapEnabled() const noexcept
{
    return scopeTapEnabled.load(std::memory_order_acquire);
}

/// Starts or stops metering the output for an editor.
/// Stopping clears the readings, so the next editor starts without stale values.
void MSControlProcessor::setMeteringEnabled(const bool enabled) noexcept
{
    meteringEnabled.store(enabled, std::memory_order_relaxed);
    if (!enabled) {
        midPeak.store(0.0F, std::memory_order_relaxed);
        sidePeak.store(0.0F, std::memory_order_relaxed);
        outputCorrelation.store(std::numeric_limits<float>::quiet_NaN(), std::memory_order_relaxed);
        outputWidth.store(std::numeric_limits<float>::quiet_NaN(), std::memory_order_relaxed);
    }
}

/// Starts or stops queueing the output for a stereo scope. Runs on the message thread.
/// Starting begins a new epoch before the audio thread can see the flag,
/// so neither queued frames nor a block already in progress count as current in a reopened scope.
void MSControlProcessor::setScopeTapEnabled(const bool enabled) noexcept
{
    if (enabled) {
        scopeFifo.beginEpoch();
    }
    scopeTapEnabled.store(enabled, std::memory_order_release);
}

/// Creates MS Control's compact editor, which the host owns.
juce::AudioProcessorEditor* MSControlProcessor::createEditor()
{
    return new MSControlEditor(*this);
}

/// Reads every parameter into the strip's targets, in the linear units the processing applies.
/// A mono input has no Side to recover, so Recover stays off and Mid never passes the allpass paths.
/// The crossovers are ordered with ImageControl's rule, so the bands keep their order and minimum width.
/// Runs on the audio thread once per block, without allocating.
StripTargets MSControlProcessor::currentTargets(const bool bypassed) const noexcept
{
    StripTargets targets {
        .midGain = trimGainFromDecibels(midValue.load(std::memory_order_relaxed)),
        .sideGain = trimGainFromDecibels(sideValue.load(std::memory_order_relaxed)),
        .width = widthValue.load(std::memory_order_relaxed),
        .recovery
        = inputChannels == 1 ? 0.0F : recoverValue.load(std::memory_order_relaxed) / plugin_shared::PERCENT_PER_UNIT,
        .pan = plugin_shared::panFromPercent(panValue.load(std::memory_order_relaxed)),
        .outputGain = outputGainFromDecibels(outputGainValue.load(std::memory_order_relaxed)),
        .bandCount = choiceIndex(bandCountValue, BAND_COUNT_CHOICES) + static_cast<int>(MIN_BANDS),
        .panLaw = static_cast<PanLaw>(choiceIndex(panLawValue, PAN_LAW_COUNT)),
        .listen = static_cast<Listen>(choiceIndex(listenValue, LISTEN_COUNT)),
        .swap = isOn(swapValue),
        .invertLeft = isOn(invertLeftValue),
        .invertRight = isOn(invertRightValue),
        .bypassed = bypassed,
        .delta = isOn(deltaValue),
        .mono = isOn(monoValue),
    };
    for (std::size_t band = 0; band < MAX_BANDS; ++band) {
        if (inputChannels == 2) {
            targets.routing[band] = {
                .swap = isOn(bandSwapValues[band].get()),
                .invertLeft = isOn(bandInvertLeftValues[band].get()),
                .invertRight = isOn(bandInvertRightValues[band].get()),
            };
        }
        targets.bandSolos[band] = isOn(bandSoloValues[band].get());
        targets.bandMidGains[band] = trimGainFromDecibels(bandMidValues[band].get().load(std::memory_order_relaxed));
        targets.bandSideGains[band] = trimGainFromDecibels(bandSideValues[band].get().load(std::memory_order_relaxed));
        targets.bandWidths[band] = bandWidthValues[band].get().load(std::memory_order_relaxed);
    }
    std::array<float, CROSSOVER_COUNT> requested {};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        requested[crossover] = crossoverValues[crossover].get().load(std::memory_order_relaxed);
    }
    targets.crossovers = orderCrossovers(requested);
    return targets;
}

/// Hands the current parameters to both paths and processes the block in place through the active one.
/// Every control change glides from the block's first sample,
/// so real-time and offline rendering, and any split of the host blocks, give the same output.
/// A Phase change, or a Slope change in minimum-phase mode, fades the output out,
/// switches the path while it is silent, and fades the input of the new path in,
/// because the paths are not time-aligned and the slopes do not share filter states.
/// The idle linear-phase path keeps following the crossovers, so a switch to it starts with their kernels.
/// The meters and the scope tap read the final output, and the scope epoch is captured before the processing,
/// so a scope that opens during a block starts with the next one.
void MSControlProcessor::process(juce::AudioBuffer<float>& buffer, const bool bypassed) noexcept
{
    const juce::ScopedNoDenormals noDenormals;
    const auto scopeEpoch = scopeFifo.getEpoch();
    const auto targets = currentTargets(bypassed);
    sideSoloShare.setTargetValue(sideSoloTarget(targets));
    strip.setTargets(targets);
    linearStrip.setTargets(targets);
    linearStrip.setNonRealtime(isNonRealtime());
    if (phaseSwitch.getActiveMode() != plugin_shared::PhaseMode::linear) {
        linearStrip.followCrossovers();
    }
    phaseSwitch.request(requestedMode(), requestedSlope());
    const int channels = buffer.getNumChannels();
    // Before preparation the input channel count is still its default,
    // so it never reaches beyond the channels the host passed.
    const int sourceChannels = std::min(inputChannels, channels);
    const int samples = buffer.getNumSamples();
    int done = 0;
    while (done < samples) {
        const int length = phaseSwitch.beginSegment(samples - done);
        juce::AudioBuffer<float> segment(buffer.getArrayOfWritePointers(), channels, done, length);
        phaseSwitch.fadeInput(segment, sourceChannels, 0, length);
        if (phaseSwitch.getActiveMode() == plugin_shared::PhaseMode::linear) {
            linearStrip.process(segment, sourceChannels);
        } else {
            strip.process(segment, sourceChannels);
        }
        phaseSwitch.fadeOutput(segment, channels, 0, length);
        done += length;
        if (phaseSwitch.advance(length)) {
            switchPath();
        }
    }
    if (meteringEnabled.load(std::memory_order_relaxed)) {
        meterOutput(buffer);
    } else {
        meteredPreviousBlock = false;
    }
    if (scopeTapEnabled.load(std::memory_order_acquire)) {
        pushToScope(buffer, scopeEpoch);
    } else {
        sideSoloShare.skip(samples);
    }
}

/// Reads the requested slope of the minimum-phase crossovers.
plugin_shared::CrossoverSlope MSControlProcessor::requestedSlope() const noexcept
{
    return plugin_shared::crossoverSlopeFromValue(slopeValue.load(std::memory_order_relaxed));
}

/// Reads the requested phase mode.
plugin_shared::PhaseMode MSControlProcessor::requestedMode() const noexcept
{
    return plugin_shared::phaseModeFromValue(phaseValue.load(std::memory_order_relaxed));
}

/// Raises the Mid and Side peaks of the output and publishes its correlation and width.
/// Runs on the audio thread without allocating or locking.
/// The moments start clear whenever metering starts, so a reopened editor shows no stale reading.
void MSControlProcessor::meterOutput(const juce::AudioBuffer<float>& buffer) noexcept
{
    if (!meteredPreviousBlock) {
        outputMoments = {};
        meteredPreviousBlock = true;
    }
    const auto samples = static_cast<std::size_t>(buffer.getNumSamples());
    const bool stereo = buffer.getNumChannels() > 1;
    const std::span<const float> left(buffer.getReadPointer(0), samples);
    const std::span<const float> right(buffer.getReadPointer(stereo ? 1 : 0), samples);
    float mid = 0.0F;
    float side = 0.0F;
    for (std::size_t sample = 0; sample < samples; ++sample) {
        mid = std::max(mid, std::abs((left[sample] + right[sample]) * 0.5F));
        if (stereo) {
            side = std::max(side, std::abs((left[sample] - right[sample]) * 0.5F));
            plugin_shared::accumulateMoments(outputMoments, momentWeight, left[sample], right[sample]);
        }
    }
    if (mid > midPeak.load(std::memory_order_relaxed)) {
        midPeak.store(mid, std::memory_order_relaxed);
    }
    if (side > sidePeak.load(std::memory_order_relaxed)) {
        sidePeak.store(side, std::memory_order_relaxed);
    }
    constexpr float unavailable {std::numeric_limits<float>::quiet_NaN()};
    const auto reading = stereo ? plugin_shared::readMoments(outputMoments)
                                : plugin_shared::StereoReading {.correlation = unavailable, .width = unavailable};
    outputCorrelation.store(reading.correlation, std::memory_order_relaxed);
    outputWidth.store(reading.width, std::memory_order_relaxed);
}

/// Queues the final output for the stereo scope, dropping the frames that do not fit.
/// Listen Side plays Side on both channels, which would look like Mid,
/// so the right channel turns back to the opposite polarity by the gliding share of the solo.
/// Mono output has no Side to show, so it is not queued.
/// Runs on the audio thread without allocating, locking, or waiting for the reader.
void MSControlProcessor::pushToScope(
    const juce::AudioBuffer<float>& buffer,
    const plugin_shared::AnalyzerEpoch epoch
) noexcept
{
    if (buffer.getNumChannels() < 2) {
        sideSoloShare.skip(buffer.getNumSamples());
        return;
    }
    const auto samples = static_cast<std::size_t>(buffer.getNumSamples());
    const std::span<const float> left(buffer.getReadPointer(0), samples);
    const std::span<const float> right(buffer.getReadPointer(1), samples);
    if (!sideSoloShare.isSmoothing() && juce::exactlyEqual(sideSoloShare.getCurrentValue(), 0.0F)) {
        scopeFifo.push(left, right, epoch);
        return;
    }
    std::array<float, SCOPE_CHUNK_SAMPLES> turned {};
    for (std::size_t start = 0; start < samples; start += turned.size()) {
        const auto source = right.subspan(start, std::min(turned.size(), samples - start));
        std::ranges::transform(source, turned.begin(), [this](const float sample) {
            return sample * (1.0F - 2.0F * sideSoloShare.getNextValue());
        });
        scopeFifo.push(left.subspan(start, source.size()), std::span(turned).first(source.size()), epoch);
    }
}

/// Switches to the active phase mode and slope while the output is silent between the fades of a switch,
/// and clears the history of both paths, so the new path starts from the faded-in input.
void MSControlProcessor::switchPath() noexcept
{
    strip.setSlope(phaseSwitch.getActiveSlope());
    strip.reset();
    linearStrip.reset();
}
}  // namespace esgrove::ms_control

/// Creates a new instance of the plugin for the JUCE plugin wrappers.
juce::AudioProcessor* JUCE_CALLTYPE createPluginFilter()
{
    return new esgrove::ms_control::MSControlProcessor();
}
