/// Implements the ImageControl processor and the JUCE plugin entry point:
/// the bus layouts, reading the parameters each block, the analyzer tap,
/// and saving and restoring the parameters together with the editor settings.

#include "ImageControlProcessor.h"

#include "dsp/BandCorrelation.h"
#include "dsp/MultibandImager.h"
#include "ImageControlEditor.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/dsp/CrossoverDesign.h"
#include "plugin-shared/dsp/LinkwitzRileySplitter.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/state/EditableProcessor.h"
#include "plugin-shared/ui/MeterRange.h"
#include "ProcessingState.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <limits>
#include <span>
#include <utility>

namespace esgrove::image_control
{
namespace
{
/// Tag of the parameter tree, and the root element of the saved state.
constexpr auto STATE_TAG {"ImageControl"};

/// Monotonic 64-bit millisecond clock clamped above zero so zero stays the unpublished sentinel.
std::uint64_t monotonicMilliseconds() noexcept
{
    const auto ticks
        = std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now().time_since_epoch())
              .count();
    return ticks > 0 ? static_cast<std::uint64_t>(ticks) : std::uint64_t {1};
}

/// Builds deterministic editor defaults independently of any edits on the current instance.
/// Optional geometry is absent so the editor's layout defaults apply when loading a state without it.
juce::ValueTree defaultEditorState()
{
    juce::ValueTree defaults(plugin_shared::EDITOR_STATE_TAG);
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        defaults.setProperty(linkPropertyName(band), true, nullptr);
    }
    defaults.setProperty(ANALYZE_OUTPUT_PROPERTY, true, nullptr);
    defaults.setProperty(PERSISTENCE_PROPERTY, DEFAULT_PERSISTENCE_SECONDS, nullptr);
    defaults.setProperty(PAN_MIDPOINT_PROPERTY, DEFAULT_PAN_MIDPOINT_DB, nullptr);
    defaults.setProperty(PAN_EDGE_PROPERTY, DEFAULT_PAN_EDGE_DB, nullptr);
    defaults.setProperty(CONTRAST_PROPERTY, DEFAULT_CONTRAST_PERCENT, nullptr);
    defaults.setProperty(SOLID_RENDERING_PROPERTY, false, nullptr);
    defaults.setProperty(PHASE_COLOURS_PROPERTY, false, nullptr);
    defaults.setProperty(MEL_SCALE_PROPERTY, false, nullptr);
    defaults.setProperty(SHOW_FPS_PROPERTY, false, nullptr);
    defaults.setProperty(SHOW_BAND_CORRELATION_PROPERTY, true, nullptr);
    defaults.setProperty(SMOOTH_CORRELATION_READOUT_PROPERTY, true, nullptr);
    defaults.setProperty(BYPASS_RENDERING_PROPERTY, false, nullptr);
    defaults.setProperty(HIDE_SPECTROGRAM_PROPERTY, false, nullptr);
    defaults.setProperty(MAXIMIZE_SPECTROGRAM_PROPERTY, false, nullptr);
    defaults.setProperty(SHOW_POSITION_PROFILE_PROPERTY, false, nullptr);
    defaults.setProperty(POSITION_PROFILE_RANGE_PROPERTY, DEFAULT_POSITION_PROFILE_RANGE_DB, nullptr);
    defaults.setProperty(SHOW_PROCESSING_TOOLBAR_PROPERTY, true, nullptr);
    defaults.setProperty(COMPACT_BAND_CONTROLS_PROPERTY, false, nullptr);
    defaults.setProperty(SHOW_STEREO_HISTORY_PROPERTY, false, nullptr);
    defaults.setProperty(SHOW_FULL_BAND_PANEL_PROPERTY, false, nullptr);
    defaults.setProperty(SHOW_FULL_BAND_HISTORY_PROPERTY, true, nullptr);
    defaults.setProperty(HISTORY_SECONDS_PROPERTY, DEFAULT_HISTORY_SECONDS, nullptr);
    defaults.setProperty(HISTORY_TRACES_PROPERTY, historyTracesName(HistoryTraces::both), nullptr);
    plugin_shared::storeMeterRange(defaults, plugin_shared::MeterRange {});
    return defaults;
}

/// Converts an effective raw control only when its exact value changes, retaining audio-thread-owned targets.
template<typename Convert>
bool updateCachedControl(const float raw, float& previousRaw, float& target, const bool initialized, Convert convert)
{
    if (initialized && juce::exactlyEqual(raw, previousRaw)) {
        return false;
    }
    previousRaw = raw;
    target = convert(raw);
    return true;
}

/// Returns the raw value of a parameter the layout is known to contain.
std::atomic<float>& getRawValue(const juce::AudioProcessorValueTreeState& parameters, const juce::String& parameterId)
{
    // JUCE owns the lookup result, which is required by the fixed layout and remains valid for the APVTS lifetime.
    auto* value = parameters.getRawParameterValue(parameterId);
    jassert(value != nullptr);
    return *value;
}

/// Binds every indexed raw value during construction, preserving the parameter layout's index order.
template<std::size_t... Indices>
std::array<std::reference_wrapper<std::atomic<float>>, sizeof...(Indices)> getRawValues(
    const juce::AudioProcessorValueTreeState& parameters,
    juce::String (&parameterId)(std::size_t),
    std::index_sequence<Indices...> /*indices*/
)
{
    return {getRawValue(parameters, parameterId(Indices))...};
}
}  // namespace

/// Creates the processor with a stereo main bus, the default parameters, and default editor settings,
/// and binds the raw parameter values that the audio thread reads.
ImageControlProcessor::ImageControlProcessor() :
    EditableProcessor(
        BusesProperties()
            .withInput("Input", juce::AudioChannelSet::stereo(), true)
            .withOutput("Output", juce::AudioChannelSet::stereo(), true),
        STATE_TAG,
        createParameterLayout(),
        defaultEditorState(),
        imageControlSoundSchema()
    ),
    crossoverValues(getRawValues(getParameters(), crossoverParameterId, std::make_index_sequence<CROSSOVER_COUNT> {})),
    midGainValues(getRawValues(getParameters(), midGainParameterId, std::make_index_sequence<BAND_COUNT> {})),
    panValues(getRawValues(getParameters(), panParameterId, std::make_index_sequence<BAND_COUNT> {})),
    recoverValues(getRawValues(getParameters(), recoverParameterId, std::make_index_sequence<BAND_COUNT> {})),
    sideGainValues(getRawValues(getParameters(), sideGainParameterId, std::make_index_sequence<BAND_COUNT> {})),
    soloValues(getRawValues(getParameters(), soloParameterId, std::make_index_sequence<BAND_COUNT> {})),
    bandSwapValues(getRawValues(getParameters(), swapParameterId, std::make_index_sequence<BAND_COUNT> {})),
    bandInvertLeftValues(getRawValues(getParameters(), invertLeftParameterId, std::make_index_sequence<BAND_COUNT> {})),
    bandInvertRightValues(
        getRawValues(getParameters(), invertRightParameterId, std::make_index_sequence<BAND_COUNT> {})
    ),
    widthValues(getRawValues(getParameters(), widthParameterId, std::make_index_sequence<BAND_COUNT> {})),
    fullMidValue(getRawValue(getParameters(), FULL_MID_ID)),
    fullSideValue(getRawValue(getParameters(), FULL_SIDE_ID)),
    fullWidthValue(getRawValue(getParameters(), FULL_WIDTH_ID)),
    outputGainValue(getRawValue(getParameters(), OUTPUT_GAIN_ID)),
    bypassValue(getRawValue(getParameters(), BYPASS_ID)),
    deltaValue(getRawValue(getParameters(), DELTA_ID)),
    monoValue(getRawValue(getParameters(), MONO_ID)),
    phaseValue(getRawValue(getParameters(), PHASE_ID)),
    slopeValue(getRawValue(getParameters(), SLOPE_ID))
{}

/// Releases the processing state. The shared base stops listening to the editor settings afterwards.
ImageControlProcessor::~ImageControlProcessor() = default;

/// Returns the ring the audio thread fills for the editor's analyzer.
plugin_shared::StereoSampleFifo& ImageControlProcessor::getAnalyzerFifo()
{
    return analyzerFifo;
}

/// Returns the most recently published independent band correlation values.
BandCorrelations ImageControlProcessor::getBandCorrelations() const noexcept
{
    return getBandCorrelationSnapshot().readings;
}

/// Associates readings with their lifecycle so the editor can reset history even if it missed invalidation.
BandCorrelationSnapshot ImageControlProcessor::getBandCorrelationSnapshot() const noexcept
{
    const auto generation = correlationGeneration.load(std::memory_order_acquire);
    const auto updated = correlationUpdateMilliseconds.load(std::memory_order_acquire);
    const auto now = monotonicMilliseconds();
    const auto age = now >= updated ? now - updated : std::uint64_t {0};
    if (!correlationEnabled.load(std::memory_order_relaxed) || updated == 0
        || publishedCorrelationGeneration.load(std::memory_order_acquire) != generation
        || age > correlationExpiryMilliseconds.load(std::memory_order_relaxed))
    {
        BandCorrelations unavailable {};
        unavailable.fill(std::numeric_limits<float>::quiet_NaN());
        return {
            .readings = unavailable,
            .widths = unavailable,
            .fullBand = {.correlation = unavailable[0], .width = unavailable[0]},
            .generation = generation,
        };
    }
    auto readings = imager.getBandCorrelations();
    auto widths = imager.getMeasuredWidths();
    auto fullBand = imager.getFullBandReading();
    if (correlationGeneration.load(std::memory_order_acquire) != generation) {
        readings.fill(std::numeric_limits<float>::quiet_NaN());
        widths.fill(std::numeric_limits<float>::quiet_NaN());
        fullBand = {.correlation = readings[0], .width = readings[0]};
    }
    return {.readings = readings, .widths = widths, .fullBand = fullBand, .generation = generation};
}

/// Lets an open editor request band metering. Hidden meters and closed editors disable the extra work.
void ImageControlProcessor::setCorrelationEnabled(const bool enabled) noexcept
{
    if (correlationEnabled.exchange(enabled, std::memory_order_acq_rel) != enabled) {
        correlationGeneration.fetch_add(1, std::memory_order_acq_rel);
        correlationUpdateMilliseconds.store(0, std::memory_order_release);
    }
}

/// Lets an open editor request the final-output Mid and Side peaks. Disabling clears any held peak.
void ImageControlProcessor::setPeakMeteringEnabled(const bool enabled) noexcept
{
    peakMeteringEnabled.store(enabled, std::memory_order_relaxed);
    if (!enabled) {
        midPeak.store(0.0F, std::memory_order_relaxed);
        sidePeak.store(0.0F, std::memory_order_relaxed);
    }
}

/// Returns the Mid and Side peaks since the previous read and starts the next interval at zero.
/// Runs on the message thread. Each peak is independent of the other.
/// A raise racing the exchange can drop that one block's peak, which a display refreshed every frame tolerates.
MidSidePeaks ImageControlProcessor::takeMidSidePeaks() noexcept
{
    return {
        .mid = midPeak.exchange(0.0F, std::memory_order_relaxed),
        .side = sidePeak.exchange(0.0F, std::memory_order_relaxed),
    };
}

/// Returns the crossover parameters ordered the way the imager applies them.
Crossovers ImageControlProcessor::getCrossovers() const
{
    Crossovers crossovers {};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        crossovers.at(crossover) = crossoverValues.at(crossover).get().load(std::memory_order_relaxed);
    }
    return orderCrossovers(crossovers);
}

/// Returns the plugin name.
const juce::String ImageControlProcessor::getName() const
{
    return JucePlugin_Name;
}

/// The single program is called Default, since the VST3 validator rejects a program without a name.
const juce::String ImageControlProcessor::getProgramName(int /*index*/)
{
    return "Default";
}

/// Creates the editor with the spatial spectrogram and the band controls. The host takes ownership.
juce::AudioProcessorEditor* ImageControlProcessor::createEditor()
{
    return new ImageControlEditor(*this);
}

/// The effect takes no MIDI.
bool ImageControlProcessor::acceptsMidi() const
{
    return false;
}

/// The plugin has its own editor.
bool ImageControlProcessor::hasEditor() const
{
    return true;
}

/// The effect processes audio, not MIDI.
bool ImageControlProcessor::isMidiEffect() const
{
    return false;
}

/// The effect sends no MIDI.
bool ImageControlProcessor::producesMidi() const
{
    return false;
}

/// Reports the FIR post-ringing beyond the latency-compensated input endpoint in linear-phase mode,
/// and none in minimum-phase mode.
/// The bound is independent of the other parameters, since solos or unequal band gains expose the full kernel response.
double ImageControlProcessor::getTailLengthSeconds() const
{
    return imager.getTailLengthSeconds(plugin_shared::phaseModeFromValue(phaseValue.load(std::memory_order_relaxed)));
}

/// The single program is always current.
int ImageControlProcessor::getCurrentProgram()
{
    return 0;
}

/// The plugin has a single program.
int ImageControlProcessor::getNumPrograms()
{
    return 1;
}

/// Ignores renames because the single program keeps its fixed Default name.
void ImageControlProcessor::changeProgramName(int /*index*/, const juce::String& /*newName*/) {}

/// Prepares the imager for the sample rate and channel count with the current crossovers,
/// and reports its latency to the host.
void ImageControlProcessor::prepareToPlay(const double sampleRate, const int maximumBlockSize)
{
    const double validSampleRate
        = std::isfinite(sampleRate) && sampleRate > 0.0 ? sampleRate : plugin_shared::REFERENCE_SAMPLE_RATE;
    const bool bypassed = bypassValue.load(std::memory_order_relaxed) >= 0.5F;
    updateProcessingTargets(bypassed);
    imager.setBypassed(bypassed);
    imager.prepare(
        validSampleRate,
        getTotalNumOutputChannels(),
        getCrossovers(),
        plugin_shared::phaseModeFromValue(phaseValue.load(std::memory_order_relaxed)),
        plugin_shared::crossoverSlopeFromValue(slopeValue.load(std::memory_order_relaxed))
    );
    analyzerFifo.setSampleRate(validSampleRate);
    analyzerFifo.beginEpoch();
    constexpr double millisecondsPerSecond {1000.0};
    constexpr std::uint64_t minCorrelationExpiryMilliseconds {250};
    constexpr double maxCorrelationExpiryMilliseconds {60'000.0};
    const double rawExpiry
        = std::ceil(static_cast<double>(std::max(maximumBlockSize, 0)) * 2.0 * millisecondsPerSecond / validSampleRate);
    const auto blockExpiry = std::isfinite(rawExpiry) && rawExpiry > 0.0
        ? static_cast<std::uint64_t>(std::min(rawExpiry, maxCorrelationExpiryMilliseconds))
        : std::uint64_t {0};
    correlationExpiryMilliseconds.store(
        std::max(minCorrelationExpiryMilliseconds, blockExpiry), std::memory_order_relaxed
    );
    correlationGeneration.fetch_add(1, std::memory_order_acq_rel);
    correlationUpdateMilliseconds.store(0, std::memory_order_release);
    monoSmoother.reset(validSampleRate, GAIN_SMOOTHING_SECONDS);
    monoSmoother.setCurrentAndTargetValue(monoValue.load(std::memory_order_relaxed) >= 0.5F ? 1.0F : 0.0F);
    setLatencySamples(imager.getLatencySamples());
    republishPreparedLatency();
}

/// Processes a block with the current parameters, bypassed when the bypass parameter is on.
void ImageControlProcessor::processBlock(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& /*midiMessages*/)
{
    processWithBypass(buffer, bypassValue.load(std::memory_order_relaxed) >= 0.5F);
}

/// Processes a block bypassed when a host bypasses the plugin without the bypass parameter.
void ImageControlProcessor::processBlockBypassed(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& /*midiMessages*/)
{
    processWithBypass(buffer, true);
}

/// Returns the bypass parameter, which hosts use as the plugin's own bypass.
juce::AudioProcessorParameter* ImageControlProcessor::getBypassParameter() const
{
    return getParameters().getParameter(BYPASS_ID);
}

/// Hands the current parameters to the imager, processes the block, and pushes the analyzer tap.
/// Bypassing glides every gain and Width to unity, Recover off, every pan to the centre, and solo-muted bands back in,
/// instead of skipping the imager,
/// so the latency stays the same and the output becomes the delayed input bit for bit without a click.
/// Delta mode subtracts the delayed input from the output, and bypassing turns it off,
/// so bypass restores the delayed input before the final Mono fold.
/// Offline rendering designs moved crossovers synchronously, so its output does not depend on thread timing.
void ImageControlProcessor::processWithBypass(juce::AudioBuffer<float>& buffer, const bool bypassed)
{
    const juce::ScopedNoDenormals noDenormals;

    updateProcessingTargets(bypassed);
    Crossovers rawCrossovers {};
    for (std::size_t crossover = 0; crossover < CROSSOVER_COUNT; ++crossover) {
        rawCrossovers[crossover] = crossoverValues[crossover].get().load(std::memory_order_relaxed);
    }
    imager.setCrossovers(rawCrossovers, isNonRealtime());
    imager.setPhase(
        plugin_shared::phaseModeFromValue(phaseValue.load(std::memory_order_relaxed)),
        plugin_shared::crossoverSlopeFromValue(slopeValue.load(std::memory_order_relaxed))
    );
    imager.setBypassed(bypassed);
    const auto meterGeneration = correlationGeneration.load(std::memory_order_acquire);
    const bool meterEnabled = correlationEnabled.load(std::memory_order_relaxed) && !isNonRealtime();
    if (activeCorrelationGeneration != meterGeneration) {
        imager.setCorrelationEnabled(false);
        activeCorrelationGeneration = meterGeneration;
    }
    imager.setCorrelationEnabled(meterEnabled);

    const auto analyzerEpoch = analyzerFifo.getEpoch();
    const bool tapOutput = plugin_shared::StereoSampleFifo::analyzesOutput(analyzerEpoch);
    if (!tapOutput) {
        pushToAnalyzer(buffer, analyzerEpoch);
    }
    imager.process(buffer);
    applyMono(buffer);
    if (peakMeteringEnabled.load(std::memory_order_relaxed)) {
        updateMidSidePeaks(buffer);
    }
    if (tapOutput) {
        pushToAnalyzer(buffer, analyzerEpoch);
    }
    if (meterEnabled && buffer.getNumSamples() > 0) {
        publishedCorrelationGeneration.store(meterGeneration, std::memory_order_release);
        correlationUpdateMilliseconds.store(monotonicMilliseconds(), std::memory_order_release);
    }
}

/// Updates changed raw controls and converted targets without touching filter history, kernels, or metering.
/// The cache belongs to the audio thread, or prepare/reset while callbacks are stopped, never parameter listeners.
/// Preparation and reset call this before settling the imager, including after host bypass or stopped parameter edits.
void ImageControlProcessor::updateProcessingTargets(const bool bypassed)
{
    ProcessingControlValues raw;
    raw.widths.fill(1.0F);
    if (!bypassed) {
        for (std::size_t band = 0; band < BAND_COUNT; ++band) {
            raw.routing[band] = {
                .swap = bandSwapValues[band].get().load(std::memory_order_relaxed) >= 0.5F,
                .invertLeft = bandInvertLeftValues[band].get().load(std::memory_order_relaxed) >= 0.5F,
                .invertRight = bandInvertRightValues[band].get().load(std::memory_order_relaxed) >= 0.5F,
            };
            raw.solos[band] = soloValues[band].get().load(std::memory_order_relaxed) >= 0.5F;
            raw.mid[band] = midGainValues[band].get().load(std::memory_order_relaxed);
            raw.side[band] = sideGainValues[band].get().load(std::memory_order_relaxed);
            raw.pans[band] = panValues[band].get().load(std::memory_order_relaxed);
            raw.widths[band] = widthValues[band].get().load(std::memory_order_relaxed);
            raw.recoveries[band] = recoverValues[band].get().load(std::memory_order_relaxed);
        }
        raw.fullMid = fullMidValue.load(std::memory_order_relaxed);
        raw.fullSide = fullSideValue.load(std::memory_order_relaxed);
        raw.fullWidth = fullWidthValue.load(std::memory_order_relaxed);
        raw.output = outputGainValue.load(std::memory_order_relaxed);
        raw.delta = deltaValue.load(std::memory_order_relaxed) >= 0.5F;
    }
    bool fullBandChanged = false;
    bool gainsChanged = false;
    bool pansChanged = false;
    bool widthsChanged = false;
    bool recoveriesChanged = false;
    const auto unchangedScale = [](const float value) { return value; };
    const auto recoveryScale = [](const float percent) { return percent / PERCENT_PER_UNIT; };
    for (std::size_t band = 0; band < BAND_COUNT; ++band) {
        gainsChanged |= updateCachedControl(
            raw.mid[band],
            cachedRawControls.mid[band],
            cachedProcessingTargets.mid[band],
            processingControlsValid,
            bandGainFromDecibels
        );
        gainsChanged |= updateCachedControl(
            raw.side[band],
            cachedRawControls.side[band],
            cachedProcessingTargets.side[band],
            processingControlsValid,
            bandGainFromDecibels
        );
        pansChanged |= updateCachedControl(
            raw.pans[band],
            cachedRawControls.pans[band],
            cachedProcessingTargets.pans[band],
            processingControlsValid,
            panFromPercent
        );
        widthsChanged |= updateCachedControl(
            raw.widths[band],
            cachedRawControls.widths[band],
            cachedProcessingTargets.widths[band],
            processingControlsValid,
            unchangedScale
        );
        recoveriesChanged |= updateCachedControl(
            raw.recoveries[band],
            cachedRawControls.recoveries[band],
            cachedProcessingTargets.recoveries[band],
            processingControlsValid,
            recoveryScale
        );
    }
    fullBandChanged |= updateCachedControl(
        raw.fullMid,
        cachedRawControls.fullMid,
        cachedProcessingTargets.fullMid,
        processingControlsValid,
        bandGainFromDecibels
    );
    fullBandChanged |= updateCachedControl(
        raw.fullSide,
        cachedRawControls.fullSide,
        cachedProcessingTargets.fullSide,
        processingControlsValid,
        bandGainFromDecibels
    );
    fullBandChanged |= updateCachedControl(
        raw.fullWidth,
        cachedRawControls.fullWidth,
        cachedProcessingTargets.fullWidth,
        processingControlsValid,
        unchangedScale
    );
    gainsChanged |= updateCachedControl(
        raw.output,
        cachedRawControls.output,
        cachedProcessingTargets.output,
        processingControlsValid,
        outputGainFromDecibels
    );
    if (gainsChanged) {
        imager.setGains(cachedProcessingTargets.mid, cachedProcessingTargets.side, cachedProcessingTargets.output);
    }
    if (fullBandChanged) {
        imager.setFullBand(
            cachedProcessingTargets.fullMid, cachedProcessingTargets.fullSide, cachedProcessingTargets.fullWidth
        );
    }
    if (pansChanged) {
        imager.setPans(cachedProcessingTargets.pans);
    }
    if (widthsChanged) {
        imager.setWidths(cachedProcessingTargets.widths);
    }
    if (recoveriesChanged) {
        imager.setRecoveries(cachedProcessingTargets.recoveries);
    }
    if (!processingControlsValid || raw.routing != cachedRawControls.routing) {
        cachedRawControls.routing = raw.routing;
        imager.setRouting(raw.routing);
    }
    if (!processingControlsValid || raw.solos != cachedRawControls.solos) {
        cachedRawControls.solos = raw.solos;
        imager.setSolos(soloGains(raw.solos));
    }
    if (!processingControlsValid || raw.delta != cachedRawControls.delta) {
        cachedRawControls.delta = raw.delta;
        imager.setDelta(raw.delta);
    }
    processingControlsValid = true;
}

/// Raises the held Mid and Side peaks to this block's final output, after Mono.
/// The processing thread is the only writer, so a load and a store raise each peak without a compare loop.
void ImageControlProcessor::updateMidSidePeaks(const juce::AudioBuffer<float>& buffer) noexcept
{
    const auto samples = static_cast<std::size_t>(buffer.getNumSamples());
    const std::span<const float> left(buffer.getReadPointer(0), samples);
    const std::span<const float> right(buffer.getReadPointer(buffer.getNumChannels() > 1 ? 1 : 0), samples);
    const bool stereo = buffer.getNumChannels() > 1;
    float mid = 0.0F;
    float side = 0.0F;
    for (std::size_t sample = 0; sample < samples; ++sample) {
        mid = std::max(mid, std::abs((left[sample] + right[sample]) * 0.5F));
        if (stereo) {
            side = std::max(side, std::abs((left[sample] - right[sample]) * 0.5F));
        }
    }
    if (mid > midPeak.load(std::memory_order_relaxed)) {
        midPeak.store(mid, std::memory_order_relaxed);
    }
    if (side > sidePeak.load(std::memory_order_relaxed)) {
        sidePeak.store(side, std::memory_order_relaxed);
    }
}

/// Folds the final processed output equally into both channels before Post analysis, with a click-free blend.
/// Mono follows Delta and bypass and applies identically to real-time and offline output.
void ImageControlProcessor::applyMono(juce::AudioBuffer<float>& buffer)
{
    monoSmoother.setTargetValue(monoValue.load(std::memory_order_relaxed) >= 0.5F ? 1.0F : 0.0F);
    if (buffer.getNumChannels() < 2) {
        monoSmoother.skip(buffer.getNumSamples());
        return;
    }
    if (!monoSmoother.isSmoothing() && juce::exactlyEqual(monoSmoother.getCurrentValue(), 0.0F)) {
        return;
    }
    const auto samples = static_cast<std::size_t>(buffer.getNumSamples());
    const std::span<float> left(buffer.getWritePointer(0), samples);
    const std::span<float> right(buffer.getWritePointer(1), samples);
    for (std::size_t sample = 0; sample < samples; ++sample) {
        const float blend = monoSmoother.getNextValue();
        const float mono = (left[sample] + right[sample]) * 0.5F;
        if (juce::exactlyEqual(blend, 1.0F)) {
            left[sample] = mono;
            right[sample] = mono;
        } else {
            left[sample] += blend * (mono - left[sample]);
            right[sample] += blend * (mono - right[sample]);
        }
    }
}

/// Clears pending audio and settles every control at its parameter, preserving parameters and prepared kernels.
/// The crossovers may have moved while no callback ran, so the imager gets them here and does not glide to them later.
void ImageControlProcessor::reset()
{
    correlationUpdateMilliseconds.store(0, std::memory_order_release);
    correlationGeneration.fetch_add(1, std::memory_order_acq_rel);
    const bool bypassed = bypassValue.load(std::memory_order_relaxed) >= 0.5F;
    updateProcessingTargets(bypassed);
    imager.setCrossovers(getCrossovers(), isNonRealtime());
    imager.setPhase(
        plugin_shared::phaseModeFromValue(phaseValue.load(std::memory_order_relaxed)),
        plugin_shared::crossoverSlopeFromValue(slopeValue.load(std::memory_order_relaxed))
    );
    imager.setBypassed(bypassed);
    imager.reset();
    analyzerFifo.beginEpoch();
    monoSmoother.setCurrentAndTargetValue(monoValue.load(std::memory_order_relaxed) >= 0.5F ? 1.0F : 0.0F);
}

/// Stops the imager's design thread.
void ImageControlProcessor::releaseResources()
{
    correlationUpdateMilliseconds.store(0, std::memory_order_release);
    correlationGeneration.fetch_add(1, std::memory_order_acq_rel);
    imager.release();
}

/// Returns the latency of a phase mode for the prepared sample rate, which the base reports on the message thread.
int ImageControlProcessor::latencySamplesFor(const plugin_shared::PhaseMode mode) const
{
    return imager.getLatencySamples(mode);
}

/// Ignores program changes, since there is only one program.
void ImageControlProcessor::setCurrentProgram(int /*index*/) {}

/// Accepts a mono or stereo main bus with the same layout on the input and the output.
bool ImageControlProcessor::isBusesLayoutSupported(const BusesLayout& layouts) const
{
    const auto output = layouts.getMainOutputChannelSet();
    if (output != juce::AudioChannelSet::mono() && output != juce::AudioChannelSet::stereo()) {
        return false;
    }
    return layouts.getMainInputChannelSet() == output;
}

/// Chooses the analyzer tap from the published editor settings, under the base's editor-state mutex.
void ImageControlProcessor::editorSettingsPublished(const juce::ValueTree& settings)
{
    analyzerFifo.setTap(static_cast<bool>(settings.getProperty(ANALYZE_OUTPUT_PROPERTY, true)));
}

/// Linear focus has no equivalent on the pan curve, so missing curve settings take their defaults.
void ImageControlProcessor::migrateRestoredEditorSettings(juce::ValueTree& settings)
{
    settings.removeProperty(LEGACY_FOCUS_PROPERTY, nullptr);
}

/// Pushes a block to the analyzer ring, with a mono signal on both channels.
void ImageControlProcessor::pushToAnalyzer(
    const juce::AudioBuffer<float>& buffer,
    const plugin_shared::AnalyzerEpoch epoch
)
{
    const auto samples = static_cast<std::size_t>(buffer.getNumSamples());
    if (buffer.getNumChannels() == 0 || samples == 0) {
        return;
    }
    const std::span<const float> left(buffer.getReadPointer(0), samples);
    const std::span<const float> right(buffer.getReadPointer(buffer.getNumChannels() > 1 ? 1 : 0), samples);
    analyzerFifo.push(left, right, epoch);
}
}  // namespace esgrove::image_control

/// Creates the processor for the JUCE plugin wrapper.
juce::AudioProcessor* JUCE_CALLTYPE createPluginFilter()
{
    return new esgrove::image_control::ImageControlProcessor();
}
