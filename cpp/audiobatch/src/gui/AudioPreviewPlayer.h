/// Audio playback for the GUI file preview.
/// Declares AudioPreviewPlayer, which owns the audio device, the live renderer, and the read-ahead thread
/// that play the selected file, and keeps their setup and teardown in the required order.

#pragma once

#include "plugins/PluginPreviewSource.h"
#include "utils/AudioFormatUtils.h"
#include "utils/CallbackAccess.h"

#include <JuceHeader.h>

#include <atomic>
#include <functional>
#include <memory>
#include <optional>
#include <vector>

namespace audiobatch
{
class LiveChain;

#ifdef AUDIOBATCH_TESTING
/// Source progress and failure flags observed outside callback timing, while callback execution is quiescent.
struct TestCallbackProgress {
    juce::int64 bufferedReadPosition {};
    bool bufferUnderrun {};
    bool readFailed {};
    bool rendererFailed {};
};
#endif

/// Name and configuration of the preview output device, shown in the status bar.
/// A value that is not known yet is empty or zero.
struct AudioOutputStatus {
    // Preserve the device/rate/buffer/open aggregate order used by status snapshots.
    /// Name of the output device.
    juce::String deviceName;
    /// Sample rate of the device in hertz.
    double sampleRate {};
    /// Buffer size of the device in samples.
    int bufferSize {};
    /// True while the device is open, which is only during preview playback or while the audio settings are shown.
    bool open {};
};

/// Plays one audio file at a time through the default output device.
/// Must be created and used on the message thread.
/// Components that hold references to its format manager,
/// playback controller or device manager must be destroyed before it.
class AudioPreviewPlayer :
    public juce::ChangeBroadcaster,
    private juce::AudioIODeviceCallback,
    private juce::AsyncUpdater,
    private juce::Timer
{
public:
    explicit AudioPreviewPlayer(bool allowAudioHardware = true);

    ~AudioPreviewPlayer() override;

    AudioPreviewPlayer(const AudioPreviewPlayer&) = delete;
    AudioPreviewPlayer& operator=(const AudioPreviewPlayer&) = delete;
    AudioPreviewPlayer(AudioPreviewPlayer&&) = delete;
    AudioPreviewPlayer& operator=(AudioPreviewPlayer&&) = delete;

    [[nodiscard]] AudioOutputStatus getOutputStatus() const;

    /// Returns the device manager, used by the audio settings dialog.
    [[nodiscard]] juce::AudioDeviceManager& getDeviceManager() noexcept
    {
        return deviceManager;
    }

    /// Returns the format manager that creates the preview readers, also used by the waveform thumbnail.
    [[nodiscard]] juce::AudioFormatManager& getFormatManager() noexcept
    {
        return formatManager;
    }

    /// Coordinates nestable control-side lifecycle work with single-attempt callback admission.
    [[nodiscard]] utils::CallbackAccess& getRenderingAccess() noexcept
    {
        return renderingAccess;
    }

    [[nodiscard]] std::unique_ptr<juce::XmlElement> createDeviceState() const;

    [[nodiscard]] std::optional<double> getLoadedDurationSeconds() const;
    [[nodiscard]] std::optional<juce::int64> getLoadedLengthInSamples() const;

    [[nodiscard]] bool hasLoadedSource() const noexcept;
    [[nodiscard]] bool isPlaying() const;
    [[nodiscard]] bool isPluginPreviewEnabled() const noexcept;
    [[nodiscard]] bool isStopping() const;
    [[nodiscard]] bool load(const juce::URL& audioUrl, bool waitForInitialPosition = false);
    bool refreshPluginChain();
    bool setPluginPreviewEnabled(bool enabled);
#ifdef AUDIOBATCH_TESTING
    [[nodiscard]] TestCallbackProgress getTestCallbackProgress() const;
    [[nodiscard]] bool waitForReadAhead(int sourceSamples, juce::uint32 timeoutMilliseconds);
    void renderTestCallback(float* const* outputChannels, int outputChannelCount, int sampleCount);
    void setTestCallbackChain(std::vector<juce::AudioPluginInstance*> processors);
    void setTestCallbackInput(juce::AudioSource& input, double durationSeconds, int channels, double rate, int block);
#if JUCE_WINDOWS
    void setTestForegroundCheck(std::function<bool()> check);
#endif
#endif

    [[nodiscard]] double getCurrentPosition() const;

    void completeInitialPosition(double seconds);
    void detachLiveChain();
    void release();
    void setApplicationActive(bool active);
    void setDeviceSettingsActive(bool active);
    void setEndedCallback(std::function<void()> callback);
    void setErrorCallback(std::function<void(const juce::String&)> callback);
    void setInputGain(LinearGain gain, bool immediately = false);
    void setLatencyCompensated(bool enabled);
    void setLiveChain(LiveChain& chain);
    void setPosition(double seconds);

    // Device persistence and transport commands.
    void setSavedDeviceState(std::unique_ptr<juce::XmlElement> state);
    void start();
    void stop();
    void suspend();
    void togglePlayback();
    void updatePlaybackStatus();

private:
    bool openAudioDevice();
    bool refreshPreparedPluginChain();
    bool reposition(double seconds, bool resume);

    void closeAudioDevice();
    void instantiatePreviewChain(bool loadEnabled);
    void prepareInput();
    void publishState();
    void reportError(const juce::String& message) const;

    // juce::AudioIODeviceCallback
    void audioDeviceAboutToStart(juce::AudioIODevice* device) override;
    void audioDeviceIOCallbackWithContext(
        const float* const* inputChannels,
        int inputChannelCount,
        float* const* outputChannels,
        int outputChannelCount,
        int sampleCount,
        const juce::AudioIODeviceCallbackContext& context
    ) override;
    void audioDeviceStopped() override;

    // juce::AsyncUpdater
    void handleAsyncUpdate() override;

    // juce::Timer
    void timerCallback() override;

    // Preserve the renderer/device/source dependency order.
    // Shutdown stops device and read-ahead callbacks before releasing sources.
    // Sources borrow the failure flags. Rendering access excludes control mutations until a callback finishes.
    /// Delivers errors on the message thread, never from audio or read-ahead callbacks.
    std::function<void(const juce::String&)> onError;
    /// Delivers the natural end of playback on the message thread, after the file and any effect tail finished.
    std::function<void()> onEnded;

    /// Shared with the live chain. Control owners exclude new callbacks before waiting for in-flight rendering.
    /// The callback makes one atomic attempt, and never enters the control-side mutex or waits.
    /// Device callbacks are disconnected before this coordinator or its protected resources are destroyed.
    mutable utils::CallbackAccess renderingAccess;
    /// False for isolated workflows that must never open an audio device.
    bool audioHardwareAllowed {true};
    /// The output device, opened only while something plays or the audio settings need it.
    juce::AudioDeviceManager deviceManager;
    /// Creates the readers of remote preview files, and of the waveform thumbnail.
    juce::AudioFormatManager formatManager;
    /// Renders the file through the live chain at the device rate.
    PluginPreviewSource previewSource;
    /// The slot owner, which can be destroyed or detached independently of the player.
    juce::WeakReference<LiveChain> liveChain;

    /// Reader source of the loaded file, or nullptr when nothing is loaded.
    std::unique_ptr<juce::AudioFormatReaderSource> readerSource;
    /// Buffers the decoded file ahead of playback on the read-ahead thread, or null when nothing is loaded.
    std::unique_ptr<juce::BufferingAudioSource> bufferingSource;
    /// Converts the buffered file to the device rate, or null when nothing is loaded.
    std::unique_ptr<juce::ResamplingAudioSource> resamplingSource;

    /// Reads ahead from the file so playback does not decode on the audio thread.
    juce::TimeSliceThread readAheadThread {"audio file preview"};

    /// Set by the audio callback when the buffered input ran out.
    std::atomic<bool> bufferUnderrun {false};
    /// Set when playback reached the end of the file and its tail, until the message thread delivers it.
    std::atomic<bool> endedPending {false};
    /// True once the input and the chain are prepared for the open device, so the callback may render.
    std::atomic<bool> deviceReady {false};
    /// Set by the read-ahead thread when decoding the file fails.
    std::atomic<bool> readFailed {false};
    /// Sample rate of the device that is starting, until the message thread prepares for it.
    std::atomic<double> pendingRate {0.0};
    /// Block size of the device that is starting, until the message thread prepares for it.
    std::atomic<int> pendingBlockSize {512};

    /// Whether playback failed.
    /// This and the other published values are the playback state,
    /// published under exclusive control or callback admission after each change and rendered block.
    /// The message thread reads them without excluding callbacks. Excluded callbacks leave them untouched.
    std::atomic<bool> publishedFailed {false};
    /// Whether the transport was playing at the last publication.
    std::atomic<bool> publishedPlaying {false};
    /// Whether playback was stopping at the last publication.
    std::atomic<bool> publishedStopping {false};
    /// Playback position at the last publication, in seconds.
    std::atomic<double> publishedPosition {0.0};

    /// Device state saved by an earlier session, used and cleared by the first open.
    std::unique_ptr<juce::XmlElement> savedDeviceState;
#if JUCE_WINDOWS
    /// Tells whether this process owns the foreground window, which decides whether the app holds the device.
    /// Windows reports no activation to the player, so the player asks. Tests replace the question.
    std::function<bool()> isForegroundProcess {juce::Process::isForegroundProcess};
#endif

    /// False in the background, where the app gives up the device.
    bool applicationActive {true};
    /// Suppresses focus-driven retries until an explicit retry or working device selection.
    bool deviceOpenFailed {false};
    /// Keeps the device open while audio settings are shown.
    bool deviceSettingsActive {false};
    /// Last playing state sent to listeners.
    bool lastReportedPlaying {false};
    /// Discards latency pre-roll so sound aligns with the waveform.
    bool latencyCompensated {true};
    /// True while rendering through the live chain.
    bool pluginPreviewEnabled {false};

    /// Playback intent retained while awaiting cue metadata.
    bool startWhenInitialPositionReady {false};
    /// Holds new files silent until cue metadata resolves. Explicit seeks cancel the wait.
    bool waitingForInitialPosition {false};

    /// Sample rate at which the input and chain are prepared.
    double sampleRate {utils::DEFAULT_SAMPLE_RATE};
    /// Block size at which the input and chain are prepared.
    int blockSize {512};
    /// Last applied tail, avoiding unnecessary rendering-lock acquisitions.
    juce::int64 appliedTailSamples {-1};

    JUCE_DECLARE_WEAK_REFERENCEABLE(AudioPreviewPlayer)
    JUCE_LEAK_DETECTOR(AudioPreviewPlayer)
};
}  // namespace audiobatch
