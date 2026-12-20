/// Declares MSControlProcessor, the audio processor shared by MS Control's plugin formats.
/// It owns the zero-latency Mid/Side processing of one track,
/// and through EditableProcessor the parameters, editor settings, A/B comparison, presets, and local undo.

#pragma once

#include "shared/state/EditableProcessor.h"

#include <juce_audio_processors/juce_audio_processors.h>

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
    void setCurrentProgram(int index) override;

protected:
    [[nodiscard]] bool isBusesLayoutSupported(const BusesLayout& layouts) const override;

private:
    [[nodiscard]] juce::AudioProcessorEditor* createEditor() override;

    void copyMonoInputToStereo(juce::AudioBuffer<float>& buffer) const noexcept;
};
}  // namespace esgrove::ms_control
