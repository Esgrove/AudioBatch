/// Declares MidSideTestProcessor, the audio processor of the AudioBatch Test MS plugin.
/// The C++ and the Rust test suites both host this VST3 effect,
/// and compare what it renders against the expected files in the root fixtures directory.
/// Its processing is plain float arithmetic, so the expected output can be computed exactly outside any host.

#pragma once

#include <juce_audio_processors/juce_audio_processors.h>

#include <atomic>

namespace audiobatch::test_plugin
{
/// Index and VST3 id of the linear gain parameter, which spans 0 to 2.
constexpr int GAIN_PARAMETER_INDEX {0};
/// Index and VST3 id of the stereo width parameter, which spans 0 to 2.
constexpr int WIDTH_PARAMETER_INDEX {1};
/// Upper end of both parameter ranges, which start from zero.
constexpr float PARAMETER_MAXIMUM {2.0F};
/// Default of both parameters, which leaves the signal unchanged.
constexpr float PARAMETER_DEFAULT {1.0F};
/// Index and VST3 id of the latency parameter, in samples.
constexpr int LATENCY_PARAMETER_INDEX {2};
/// Largest latency in samples. A power of two, so whole sample values map to exact normalized values.
constexpr int LATENCY_MAXIMUM {1024};

/// A mid/side width and gain effect without an editor or tail, with an optional latency.
/// A stereo input is split into mid and side, the side is scaled by the width,
/// and both output channels are scaled by the gain.
/// A mono input is only scaled by the gain.
/// The output is then delayed by the latency, which the plugin reports so hosts can compensate it.
/// The latency is read when the plugin is prepared, and defaults to none.
class MidSideTestProcessor final : public juce::AudioProcessor
{
public:
    MidSideTestProcessor();

    [[nodiscard]] const juce::String getName() const override;
    [[nodiscard]] const juce::String getProgramName(int index) override;

    [[nodiscard]] bool acceptsMidi() const override;
    [[nodiscard]] bool hasEditor() const override;
    [[nodiscard]] bool isMidiEffect() const override;
    [[nodiscard]] bool producesMidi() const override;

    [[nodiscard]] double getTailLengthSeconds() const override;

    [[nodiscard]] int getCurrentProgram() override;
    [[nodiscard]] int getNumPrograms() override;

    void changeProgramName(int index, const juce::String& newName) override;
    void getStateInformation(juce::MemoryBlock& destinationData) override;
    void prepareToPlay(double sampleRate, int maximumBlockSize) override;
    void processBlock(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midiMessages) override;
    void releaseResources() override;
    void setCurrentProgram(int index) override;
    void setStateInformation(const void* data, int sizeInBytes) override;

protected:
    [[nodiscard]] bool isBusesLayoutSupported(const BusesLayout& layouts) const override;

private:
    [[nodiscard]] juce::AudioProcessorEditor* createEditor() override;

    void delayBlock(juce::AudioBuffer<float>& buffer);

    /// One ring buffer per channel holding the last latency samples, allocated when the plugin is prepared.
    juce::AudioBuffer<float> delayLine;
    /// Owns the parameters before the references below bind to them.
    juce::AudioProcessorValueTreeState parameters;

    /// Current linear gain, owned by the parameter tree.
    std::atomic<float>& gain;
    /// Current latency in samples, owned by the parameter tree and read when the plugin is prepared.
    std::atomic<float>& latency;
    /// Current stereo width, owned by the parameter tree.
    std::atomic<float>& width;

    /// Position in the ring buffers of the oldest delayed sample.
    int delayPosition {0};
    /// Latency in samples the plugin reported when it was prepared.
    int delaySamples {0};
};
}  // namespace audiobatch::test_plugin
