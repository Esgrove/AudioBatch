/// Declares MSControlProcessor, the audio processor shared by MS Control's plugin formats.
/// It owns the Mid/Side processing of one track, minimum-phase with zero latency or linear-phase with latency,
/// and through EditableProcessor the parameters, editor settings, A/B comparison, presets, and local undo.

#pragma once

#include "dsp/LinearPhaseStrip.h"
#include "dsp/MidSideStrip.h"
#include "Parameters.h"
#include "plugin-shared/analysis/StereoSampleFifo.h"
#include "plugin-shared/dsp/PhaseSwitch.h"
#include "plugin-shared/dsp/SmoothedGain.h"
#include "plugin-shared/dsp/StereoMoments.h"
#include "plugin-shared/state/EditableProcessor.h"

#include <juce_audio_processors/juce_audio_processors.h>

#include <array>
#include <atomic>
#include <functional>
#include <limits>

namespace esgrove::ms_control
{
/// The output meter readings since the previous read.
struct OutputMeters final {
    /// Highest absolute Mid sample of the output, the half sum of its channels, as a linear amplitude.
    float midPeak {0.0F};
    /// Highest absolute Side sample of the output, the half difference of its channels, zero for mono output.
    float sidePeak {0.0F};
    /// Latest correlation and Side to Mid width of the output, NaN for mono output or before any reading.
    plugin_shared::StereoReading stereo {};
};

/// The MS Control audio processor.
/// It accepts mono to mono, stereo to stereo, and mono to stereo main buses,
/// and reports the latency and tail of the selected phase mode, none in minimum-phase mode.
class MSControlProcessor final : public plugin_shared::EditableProcessor
{
public:
    MSControlProcessor();

    ~MSControlProcessor() override;

    MSControlProcessor(const MSControlProcessor&) = delete;
    MSControlProcessor(MSControlProcessor&&) = delete;
    MSControlProcessor& operator=(const MSControlProcessor&) = delete;
    MSControlProcessor& operator=(MSControlProcessor&&) = delete;

    [[nodiscard]] const juce::String getName() const override;
    [[nodiscard]] const juce::String getProgramName(int index) override;
    [[nodiscard]] OutputMeters takeOutputMeters() noexcept;
    [[nodiscard]] plugin_shared::StereoSampleFifo& getScopeFifo() noexcept;
    [[nodiscard]] bool isScopeTapEnabled() const noexcept;
    void setMeteringEnabled(bool enabled) noexcept;
    void setScopeTapEnabled(bool enabled) noexcept;

    [[nodiscard]] juce::AudioProcessorParameter* getBypassParameter() const override;

    [[nodiscard]] bool acceptsMidi() const override;
    [[nodiscard]] bool hasEditor() const override;
    [[nodiscard]] bool isMidiEffect() const override;
    [[nodiscard]] bool producesMidi() const override;

    [[nodiscard]] double getTailLengthSeconds() const override;

    [[nodiscard]] int getCurrentProgram() override;
    [[nodiscard]] int getNumPrograms() override;

    void changeProgramName(int index, const juce::String& newName) override;
    void prepareToPlay(double hostSampleRate, int maximumBlockSize) override;
    void processBlock(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midiMessages) override;
    void processBlockBypassed(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midiMessages) override;
    void releaseResources() override;
    void reset() override;
    void setCurrentProgram(int index) override;

protected:
    [[nodiscard]] bool isBusesLayoutSupported(const BusesLayout& layouts) const override;
    [[nodiscard]] int latencySamplesFor(plugin_shared::PhaseMode mode) const override;
    void migrateRestoredEditorSettings(juce::ValueTree& settings) override;

private:
    [[nodiscard]] juce::AudioProcessorEditor* createEditor() override;

    [[nodiscard]] StripTargets currentTargets(bool bypassed) const noexcept;
    [[nodiscard]] plugin_shared::CrossoverSlope requestedSlope() const noexcept;
    [[nodiscard]] plugin_shared::PhaseMode requestedMode() const noexcept;

    void meterOutput(const juce::AudioBuffer<float>& buffer) noexcept;
    void process(juce::AudioBuffer<float>& buffer, bool bypassed) noexcept;
    void pushToScope(const juce::AudioBuffer<float>& buffer, plugin_shared::AnalyzerEpoch epoch) noexcept;
    void switchPath() noexcept;

    /// The minimum-phase Mid/Side processing, owned by the audio thread once prepared.
    MidSideStrip strip;
    /// The linear-phase Mid/Side processing, owned by the audio thread once prepared.
    LinearPhaseStrip linearStrip;
    /// Active and requested phase mode and slope, and the fades between them, owned by the audio thread.
    plugin_shared::PhaseSwitch phaseSwitch;

    /// Raw Mid gain in dB, owned by the parameter tree, which lives as long as the processor.
    std::atomic<float>& midValue;
    /// Raw Side gain in dB.
    std::atomic<float>& sideValue;
    /// Raw Width.
    std::atomic<float>& widthValue;
    /// Raw Recover in percent.
    std::atomic<float>& recoverValue;
    /// Raw Pan in percent.
    std::atomic<float>& panValue;
    /// Raw Pan law choice.
    std::atomic<float>& panLawValue;
    /// Raw Swap L/R switch.
    std::atomic<float>& swapValue;
    /// Raw Invert Left switch.
    std::atomic<float>& invertLeftValue;
    /// Raw Invert Right switch.
    std::atomic<float>& invertRightValue;
    /// Raw output gain in dB.
    std::atomic<float>& outputGainValue;
    /// Raw Listen choice.
    std::atomic<float>& listenValue;
    /// Raw Bypass switch.
    std::atomic<float>& bypassValue;
    /// Raw Delta switch.
    std::atomic<float>& deltaValue;
    /// Raw Mono switch.
    std::atomic<float>& monoValue;
    /// Raw band count choice.
    std::atomic<float>& bandCountValue;
    /// Raw Phase choice.
    std::atomic<float>& phaseValue;
    /// Raw Slope choice.
    std::atomic<float>& slopeValue;
    /// Raw crossover frequencies in Hz.
    std::array<std::reference_wrapper<std::atomic<float>>, CROSSOVER_COUNT> crossoverValues;
    /// Raw band Mid trims in dB.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandMidValues;
    /// Raw band Side trims in dB.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandSideValues;
    /// Raw band Width trims.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandWidthValues;
    /// Raw band Solo switches.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandSoloValues;
    /// Per-band swap switches owned by the parameter tree.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandSwapValues;
    /// Per-band invertLeft switches owned by the parameter tree.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandInvertLeftValues;
    /// Per-band invertRight switches owned by the parameter tree.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandInvertRightValues;

    /// Exponentially weighted moments of the output, owned by the audio thread.
    plugin_shared::CorrelationMoments outputMoments;
    /// Weight of one sample in the output moments at the prepared sample rate.
    double momentWeight {plugin_shared::correlationSampleWeight(DEFAULT_SAMPLE_RATE)};

    /// Whether an editor shows the meters. Never serialized.
    std::atomic<bool> meteringEnabled {false};
    /// Highest Mid peak since the last read, raised by the audio thread and cleared by the reader.
    std::atomic<float> midPeak {0.0F};
    /// Highest Side peak since the last read, raised by the audio thread and cleared by the reader.
    std::atomic<float> sidePeak {0.0F};
    /// Latest output correlation, published by the audio thread.
    std::atomic<float> outputCorrelation {std::numeric_limits<float>::quiet_NaN()};
    /// Latest output Side to Mid width, published by the audio thread.
    std::atomic<float> outputWidth {std::numeric_limits<float>::quiet_NaN()};

    /// The final stereo output for the stereo scope, filled by the audio thread and drained by the message thread.
    plugin_shared::StereoSampleFifo scopeFifo;
    /// Share of Listen Side in the output, which glides like the strip and turns what the scope reads.
    /// Owned by the audio thread once prepared.
    plugin_shared::SmoothedGain sideSoloShare;
    /// Whether a stereo scope reads the output. Independent of the meters and never serialized.
    std::atomic<bool> scopeTapEnabled {false};

    /// Channels of the main input bus, 1 for the mono layouts, set when the processor is prepared.
    int inputChannels {2};
    /// Whether the audio thread metered the previous block, so a new metering interval starts from clear moments.
    bool meteredPreviousBlock {false};
};
}  // namespace esgrove::ms_control
