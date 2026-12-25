/// Implementation of PreviewController:
/// the transitions between an empty, released, and loaded preview,
/// and scheduler artifact requests with generation-checked adoption for the loaded file.

#include "gui/PreviewController.h"

#include "analysis/AudioAnalysisTypes.h"
#include "gui/AudioPreviewPlayer.h"
#include "serato/SeratoTagTypes.h"

#include <cmath>
#include <cstdint>
#include <memory>
#include <optional>
#include <utility>
#include <variant>

namespace audiobatch
{
/// Routes selected preview artifact work to the GUI-owned scheduler, without creating a decoder thread.
PreviewController::PreviewController(AudioPreviewPlayer& previewPlayer, ArtifactRequest onRequest) :
    player(previewPlayer),
    requestArtifacts(std::move(onRequest))
{}

/// Returns the selection generation used to reject A to B to A artifact deliveries.
std::uint64_t PreviewController::getGeneration() const noexcept
{
    return generation;
}

/// Returns the current preview state.
const PreviewState& PreviewController::getState() const noexcept
{
    return state;
}

/// Returns the file selected for the preview, loaded or released, or an empty file when there is none.
juce::File PreviewController::getFile() const
{
    if (const auto* loaded = std::get_if<LoadedPreview>(&state)) {
        return loaded->file;
    }
    if (const auto* released = std::get_if<ReleasedPreview>(&state)) {
        return released->file;
    }
    return {};
}

/// Returns the adopted Serato tags of the loaded file, or null while none are adopted.
std::shared_ptr<const serato::SeratoData> PreviewController::getSeratoData() const
{
    if (const auto* loaded = std::get_if<LoadedPreview>(&state)) {
        return loaded->seratoData;
    }
    return nullptr;
}

/// Reports whether the loaded file has changed on disk since its tags were requested,
/// so a reanalysis of the same path should read them again.
bool PreviewController::isSeratoDataOutdated(const juce::File& file) const
{
    const auto* loaded = std::get_if<LoadedPreview>(&state);
    return loaded != nullptr && loaded->file == file && loaded->seratoIdentity.has_value()
        && !loaded->seratoIdentity->describes(file);
}

/// Reports whether the loaded preview has adopted a cached or freshly built scheduler waveform.
bool PreviewController::isWaveformLoadedFromCache() const noexcept
{
    const auto* loaded = std::get_if<LoadedPreview>(&state);
    return loaded != nullptr && loaded->waveformLoadedFromCache;
}

/// Requires reloading for a different source, a released decoder, or a changed same-path source.
/// A file whose load failed is the exception: it needs no reload until it changes on disk,
/// so refreshing the selection does not report the same failure again.
bool PreviewController::needsReload(const juce::File& file) const
{
    if (const auto* released = std::get_if<ReleasedPreview>(&state);
        released != nullptr && released->file == file && released->failedIdentity.has_value())
    {
        return !released->failedIdentity->describes(file);
    }
    const auto* loaded = std::get_if<LoadedPreview>(&state);
    return loaded == nullptr || loaded->file != file || !player.hasLoadedSource() || !loaded->identity.describes(file);
}

/// Accepts source histories only for complete analysis of the unchanged file backing the loaded waveform.
/// A released preview, another selection, or a replaced file must never inherit source warning marks.
/// Gain and plugin-preview preferences deliberately play no part in this identity check.
bool PreviewController::canDisplayAnalysis(const AudioAnalysisRecord& record) const
{
    const auto* loaded = std::get_if<LoadedPreview>(&state);
    return loaded != nullptr && player.hasLoadedSource() && record.isReady() && record.file == loaded->file
        && record.fullPath == loaded->identity.path && record.fileSize == loaded->identity.fileSize
        && record.modifiedTimeMs == loaded->identity.modifiedTimeMs && loaded->identity.describes(loaded->file);
}

/// Adopts the Serato tags read for the loaded file while the request generation and the file still match.
/// A stale result is ignored.
/// A result for a file that changed on disk is rejected and resolves the pending start position at the beginning.
/// Returns true when the tags were adopted, after which the caller resolves the start position and shows them.
bool PreviewController::adoptSeratoData(
    const utils::FileIdentity& identity,
    const std::uint64_t resultGeneration,
    std::shared_ptr<const serato::SeratoData> data
)
{
    auto* loaded = std::get_if<LoadedPreview>(&state);
    if (loaded == nullptr || !player.hasLoadedSource() || identity.path != loaded->file.getFullPathName()
        || resultGeneration != generation)
    {
        return false;
    }

    if (!identity.isSameVersion(loaded->identity) || !identity.describes(loaded->file)) {
        player.completeInitialPosition(0.0);
        return false;
    }

    loaded->seratoIdentity = identity;
    loaded->seratoData = std::move(data);
    return true;
}

/// Loads a file into the preview player and invalidates artifact deliveries for the previous selection.
/// On failure the player is released and the file stays selected with the version that failed,
/// so needsReload asks for it again only once the file changes on disk.
/// Returns true when the file was loaded.
bool PreviewController::load(const juce::File& file, const bool playFromFirstCuePoint)
{
    ++generation;
    // The identity is taken before loading, so a change during the load makes the analysis look outdated.
    // A file that changed during a failed load differs from it too, so that file is loaded again.
    const utils::FileIdentity identity(file);

    if (!player.load(juce::URL(file), playFromFirstCuePoint) || !identity.describes(file)) {
        state = ReleasedPreview {.file = file, .failedIdentity = identity};
        release();
        return false;
    }

    state = LoadedPreview {
        .file = file,
        .identity = identity,
        .waveformLoadedFromCache = false,
        .seratoData = nullptr,
        .seratoIdentity = std::nullopt,
    };
    return true;
}

/// Releases the preview and forgets its file.
void PreviewController::clear()
{
    release();
    state = NoPreview {};
}

/// Stops playback and closes the preview file, keeping it selected,
/// so the file on disk can be replaced or the preview loaded again.
void PreviewController::release()
{
    ++generation;
    if (const auto* loaded = std::get_if<LoadedPreview>(&state)) {
        state = ReleasedPreview {.file = loaded->file, .failedIdentity = std::nullopt};
    }
    player.release();
}

/// Forgets adopted tags and requests current artifacts through the GUI-owned scheduler.
/// A new selection generation invalidates any already queued artifact delivery.
/// Without a loaded file of known length, the pending start position resolves at the beginning instead.
void PreviewController::requestSeratoData()
{
    auto* loaded = std::get_if<LoadedPreview>(&state);
    if (loaded != nullptr) {
        loaded->seratoData.reset();
        loaded->seratoIdentity.reset();
    }

    const auto duration = player.getLoadedDurationSeconds();
    if (loaded == nullptr || !duration.has_value() || !std::isfinite(*duration) || *duration <= 0.0) {
        ++generation;
        player.completeInitialPosition(0.0);
        return;
    }

    if (!loaded->identity.describes(loaded->file)) {
        ++generation;
        player.completeInitialPosition(0.0);
        return;
    }
    loaded->seratoIdentity = loaded->identity;
    ++generation;
    if (requestArtifacts) {
        requestArtifacts(loaded->identity, generation);
    } else {
        player.completeInitialPosition(0.0);
    }
}

/// Records whether the loaded preview has adopted a cached or freshly built scheduler waveform.
void PreviewController::setWaveformLoadedFromCache(const bool loadedFromCache)
{
    if (auto* loaded = std::get_if<LoadedPreview>(&state)) {
        loaded->waveformLoadedFromCache = loadedFromCache;
    }
}

/// Invalidates selected deliveries without waiting for background cache or decoding work.
void PreviewController::stop()
{
    ++generation;
}
}  // namespace audiobatch
