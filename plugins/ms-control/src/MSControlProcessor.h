/// Declares MSControlProcessor, the audio processor shared by MS Control's plugin formats.
/// It owns the zero-latency Mid/Side processing of one track,
/// and through EditableProcessor the parameters, editor settings, A/B comparison, presets, and local undo.

#pragma once

#include "dsp/MidSideStrip.h"
#include "Parameters.h"
#include "shared/state/EditableProcessor.h"

#include <juce_audio_processors/juce_audio_processors.h>

#include <array>
#include <atomic>
#include <functional>

namespace esgrove::ms_control
{
/// The MS Control audio processor.
/// It accepts mono to mono, stereo to stereo, and mono to stereo main buses, and reports zero latency and tail.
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

private:
    [[nodiscard]] juce::AudioProcessorEditor* createEditor() override;

    [[nodiscard]] StripTargets currentTargets(bool bypassed) const noexcept;

    void process(juce::AudioBuffer<float>& buffer, bool bypassed) noexcept;

    /// The single-band processing, owned by the audio thread once prepared.
    MidSideStrip strip;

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
    /// Raw band count choice.
    std::atomic<float>& bandCountValue;
    /// Raw crossover frequencies in Hz.
    std::array<std::reference_wrapper<std::atomic<float>>, CROSSOVER_COUNT> crossoverValues;
    /// Raw band Mid trims in dB.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandMidValues;
    /// Raw band Side trims in dB.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandSideValues;
    /// Raw band Width trims.
    std::array<std::reference_wrapper<std::atomic<float>>, MAX_BANDS> bandWidthValues;

    /// Channels of the main input bus, 1 for the mono layouts, set when the processor is prepared.
    int inputChannels {2};
};
}  // namespace esgrove::ms_control
