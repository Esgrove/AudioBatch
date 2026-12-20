/// Implements the MS Control processor and the JUCE plugin entry point:
/// the bus layouts, the host metadata, and the zero-latency processing callback.

#include "MSControlProcessor.h"

#include "Parameters.h"
#include "shared/state/EditableProcessor.h"

namespace esgrove::ms_control
{
namespace
{
/// Tag of the parameter tree, and the root element of the saved state.
constexpr auto STATE_TAG {"MSControl"};

/// Builds the fixed editor defaults, which a state restore starts from before applying the saved settings.
juce::ValueTree defaultEditorState()
{
    return juce::ValueTree(plugin_shared::EDITOR_STATE_TAG);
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
    )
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

/// Every path is a per-sample matrix or a low-order IIR filter that rings for only milliseconds,
/// so the output ends with the input and there is no tail to report.
double MSControlProcessor::getTailLengthSeconds() const
{
    return 0.0;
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

/// Prepares the processing for the sample rate and block size, and reports zero latency to the host.
void MSControlProcessor::prepareToPlay(double /*sampleRate*/, int /*maximumBlockSize*/)
{
    setLatencySamples(0);
}

/// Processes one block. A mono input to a stereo output feeds both output channels.
void MSControlProcessor::processBlock(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& /*midiMessages*/)
{
    const juce::ScopedNoDenormals noDenormals;
    copyMonoInputToStereo(buffer);
}

/// Passes the input through unchanged, feeding both output channels from a mono input.
void MSControlProcessor::processBlockBypassed(juce::AudioBuffer<float>& buffer, juce::MidiBuffer& /*midiMessages*/)
{
    copyMonoInputToStereo(buffer);
}

/// Releases nothing, since preparation allocates no buffers.
void MSControlProcessor::releaseResources() {}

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

/// Creates JUCE's generic editor, which lists every parameter.
juce::AudioProcessorEditor* MSControlProcessor::createEditor()
{
    return new juce::GenericAudioProcessorEditor(*this);
}

/// Copies a mono input into the second output channel, which the host leaves unfilled for a mono to stereo layout.
/// Runs on the audio thread without allocating.
void MSControlProcessor::copyMonoInputToStereo(juce::AudioBuffer<float>& buffer) const noexcept
{
    if (getTotalNumInputChannels() == 1 && buffer.getNumChannels() > 1) {
        buffer.copyFrom(1, 0, buffer, 0, 0, buffer.getNumSamples());
    }
}
}  // namespace esgrove::ms_control

/// Creates a new instance of the plugin for the JUCE plugin wrappers.
juce::AudioProcessor* JUCE_CALLTYPE createPluginFilter()
{
    return new esgrove::ms_control::MSControlProcessor();
}
