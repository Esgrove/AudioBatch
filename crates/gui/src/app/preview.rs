//! The live preview through the plugin chain in the main view.
//!
//! The player gets a new chain whenever the structure of the chain, the preview options, or the instances change,
//! and none while the preview is off or no plugin is enabled.
//! Before instances are prepared again, the chain is taken out of the player,
//! and the view waits until the audio callback has let go of it, so no processor runs during the reconfiguration.
//! Saving the settings of a closed editor or a preset leaves the chain in the player,
//! once its processors have received every edit.
//! The housekeeping tick passes changed tails on to the player
//! and turns the preview off when a plugin failed, reporting the plugin and its error.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use audiobatch_core::AnalysisRecord;
use audiobatch_core::record::file_identity;
use audiobatch_playback::Player;
use audiobatch_plugins::HostError;
use gpui_kit::Context;
use vst3_host::UiThread;

use super::AppView;
use crate::plugins::preview::ChainInsert;

/// Longest wait for the audio callback to let go of a chain.
/// A running stream takes it within one callback, so only a stopped stream takes this long.
const DETACH_TIMEOUT: Duration = Duration::from_millis(250);

/// How often the waits check whether the audio callback let go of the chain or delivered the edits.
const DETACH_POLL_INTERVAL: Duration = Duration::from_millis(1);

/// Longest wait for the preview's processors to receive every edit before a capture takes the chain out instead.
/// A running stream delivers them within one callback, so only a stopped stream takes this long.
const LIVE_CAPTURE_TIMEOUT: Duration = Duration::from_millis(50);

/// A source version shared by decoding, tags and analysis presentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PreviewVersion {
    path: PathBuf,
    identity: audiobatch_core::record::FileIdentity,
}

/// Tracks the source captured before a decoder load and invalidates callbacks across same-path reloads.
#[derive(Debug, Default)]
pub(super) struct PreviewSource {
    version: Option<PreviewVersion>,
    generation: u64,
}

/// An immutable source capture paired with the load generation that authorized an asynchronous request.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PreviewToken {
    version: PreviewVersion,
    pub(super) generation: u64,
}

impl PreviewVersion {
    /// Captures the existing source without treating missing metadata as a usable identity.
    fn capture(path: &Path) -> Option<Self> {
        Some(Self {
            path: path.to_path_buf(),
            identity: file_identity(path)?,
        })
    }

    /// Accepts analysis only while it describes this source and the file is still unchanged.
    fn matches_record(&self, record: &AnalysisRecord) -> bool {
        record.is_ready()
            && record.path == self.path
            && record.file_size == self.identity.file_size
            && record.modified_time_ms == self.identity.modified_time_ms
            && self.matches_disk()
    }

    /// Checks the captured version rather than sampling a new identity at callback publication.
    fn matches_disk(&self) -> bool {
        file_identity(&self.path) == Some(self.identity)
    }
}

impl PreviewSource {
    /// Captures a new source and invalidates all callbacks of the previous load, including same-path retries.
    pub(super) fn begin(&mut self, path: &Path) {
        self.generation = self.generation.wrapping_add(1);
        self.version = PreviewVersion::capture(path);
    }

    /// Releases source authority while retaining static source presentation in its separate owners.
    pub(super) fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.version = None;
    }

    /// Returns an immutable request token for asynchronous tag work.
    pub(super) fn token(&self) -> Option<PreviewToken> {
        Some(PreviewToken {
            version: self.version.clone()?,
            generation: self.generation,
        })
    }

    /// Rejects callbacks from an older load even when the path and filesystem metadata are equal.
    pub(super) fn accepts(&self, token: &PreviewToken) -> bool {
        token.generation == self.generation
            && self.version.as_ref() == Some(&token.version)
            && token.version.matches_disk()
    }

    /// Counts the loads and releases so far, for tests that require an action to start no further load.
    #[cfg(test)]
    pub(super) const fn generation(&self) -> u64 {
        self.generation
    }

    /// Reports whether the current decoder belongs to the selected source version.
    pub(super) fn needs_reload(&self, path: &Path, loaded_path: Option<&Path>) -> bool {
        loaded_path != Some(path)
            || self
                .version
                .as_ref()
                .is_none_or(|version| version.path != path || !version.matches_disk())
    }

    /// Authorizes analysis, gain and source warnings against the decoder's captured version.
    pub(super) fn matches_record(&self, record: &AnalysisRecord) -> bool {
        self.version
            .as_ref()
            .is_some_and(|version| version.matches_record(record))
    }
}

impl AppView {
    /// Invalidates every selected-source consumer before a reload, without changing the caller's seek or zoom intent.
    pub(super) fn prepare_preview_reload(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.enrichment.deselect();
        self.table
            .update(cx, |state, _| state.delegate_mut().release_waveforms_except(Some(path)));
        self.preview_source.begin(path);
        self.selected_tags = None;
        self.clear_tag_marks(cx);
        if let Some(coordinator) = &self.coordinator {
            let generation = self.preview_source.token().map_or(0, |token| token.generation);
            coordinator.select_preview(Some(path), generation);
        }
        self.request_artwork(Some(path), cx);
    }

    /// Replaces stale same-path playback and its tags as one load generation before showing new analysis.
    /// An absent player still permits useful static waveform and metadata presentation.
    pub(super) fn reconcile_selected_preview(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        if self.artwork_rewrites.contains(&path) {
            return;
        }
        let loaded_path = self.player.as_ref().and_then(Player::loaded_path);
        if !self.preview_source.needs_reload(&path, loaded_path) {
            return;
        }
        self.prepare_preview_reload(&path, cx);
        self.start_after_cues = self
            .settings
            .play_from_first_cue_point
            .then(|| super::cue_start::CueStartIntent::seek(&path));
        if let Some(player) = &mut self.player {
            player.load(&path, 0.0, false);
        }
        self.request_selected_enrichment(cx);
        self.refresh_selected_waveform(cx);
        self.apply_preview_gain(cx);
    }

    /// Gives the player a new chain of the enabled plugins.
    /// It takes the chain out instead while the preview is off or no plugin is enabled,
    /// and suspends it while the instances are not yet prepared for the player's rate, which the next tick does.
    /// An enabled plugin that is not ready turns the preview off with its error.
    pub(super) fn refresh_plugin_preview(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = UiThread::current() else {
            return;
        };
        // The enabled plugins load the first time the preview needs them.
        if self.settings.preview_plugin_chain {
            self.plugins.chain.load_slots(&ui, true);
        }
        let Some(player) = &mut self.player else {
            self.plugins.preview.detached();
            return;
        };
        player.set_latency_compensation(self.settings.compensate_preview_latency);
        self.plugins.preview.detached();
        let chain = if self.settings.preview_plugin_chain {
            if self.plugins.chain.sample_rate() != player.output_rate() {
                // The next tick prepares the instances and refreshes the preview, which stays silent until then.
                retire_player_insert(player);
                return;
            }
            self.plugins
                .chain
                .replace_preview_chain(&ui, || retire_player_insert(player))
        } else {
            retire_player_insert(player);
            Ok(None)
        };
        // Every outcome sets the insert, because the player stays silent after the retirement until then.
        match chain {
            Ok(Some(chain)) => {
                let failure = chain.failure();
                let tail_frames = chain.tail_frames();
                match player.set_insert(Some(Box::new(ChainInsert(chain)))) {
                    Ok(()) => self.plugins.preview.attached(failure, tail_frames),
                    Err(error) => {
                        self.plugins.preview.detached();
                        self.report_status(format!("{error:#}"), cx);
                    }
                }
            }
            Ok(None) => {
                let _ = player.set_insert(None);
            }
            Err(error) => {
                let _ = player.set_insert(None);
                self.turn_plugin_preview_off(error.to_string(), cx);
            }
        }
    }

    /// Takes the chain out of the player and waits until the audio callback has let go of it,
    /// so the instances can be prepared again.
    /// The player is silent from then on, so the caller refreshes the preview when it is done with the instances.
    /// After `DETACH_TIMEOUT` it gives up, which happens only when the stream stopped,
    /// and preparing an instance the callback still holds then fails with a message in the chain window.
    pub(super) fn detach_plugin_preview(&mut self) {
        self.plugins.preview.detached();
        let Some(player) = &mut self.player else {
            return;
        };
        retire_player_insert(player);
    }

    /// Captures the settings of the live instances into the chain.
    /// The chain is detached and all processors retired before draining edits, even during playback.
    /// A plugin that cannot be captured keeps its previous saved settings,
    /// and is reported to the operation that requested it.
    ///
    /// # Errors
    ///
    /// Returns an error off the UI thread, or when any instance cannot be captured.
    pub(super) fn capture_plugin_states(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let ui = UiThread::current().ok_or_else(|| anyhow::anyhow!("Plugin settings require the UI thread"))?;
        let attached = self.plugins.preview.is_attached();
        // A finite state snapshot requires exclusive processor ownership, even while playback runs.
        self.detach_plugin_preview();
        let result = self.plugins.chain.capture_states(&ui);
        if attached {
            self.refresh_plugin_preview(cx);
        }
        result
    }

    /// Captures the settings of the live instances into the chain while the preview keeps playing.
    /// It waits up to `LIVE_CAPTURE_TIMEOUT` for the preview's processors to receive every edit,
    /// which a running stream does within one audio block,
    /// and otherwise captures with the chain taken out of the player, like `capture_plugin_states`.
    ///
    /// # Errors
    ///
    /// Returns an error off the UI thread, or when any instance cannot be captured.
    pub(super) fn capture_plugin_states_live(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let ui = UiThread::current().ok_or_else(|| anyhow::anyhow!("Plugin settings require the UI thread"))?;
        let deadline = Instant::now() + LIVE_CAPTURE_TIMEOUT;
        loop {
            match self.plugins.chain.capture_states_live(&ui) {
                Err(error)
                    if error
                        .downcast_ref::<HostError>()
                        .is_some_and(HostError::is_edits_pending) =>
                {
                    if Instant::now() >= deadline {
                        return self.capture_plugin_states(cx);
                    }
                    thread::sleep(DETACH_POLL_INTERVAL);
                }
                result => return result,
            }
        }
    }

    /// Prepares the live instances again for a new output rate or after their restart requests,
    /// with the chain taken out of the player, and attaches a chain to a replaced player.
    /// Also passes a changed tail on to the player, turns the preview off after a plugin failed,
    /// and drops the chains the audio callback let go of.
    /// Returns true when instances were prepared again.
    pub(super) fn sync_plugin_preview(&mut self, ui: &UiThread, cx: &mut Context<Self>) -> bool {
        // A paused stream does not call the insert. Retire its lease before servicing CLAP audio requests.
        if self.player.as_ref().is_none_or(|player| !player.is_playing()) && self.plugins.chain.needs_idle_service() {
            let attached = self.plugins.preview.is_attached();
            self.detach_plugin_preview();
            if let Err(error) = self.plugins.chain.service_idle(ui) {
                self.report_status(format!("Could not update plugin settings: {error:#}"), cx);
            }
            if attached {
                self.refresh_plugin_preview(cx);
            }
        }
        let sample_rate = self.preview_sample_rate();
        let rate_changed = sample_rate != self.plugins.chain.sample_rate();
        let restarts = self.plugins.chain.take_restart_requests();
        let prepared = rate_changed || !restarts.is_empty();
        if prepared {
            self.detach_plugin_preview();
            let owner = self.plugins.editor_owner;
            if let Err(error) = self.plugins.chain.apply_restarts(ui, sample_rate, &restarts, owner) {
                self.report_status(format!("Could not restart the plugin chain: {error:#}"), cx);
            }
        }
        if (self.plugins.preview.take_refresh_pending() || prepared) && !self.plugins.chain.has_pending_restarts() {
            self.refresh_plugin_preview(cx);
        }
        if let Some(message) = self.plugins.preview.failure() {
            self.turn_plugin_preview_off(message, cx);
        } else if self.plugins.preview.is_attached() {
            let tail_frames = self.plugins.chain.preview_tail_frames(ui);
            if self.plugins.preview.tail_changed(tail_frames)
                && let Some(player) = &self.player
            {
                player.set_insert_tail(tail_frames);
            }
        }
        if let Some(player) = &mut self.player {
            drop(player.take_retired_inserts());
        }
        prepared
    }

    /// Turns the preview off, saving the choice like the user turning it off, and shows why.
    fn turn_plugin_preview_off(&mut self, message: String, cx: &mut Context<Self>) {
        let mut settings = self.settings.clone();
        settings.preview_plugin_chain = false;
        self.apply_settings(settings, cx);
        self.report_status(message, cx);
    }
}

/// Returns callback ownership before another chain can lease the same native processors.
/// A player with a chain stays silent until the next `set_insert`, instead of playing the file unprocessed.
/// Idle or paused streams settle immediately via control exclusion.
/// Active streams get one short callback window before control exclusion reclaims the insert
/// without blocking the UI for 250 ms.
fn retire_player_insert(player: &mut Player) {
    let _ = player.suspend_insert();
    if !player.is_insert_settled() {
        let deadline = Instant::now() + Duration::from_millis(25).min(DETACH_TIMEOUT);
        while !player.is_insert_settled() && Instant::now() < deadline {
            thread::sleep(DETACH_POLL_INTERVAL);
        }
        if !player.is_insert_settled() {
            drop(player.flush_insert_changes());
            return;
        }
    }
    drop(player.take_retired_inserts());
}

#[cfg(test)]
mod test_preview_source {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn same_path_retry_invalidates_old_tag_generation() {
        let file = tempfile::NamedTempFile::new().expect("temporary source");
        let mut source = PreviewSource::default();
        source.begin(file.path());
        let token = source.token().expect("captured source");
        assert!(source.accepts(&token));
        source.begin(file.path());
        assert!(!source.accepts(&token));
        assert!(!source.needs_reload(file.path(), Some(file.path())));
        source.clear();
        assert!(source.needs_reload(file.path(), Some(file.path())));
        assert!(source.token().is_none());
    }

    #[test]
    fn changed_source_requires_new_decoder_and_rejects_old_analysis() {
        let mut file = tempfile::NamedTempFile::new().expect("temporary source");
        let mut source = PreviewSource::default();
        source.begin(file.path());
        let token = source.token().expect("captured source");
        let mut record = AnalysisRecord {
            path: file.path().to_path_buf(),
            file_size: token.version.identity.file_size,
            modified_time_ms: token.version.identity.modified_time_ms,
            status: audiobatch_core::AnalysisStatus::Analyzed,
            ..AnalysisRecord::default()
        };
        assert!(source.matches_record(&record));
        file.write_all(b"replacement bytes").expect("replace source");
        assert!(source.needs_reload(file.path(), Some(file.path())));
        assert!(!source.accepts(&token));
        assert!(!source.matches_record(&record));
        source.begin(file.path());
        assert!(!source.matches_record(&record));
        let audiobatch_core::record::FileIdentity {
            file_size,
            modified_time_ms,
        } = file_identity(file.path()).expect("replacement identity");
        record.file_size = file_size;
        record.modified_time_ms = modified_time_ms;
        record.status = audiobatch_core::AnalysisStatus::Cached;
        assert!(source.matches_record(&record));
    }

    #[test]
    fn released_or_missing_decoder_is_retryable() {
        let file = tempfile::NamedTempFile::new().expect("temporary source");
        let mut source = PreviewSource::default();
        source.begin(file.path());
        assert!(source.needs_reload(file.path(), None));
        assert!(source.needs_reload(Path::new("another.wav"), Some(file.path())));
        source.begin(Path::new("/missing/audiobatch/preview.wav"));
        assert!(source.token().is_none());
        assert!(source.needs_reload(file.path(), Some(file.path())));
    }
}
