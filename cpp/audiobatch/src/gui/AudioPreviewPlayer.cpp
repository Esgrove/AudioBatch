/// Message-thread preview control and a non-blocking audio-device rendering callback.
/// File decoding runs on the read-ahead thread, live processors share their editor instances,
/// and all seeks and device changes preserve the processing source's audible clock.

#include "gui/AudioPreviewPlayer.h"

#include "analysis/AudioAnalysisTypes.h"
#include "gui/LiveChain.h"
#include "plugins/PluginChainPreparation.h"
#include "utils/AudioFormatUtils.h"
#include "utils/CallbackAccess.h"
#include "utils/Log.h"
#include "utils/StringFormat.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <functional>
#include <memory>
#include <optional>
#include <span>
#include <utility>
#include <vector>

namespace audiobatch
{
namespace
{
constexpr int READ_AHEAD_BUFFER_SAMPLES {32'768};
constexpr int READ_AHEAD_THREAD_STOP_TIMEOUT_MILLISECONDS {2000};
constexpr juce::uint32 SEEK_BUFFER_TIMEOUT_MILLISECONDS {2000};
/// Device ownership must not depend on visible waveform refreshes or focused component callbacks.
constexpr int DEVICE_STATUS_INTERVAL_MILLISECONDS {50};

/// Records read failures on the decoding thread rather than silently turning them into successful playback.
class PreviewReaderSource final : public juce::AudioFormatReaderSource
{
public:
    /// Transfers reader ownership to JUCE and retains the host's thread-safe error flag.
    PreviewReaderSource(std::unique_ptr<juce::AudioFormatReader> audioReader, std::atomic<bool>& failure) :
        juce::AudioFormatReaderSource(audioReader.release(), true),
        readFailure(failure)
    {}

    ~PreviewReaderSource() override = default;

    PreviewReaderSource(const PreviewReaderSource&) = delete;
    PreviewReaderSource& operator=(const PreviewReaderSource&) = delete;
    PreviewReaderSource(PreviewReaderSource&&) = delete;
    PreviewReaderSource& operator=(PreviewReaderSource&&) = delete;

    /// Reads only available source samples and pads EOF, preserving the buffering source's position contract.
    void getNextAudioBlock(const juce::AudioSourceChannelInfo& info) override
    {
        auto* audioReader = getAudioFormatReader();
        const auto position = getNextReadPosition();
        const auto samples
            = static_cast<int>(juce::jlimit<juce::int64>(0, info.numSamples, audioReader->lengthInSamples - position));
        info.clearActiveBufferRegion();
        if (samples > 0 && !audioReader->read(info.buffer, info.startSample, samples, position, true, true)) {
            readFailure.store(true);
            info.clearActiveBufferRegion();
        }
        setNextReadPosition(position + info.numSamples);
    }

private:
    /// Set when a read fails, owned by the player, which outlives the source.
    std::atomic<bool>& readFailure;
};

/// Detects a total cache miss so the host can stop with an explicit error rather than advance through silent audio.
class PreviewBufferingSource final : public juce::BufferingAudioSource
{
public:
    /// Keeps all decoding on the existing time-slice thread and pre-fills before playback starts.
    /// The player owns the input source and keeps it alive until this buffering source is destroyed.
    PreviewBufferingSource(
        juce::PositionableAudioSource& source,
        juce::TimeSliceThread& thread,
        const int bufferSamples,
        std::atomic<bool>& underrun
    ) :
        juce::BufferingAudioSource(&source, thread, false, bufferSamples, 2, true),
        underrunFlag(underrun)
    {}

    ~PreviewBufferingSource() override = default;

    PreviewBufferingSource(const PreviewBufferingSource&) = delete;
    PreviewBufferingSource& operator=(const PreviewBufferingSource&) = delete;
    PreviewBufferingSource(PreviewBufferingSource&&) = delete;
    PreviewBufferingSource& operator=(PreviewBufferingSource&&) = delete;

    /// Observes whether JUCE could advance its buffered input cursor.
    void getNextAudioBlock(const juce::AudioSourceChannelInfo& info) override
    {
        const auto before = getNextReadPosition();
        juce::BufferingAudioSource::getNextAudioBlock(info);
        if (info.numSamples > 0 && getNextReadPosition() == before) {
            underrunFlag.store(true);
        }
    }

private:
    /// Set when a block finds no buffered input, owned by the player, which outlives the source.
    std::atomic<bool>& underrunFlag;
};

/// Tries other ASIO outputs after an unconfigured default fails, logging each unavailable driver.
juce::String openAlternativeAsioOutput(
    juce::AudioDeviceManager& manager,
    juce::AudioDeviceManager::AudioDeviceSetup setup,
    juce::String error
)
{
    const auto* type = manager.getCurrentDeviceTypeObject();
    if (type == nullptr || type->getTypeName() != "ASIO") {
        return error;
    }
    const auto names = type->getDeviceNames(false);
    const auto& defaultOutput = names[type->getDefaultDeviceIndex(false)];
    auto attempted = defaultOutput;
    utils::logWarn("Audio preview: ASIO output {}: {}", attempted.quoted(), error);
    for (const auto& name : names) {
        if (name == defaultOutput) {
            continue;
        }
        setup.outputDeviceName = name;
        error = manager.setAudioDeviceSetup(setup, false);
        attempted = name;
        if (error.isEmpty()) {
            utils::logInfo("Audio preview: Using ASIO output {}", name.quoted());
            return {};
        }
        utils::logWarn("Audio preview: ASIO output {}: {}", name.quoted(), error);
    }
    return utils::format("No ASIO output could be opened. Last attempt {}: {}", attempted.quoted(), error);
}
}  // namespace

/// Creates a device-free player. The output device opens only when playback starts.
AudioPreviewPlayer::AudioPreviewPlayer(const bool allowAudioHardware) : audioHardwareAllowed(allowAudioHardware)
{
    utils::registerAudioFormats(formatManager);
    readAheadThread.startThread(juce::Thread::Priority::high);
    deviceManager.addAudioCallback(this);
    startTimer(DEVICE_STATUS_INTERVAL_MILLISECONDS);
}

/// Disconnects callbacks before destroying file buffers or the read-ahead thread.
AudioPreviewPlayer::~AudioPreviewPlayer()
{
    stopTimer();
    suspend();
    cancelPendingUpdate();
    deviceManager.removeAudioCallback(this);
    detachLiveChain();
    release();
    readAheadThread.stopThread(READ_AHEAD_THREAD_STOP_TIMEOUT_MILLISECONDS);
}

/// Opens only output channels, retaining a selection or finding a connected ASIO output when none was chosen.
/// Initial startup alone never opens hardware or requests recording permission.
bool AudioPreviewPlayer::openAudioDevice()
{
    if (!audioHardwareAllowed) {
        return false;
    }
    deviceOpenFailed = false;
    if (deviceManager.getCurrentAudioDevice() != nullptr) {
        return true;
    }
    auto setup = deviceManager.getAudioDeviceSetup();
    setup.inputDeviceName.clear();
    setup.inputChannels.clear();
    setup.useDefaultInputChannels = false;
    // The first open restores the device saved by the last session, or the default device when it is gone.
    auto savedState = std::exchange(savedDeviceState, nullptr);
    const bool restoringSelection = savedState != nullptr
        && std::ranges::any_of(deviceManager.getAvailableDeviceTypes(), [&savedState](const auto* type) {
                                        const auto name = savedState->getStringAttribute(
                                            "audioOutputDeviceName", savedState->getStringAttribute("audioDeviceName")
                                        );
                                        return type->getTypeName() == savedState->getStringAttribute("deviceType")
                                            && type->getDeviceNames(false).contains(name);
                                    });
    auto error = setup.outputDeviceName.isEmpty()
        ? deviceManager.initialise(0, 2, savedState.get(), !restoringSelection, {}, &setup)
        : deviceManager.setAudioDeviceSetup(setup, false);
    if (error.isNotEmpty() && !restoringSelection && setup.outputDeviceName.isEmpty()) {
        error = openAlternativeAsioOutput(deviceManager, setup, std::move(error));
    }
    if (error.isNotEmpty() || deviceManager.getCurrentAudioDevice() == nullptr) {
        if (restoringSelection) {
            savedDeviceState = std::move(savedState);
        }
        closeAudioDevice();
        deviceOpenFailed = true;
        reportError(error.isNotEmpty() ? error : juce::String("No audio output device is available"));
        return false;
    }
    cancelPendingUpdate();
    handleAsyncUpdate();
    return deviceReady.load();
}

/// Keeps the device state of an earlier session, which the first open restores instead of the default device.
/// Opens nothing by itself.
void AudioPreviewPlayer::setSavedDeviceState(std::unique_ptr<juce::XmlElement> state)
{
    savedDeviceState = std::move(state);
}

/// Returns the device the user chose in the audio settings, for saving, or nullptr before any choice.
std::unique_ptr<juce::XmlElement> AudioPreviewPlayer::createDeviceState() const
{
    return deviceManager.createStateXml();
}

/// Releases the driver on the message thread, retaining its selected configuration for the next explicit play.
/// Callbacks excluded by control return silence immediately, so driver shutdown cannot wait on control ownership.
void AudioPreviewPlayer::closeAudioDevice()
{
    cancelPendingUpdate();
    deviceReady.store(false);
    pendingRate.store(0.0);
    if (deviceManager.getCurrentAudioDevice() != nullptr) {
        deviceManager.closeAudioDevice();
        deviceManager.sendChangeMessage();
        sendChangeMessage();
    }
}

/// Stops immediately and relinquishes the driver without unloading the file or auto-resuming later.
/// Used for application focus loss and shutdown, when retaining a driver for the stop ramp is inappropriate.
void AudioPreviewPlayer::suspend()
{
    const utils::CallbackControlGuard control(renderingAccess);
    startWhenInitialPositionReady = false;
    previewSource.stop();
    publishState();
    closeAudioDevice();
    sendChangeMessage();
}

/// Releases the interface on app deactivation without auto-resuming preview when focus returns.
/// An explicitly open settings window may reacquire the interface to configure it after reactivation.
void AudioPreviewPlayer::setApplicationActive(const bool active)
{
    if (applicationActive == active) {
        return;
    }
    applicationActive = active;
    if (!active) {
        if (deviceManager.getCurrentAudioDevice() != nullptr) {
            deviceOpenFailed = false;
        }
        suspend();
    } else if (deviceSettingsActive && !deviceOpenFailed) {
        const auto opened = openAudioDevice();
        juce::ignoreUnused(opened);
    }
}

/// Temporarily leases the interface for its native settings UI, but only while this application is active.
void AudioPreviewPlayer::setDeviceSettingsActive(const bool active)
{
    if (deviceSettingsActive == active) {
        return;
    }
    deviceSettingsActive = active;
    if (active && applicationActive) {
        const auto opened = openAudioDevice();
        juce::ignoreUnused(opened);
    } else {
        updatePlaybackStatus();
    }
}

/// Keeps device release independent of GUI painting, including EOF, hidden windows and Windows app switching.
void AudioPreviewPlayer::timerCallback()
{
#if JUCE_WINDOWS
    setApplicationActive(isForegroundProcess());
#endif
    updatePlaybackStatus();
}

/// Loads a mono/stereo source without starting it or altering the file on disk.
/// Optionally defers playback until the owner supplies the cue-derived initial position.
/// The file is opened and its header read before the renderer access guard is taken,
/// since the new reader is not part of the preview until it replaces the released one.
bool AudioPreviewPlayer::load(const juce::URL& audioUrl, const bool waitForInitialPosition)
{
    auto reader = audioUrl.isLocalFile()
        ? utils::createAudioReader(audioUrl.getLocalFile())
        : std::unique_ptr<juce::AudioFormatReader>(formatManager.createReaderFor(
              audioUrl.createInputStream(juce::URL::InputStreamOptions(juce::URL::ParameterHandling::inAddress))
          ));
    instantiatePreviewChain(pluginPreviewEnabled);
    const utils::CallbackControlGuard control(renderingAccess);
    release();
    endedPending.store(false);
    if (reader == nullptr) {
        reportError("Could not decode the selected audio file");
        return false;
    }
    if (reader->numChannels < 1 || reader->numChannels > 2 || reader->sampleRate <= 0.0) {
        reportError("Audio preview requires a mono or stereo file with a valid sample rate");
        return false;
    }
    readerSource = std::make_unique<PreviewReaderSource>(std::move(reader), readFailed);
    prepareInput();
    previewSource.setInputGain(LinearGain {.value = 1.0f}, true);
    const auto refreshed = refreshPreparedPluginChain();
    juce::ignoreUnused(refreshed);
    waitingForInitialPosition = waitForInitialPosition;
    publishState();
    sendChangeMessage();
    return true;
}

/// Allocates and pre-fills device-rate input buffers outside the audio callback.
void AudioPreviewPlayer::prepareInput()
{
    previewSource.releaseResources();
    previewSource.setInput(nullptr, 0.0, 2);
    resamplingSource.reset();
    bufferingSource.reset();
    if (readerSource == nullptr) {
        return;
    }
    const auto* reader = readerSource->getAudioFormatReader();
    const auto ratio = reader->sampleRate / sampleRate;
    const auto bufferSamples
        = juce::jmax(READ_AHEAD_BUFFER_SAMPLES, static_cast<int>(std::ceil(blockSize * ratio * 8.0)) + 256);
    bufferingSource
        = std::make_unique<PreviewBufferingSource>(*readerSource, readAheadThread, bufferSamples, bufferUnderrun);
    resamplingSource = std::make_unique<juce::ResamplingAudioSource>(bufferingSource.get(), false, 2);
    resamplingSource->setResamplingRatio(ratio);
    previewSource.setInput(
        resamplingSource.get(),
        static_cast<double>(reader->lengthInSamples) / reader->sampleRate,
        static_cast<int>(reader->numChannels)
    );
    previewSource.prepareToPlay(blockSize, sampleRate);
}

/// Closes the file after callbacks have stopped referencing its resampler and buffered reader.
/// The output device stays open, so selecting the next file while playing does not reopen it,
/// and the status timer closes it once nothing plays.
void AudioPreviewPlayer::release()
{
    const utils::CallbackControlGuard control(renderingAccess);
    startWhenInitialPositionReady = false;
    previewSource.stop();
    previewSource.releaseResources();
    previewSource.setInput(nullptr, 0.0, 2);
    resamplingSource.reset();
    bufferingSource.reset();
    readerSource.reset();
    waitingForInitialPosition = false;
    startWhenInitialPositionReady = false;
    readFailed.store(false);
    bufferUnderrun.store(false);
    publishState();
    sendChangeMessage();
}

/// Attaches the slot owner while retaining a weak observer and safe processor lifetimes.
void AudioPreviewPlayer::setLiveChain(LiveChain& chain)
{
    const juce::WeakReference safeChain(&chain);
    chain.instantiatePreview(sampleRate, blockSize, false, pluginPreviewEnabled);
    const utils::CallbackControlGuard control(renderingAccess);
    if (liveChain != nullptr) {
        liveChain->setPreviewDetachCallback({});
    }
    liveChain = safeChain;
    if (liveChain != nullptr) {
        const juce::WeakReference safeThis(this);
        liveChain->setPreviewDetachCallback([safeThis] {
            if (safeThis != nullptr) {
                safeThis->detachLiveChain();
            }
        });
    }
    const auto refreshed = refreshPreparedPluginChain();
    juce::ignoreUnused(refreshed);
}

/// Releases the weak slot observer and clears its processors from the preview before owner teardown.
void AudioPreviewPlayer::detachLiveChain()
{
    const utils::CallbackControlGuard control(renderingAccess);
    if (liveChain != nullptr) {
        liveChain->setPreviewDetachCallback({});
    }
    liveChain = nullptr;
    const auto refreshed = refreshPreparedPluginChain();
    juce::ignoreUnused(refreshed);
}

/// Rebuilds the prepared pointer view after a structural or latency change, preserving audible time and intent.
bool AudioPreviewPlayer::refreshPluginChain()
{
    instantiatePreviewChain(pluginPreviewEnabled);
    return refreshPreparedPluginChain();
}

/// Creates unattached plugin instances before any control exclusion, leaving current audio running during loading.
void AudioPreviewPlayer::instantiatePreviewChain(const bool loadEnabled)
{
    if (liveChain != nullptr) {
        liveChain->instantiatePreview(sampleRate, blockSize, false, loadEnabled);
    }
}

/// Publishes a prepared chain while callback access is excluded, preserving nested control ownership.
bool AudioPreviewPlayer::refreshPreparedPluginChain()
{
    const utils::CallbackControlGuard control(renderingAccess);
    const auto position = previewSource.getCurrentPosition();
    auto resume = previewSource.isPlaying();
    previewSource.stop();
    PreviewChain chain;
    if (liveChain != nullptr) {
        chain = liveChain->prepareInstantiatedPreview(sampleRate, blockSize, false, pluginPreviewEnabled);
    }
    const auto error = pluginPreviewEnabled ? chain.preparation.errorMessage : juce::String();
    if (error.isNotEmpty()) {
        pluginPreviewEnabled = false;
        startWhenInitialPositionReady = false;
        resume = false;
    }
    previewSource.setChain(
        pluginPreviewEnabled ? std::move(chain.instances) : std::vector<juce::AudioPluginInstance*>(),
        chain.preparation,
        pluginPreviewEnabled,
        latencyCompensated
    );
    // The new chain carries its own tail, so the next status update applies the polled tail again.
    appliedTailSamples = -1;
    const bool positioned = reposition(position, resume);
    if (error.isNotEmpty()) {
        reportError(error);
    }
    sendChangeMessage();
    return error.isEmpty() && positioned;
}

/// Toggles the real-time chain, returning false if its complete configuration could not be prepared.
bool AudioPreviewPlayer::setPluginPreviewEnabled(const bool enabled)
{
    instantiatePreviewChain(enabled);
    const utils::CallbackControlGuard control(renderingAccess);
    pluginPreviewEnabled = enabled;
    return refreshPreparedPluginChain();
}

/// Changes compensation at the same audible position, re-priming only when playback is active.
void AudioPreviewPlayer::setLatencyCompensated(const bool enabled)
{
    instantiatePreviewChain(pluginPreviewEnabled);
    const utils::CallbackControlGuard control(renderingAccess);
    latencyCompensated = enabled;
    const auto refreshed = refreshPreparedPluginChain();
    juce::ignoreUnused(refreshed);
}

/// Applies custom input gain to the wet path without changing dry preview or normalization.
void AudioPreviewPlayer::setInputGain(const LinearGain gain, const bool immediately)
{
    const utils::CallbackControlGuard control(renderingAccess);
    previewSource.setInputGain(gain, immediately);
}

/// Flushes decoder/resampler history before resuming from an audible position.
bool AudioPreviewPlayer::reposition(const double seconds, const bool resume)
{
    previewSource.stop();
    previewSource.setPosition(seconds);
    bool positioned = true;
    if (bufferingSource != nullptr && resamplingSource != nullptr) {
        const auto* reader = readerSource->getAudioFormatReader();
        bufferingSource->setNextReadPosition(
            static_cast<juce::int64>(std::llround(previewSource.getCurrentPosition() * reader->sampleRate))
        );
        resamplingSource->flushBuffers();
        if (resume) {
            const auto inputSamples = static_cast<int>(std::ceil(blockSize * reader->sampleRate / sampleRate)) + 32;
            if (bufferingSource->waitForNextAudioBlockReady(
                    {nullptr, 0, inputSamples}, SEEK_BUFFER_TIMEOUT_MILLISECONDS
                ))
            {
                previewSource.start();
            } else {
                reportError("Timed out buffering audio preview after a seek");
                positioned = false;
            }
        }
    }
    publishState();
    return positioned;
}

/// Starts or restarts playback without allowing the waveform to bypass latency compensation.
/// On Windows the timer follows the foreground state only at intervals,
/// so the click or key that activates the window can arrive while the player still holds the background state.
/// The state is asked for again here, so that play command is not ignored.
void AudioPreviewPlayer::start()
{
#if JUCE_WINDOWS
    if (!applicationActive && isForegroundProcess()) {
        setApplicationActive(true);
    }
#endif
    instantiatePreviewChain(pluginPreviewEnabled);
    const utils::CallbackControlGuard control(renderingAccess);
    if (readerSource == nullptr || !applicationActive) {
        return;
    }
    if (waitingForInitialPosition) {
        startWhenInitialPositionReady = true;
        sendChangeMessage();
        return;
    }
    if (!openAudioDevice()) {
        previewSource.stop();
        publishState();
        sendChangeMessage();
        return;
    }
    const auto* reader = readerSource->getAudioFormatReader();
    const auto duration = static_cast<double>(reader->lengthInSamples) / reader->sampleRate;
    const auto position = previewSource.getCurrentPosition();
    const auto positioned = reposition(position >= duration ? 0.0 : position, true);
    juce::ignoreUnused(positioned);
    sendChangeMessage();
}

/// Marks playback stopped immediately while fading the remaining callback audio to silence.
void AudioPreviewPlayer::stop()
{
    const utils::CallbackControlGuard control(renderingAccess);
    startWhenInitialPositionReady = false;
    previewSource.requestStop();
    publishState();
    sendChangeMessage();
}

/// Seeks while preserving playback intent, including during cue loading or compensation pre-roll.
/// An explicit seek takes precedence over any initial cue position that arrives later.
void AudioPreviewPlayer::setPosition(const double seconds)
{
    const utils::CallbackControlGuard control(renderingAccess);
    const auto resume = isPlaying();
    waitingForInitialPosition = false;
    startWhenInitialPositionReady = false;
    if (resume && !openAudioDevice()) {
        previewSource.stop();
        publishState();
        sendChangeMessage();
        return;
    }
    const auto positioned = reposition(seconds, resume);
    juce::ignoreUnused(positioned);
    sendChangeMessage();
}

/// Applies the asynchronous initial position once, unless an explicit seek superseded it.
/// The owner must validate that the completion belongs to the loaded file.
/// Stopped previews stay stopped, and a pending start begins directly at the resolved position.
void AudioPreviewPlayer::completeInitialPosition(const double seconds)
{
    const utils::CallbackControlGuard control(renderingAccess);
    if (waitingForInitialPosition) {
        setPosition(seconds);
    }
}

/// Toggles playback using the same path as waveform and cue interactions.
void AudioPreviewPlayer::togglePlayback()
{
    if (isPlaying()) {
        stop();
    } else {
        start();
    }
}

#if defined(AUDIOBATCH_TESTING) && JUCE_WINDOWS
/// Test-only: replaces the question whether this process owns the foreground window,
/// which a test process never does.
void AudioPreviewPlayer::setTestForegroundCheck(std::function<bool()> check)
{
    isForegroundProcess = std::move(check);
}
#endif

#ifdef AUDIOBATCH_TESTING
/// Test-only: blocks until the read-ahead thread has decoded the source samples after the buffered read position,
/// or the timeout passes, and reports whether they are ready.
/// A seek only waits for the first output block, which a real-time device never outruns,
/// but device-free tests render many blocks back to back and would otherwise outpace the decoder.
/// It holds the renderer access guard, so the audio callback outputs silence while it waits.
bool AudioPreviewPlayer::waitForReadAhead(const int sourceSamples, const juce::uint32 timeoutMilliseconds)
{
    const utils::CallbackControlGuard control(renderingAccess);
    return bufferingSource != nullptr
        && bufferingSource->waitForNextAudioBlockReady({nullptr, 0, sourceSamples}, timeoutMilliseconds);
}

/// Snapshots the real buffered cursor and failure flags outside the measured callback.
TestCallbackProgress AudioPreviewPlayer::getTestCallbackProgress() const
{
    const utils::CallbackControlGuard control(renderingAccess);
    return {
        .bufferedReadPosition = bufferingSource != nullptr ? bufferingSource->getNextReadPosition() : 0,
        .bufferUnderrun = bufferUnderrun.load(),
        .readFailed = readFailed.load(),
        .rendererFailed = publishedFailed.load(),
    };
}

/// Attaches test-owned prepared processors to the production player without installed plugin or settings state.
/// Callers keep processors alive until detachment, and prepare/release them only while callbacks are quiescent.
void AudioPreviewPlayer::setTestCallbackChain(std::vector<juce::AudioPluginInstance*> processors)
{
    const utils::CallbackControlGuard control(renderingAccess);
    const auto position = previewSource.getCurrentPosition();
    const auto resume = previewSource.isPlaying();
    previewSource.stop();
    plugin_processing::ChainPreparation preparation;
    for (const auto* processor : processors) {
        plugin_processing::addToPreparation(preparation, *processor, sampleRate);
    }
    pluginPreviewEnabled = !processors.empty();
    previewSource.setChain(std::move(processors), preparation, pluginPreviewEnabled, latencyCompensated);
    const auto positioned = reposition(position, resume);
    juce::ignoreUnused(positioned);
}

/// Attaches a test-owned source to the real renderer without JUCE device dispatch or buffering dependencies.
/// The source must outlive the player or its next release. Only setup bypasses the decoder, never callback execution.
void AudioPreviewPlayer::setTestCallbackInput(
    juce::AudioSource& input,
    const double durationSeconds,
    const int channels,
    const double rate,
    const int block
)
{
    const utils::CallbackControlGuard control(renderingAccess);
    release();
    sampleRate = rate;
    blockSize = block;
    previewSource.setInput(&input, durationSeconds, channels);
    previewSource.prepareToPlay(blockSize, sampleRate);
    previewSource.start();
    deviceReady.store(true);
    publishState();
}

/// Forwards hardware-free sanitizer tests through the complete production callback, including access release.
void AudioPreviewPlayer::renderTestCallback(
    float* const* outputChannels,
    const int outputChannelCount,
    const int sampleCount
)
{
    audioDeviceIOCallbackWithContext(nullptr, 0, outputChannels, outputChannelCount, sampleCount, {});
}
#endif

/// Reports whether a source file is open.
bool AudioPreviewPlayer::hasLoadedSource() const noexcept
{
    return readerSource != nullptr;
}

/// Reports logical playback, including a start waiting for cue metadata, rather than the reader's advanced position.
/// Reads the published state, so the waveform and table updates never take the renderer access guard.
bool AudioPreviewPlayer::isPlaying() const
{
    return startWhenInitialPositionReady || publishedPlaying.load();
}

/// Reports a stop whose fade-out the audio callback has not finished rendering yet.
/// Reads the published state, so mouse handlers never take the renderer access guard.
bool AudioPreviewPlayer::isStopping() const
{
    return publishedStopping.load();
}

/// Reports the actual wet-path setting, including a failed attempt to enable a plugin.
bool AudioPreviewPlayer::isPluginPreviewEnabled() const noexcept
{
    return pluginPreviewEnabled;
}

/// Returns the audible file position for the waveform, held at EOF while tails drain.
/// Reads the published state, so the per-frame waveform update never takes the renderer access guard.
double AudioPreviewPlayer::getCurrentPosition() const
{
    return publishedPosition.load();
}

/// Publishes the preview source's playback state for the lock-free getters.
/// Called with exclusive control or callback admission, after every change and rendered block,
/// so the published values always describe the state the previous exclusive owner left behind.
void AudioPreviewPlayer::publishState()
{
    publishedPosition.store(previewSource.getCurrentPosition());
    publishedPlaying.store(previewSource.isPlaying());
    publishedStopping.store(previewSource.isStopping());
    publishedFailed.store(previewSource.hasFailed());
    if (previewSource.takeEnded()) {
        endedPending.store(true);
    }
}

/// Returns the source duration independently of plugin latency and tail.
std::optional<double> AudioPreviewPlayer::getLoadedDurationSeconds() const
{
    if (readerSource == nullptr) {
        return std::nullopt;
    }
    const auto* reader = readerSource->getAudioFormatReader();
    return static_cast<double>(reader->lengthInSamples) / reader->sampleRate;
}

/// Returns the source length in samples, which sizes the waveform detail of the loaded file.
std::optional<juce::int64> AudioPreviewPlayer::getLoadedLengthInSamples() const
{
    if (readerSource == nullptr) {
        return std::nullopt;
    }
    return readerSource->getAudioFormatReader()->lengthInSamples;
}

/// Describes the output device without opening it.
/// While the device is closed, this reports the last configuration the device manager kept,
/// which stays empty until the device has been opened once.
AudioOutputStatus AudioPreviewPlayer::getOutputStatus() const
{
    if (auto* device = deviceManager.getCurrentAudioDevice(); device != nullptr) {
        return {
            .deviceName = device->getName(),
            .sampleRate = device->getCurrentSampleRate(),
            .bufferSize = device->getCurrentBufferSizeSamples(),
            .open = true,
        };
    }

    const auto setup = deviceManager.getAudioDeviceSetup();
    return {
        .deviceName = setup.outputDeviceName,
        .sampleRate = setup.sampleRate,
        .bufferSize = setup.bufferSize,
        .open = false,
    };
}

/// Records device configuration without preparing a VST3/AU from the device's callback thread.
void AudioPreviewPlayer::audioDeviceAboutToStart(juce::AudioIODevice* device)
{
    deviceReady.store(false);
    pendingRate.store(device->getCurrentSampleRate());
    pendingBlockSize.store(device->getCurrentBufferSizeSamples());
    triggerAsyncUpdate();
}

/// Gates rendering while the device is stopped or being replaced.
void AudioPreviewPlayer::audioDeviceStopped()
{
    deviceReady.store(false);
}

/// Prepares the new device context on the message thread while callbacks emit silence rather than wait.
void AudioPreviewPlayer::handleAsyncUpdate()
{
    const utils::CallbackControlGuard control(renderingAccess);
    if (deviceManager.getCurrentAudioDevice() == nullptr) {
        return;
    }
    const auto position = previewSource.getCurrentPosition();
    const auto resume = previewSource.isPlaying();
    const auto newRate = pendingRate.load();
    const auto newBlockSize = pendingBlockSize.load();
    if (newRate <= 0.0 || newBlockSize <= 0) {
        reportError("The audio device reported an invalid playback configuration");
        return;
    }
    deviceOpenFailed = false;
    sampleRate = newRate;
    blockSize = newBlockSize;
    prepareInput();
    const bool refreshed = refreshPreparedPluginChain();
    const bool positioned = reposition(position, resume && refreshed);
    juce::ignoreUnused(positioned);
    deviceReady.store(true);
    sendChangeMessage();
}

/// Renders only when all resources are ready. Message-thread lifecycle work never blocks this callback.
void AudioPreviewPlayer::audioDeviceIOCallbackWithContext(
    const float* const* /*inputChannels*/,
    int /*inputChannelCount*/,
    float* const* outputChannels,
    const int outputChannelCount,
    const int sampleCount,
    const juce::AudioIODeviceCallbackContext& /*context*/
)
{
    const std::span outputs(outputChannels, static_cast<std::size_t>(outputChannelCount));
    for (auto* channel : outputs) {
        if (channel != nullptr) {
            juce::FloatVectorOperations::clear(channel, sampleCount);
        }
    }
    const utils::CallbackAccessGuard access(renderingAccess);
    if (!access.isAcquired() || !deviceReady.load()) {
        return;
    }
    std::array<float*, 2> activeChannels {};
    int activeCount = 0;
    for (auto* channel : outputs) {
        if (channel != nullptr && activeCount < 2) {
            activeChannels[static_cast<std::size_t>(activeCount++)] = channel;
        }
    }
    if (activeCount > 0) {
        juce::AudioBuffer<float> output(activeChannels.data(), activeCount, sampleCount);
        previewSource.getNextAudioBlock({&output, 0, sampleCount});
        publishState();
    }
}

/// Moves audio/read-thread failures and EOF notifications onto the message thread.
/// The waveform's VBlankAttachment calls this at the current display's refresh rate, including while idle or hidden.
/// Every frame reads the published state and the plugin tails without the renderer access guard,
/// and takes it only to apply a changed tail or to stop after a failure,
/// because the audio callback outputs silence whenever control has closed admission.
void AudioPreviewPlayer::updatePlaybackStatus()
{
    if (liveChain != nullptr) {
        liveChain->updatePreviewStatus();
        if (pluginPreviewEnabled) {
            // The plugins are only destroyed on the message thread, so querying them here needs no lock.
            if (const auto tailSamples = liveChain->getPreviewTailSamples(); tailSamples != appliedTailSamples) {
                const utils::CallbackControlGuard control(renderingAccess);
                previewSource.setTailSamples(tailSamples);
                appliedTailSamples = tailSamples;
            }
        }
    }
    const bool decodeFailed = readFailed.exchange(false);
    const bool underrun = bufferUnderrun.exchange(false);
    if (decodeFailed || underrun || publishedFailed.load()) {
        juce::String pluginFailure;
        {
            const utils::CallbackControlGuard control(renderingAccess);
            startWhenInitialPositionReady = false;
            previewSource.stop();
            if (previewSource.hasFailed()) {
                pluginFailure = previewSource.describeFailure();
            }
            previewSource.setPosition(previewSource.getCurrentPosition());
            publishState();
        }
        reportError(
            pluginFailure.isNotEmpty()
                ? utils::format("{}. Preview was stopped.", pluginFailure)
                : juce::String(
                      "Audio preview could not read the source fast enough or decoding failed. Preview was stopped."
                  )
        );
    }
    if (lastReportedPlaying != isPlaying()) {
        lastReportedPlaying = isPlaying();
        sendChangeMessage();
    }
    if (endedPending.exchange(false) && onEnded) {
        onEnded();
    }
    if ((!applicationActive || !deviceSettingsActive) && !isPlaying() && !publishedStopping.load()) {
        closeAudioDevice();
    }
}

/// Installs the end-of-playback callback on the message thread, or clears it when the owner disconnects.
void AudioPreviewPlayer::setEndedCallback(std::function<void()> callback)
{
    onEnded = std::move(callback);
}

/// Installs the error notification callback on the message thread, or clears it when the owner disconnects.
void AudioPreviewPlayer::setErrorCallback(std::function<void(const juce::String&)> callback)
{
    onError = std::move(callback);
}

/// Logs every failure and gives the GUI an explicit message-thread notification.
/// The GUI handler opens a dialog and saves the settings,
/// so the per-frame status update reports its failures after releasing the renderer access guard.
/// Other failures occur while playback is stopping or inactive, where keeping control admission closed is inaudible.
void AudioPreviewPlayer::reportError(const juce::String& message) const
{
    utils::logError("Audio preview: {}", message);
    if (onError) {
        onError(message);
    }
}
}  // namespace audiobatch
