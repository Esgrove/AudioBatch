/// Launches isolated plugin scan workers, waits for their replies, and handles crashes, cancellation, and timeouts.

#include "plugins/OutOfProcessPluginScanner.h"

#include "plugins/PluginScanner.h"
#include "utils/Log.h"
#include <condition_variable>

#include <chrono>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <utility>

namespace audiobatch
{
namespace
{
/// Outcome of waiting for the reply to one scan request.
enum class PluginScanResponseState : std::uint8_t { timeout, cancelled, gotResult, connectionLost };

/// Reply to one scan request.
struct PluginScanResponse {
    /// Whether a reply arrived, the wait timed out or was cancelled, or the worker went away.
    PluginScanResponseState state {PluginScanResponseState::timeout};
    /// The plugin descriptions the worker replied with, or null without a reply.
    std::unique_ptr<juce::XmlElement> xml;
};

/// How often waiting for a worker reply checks whether the scan was cancelled.
constexpr auto RESPONSE_POLL_INTERVAL {std::chrono::milliseconds(50)};

/// Adds the plugin descriptions in a worker reply to the scan results, skipping entries that do not parse.
void addDescriptions(const juce::XmlElement& reply, juce::OwnedArray<juce::PluginDescription>& result)
{
    for (const auto* element : reply.getChildIterator()) {
        if (auto description = std::make_unique<juce::PluginDescription>(); description->loadFromXml(*element)) {
            result.add(std::move(description));
        }
    }
}

/// Builds a scan request for one plugin file or identifier.
juce::MemoryBlock createScanRequest(const juce::String& formatName, const juce::String& fileOrIdentifier)
{
    juce::MemoryBlock request;
    juce::MemoryOutputStream stream(request, false);
    stream.writeString(formatName);
    stream.writeString(fileOrIdentifier);
    return request;
}
}  // namespace

/// Owns one launched worker process and hands its replies to the waiting scan call.
/// Replies and connection loss arrive on the connection thread,
/// while the scan call waits on whichever thread KnownPluginList scans from.
class PluginScanWorkerProcess final : juce::ChildProcessCoordinator
{
public:
    /// Launches this executable as a scan worker.
    /// Check isRunning afterwards, since the launch can fail.
    PluginScanWorkerProcess()
    {
        // The worker's stdout and stderr are not read, so do not capture them.
        // An undrained pipe would block the worker once it fills up.
        running = launchWorkerProcess(
            juce::File::getSpecialLocation(juce::File::currentExecutableFile), PLUGIN_SCAN_WORKER_PROCESS_UID, 0, 0
        );
    }

    /// Kills the worker process.
    ~PluginScanWorkerProcess() override
    {
        killWorkerProcess();
    }

    PluginScanWorkerProcess(const PluginScanWorkerProcess&) = delete;
    PluginScanWorkerProcess& operator=(const PluginScanWorkerProcess&) = delete;
    PluginScanWorkerProcess(PluginScanWorkerProcess&&) = delete;
    PluginScanWorkerProcess& operator=(PluginScanWorkerProcess&&) = delete;

    /// Waits for the reply to the last request, until the deadline passes or the scan is cancelled.
    /// It wakes at short intervals to check for cancellation.
    /// A reply wins over a lost connection that arrived with it,
    /// since the worker finished the plugin before it went away and the plugin must not be blacklisted.
    PluginScanResponse waitForResponse(
        const std::chrono::steady_clock::time_point deadline,
        const std::function<bool()>& isCancelled
    )
    {
        std::unique_lock lock(mutex);

        while (!condition.wait_for(lock, RESPONSE_POLL_INTERVAL, [this] { return gotResult || connectionLost; })) {
            if (isCancelled()) {
                return {.state = PluginScanResponseState::cancelled, .xml = nullptr};
            }
            if (std::chrono::steady_clock::now() >= deadline) {
                return {.state = PluginScanResponseState::timeout, .xml = nullptr};
            }
        }

        PluginScanResponse response;
        response.state = gotResult ? PluginScanResponseState::gotResult : PluginScanResponseState::connectionLost;
        response.xml = std::move(resultXml);
        gotResult = false;
        return response;
    }

    /// True once the worker process has gone away.
    [[nodiscard]] bool hasLostConnection()
    {
        const std::scoped_lock lock(mutex);
        return connectionLost;
    }

    /// True when the worker process was launched and connected.
    [[nodiscard]] bool isRunning() const noexcept
    {
        return running;
    }

    /// Sends a scan request to the worker. Returns false when the worker is unreachable.
    bool sendRequest(const juce::MemoryBlock& request)
    {
        return sendMessageToWorker(request);
    }

private:
    /// Records that the worker died, usually because the plugin crashed it, and wakes the waiting scan call.
    void handleConnectionLost() override
    {
        const std::scoped_lock lock(mutex);
        connectionLost = true;
        condition.notify_one();
    }

    /// Stores the worker's reply and wakes the waiting scan call.
    void handleMessageFromWorker(const juce::MemoryBlock& message) override
    {
        const std::scoped_lock lock(mutex);
        resultXml = juce::parseXML(message.toString());
        gotResult = true;
        condition.notify_one();
    }

    /// Guards the reply state, which the coordinator thread writes and the scan call reads.
    /// Keep the mutex alive until the condition variable has been destroyed.
    std::mutex mutex;
    /// Wakes the scan call when a reply arrives or the worker goes away.
    std::condition_variable condition;
    /// The plugin descriptions of the last reply.
    std::unique_ptr<juce::XmlElement> resultXml;

    /// True once the worker process went away.
    bool connectionLost {false};
    /// True once a reply to the current request arrived.
    bool gotResult {false};
    /// True when the worker process was launched and connected.
    bool running {false};

    JUCE_LEAK_DETECTOR(PluginScanWorkerProcess)
};

/// Creates the scanner without starting a worker.
/// The worker process is launched on the first scan request, and relaunched after a crash or a cancelled scan.
/// The list must be the one that this scanner is installed in, so it outlives the scanner.
/// The optional callbacks let the owner coordinate the scan with other processes,
/// for example through a PluginScanLock.
OutOfProcessPluginScanner::OutOfProcessPluginScanner(
    juce::KnownPluginList& listToUpdate,
    ScanStartingCallback scanStartingCallback,
    ScanFinishedCallback scanFinishedCallback
) :
    knownPluginList(listToUpdate),
    onScanStarting(std::move(scanStartingCallback)),
    onScanFinished(std::move(scanFinishedCallback))
{}

/// Stops the worker process, if one is running.
OutOfProcessPluginScanner::~OutOfProcessPluginScanner() = default;

/// Scans one plugin file in the worker process and adds the descriptions it found.
/// Blocks until the worker replies, the worker process dies, the scan is cancelled, or the per-plugin timeout passes.
/// A worker that times out is dropped, since it may be stuck inside the plugin.
/// A reply or a crash also removes the listed plugins of the file that it did not report,
/// while a scan that was skipped, cancelled, or timed out leaves them in the list.
/// A worker is kept for the next plugin after it replied, so its death during
/// that plugin can be the late effect of the earlier one, such as a thread that the earlier plugin left running.
/// The plugin is then scanned once more in a new worker, and only a death of that worker is its own.
/// Returns false only when a worker that scanned nothing before crashed,
/// which makes KnownPluginList blacklist the plugin.
bool OutOfProcessPluginScanner::findPluginTypesFor(
    juce::AudioPluginFormat& format,
    juce::OwnedArray<juce::PluginDescription>& result,
    const juce::String& fileOrIdentifier
)
{
    if (!scanStarted) {
        scanStarted = true;
        scanSkipped = onScanStarting != nullptr && !onScanStarting([this] { return shouldExit(); });
        if (scanSkipped) {
            // Ends the scan after this plugin, without listing the plugins it did not load as failed.
            abandonScan();
        }
    }

    if (scanSkipped) {
        // Report the plugin as scanned without loading it, so it is not blacklisted.
        return true;
    }

    const auto request = createScanRequest(format.getName(), fileOrIdentifier);

    for (;;) {
        // A worker is only kept after a reply, so an existing one has answered an earlier request.
        const bool answeredEarlierRequest = worker != nullptr;
        if (!answeredEarlierRequest && !launchWorker()) {
            // Without a worker there is nothing to isolate the plugin with.
            // Skip it instead of blacklisting, so a later scan can try again.
            return true;
        }

        if (!worker->sendRequest(request)) {
            worker.reset();
            if (answeredEarlierRequest) {
                continue;
            }
            // A new worker that takes no request has loaded no plugin, so the plugin is skipped, not blacklisted.
            utils::logWarn("Plugin scan worker is not reachable, skipping {}", fileOrIdentifier.quoted());
            return true;
        }

        const auto response = worker->waitForResponse(std::chrono::steady_clock::now() + PLUGIN_SCAN_TIMEOUT, [this] {
            return shouldExit();
        });

        switch (response.state) {
            case PluginScanResponseState::cancelled:
                // Drop the worker, which may be stuck inside the plugin.
                worker.reset();
                return true;

            case PluginScanResponseState::timeout:
                // Skipped instead of blacklisted, so a plugin that was only slow is scanned again next time.
                utils::logWarn(
                    "Plugin scan timed out after {} seconds, skipping {}",
                    PLUGIN_SCAN_TIMEOUT.count(),
                    fileOrIdentifier.quoted()
                );
                timedOutFiles.addIfNotAlreadyThere(fileOrIdentifier);
                worker.reset();
                return true;

            case PluginScanResponseState::connectionLost:
                worker.reset();
                if (answeredEarlierRequest) {
                    utils::logWarn(
                        "Plugin scan worker went away after an earlier plugin, scanning {} again in a new one",
                        fileOrIdentifier.quoted()
                    );
                    continue;
                }
                utils::logWarn("Plugin scan worker crashed while scanning {}", fileOrIdentifier.quoted());
                removeUnreportedPlugins(knownPluginList, format.getName(), fileOrIdentifier, result);
                return false;

            case PluginScanResponseState::gotResult:
                if (response.xml != nullptr) {
                    addDescriptions(*response.xml, result);
                    removeUnreportedPlugins(knownPluginList, format.getName(), fileOrIdentifier, result);
                }
                // A worker that went away after replying is relaunched for the next plugin.
                if (worker->hasLostConnection()) {
                    worker.reset();
                }
                return true;
        }
    }
}

/// Launches a new worker process for the next request.
/// Returns false, and keeps no worker, when the process could not be launched.
bool OutOfProcessPluginScanner::launchWorker()
{
    worker = std::make_unique<PluginScanWorkerProcess>();
    if (!worker->isRunning()) {
        utils::logErrorAlways("Could not launch the plugin scan worker process");
        worker.reset();
        return false;
    }
    return true;
}

/// Stops the worker process once the scan has finished and invokes the scan-finished callback.
/// KnownPluginList clears the abandon request only after this call, so shouldExit still tells a cancelled scan apart.
void OutOfProcessPluginScanner::scanFinished()
{
    worker.reset();

    if (scanStarted && onScanFinished != nullptr) {
        onScanFinished(!scanSkipped && !shouldExit());
    }

    scanStarted = false;
    scanSkipped = false;
}
}  // namespace audiobatch
