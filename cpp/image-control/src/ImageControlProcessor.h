/// Declares ImageControlProcessor, the audio processor shared by ImageControl's plugin formats.
/// It owns the parameters, the multiband imager that processes the audio,
/// the ring that carries audio to the editor's spatial spectrogram,
/// and the editor-only settings saved with the plugin state.

#pragma once

#include "dsp/MultibandImager.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/state/EditableProcessor.h"

#include <juce_audio_processors/juce_audio_processors.h>

#include <array>
#include <atomic>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>

namespace esgrove::image_control
{
/// Independent correlation and width readings associated with one processor monitoring lifecycle.
struct BandCorrelationSnapshot final {
    /// Latest readings, with NaNs for unavailable bands.
    BandCorrelations readings {};
    /// Latest measured Side to Mid ratios, with NaNs for unavailable bands and infinity for Side-only bands.
    MeasuredWidths widths {};
    /// Full-band correlation and width after the full-band stage, before output gain, Delta, and Mono.
    plugin_shared::StereoReading fullBand {};
    /// Changes on monitoring visibility, prepare, reset, and release, even between display refreshes.
    std::uint32_t generation {0};
};

/// Highest absolute Mid and Side samples of the final output since the previous read, as linear amplitudes.
struct MidSidePeaks final {
    /// Peak of the half sum of the output channels.
    float mid {0.0F};
    /// Peak of the half difference of the output channels, zero for mono output.
    float side {0.0F};
};

/// Last effective raw controls and their converted targets, owned exclusively by the processing lifecycle thread.
/// Bypass supplies neutral values here without modifying host parameters.
struct ProcessingControlValues final {
    /// Mid values, in dB for raw controls and linear amplitude for converted targets.
    BandGains mid {};
    /// Side values, in dB for raw controls and linear amplitude for converted targets.
    BandGains side {};
    /// Pan values, in percent for raw controls and signed unit amounts for converted targets.
    BandPans pans {};
    /// Independent Width multipliers.
    BandWidths widths {};
    /// Recover values, in percent for raw controls and unit amounts for converted targets.
    BandRecoveries recoveries {};
    /// Solo switches before their combined audible-band conversion.
    BandSolos solos {};
    /// Effective stereo routing before the band gains.
    std::array<plugin_shared::BandRouting, BAND_COUNT> routing {};
    /// Full-band Mid gain, in dB for raw controls and linear amplitude for converted targets.
    float fullMid {0.0F};
    /// Full-band Side gain, in dB for raw controls and linear amplitude for converted targets.
    float fullSide {0.0F};
    /// Full-band Width multiplier.
    float fullWidth {1.0F};
    /// Output gain, in dB for raw controls and linear amplitude for converted targets.
    float output {0.0F};
    /// Effective Delta switch.
    bool delta {false};
};

/// The ImageControl audio processor.
/// The audio thread reads parameters each block, reuses unchanged conversions, and updates MultibandImager targets.
/// The analyzer tap pushes either the input or the output to the editor's ring.
/// EditableProcessor saves the state and owns the editing, comparison, and preset commands.
class ImageControlProcessor final : public plugin_shared::EditableProcessor
{
public:
    ImageControlProcessor();

    ~ImageControlProcessor() override;

    ImageControlProcessor(const ImageControlProcessor&) = delete;
    ImageControlProcessor(ImageControlProcessor&&) = delete;
    ImageControlProcessor& operator=(const ImageControlProcessor&) = delete;
    ImageControlProcessor& operator=(ImageControlProcessor&&) = delete;

    [[nodiscard]] plugin_shared::StereoSampleFifo& getAnalyzerFifo();

    [[nodiscard]] BandCorrelationSnapshot getBandCorrelationSnapshot() const noexcept;
    [[nodiscard]] BandCorrelations getBandCorrelations() const noexcept;
    [[nodiscard]] Crossovers getCrossovers() const;
    [[nodiscard]] MidSidePeaks takeMidSidePeaks() noexcept;

    void setCorrelationEnabled(bool enabled) noexcept;
    void setPeakMeteringEnabled(bool enabled) noexcept;

    [[nodiscard]] const juce::String getName() const override;
    [[nodiscard]] const juce::String getProgramName(int index) override;
    [[nodiscard]] juce::AudioProcessorParameter* getBypassParameter() const override;

    [[nodiscard]] bool acceptsMidi() const override;
    [[nodiscard]] bool hasEditor() const override;
    [[nodiscard]] bool isMidiEffect() const override;
    [[nodiscard]] bool producesMidi() const override;

    [[nodiscard]] double getTailLengthSeconds() const override;

    [[nodiscard]] int getCurrentProgram() override;
    [[nodiscard]] int getNumPrograms() override;

    void changeProgramName(int index, const juce::String& newName) override;
    void prepareToPlay(double sampleRate, int maximumBlockSize) override;
    void processBlock(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midiMessages) override;
    void processBlockBypassed(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midiMessages) override;
    void releaseResources() override;
    void reset() override;
    void setCurrentProgram(int index) override;

protected:
    [[nodiscard]] bool isBusesLayoutSupported(const BusesLayout& layouts) const override;
    [[nodiscard]] int latencySamplesFor(plugin_shared::PhaseMode mode) const override;

    void editorSettingsPublished(const juce::ValueTree& settings) override;
    void migrateRestoredEditorSettings(juce::ValueTree& settings) override;

private:
    [[nodiscard]] juce::AudioProcessorEditor* createEditor() override;

    void applyMono(juce::AudioBuffer<float>& buffer);
    void processWithBypass(juce::AudioBuffer<float>& buffer, bool bypassed);
    void pushToAnalyzer(const juce::AudioBuffer<float>& buffer, plugin_shared::AnalyzerEpoch epoch);
    void updateMidSidePeaks(const juce::AudioBuffer<float>& buffer) noexcept;
    void updateProcessingTargets(bool bypassed);

    /// The audio processing.
    MultibandImager imager;
    /// Carries audio from the audio thread to the editor's analyzer.
    plugin_shared::StereoSampleFifo analyzerFifo;

    /// Raw crossover values, owned by the parameter tree and valid for this processor's lifetime.
    std::array<std::reference_wrapper<std::atomic<float>>, CROSSOVER_COUNT> crossoverValues;
    /// Raw Mid gain values, owned by the parameter tree and valid for this processor's lifetime.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> midGainValues;
    /// Raw pan values, owned by the parameter tree and valid for this processor's lifetime.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> panValues;
    /// Raw recovery percentages, owned by the parameter tree and valid for this processor's lifetime.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> recoverValues;
    /// Raw Side gain values, owned by the parameter tree and valid for this processor's lifetime.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> sideGainValues;
    /// Raw Solo values, owned by the parameter tree and valid for this processor's lifetime.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> soloValues;
    /// Per-band swap switches owned by the parameter tree.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> bandSwapValues;
    /// Per-band invertLeft switches owned by the parameter tree.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> bandInvertLeftValues;
    /// Per-band invertRight switches owned by the parameter tree.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> bandInvertRightValues;
    /// Raw Width values, owned by the parameter tree and valid for this processor's lifetime.
    std::array<std::reference_wrapper<std::atomic<float>>, BAND_COUNT> widthValues;
    /// Raw full-band Mid gain, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& fullMidValue;
    /// Raw full-band Side gain, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& fullSideValue;
    /// Raw full-band Width, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& fullWidthValue;
    /// Raw output gain, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& outputGainValue;
    /// Raw bypass value, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& bypassValue;
    /// Raw Delta value, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& deltaValue;

    /// Raw Mono value, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& monoValue;
    /// Raw phase mode, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& phaseValue;
    /// Raw minimum-phase slope, owned by the parameter tree and valid for this processor's lifetime.
    std::atomic<float>& slopeValue;

    /// Effective raw values seen by the last callback, prepare, or reset. Never changed by parameter listeners.
    ProcessingControlValues cachedRawControls;
    /// Converted targets reused when their exact raw values are unchanged.
    ProcessingControlValues cachedProcessingTargets;
    /// Whether the processing lifecycle has initialized every cached conversion and imager target.
    bool processingControlsValid {false};

    /// Audio-thread-owned click-free fold of the final output before Post analysis.
    plugin_shared::SmoothedGain monoSmoother;
    /// Whether an editor requests correlation measurements. Never serialized.
    std::atomic<bool> correlationEnabled {false};
    /// Last metered callback time. Zero means no reading has been published for this view generation.
    std::atomic<std::uint64_t> correlationUpdateMilliseconds {0};
    /// Monitor generation rejects a callback finishing after its requesting view was hidden or closed.
    std::atomic<std::uint32_t> correlationGeneration {1};
    /// Generation of the most recently published processor meter readings.
    std::atomic<std::uint32_t> publishedCorrelationGeneration {0};
    /// Last view generation applied to the imager, accessed only by the processing thread.
    std::uint32_t activeCorrelationGeneration {0};
    /// Expiry is computed from the prepared host block size before callbacks can publish readings.
    std::atomic<std::uint64_t> correlationExpiryMilliseconds {0};
    /// Whether an editor requests the final-output Mid and Side peaks. Never serialized.
    std::atomic<bool> peakMeteringEnabled {false};
    /// Highest Mid peak since the last read, written only by the processing thread and cleared by the reader.
    std::atomic<float> midPeak {0.0F};
    /// Highest Side peak since the last read, written only by the processing thread and cleared by the reader.
    std::atomic<float> sidePeak {0.0F};
};
}  // namespace esgrove::image_control
