/// Serializes optional artifact repair and explicit GUI cache edits on one owned connection.
/// The single detached worker owns all of its dependencies, never waits for UI delivery,
/// and polls cancellation between combined waveform/spectrogram blocks and metadata stages.

#include "gui/PreviewEnrichmentScheduler.h"

#include "analysis/AnalysisCache.h"
#include "analysis/AudioAnalysisTypes.h"
#include "gui/PreviewArtifactDecoder.h"
#include "serato/SeratoPreviewLoader.h"
#include "serato/SeratoTagCache.h"
#include "serato/SeratoTagTypes.h"
#include "utils/FileUtils.h"
#include "utils/Log.h"
#include "utils/ThreadUtils.h"
#include <condition_variable>
#include <unordered_map>
#include <unordered_set>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <deque>
#include <memory>
#include <mutex>
#include <optional>
#include <thread>
#include <utility>
#include <vector>

namespace audiobatch
{
/// State shared only because a cancelled worker may outlive its GUI owner.
struct PreviewEnrichmentState {
    /// Constructs a worker-owned connection without opening it on the message thread.
    PreviewEnrichmentState(
        const juce::File& databaseFile,
        PreviewEnrichmentScheduler::Completion onCompletion,
        PreviewEnrichmentScheduler::Work onWork
    ) :
        cache(databaseFile),
        completion(std::move(onCompletion)),
        work(std::move(onWork))
    {}

    /// Worker-owned cache connection, used only on the worker thread.
    AnalysisCache cache;
    /// Delivers artifacts of the selected file from the worker thread.
    PreviewEnrichmentScheduler::Completion completion;
    /// Injected test work that replaces enrichment of a candidate, empty in the application.
    PreviewEnrichmentScheduler::Work work;
    /// Path of the candidate the worker is processing, empty while idle.
    juce::String activePath;
    /// Optional audio repair stage, protected by mutex and cleared at job retirement.
    juce::String activity;

    /// Set once by shutdown, after which nothing is published.
    std::atomic<bool> stopped {false};
    /// Incremented to cancel the active job cooperatively.
    std::atomic<std::uint64_t> interruption {0};
    /// Incremented by each foreground load or removal, invalidating older deliveries.
    std::atomic<std::uint64_t> loadGeneration {1};

    /// Wakes the worker when work arrives or the scheduler stops.
    std::condition_variable condition;
    /// Wakes the shutdown when the worker retires a job.
    std::condition_variable retired;
    /// Protects every non-atomic field shared with the worker.
    std::mutex mutex;

    /// Committed outputs to persist, each with the converted source row to remove.
    std::deque<std::pair<AudioAnalysisRecord, std::optional<AudioAnalysisRecord>>> outputs;
    /// Directory candidates waiting for optional artifact repair.
    std::deque<PreviewEnrichmentCandidate> pending;
    /// Candidate of the job the worker is processing, empty while idle.
    std::optional<PreviewEnrichmentCandidate> activeCandidate;
    /// Identity of the selected file, the only one whose artifacts are delivered.
    std::optional<utils::FileIdentity> selected;
    /// Explicit gain edits whose rows were not stored yet, retried once after foreground completion.
    std::unordered_map<juce::String, CustomGainUpdate> deferredGains;
    /// Explicit gain edits waiting to be persisted, coalesced by path.
    std::unordered_map<juce::String, CustomGainUpdate> gains;

    /// Directory paths accepted for this pass. Selected paths outside this set do not inflate its total.
    std::unordered_set<juce::String> candidatePaths;
    /// Successfully retired directory paths, preventing selected promotion from counting a file twice.
    std::unordered_set<juce::String> completedPaths;

    /// End of the time that shutdown waits for explicit writes, set before stopped.
    std::chrono::steady_clock::time_point writeDeadline;

    /// True while the active job stores gain edits or a committed output.
    bool activeWrite {false};
    /// True while the active job serves the selected file, so it also loads or builds the spectrogram.
    bool activeOpened {false};
    /// True while an analysis run, which replaces no files, lets the selected file be decoded.
    bool foregroundDecodes {false};
    /// True while foreground work has finished and directory repair may read missing artifacts.
    bool gateOpen {false};
    /// True when deferred gain edits should be retried once.
    bool retryDeferredGains {false};
    /// True when the selected file still needs a job.
    bool selectionPending {false};

    /// Interruption counter captured by the active job.
    std::uint64_t activeInterruption {0};
    /// Selection generation captured by the active job.
    std::uint64_t activeSelectionGeneration {0};
    /// Generation of the latest selection request.
    std::uint64_t selectionGeneration {0};
};

namespace
{
/// How long quitting waits for the worker to store the queued explicit edits and committed outputs.
/// It covers two attempts at a database that another connection keeps locked for the whole busy timeout.
constexpr std::chrono::seconds SHUTDOWN_WRITE_TIMEOUT {5};
/// Pause before the worker repeats a refused write while the application quits.
constexpr std::chrono::milliseconds SHUTDOWN_RETRY_INTERVAL {250};

/// A committed output and the captured source row to remove if conversion changed its path.
struct EnrichmentOutput {
    AudioAnalysisRecord output;
    std::optional<AudioAnalysisRecord> convertedSource;
};

/// One admitted unit of work, keeping source ownership separate from foreground and selection generations.
struct EnrichmentJob {
    std::optional<PreviewEnrichmentCandidate> candidate;
    std::optional<EnrichmentOutput> output;
    std::vector<CustomGainUpdate> gains;

    /// Whether the job may decode the file for its missing artifacts.
    bool decodeMissing {false};
    /// Whether the job serves the selected file, the only kind that gets a spectrogram.
    bool opened {false};
    bool readMissing {false};
    bool retryingGains {false};

    std::uint64_t interruption {0};
    std::uint64_t loadGeneration {0};
};

/// Publishes artifacts only for the latest selected identity, generation and foreground load.
void deliver(
    PreviewEnrichmentState& state,
    const utils::FileIdentity& identity,
    const std::uint64_t loadGeneration,
    std::shared_ptr<const serato::SeratoData> tags,
    std::optional<juce::MemoryBlock> waveform,
    const bool tagsReady,
    std::shared_ptr<const SpectrogramData> spectrogram = {},
    const bool spectrogramReady = false
)
{
    std::uint64_t selectionGeneration = 0;
    {
        const std::scoped_lock lock(state.mutex);
        if (state.stopped || state.loadGeneration != loadGeneration || !state.selected
            || state.activeSelectionGeneration != state.selectionGeneration || !state.selected->isSameVersion(identity))
        {
            return;
        }
        selectionGeneration = state.selectionGeneration;
    }
    if (identity.describes(juce::File(identity.path)) && !state.stopped && state.completion) {
        state.completion({
            .identity = identity,
            .selectionGeneration = selectionGeneration,
            .loadGeneration = loadGeneration,
            .seratoData = std::move(tags),
            .waveform = std::move(waveform),
            .spectrogram = std::move(spectrogram),
            .tagsReady = tagsReady,
            .spectrogramReady = spectrogramReady,
        });
    }
}

/// Reads and publishes metadata before audio repair, retaining independent tag failure and cancellation behavior.
void enrichTags(
    PreviewEnrichmentState& state,
    const utils::FileIdentity& identity,
    const bool readMissing,
    const std::uint64_t loadGeneration,
    const utils::CancellationCheck& cancelled
)
{
    const auto cachedTags = serato::getCachedTags(state.cache, identity, serato::ALL_TAG_KINDS);
    const auto tagsCached = std::ranges::all_of(cachedTags, [](const auto& result) { return result.has_value(); });
    std::shared_ptr<const serato::SeratoData> tags;
    try {
        tags = serato::loadPreviewData(state.cache, identity, cancelled, readMissing);
    } catch (...) {
        // Metadata failure must not prevent independent audio-artifact repair.
        utils::logDebug("Preview metadata enrichment failed: {}", utils::describeCurrentException());
    }
    if (cancelled() || !identity.describes(juce::File(identity.path))) {
        return;
    }
    const auto finalTags = readMissing && !tagsCached
        ? serato::getCachedTags(state.cache, identity, serato::ALL_TAG_KINDS)
        : std::vector<std::optional<serato::TagReadResult>> {};
    const auto tagsReady = tagsCached
        || (readMissing && std::ranges::all_of(finalTags, [](const auto& result) { return result.has_value(); }));
    // Tag success is independently visible even if audio decoding is interrupted or fails.
    // A completed transient read resolves cue positioning too, but is retried only on a later request or load.
    if (tagsReady || tags || readMissing) {
        deliver(state, identity, loadGeneration, std::move(tags), std::nullopt, true);
    }
}

/// Loads each optional cache independently, retaining neither bulk artifact in the directory queue.
/// Spectrograms are large and quickly rebuilt, so only files the user opens have one to load.
PreviewAudioArtifacts loadCachedArtifacts(AnalysisCache& cache, const juce::File& file, const bool opened)
{
    PreviewAudioArtifacts artifacts;
    try {
        artifacts.waveform = cache.getWaveformData(file);
    } catch (...) {
        utils::logDebug("Preview waveform cache read failed: {}", utils::describeCurrentException());
    }
    if (!opened) {
        return artifacts;
    }
    try {
        artifacts.spectrogram = cache.getSpectrogramData(file);
    } catch (...) {
        utils::logDebug("Preview spectrogram cache read failed: {}", utils::describeCurrentException());
    }
    return artifacts;
}

/// Decodes only missing audio artifacts and persists each independently before selected delivery.
void repairArtifacts(
    PreviewEnrichmentState& state,
    const utils::FileIdentity& identity,
    const bool needWaveform,
    const bool needSpectrogram,
    const std::uint64_t loadGeneration,
    const utils::CancellationCheck& cancelled
)
{
    const juce::File file(identity.path);
    {
        const std::scoped_lock lock(state.mutex);
        if (cancelled()) {
            return;
        }
        state.activity = "spectrogram";
        if (needWaveform) {
            state.activity = needSpectrogram ? "waveform and spectrogram" : "waveform";
        }
    }
    PreviewAudioArtifacts artifacts;
    try {
        artifacts = buildPreviewAudioArtifacts(identity, needWaveform, needSpectrogram, cancelled);
    } catch (...) {
        utils::logDebug("Preview audio artifact decoding failed: {}", utils::describeCurrentException());
    }
    if (cancelled() || !identity.describes(file)) {
        return;
    }
    if (artifacts.waveform) {
        try {
            static_cast<void>(state.cache.storeWaveformData(identity, *artifacts.waveform));
        } catch (...) {
            utils::logDebug("Preview waveform cache write failed: {}", utils::describeCurrentException());
        }
        if (!cancelled()) {
            deliver(state, identity, loadGeneration, {}, std::move(artifacts.waveform), false);
        }
    }
    if (artifacts.spectrogram && !cancelled() && identity.describes(file)) {
        try {
            static_cast<void>(state.cache.storeSpectrogramData(identity, *artifacts.spectrogram));
        } catch (...) {
            utils::logDebug("Preview spectrogram cache write failed: {}", utils::describeCurrentException());
        }
    }
    if (needSpectrogram && !cancelled() && identity.describes(file)) {
        deliver(state, identity, loadGeneration, {}, std::nullopt, false, std::move(artifacts.spectrogram), true);
    }
}

/// Reads tags early and publishes cached audio before one combined missing-artifact repair pass.
/// Source checks and cancellation surround every stage, without changing single-worker admission.
void enrich(PreviewEnrichmentState& state, const PreviewEnrichmentCandidate& candidate, const EnrichmentJob& job)
{
    const auto loadGeneration = job.loadGeneration;
    const auto interruption = job.interruption;
    const utils::FileIdentity identity(candidate.file);
    const auto cancelled = [&state, loadGeneration, interruption] {
        return state.stopped || state.loadGeneration != loadGeneration || state.interruption != interruption;
    };
    if (identity.fileSize != candidate.fileSize || identity.modifiedTimeMs != candidate.modifiedTimeMs
        || !identity.describes(candidate.file) || cancelled())
    {
        return;
    }
    enrichTags(state, identity, job.readMissing, loadGeneration, cancelled);
    if (cancelled() || !identity.describes(candidate.file)) {
        return;
    }
    auto cached = loadCachedArtifacts(state.cache, candidate.file, job.opened);
    if (cancelled() || !identity.describes(candidate.file)) {
        return;
    }
    const auto needWaveform = !cached.waveform;
    const auto needSpectrogram = job.opened && !cached.spectrogram;
    if (cached.waveform || cached.spectrogram) {
        const auto spectrogramReady = cached.spectrogram != nullptr;
        deliver(
            state,
            identity,
            loadGeneration,
            {},
            std::move(cached.waveform),
            false,
            std::move(cached.spectrogram),
            spectrogramReady
        );
    }
    if (job.decodeMissing && (needWaveform || needSpectrogram) && !cancelled()) {
        repairArtifacts(state, identity, needWaveform, needSpectrogram, loadGeneration, cancelled);
    }
}

/// Returns true while an explicit write is queued, or deferred with a retry that is due.
/// The caller holds the queue mutex.
bool hasQueuedWrites(const PreviewEnrichmentState& state)
{
    return !state.gains.empty() || !state.outputs.empty() || (state.retryDeferredGains && !state.deferredGains.empty());
}

/// Moves explicit edits first, retrying an unavailable source row only once after foreground completion.
void takeGains(PreviewEnrichmentState& state, EnrichmentJob& job)
{
    job.retryingGains = state.gains.empty() && state.outputs.empty() && state.retryDeferredGains;
    auto& source = job.retryingGains ? state.deferredGains : state.gains;
    if (job.retryingGains) {
        state.retryDeferredGains = false;
    }
    for (auto& [path, gain] : source) {
        juce::ignoreUnused(path);
        job.gains.push_back(std::move(gain));
    }
    source.clear();
}

/// Chooses the selected request ahead of directory repair while the queue mutex is held.
void takeCandidate(PreviewEnrichmentState& state, EnrichmentJob& job)
{
    if (state.selectionPending && state.selected) {
        const auto& identity = *state.selected;
        job.candidate = PreviewEnrichmentCandidate {
            .file = juce::File(identity.path),
            .fileSize = identity.fileSize,
            .modifiedTimeMs = identity.modifiedTimeMs,
        };
        state.selectionPending = false;
        job.readMissing = state.gateOpen;
        job.decodeMissing = state.gateOpen || state.foregroundDecodes;
        job.opened = true;
        if (job.readMissing) {
            std::erase_if(state.pending, [&](const auto& item) { return item.file == job.candidate->file; });
        }
    } else if (state.gateOpen && !state.pending.empty()) {
        job.candidate = std::move(state.pending.front());
        state.pending.pop_front();
        job.readMissing = true;
        job.decodeMissing = true;
    } else {
        state.selectionPending = false;
    }
}

/// Waits for one admissible job without holding the queue lock across filesystem, SQLite or decoding work.
std::optional<EnrichmentJob> nextJob(PreviewEnrichmentState& state)
{
    std::unique_lock lock(state.mutex);
    state.condition.wait(lock, [&] {
        return state.stopped || !state.gains.empty() || !state.outputs.empty() || state.retryDeferredGains
            || state.selectionPending || (state.gateOpen && !state.pending.empty());
    });
    if (state.stopped && !hasQueuedWrites(state)) {
        return std::nullopt;
    }
    EnrichmentJob job;
    takeGains(state, job);
    if (job.gains.empty()) {
        if (!state.outputs.empty()) {
            auto& [output, convertedSource] = state.outputs.front();
            job.output = EnrichmentOutput {.output = std::move(output), .convertedSource = std::move(convertedSource)};
            state.outputs.pop_front();
        } else {
            takeCandidate(state, job);
        }
    }
    job.loadGeneration = state.loadGeneration;
    job.interruption = state.interruption;
    state.activeWrite = !job.gains.empty() || job.output.has_value();
    state.activeCandidate = job.candidate;
    state.activePath = job.candidate ? job.candidate->file.getFullPathName() : juce::String();
    state.activeOpened = job.opened;
    state.activeInterruption = job.interruption;
    state.activeSelectionGeneration = state.selectionGeneration;
    return job;
}

/// Returns true when a refused gain edit has the row that it belongs to, so only a locked database can refuse it.
bool hasMeasuredRow(AnalysisCache& cache, const CustomGainUpdate& gain)
{
    if (!cache.open()) {
        return true;
    }
    const auto record = cache.getAnalysis(gain.file);
    return record && record->fileSize == gain.fileSize && record->modifiedTimeMs == gain.modifiedTimeMs;
}

/// Stores one explicit edit, and returns false when the database refused it or has no row for it yet.
/// While the application quits there is no later attempt, so a refused edit is repeated until the shutdown gives up.
bool persistGain(PreviewEnrichmentState& state, const CustomGainUpdate& gain)
{
    const auto mayRepeat = [&state] {
        const std::scoped_lock lock(state.mutex);
        return state.stopped && std::chrono::steady_clock::now() < state.writeDeadline;
    };
    while (state.cache.storeCustomGains({gain}) <= 0) {
        if (!mayRepeat() || !hasMeasuredRow(state.cache, gain)) {
            return false;
        }
        std::this_thread::sleep_for(SHUTDOWN_RETRY_INTERVAL);
    }
    return true;
}

/// Persists coalesced explicit edits, retaining only a bounded retry when the measured row is not ready yet.
void persistGains(PreviewEnrichmentState& state, const EnrichmentJob& job)
{
    for (const auto& gain : job.gains) {
        const auto stored = persistGain(state, gain);
        const std::scoped_lock lock(state.mutex);
        if (!stored && !job.retryingGains && !state.gains.contains(gain.file.getFullPathName())) {
            state.deferredGains.insert_or_assign(gain.file.getFullPathName(), gain);
            // No foreground completion follows a shutdown, so the retry comes after the queued outputs.
            state.retryDeferredGains = state.retryDeferredGains || state.stopped;
        }
    }
}

/// Dispatches one already admitted job without creating another worker or waiting for GUI delivery.
/// Injected work borrows the state, job and cancellation callback only until the synchronous call returns.
void executeJob(PreviewEnrichmentState& state, const EnrichmentJob& job)
{
    if (!job.gains.empty()) {
        persistGains(state, job);
    } else if (job.output) {
        // Cached no-ops own no fresh measurements and must not republish a superseded cache snapshot.
        if (!job.output->output.fromCache) {
            static_cast<void>(state.cache.storeAnalysis(job.output->output));
        }
        if (job.output->convertedSource) {
            static_cast<void>(state.cache.removeAnalysis(*job.output->convertedSource));
        }
    } else if (job.candidate) {
        if (state.work) {
            state.work(*job.candidate, job.readMissing, [&state, &job] {
                return state.stopped || state.loadGeneration != job.loadGeneration
                    || state.interruption != job.interruption;
            });
        } else {
            enrich(state, *job.candidate, job);
        }
    }
}

/// Atomically retires admission and requeues only interrupted work in the surviving load generation.
void retireJob(PreviewEnrichmentState& state, const EnrichmentJob& job, const bool succeeded)
{
    const std::scoped_lock lock(state.mutex);
    if (succeeded && job.candidate && job.readMissing && !state.stopped && state.loadGeneration == job.loadGeneration
        && state.interruption == job.interruption
        && state.candidatePaths.contains(job.candidate->file.getFullPathName()))
    {
        state.completedPaths.insert(job.candidate->file.getFullPathName());
    }
    if (job.candidate && !state.stopped && state.loadGeneration == job.loadGeneration
        && state.interruption != job.interruption && job.readMissing
        && std::ranges::none_of(state.pending, [&](const auto& item) { return item.file == job.candidate->file; }))
    {
        state.pending.push_back(*job.candidate);
    }
    if (job.candidate && !state.stopped && state.loadGeneration == job.loadGeneration
        && state.interruption != job.interruption && state.selected
        && state.selected->path == job.candidate->file.getFullPathName())
    {
        // Explicit gain edits can interrupt a cache-only selection too, which still needs its artifacts delivered.
        state.selectionPending = true;
    }
    // Retirement and requeue share the selection lock, so a late request cannot join an exited job.
    state.activePath.clear();
    state.activeCandidate.reset();
    state.activity.clear();
    state.activeWrite = false;
    state.retired.notify_all();
}

/// Runs one job at a time, giving coalesced explicit gains precedence over optional audio work.
/// Borrows state kept alive by the detached worker's owning capture until this loop exits.
void run(PreviewEnrichmentState& state)
{
    while (auto job = nextJob(state)) {
        bool succeeded = false;
        try {
            executeJob(state, *job);
            succeeded = true;
        } catch (...) {
            utils::logDebug("Preview enrichment failed: {}", utils::describeCurrentException());
        }
        retireJob(state, *job, succeeded);
    }
}
}  // namespace

/// Starts the sole worker with independently owned cache and callback captures.
/// Completion runs on that worker and must enqueue GUI delivery without waiting for the message thread.
/// Callback captures must own their dependencies or use safe references because shutdown does not join the worker.
/// Injected work runs synchronously and must not retain its borrowed candidate or cancellation callback.
PreviewEnrichmentScheduler::PreviewEnrichmentScheduler(
    const juce::File& databaseFile,
    Completion completion,
    Work work
) :
    state(std::make_shared<PreviewEnrichmentState>(databaseFile, std::move(completion), std::move(work)))
{
    std::thread([shared = state] { run(*shared); }).detach();
}

/// Cancels optional work and stores the queued explicit edits, without joining the worker.
PreviewEnrichmentScheduler::~PreviewEnrichmentScheduler()
{
    stop();
}

/// Closes admission before scans or file writers start, invalidating queued artifact deliveries.
/// Only an analysis run lets the selected file be decoded, since an open reader would block replacing it on Windows.
void PreviewEnrichmentScheduler::beginForeground(const ForegroundWork work)
{
    const std::scoped_lock lock(state->mutex);
    state->foregroundDecodes = work == ForegroundWork::analysis;
    state->gateOpen = false;
    state->selectionPending = false;
    ++state->loadGeneration;
    ++state->interruption;
    state->pending.clear();
    state->candidatePaths.clear();
    state->completedPaths.clear();
    state->activity.clear();
}

/// Opens admission only after applied results and restored selection, including all-cache-hit runs.
void PreviewEnrichmentScheduler::completeForeground(std::vector<PreviewEnrichmentCandidate> candidates)
{
    {
        const std::scoped_lock lock(state->mutex);
        state->pending.clear();
        state->candidatePaths.clear();
        state->completedPaths.clear();
        for (auto& candidate : candidates) {
            if (state->candidatePaths.insert(candidate.file.getFullPathName()).second) {
                state->pending.push_back(std::move(candidate));
            }
        }
        state->gateOpen = true;
        state->retryDeferredGains = true;
        state->selectionPending = state->selected.has_value();
    }
    state->condition.notify_one();
}

/// Promotes or joins the selected path and cooperatively interrupts unselected optional-artifact decoding.
/// A directory job of the same path is interrupted too, because it builds no spectrogram.
void PreviewEnrichmentScheduler::select(const utils::FileIdentity& identity, const std::uint64_t selectionGeneration)
{
    {
        const std::scoped_lock lock(state->mutex);
        if (state->activePath.isNotEmpty() && (state->activePath != identity.path || !state->activeOpened)) {
            ++state->interruption;
        }
        state->selected = identity;
        state->selectionGeneration = selectionGeneration;
        state->selectionPending = state->activePath != identity.path || state->activeInterruption != state->interruption
            || state->activeSelectionGeneration != selectionGeneration;
    }
    state->condition.notify_one();
}

/// Drops selected delivery ownership without interrupting useful directory repair.
void PreviewEnrichmentScheduler::clearSelection()
{
    const std::scoped_lock lock(state->mutex);
    state->selected.reset();
    state->selectionPending = false;
}

/// Invalidates active publication and drops removed candidates without waiting for a decoder.
void PreviewEnrichmentScheduler::remove(const juce::StringArray& paths)
{
    const std::scoped_lock lock(state->mutex);
    ++state->loadGeneration;
    ++state->interruption;
    std::erase_if(state->pending, [&](const auto& item) { return paths.contains(item.file.getFullPathName()); });
    for (const auto& path : paths) {
        state->candidatePaths.erase(path);
        state->completedPaths.erase(path);
    }
    if (state->gateOpen && state->activeCandidate && !paths.contains(state->activePath)
        && std::ranges::none_of(
            state->pending, [&](const auto& item) { return item.file == state->activeCandidate->file; }
        ))
    {
        // The global generation cancels every active job, including useful repair of paths that survived removal.
        state->pending.push_front(*state->activeCandidate);
    }
    if (state->selected && paths.contains(state->selected->path)) {
        state->selected.reset();
        state->selectionPending = false;
    } else {
        // Removal invalidates queued delivery for every path, so refresh the surviving selected artifacts.
        state->selectionPending = state->selected.has_value();
    }
    state->condition.notify_one();
}

/// Invalidates a cleared result set and closes automatic admission.
void PreviewEnrichmentScheduler::clear()
{
    beginForeground(ForegroundWork::fileWrites);
    clearSelection();
}

/// Invalidates all publication and drains queued explicit writes after the current cancellable stage exits.
/// Waits for those writes up to SHUTDOWN_WRITE_TIMEOUT, because the process can end once the owner is destroyed,
/// and returns at once without any, or when the scheduler was stopped before.
/// The worker is not joined, so callback captures remain worker-owned and must tolerate overlapping shutdown.
/// It never waits for the message thread, so waiting for it there cannot deadlock.
void PreviewEnrichmentScheduler::stop()
{
    std::unique_lock lock(state->mutex);
    if (state->stopped) {
        return;
    }
    state->writeDeadline = std::chrono::steady_clock::now() + SHUTDOWN_WRITE_TIMEOUT;
    state->retryDeferredGains = true;
    state->stopped = true;
    ++state->interruption;
    state->condition.notify_one();
    if (!state->retired.wait_until(
            lock, state->writeDeadline, [this] { return !state->activeWrite && !hasQueuedWrites(*state); }
        ))
    {
        utils::logWarn("Quitting before the queued gain edits and output rows were stored");
    }
}

/// Coalesces only explicit edits by path and preserves their latest captured source identity.
void PreviewEnrichmentScheduler::storeCustomGains(std::vector<CustomGainUpdate> updates)
{
    {
        const std::scoped_lock lock(state->mutex);
        for (auto& update : updates) {
            state->deferredGains.erase(update.file.getFullPathName());
            state->gains.insert_or_assign(update.file.getFullPathName(), std::move(update));
        }
        ++state->interruption;
    }
    state->condition.notify_one();
}

/// Moves committed measurement-row persistence off the GUI thread, before optional repair can publish artifacts.
/// Callers persist transient audio artifacts before this handoff. This queue deliberately retains no waveform.
void PreviewEnrichmentScheduler::persistOperation(
    AudioAnalysisRecord output,
    std::optional<AudioAnalysisRecord> convertedSource
)
{
    // Processing workers persist transient audio artifacts before events. The write queue retains only the row.
    output.nativeWaveform.reset();
    if (convertedSource) {
        convertedSource->nativeWaveform.reset();
    }
    {
        const std::scoped_lock lock(state->mutex);
        state->outputs.emplace_back(std::move(output), std::move(convertedSource));
    }
    state->condition.notify_one();
}

/// Copies file-level optional-preview progress under the queue mutex without filesystem or cache work.
/// Only directory candidates contribute counts. Cache-only requests before the gate never report activity.
PreviewEnrichmentProgress PreviewEnrichmentScheduler::getProgress() const
{
    const std::scoped_lock lock(state->mutex);
    const auto completed = static_cast<int>(state->completedPaths.size());
    const auto total = static_cast<int>(state->candidatePaths.size());
    const auto active = !state->stopped && state->gateOpen && total > completed
        && (state->activeCandidate.has_value() || !state->pending.empty());
    juce::String activity;
    if (active) {
        activity = state->activity.isNotEmpty() ? state->activity : juce::String("preview analysis");
    }
    return {
        .completedFiles = completed,
        .totalFiles = total,
        .active = active,
        .activity = std::move(activity),
    };
}

/// Rejects an artifact message queued before a newer foreground generation or removal.
bool PreviewEnrichmentScheduler::isCurrentLoad(const std::uint64_t generation) const
{
    return !state->stopped && state->loadGeneration == generation;
}
}  // namespace audiobatch
