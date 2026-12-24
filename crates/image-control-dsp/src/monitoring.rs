//! Atomic monitoring configuration, detached display preferences, and generation-tagged audio transport.
//!
//! Audio owns only the producer and correlation accumulators. Audio configuration remains atomic,
//! while immutable display snapshots are loaded and replaced only by non-audio threads.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};

/// Source flag selecting unprocessed input instead of final output.
const PRE_FLAG: u64 = 1;
/// Source flag permitting audio capture.
const CAPTURE_FLAG: u64 = 2;
/// Transient source flag preventing capture while a sample rate is published.
const RATE_UNSTABLE_FLAG: u64 = 4;
/// Generation increment preserving the source flags.
const GENERATION_STEP: u64 = 8;

/// Selectable spans of the correlation and width history lanes, in seconds.
pub const HISTORY_SPAN_CHOICES: [f32; 4] = [5.0, 10.0, 30.0, 60.0];
/// History span for new instances, states without one, and the appearance reset, in seconds.
pub const DEFAULT_HISTORY_SECONDS: f32 = 10.0;

/// Selectable level ranges of the position profile, in decibels below its peak.
pub const PROFILE_RANGE_CHOICES: [f32; 4] = [24.0, 36.0, 48.0, 60.0];
/// Level range of the position profile for new instances, states without one, and the appearance reset, in decibels.
pub const DEFAULT_PROFILE_RANGE_DB: f32 = 36.0;

/// Validated, detached preferences safe to serialize off the audio thread.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DisplayPreferences {
    /// Exponential display persistence in seconds.
    pub persistence_seconds: f32,
    /// Normalized particle contrast in zero through one.
    pub contrast: f32,
    /// Frequency or phase-coherence palette.
    pub color_mode: ColourMode,
    /// HTK mel frequency projection instead of the logarithmic axis.
    pub mel_scale: bool,
    /// Density layers and contours beneath the brightest particle traces.
    pub solid_rendering: bool,
    /// Channel level difference placing a point halfway from center to either edge.
    pub pan_midpoint_db: f32,
    /// Channel level difference placing a point at 99% of the center-to-edge distance.
    pub pan_edge_db: f32,
    /// Selects the smoothed correlation number without changing audio measurements.
    pub smooth_correlation: bool,
    /// Shows the UI refresh-rate diagnostic, not an audio-performance measurement.
    pub show_fps: bool,
    /// Span of the correlation and width history lanes, one of [`HISTORY_SPAN_CHOICES`], in seconds.
    pub history_seconds: f32,
    /// Readings the history lanes plot and read out.
    pub history_traces: HistoryTraces,
    /// Level range of the position profile, one of [`PROFILE_RANGE_CHOICES`], in decibels below its peak.
    pub profile_range_db: f32,
}

/// Coherently published live preferences and a retained projection epoch, loaded exclusively off audio.
///
/// Compatible edits share the epoch. Every incompatible transition creates a fresh retained token,
/// so an A-to-B-to-A projection change cannot revive stale completions through value equality or pointer reuse.
#[derive(Debug)]
pub struct DisplayConfiguration {
    preferences: DisplayPreferences,
    projection_epoch: Arc<()>,
}

/// One meter's correlation and measured width, read independently rather than as a synchronized pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StereoReading {
    /// Signed correlation, or NaN when unavailable.
    pub correlation: f32,
    /// Side to Mid RMS ratio, NaN when unavailable and infinity when only Side has power.
    pub width: f32,
}

/// Independent meter observations with lifecycle identity and callback progress.
#[derive(Clone, Copy, Debug)]
pub struct CorrelationSnapshot {
    /// Latest correlations, with NaN representing unavailable signal power.
    pub readings: [f32; 4],
    /// Latest Side to Mid RMS ratios, with NaN for silence and infinity for Side alone.
    pub widths: [f32; 4],
    /// Full-band correlation and width after the full-band stage, before output gain, Delta, and Mono.
    pub full_band: StereoReading,
    /// Lifecycle identity used to discard old presentation history.
    pub generation: u64,
    /// Audio callback progress, used for UI-side stale-reading expiry.
    pub revision: u64,
}

/// Highest absolute Mid and Side samples of the final output since the previous read, as linear amplitudes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MidSidePeaks {
    /// Peak of the half sum of the output channels.
    pub mid: f32,
    /// Peak of the half difference of the output channels, zero for mono output.
    pub side: f32,
}

/// Coherent source identity and sample rate accepted by one analysis-worker pass.
#[derive(Clone, Copy, Debug)]
pub struct MonitoringConfiguration {
    /// Generation and capture flags sampled before choosing the analysis input.
    pub(crate) source: u64,
    /// Prepared sample rate in hertz for the same source identity.
    pub(crate) sample_rate: f32,
}

/// Atomic audio configuration and off-audio preference storage, without callback-owned GUI references.
pub struct Monitoring {
    pub(crate) source: AtomicU64,
    pub(crate) rate: AtomicU32,
    pub(crate) claimed: AtomicBool,
    pub(crate) status: AtomicU8,
    pub(crate) status_generation: AtomicU64,
    preferences: ArcSwap<DisplayConfiguration>,
    pub(crate) correlation_enabled: AtomicBool,
    pub(crate) correlation_generation: AtomicU64,
    pub(crate) correlation_revision: AtomicU64,
    pub(crate) correlation_published_generation: AtomicU64,
    pub(crate) readings: [AtomicU32; 4],
    pub(crate) widths: [AtomicU32; 4],
    pub(crate) full_band_correlation: AtomicU32,
    pub(crate) full_band_width: AtomicU32,
    pub(crate) peak_metering_enabled: AtomicBool,
    pub(crate) mid_peak: AtomicU32,
    pub(crate) side_peak: AtomicU32,
    processing_active: AtomicBool,
    maximum_block_frames: AtomicU32,
}

/// Non-automatable source of the spatial analysis.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum AnalysisTap {
    /// Untouched host input, before FIR latency and imaging.
    Pre,
    /// Final output after gain, Delta, and Mono.
    #[default]
    Post,
}

/// Worker availability, independent of audio preparation success.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum AnalysisStatus {
    /// Capture has not produced a completed frame yet.
    Waiting,
    /// Analysis is accepting the current stream.
    Running,
    /// Optional display work is disabled.
    Disabled,
    /// Audio remains available but the analyzer rate policy rejects this rate.
    UnsupportedRate,
    /// An internal transform failure prevented the latest analysis pass.
    Failed,
}

/// Readings that the history lanes plot, read out, and name in their accessible values.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum HistoryTraces {
    /// Correlation and measured width.
    #[default]
    Both,
    /// Correlation only.
    Correlation,
    /// Measured width only.
    Width,
}

/// Choice of linear-light particle palette, independent of sound parameters.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ColourMode {
    /// Frequency palette from bass red to treble violet.
    #[default]
    Frequency,
    /// Spectral phase coherence from in-phase blue to opposite-phase red.
    Phase,
}

impl Default for DisplayPreferences {
    fn default() -> Self {
        Self {
            persistence_seconds: 0.3,
            contrast: 0.6,
            color_mode: ColourMode::Frequency,
            mel_scale: false,
            solid_rendering: false,
            pan_midpoint_db: 12.0,
            pan_edge_db: 32.0,
            smooth_correlation: true,
            show_fps: false,
            history_seconds: DEFAULT_HISTORY_SECONDS,
            history_traces: HistoryTraces::Both,
            profile_range_db: DEFAULT_PROFILE_RANGE_DB,
        }
    }
}

impl DisplayPreferences {
    /// Reports whether already-projected points may decay alongside points using these settings.
    /// Live energy, contrast, position-curve, and presentation edits affect future work without reprojecting history.
    #[must_use]
    pub fn analysis_compatible(self, other: Self) -> bool {
        self.color_mode == other.color_mode && self.mel_scale == other.mel_scale
    }

    /// Rejects malformed preferences before any state publication occurs.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.persistence_seconds.is_finite()
            && (0.05..=3.0).contains(&self.persistence_seconds)
            && self.contrast.is_finite()
            && (0.0..=1.0).contains(&self.contrast)
            && self.pan_midpoint_db.is_finite()
            && (3.0..=24.0).contains(&self.pan_midpoint_db)
            && self.pan_edge_db.is_finite()
            && (12.0..=60.0).contains(&self.pan_edge_db)
            && f64::from(self.pan_edge_db) >= f64::from(self.pan_midpoint_db) + 3.0
            && is_choice(self.history_seconds, &HISTORY_SPAN_CHOICES)
            && is_choice(self.profile_range_db, &PROFILE_RANGE_CHOICES)
    }
}

impl DisplayConfiguration {
    /// Creates an independent validated projection history for non-audio render clients.
    #[must_use]
    pub fn new(preferences: DisplayPreferences) -> Option<Self> {
        preferences.is_valid().then(|| Self {
            preferences,
            projection_epoch: Arc::new(()),
        })
    }

    /// Compares retained compatibility epochs rather than live values or replaceable snapshot pointers.
    #[must_use]
    pub fn analysis_matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.projection_epoch, &other.projection_epoch)
    }
}

impl std::ops::Deref for DisplayConfiguration {
    type Target = DisplayPreferences;

    /// Borrows the complete immutable settings associated with this epoch.
    fn deref(&self) -> &Self::Target {
        &self.preferences
    }
}

impl StereoReading {
    /// A reading with neither measurement available.
    pub const UNAVAILABLE: Self = Self {
        correlation: f32::NAN,
        width: f32::NAN,
    };
}

impl CorrelationSnapshot {
    /// Returns one band's correlation and width, or an unavailable reading for an index past the last band.
    #[must_use]
    pub fn reading(&self, band: usize) -> StereoReading {
        match (self.readings.get(band), self.widths.get(band)) {
            (Some(&correlation), Some(&width)) => StereoReading { correlation, width },
            _ => StereoReading::UNAVAILABLE,
        }
    }
}

impl Monitoring {
    /// Allocates the initial immutable display record off audio, with optional measurements disabled.
    pub(crate) fn new() -> Self {
        Self {
            source: AtomicU64::new(0),
            rate: AtomicU32::new(48_000.0_f32.to_bits()),
            claimed: AtomicBool::new(false),
            status: AtomicU8::new(AnalysisStatus::Disabled as u8),
            status_generation: AtomicU64::new(0),
            preferences: ArcSwap::from_pointee(
                DisplayConfiguration::new(DisplayPreferences::default()).expect("valid default preferences"),
            ),
            correlation_enabled: AtomicBool::new(false),
            correlation_generation: AtomicU64::new(0),
            correlation_revision: AtomicU64::new(0),
            correlation_published_generation: AtomicU64::new(u64::MAX),
            readings: std::array::from_fn(|_| AtomicU32::new(f32::NAN.to_bits())),
            widths: std::array::from_fn(|_| AtomicU32::new(f32::NAN.to_bits())),
            full_band_correlation: AtomicU32::new(f32::NAN.to_bits()),
            full_band_width: AtomicU32::new(f32::NAN.to_bits()),
            peak_metering_enabled: AtomicBool::new(false),
            mid_peak: AtomicU32::new(0.0_f32.to_bits()),
            side_peak: AtomicU32::new(0.0_f32.to_bits()),
            processing_active: AtomicBool::new(true),
            maximum_block_frames: AtomicU32::new(0),
        }
    }

    /// Returns one stable source/rate snapshot, or skips this pass during concurrent publication.
    pub(crate) fn configuration(&self) -> Option<MonitoringConfiguration> {
        let before = self.source.load(Ordering::Acquire);
        if before & RATE_UNSTABLE_FLAG != 0 {
            return None;
        }
        let sample_rate = f32::from_bits(self.rate.load(Ordering::Acquire));
        (before == self.source.load(Ordering::Acquire)).then_some(MonitoringConfiguration {
            source: before,
            sample_rate,
        })
    }

    /// Publishes rate on the serialized preparation owner, never concurrently with audio processing.
    pub(crate) fn set_rate(&self, rate: f32) {
        self.source.fetch_or(RATE_UNSTABLE_FLAG, Ordering::AcqRel);
        self.rate.store(rate.to_bits(), Ordering::Release);
        let _ = self.source.try_update(Ordering::AcqRel, Ordering::Acquire, |source| {
            Some(source.wrapping_add(GENERATION_STEP) & !RATE_UNSTABLE_FLAG)
        });
    }

    /// Invalidates queued observations with one bounded callback-safe atomic operation.
    pub(crate) fn invalidate(&self) {
        self.source.fetch_add(GENERATION_STEP, Ordering::AcqRel);
        self.invalidate_correlation();
    }

    /// Publishes unavailable meter values without accessing audio-owned moments.
    pub(crate) fn invalidate_correlation(&self) {
        self.correlation_generation.fetch_add(1, Ordering::AcqRel);
        for reading in self
            .readings
            .iter()
            .chain(&self.widths)
            .chain([&self.full_band_correlation, &self.full_band_width])
        {
            reading.store(f32::NAN.to_bits(), Ordering::Relaxed);
        }
    }

    /// Copies one coherent preference record. Only UI, state, and analysis workers load these snapshots.
    pub(crate) fn preferences(&self) -> DisplayPreferences {
        self.preferences.load().preferences
    }

    /// Retains settings and their projection epoch in one atomic publication, exclusively off audio.
    pub(crate) fn preference_snapshot(&self) -> Arc<DisplayConfiguration> {
        self.preferences.load_full()
    }

    /// Rejects incompatible records even between publication and the following source-generation increment.
    pub(crate) fn preferences_match(&self, preferences: &Arc<DisplayConfiguration>) -> bool {
        preferences.analysis_matches(&self.preferences.load())
    }

    /// Publishes one complete validated record with retry-safe multiwriter compare-and-swap, exclusively off audio.
    /// Epoch selection is recomputed against the actual CAS predecessor on every RCU retry.
    /// Invalid and unchanged values preserve the snapshot.
    /// Compatible live edits preserve the projection epoch and source.
    pub(crate) fn set_preferences(&self, preferences: DisplayPreferences) -> bool {
        if !preferences.is_valid() {
            return false;
        }
        if self.publish_preferences(preferences) {
            self.source.fetch_add(GENERATION_STEP, Ordering::AcqRel);
        }
        true
    }

    /// Changes a GUI-side source flag and invalidates only when its value actually changes.
    fn set_flag(&self, flag: u64, enabled: bool) {
        let _ = self.source.try_update(Ordering::AcqRel, Ordering::Acquire, |source| {
            if (source & flag != 0) == enabled {
                None
            } else {
                Some((source ^ flag).wrapping_add(GENERATION_STEP))
            }
        });
    }

    /// Atomically couples preferences and epoch. The caller separately invalidates audio for incompatible transitions.
    /// Splitting that boundary allows deterministic tests of readers during an unfinished publication.
    fn publish_preferences(&self, preferences: DisplayPreferences) -> bool {
        let previous = self.preferences.rcu(|current| {
            if current.preferences == preferences {
                Arc::clone(current)
            } else {
                Arc::new(DisplayConfiguration {
                    preferences,
                    projection_epoch: if current.preferences.analysis_compatible(preferences) {
                        Arc::clone(&current.projection_epoch)
                    } else {
                        Arc::new(())
                    },
                })
            }
        });
        !previous.preferences.analysis_compatible(preferences)
    }
}

impl HistoryTraces {
    /// Every choice in the order Settings lists them.
    pub const ALL: [Self; 3] = [Self::Both, Self::Correlation, Self::Width];

    /// Returns the label Settings shows for the choice.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Both => "Both",
            Self::Correlation => "Correlation",
            Self::Width => "Width",
        }
    }

    /// Reports whether the lanes plot correlation.
    #[must_use]
    pub const fn shows_correlation(self) -> bool {
        matches!(self, Self::Both | Self::Correlation)
    }

    /// Reports whether the lanes plot measured width.
    #[must_use]
    pub const fn shows_width(self) -> bool {
        matches!(self, Self::Both | Self::Width)
    }
}

impl crate::SharedState {
    /// Returns the exact source identity used for queue and GPU clear validation.
    #[must_use]
    pub fn analysis_generation(&self) -> u64 {
        self.monitoring.source.load(Ordering::Acquire)
    }

    /// Returns the selected non-automatable analyzer tap.
    #[must_use]
    pub fn analysis_tap(&self) -> AnalysisTap {
        if self.analysis_generation() & PRE_FLAG != 0 {
            AnalysisTap::Pre
        } else {
            AnalysisTap::Post
        }
    }

    /// Changes the tap without changing sound controls or touching queue indices.
    pub fn set_analysis_tap(&self, tap: AnalysisTap) {
        self.monitoring.set_flag(PRE_FLAG, tap == AnalysisTap::Pre);
    }

    /// Enables capture independently of exclusive worker ownership. Call from editor/control threads only.
    pub fn set_analysis_enabled(&self, enabled: bool) {
        self.monitoring.set_flag(CAPTURE_FLAG, enabled);
    }

    /// Returns whether optional audio capture is requested.
    #[must_use]
    pub fn analysis_enabled(&self) -> bool {
        capture_enabled(self.analysis_generation())
    }

    /// Reports analysis availability without constraining supported audio rates.
    #[must_use]
    pub fn analysis_status(&self) -> AnalysisStatus {
        let source = self.analysis_generation();
        if !capture_enabled(source) {
            return AnalysisStatus::Disabled;
        }
        let published = self.monitoring.status_generation.load(Ordering::Acquire);
        let status = self.monitoring.status.load(Ordering::Acquire);
        if source != published || source != self.analysis_generation() {
            return AnalysisStatus::Waiting;
        }
        match status {
            0 => AnalysisStatus::Waiting,
            1 => AnalysisStatus::Running,
            2 => AnalysisStatus::Disabled,
            3 => AnalysisStatus::UnsupportedRate,
            _ => AnalysisStatus::Failed,
        }
    }

    /// Returns a coherent detached preference record for GUI or non-audio state callbacks.
    #[must_use]
    pub fn display_preferences(&self) -> DisplayPreferences {
        self.monitoring.preferences()
    }

    /// Retains coherent live settings and their compatibility epoch. Call only off the audio thread.
    /// Compare projection epochs with `DisplayConfiguration::analysis_matches`, alongside the source generation.
    #[must_use]
    pub fn display_preferences_snapshot(&self) -> Arc<DisplayConfiguration> {
        self.monitoring.preference_snapshot()
    }

    /// Publishes validated appearance preferences without host sound-parameter gestures.
    /// Allocates and retires immutable display snapshots. Call only from UI or non-audio state callbacks.
    pub fn set_display_preferences(&self, preferences: DisplayPreferences) -> bool {
        self.monitoring.set_preferences(preferences)
    }

    /// Reports whether an editor currently requests the optional correlation and width meters.
    #[must_use]
    pub fn correlation_enabled(&self) -> bool {
        self.monitoring.correlation_enabled.load(Ordering::Acquire)
    }

    /// Requests optional meters. Only the processing owner changes their accumulated moments.
    pub fn set_correlation_enabled(&self, enabled: bool) {
        if self.monitoring.correlation_enabled.swap(enabled, Ordering::AcqRel) != enabled {
            self.monitoring.invalidate_correlation();
        }
    }

    /// Returns independent readings and progress, rejecting observations crossing a lifecycle change.
    #[must_use]
    pub fn correlation_snapshot(&self) -> CorrelationSnapshot {
        let generation = self.monitoring.correlation_generation.load(Ordering::Acquire);
        let published_generation = self.monitoring.correlation_published_generation.load(Ordering::Acquire);
        let mut readings = self
            .monitoring
            .readings
            .each_ref()
            .map(|value| f32::from_bits(value.load(Ordering::Relaxed)));
        let mut widths = self
            .monitoring
            .widths
            .each_ref()
            .map(|value| f32::from_bits(value.load(Ordering::Relaxed)));
        let full_band = StereoReading {
            correlation: f32::from_bits(self.monitoring.full_band_correlation.load(Ordering::Relaxed)),
            width: f32::from_bits(self.monitoring.full_band_width.load(Ordering::Relaxed)),
        };
        let stale = generation != self.monitoring.correlation_generation.load(Ordering::Acquire)
            || generation != published_generation
            || !self.monitoring.correlation_enabled.load(Ordering::Acquire)
            || !self.monitoring.processing_active.load(Ordering::Acquire);
        if stale {
            readings.fill(f32::NAN);
            widths.fill(f32::NAN);
        }
        CorrelationSnapshot {
            readings,
            widths,
            full_band: if stale { StereoReading::UNAVAILABLE } else { full_band },
            generation,
            revision: self.monitoring.correlation_revision.load(Ordering::Acquire),
        }
    }

    /// Lets an open editor request the final-output Mid and Side peaks. Disabling clears any held peak.
    pub fn set_peak_metering_enabled(&self, enabled: bool) {
        self.monitoring.peak_metering_enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            self.monitoring.mid_peak.store(0.0_f32.to_bits(), Ordering::Relaxed);
            self.monitoring.side_peak.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
    }

    /// Returns the Mid and Side peaks since the previous read and starts the next interval at zero.
    /// Each peak is independent of the other.
    /// A raise racing the exchange can drop that one block's peak, which a display refreshed every frame tolerates.
    #[must_use]
    pub fn take_mid_side_peaks(&self) -> MidSidePeaks {
        MidSidePeaks {
            mid: f32::from_bits(self.monitoring.mid_peak.swap(0.0_f32.to_bits(), Ordering::Relaxed)),
            side: f32::from_bits(self.monitoring.side_peak.swap(0.0_f32.to_bits(), Ordering::Relaxed)),
        }
    }

    /// Invalidates display generations on reset/stop without locking or freeing callback-owned storage.
    pub fn invalidate_monitoring(&self) {
        self.monitoring.invalidate();
    }

    /// Publishes host processing availability without touching DSP history or consulting a clock.
    pub fn set_processing_active(&self, active: bool) {
        if self.monitoring.processing_active.swap(active, Ordering::AcqRel) != active {
            self.invalidate_monitoring();
        }
    }

    /// Records the prepared block bound for UI-side stale meter expiry.
    pub fn set_maximum_block_frames(&self, frames: u32) {
        self.monitoring.maximum_block_frames.store(frames, Ordering::Relaxed);
    }

    /// Returns the expiry allowance in seconds, at least 250 ms or two maximum host blocks.
    #[must_use]
    pub fn correlation_expiry_seconds(&self) -> f32 {
        (2.0 * self.monitoring.maximum_block_frames.load(Ordering::Relaxed) as f32 / self.sample_rate()).max(0.25)
    }
}

/// Checks the captured source rather than resampling a possibly changed tap after processing.
pub const fn capture_enabled(source: u64) -> bool {
    source & (CAPTURE_FLAG | RATE_UNSTABLE_FLAG) == CAPTURE_FLAG
}

/// Returns the selected samples using the same token that will accompany them in the queue.
pub const fn select_frame(source: u64, input: [f32; 2], output: [f32; 2]) -> [f32; 2] {
    if source & PRE_FLAG != 0 { input } else { output }
}

/// Reports whether a number is exactly one of the selectable ones, which leaves out NaN.
fn is_choice(number: f32, choices: &[f32]) -> bool {
    choices.iter().any(|choice| choice.to_bits() == number.to_bits())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde::de::value::{Error, MapDeserializer};

    use super::{DEFAULT_HISTORY_SECONDS, DisplayPreferences, GENERATION_STEP, HISTORY_SPAN_CHOICES, HistoryTraces};
    use crate::Imager;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    /// A worker snapshot couples the exact prepared rate with its source and rejects an incomplete publication.
    #[test]
    fn configuration_reports_stable_source_and_sample_rate() {
        let monitoring = super::Monitoring::new();
        let initial = monitoring.configuration().expect("initial stable configuration");
        assert_eq!(initial.source, monitoring.source.load(Ordering::Acquire));
        assert_eq!(initial.sample_rate.to_bits(), 48_000.0_f32.to_bits());

        monitoring.set_rate(96_000.0);
        let prepared = monitoring.configuration().expect("prepared stable configuration");
        assert_eq!(prepared.source, monitoring.source.load(Ordering::Acquire));
        assert_ne!(prepared.source, initial.source);
        assert_eq!(prepared.sample_rate.to_bits(), 96_000.0_f32.to_bits());

        monitoring.source.fetch_or(super::RATE_UNSTABLE_FLAG, Ordering::AcqRel);
        assert!(monitoring.configuration().is_none());
    }

    #[test]
    fn missing_display_fields_restore_fixed_defaults() {
        let legacy =
            MapDeserializer::<_, Error>::new([("persistence_seconds", 0.75_f32), ("contrast", 0.25_f32)].into_iter());
        let preferences = DisplayPreferences::deserialize(legacy).expect("legacy display fields");
        assert_eq!(
            preferences,
            DisplayPreferences {
                persistence_seconds: 0.75,
                contrast: 0.25,
                ..DisplayPreferences::default()
            }
        );
        assert!(!preferences.mel_scale);
        assert!(!preferences.solid_rendering);
        assert_eq!(preferences.pan_midpoint_db.to_bits(), 12.0_f32.to_bits());
        assert_eq!(preferences.pan_edge_db.to_bits(), 32.0_f32.to_bits());
        assert!(preferences.smooth_correlation);
        assert!(!preferences.show_fps);
        assert_eq!(preferences.history_seconds.to_bits(), DEFAULT_HISTORY_SECONDS.to_bits());
        assert_eq!(preferences.history_traces, HistoryTraces::Both);
    }

    #[test]
    fn history_choices_are_valid_and_other_spans_are_rejected() {
        for history_seconds in HISTORY_SPAN_CHOICES {
            for history_traces in HistoryTraces::ALL {
                assert!(
                    DisplayPreferences {
                        history_seconds,
                        history_traces,
                        ..DisplayPreferences::default()
                    }
                    .is_valid()
                );
            }
        }
        for history_seconds in [0.0, -0.0, 7.5, 9.999, 120.0, f32::NAN, f32::INFINITY] {
            assert!(
                !DisplayPreferences {
                    history_seconds,
                    ..DisplayPreferences::default()
                }
                .is_valid(),
                "{history_seconds}"
            );
        }
        assert_eq!(
            HistoryTraces::ALL.map(|traces| [traces.shows_correlation(), traces.shows_width()]),
            [[true, true], [true, false], [false, true]]
        );
        assert_eq!(
            HistoryTraces::ALL.map(HistoryTraces::label),
            ["Both", "Correlation", "Width"]
        );
    }

    #[test]
    fn retained_preference_snapshots_are_independent_of_audio_processing_and_replacement() {
        let mut imager = Imager::new();
        assert!(imager.prepare(48_000.0));
        let shared = imager.shared();
        let preferences = shared.monitoring.preferences.load();
        let retained = shared.monitoring.preference_snapshot();
        assert!(shared.set_display_preferences(DisplayPreferences {
            mel_scale: true,
            ..DisplayPreferences::default()
        }));
        let (sender, receiver) = std::sync::mpsc::channel();
        let processing = std::thread::spawn(move || {
            imager.begin_block();
            for _ in 0..4096 {
                let _ = imager.process_frame([0.25, -0.125]);
            }
            sender.send(()).expect("processing completion");
        });
        let completed = receiver.recv_timeout(Duration::from_secs(5));
        assert_eq!(***preferences, DisplayPreferences::default());
        assert_eq!(**retained, DisplayPreferences::default());
        processing.join().expect("processing thread");
        completed.expect("audio must finish while old snapshots remain retained");
    }

    #[test]
    fn preference_identity_rejects_the_swap_before_source_invalidation() {
        let shared = Imager::new().shared();
        let generation = shared.analysis_generation();
        let retained = shared.monitoring.preference_snapshot();
        let replacement = DisplayPreferences {
            mel_scale: true,
            ..DisplayPreferences::default()
        };
        // Pause the writer at the exact publication boundary, before the source-generation increment.
        assert!(shared.monitoring.publish_preferences(replacement));
        assert_eq!(shared.analysis_generation(), generation);
        assert!(!shared.monitoring.preferences_match(&retained));
        assert_eq!(shared.display_preferences(), replacement);
        let current = shared.display_preferences_snapshot();
        assert!(shared.monitoring.preferences_match(&current));
        let update = crate::AnalysisUpdate {
            generation,
            status: crate::AnalysisStatus::Waiting,
            preferences: std::sync::Arc::clone(&current),
        };
        assert!(update.matches(generation, &current));
        assert!(!update.matches(generation, &retained));
        shared.monitoring.source.fetch_add(GENERATION_STEP, Ordering::AcqRel);
        assert_ne!(shared.analysis_generation(), generation);
        assert!(!shared.monitoring.preferences_match(&retained));
    }

    #[test]
    fn compatible_live_edits_preserve_epoch_and_invalid_values_preserve_snapshot() {
        let shared = Imager::new().shared();
        let generation = shared.analysis_generation();
        let original = shared.display_preferences_snapshot();
        let replacement = DisplayPreferences {
            persistence_seconds: 1.25,
            contrast: 0.875,
            solid_rendering: true,
            pan_midpoint_db: 6.0,
            pan_edge_db: 18.0,
            smooth_correlation: false,
            show_fps: true,
            ..**original
        };
        assert!(shared.set_display_preferences(replacement));
        let current = shared.display_preferences_snapshot();
        assert!(!std::sync::Arc::ptr_eq(&current, &original));
        assert!(current.analysis_matches(&original));
        assert_eq!(shared.analysis_generation(), generation);
        assert_eq!(**current, replacement);
        assert!(shared.set_display_preferences(replacement));
        assert!(std::sync::Arc::ptr_eq(&current, &shared.display_preferences_snapshot()));
        assert!(!shared.set_display_preferences(DisplayPreferences {
            contrast: f32::NAN,
            ..replacement
        }));
        assert!(std::sync::Arc::ptr_eq(&current, &shared.display_preferences_snapshot()));
        assert_eq!(shared.analysis_generation(), generation);
    }

    #[test]
    fn projection_roundtrip_rejects_old_epoch_before_any_source_increment() {
        let shared = Imager::new().shared();
        let generation = shared.analysis_generation();
        let original = shared.display_preferences_snapshot();
        let projection = DisplayPreferences {
            mel_scale: true,
            ..**original
        };
        assert!(shared.monitoring.publish_preferences(projection));
        let intermediate = shared.display_preferences_snapshot();
        assert!(!intermediate.analysis_matches(&original));
        assert!(shared.monitoring.publish_preferences(**original));
        let returned = shared.display_preferences_snapshot();
        assert_eq!(**returned, **original);
        assert_eq!(shared.analysis_generation(), generation);
        assert!(
            !returned.analysis_matches(&original),
            "A-to-B-to-A must not revive retained A work"
        );
        assert!(!returned.analysis_matches(&intermediate));
        assert!(!shared.monitoring.preferences_match(&original));
    }

    #[test]
    fn concurrent_compatible_writers_share_one_coherent_epoch() {
        let shared = Imager::new().shared();
        let generation = shared.analysis_generation();
        let original = shared.display_preferences_snapshot();
        let first = DisplayPreferences {
            persistence_seconds: 2.5,
            contrast: 0.25,
            ..**original
        };
        let second = DisplayPreferences {
            persistence_seconds: 0.1,
            contrast: 0.9,
            show_fps: true,
            ..**original
        };
        let start = std::sync::Barrier::new(3);
        std::thread::scope(|scope| {
            for preferences in [first, second] {
                let shared = &shared;
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    for _ in 0..2000 {
                        assert!(shared.set_display_preferences(preferences));
                    }
                });
            }
            start.wait();
            for _ in 0..4000 {
                let snapshot = shared.display_preferences_snapshot();
                assert!(snapshot.analysis_matches(&original));
                assert!(**snapshot == **original || **snapshot == first || **snapshot == second);
                assert_eq!(shared.analysis_generation(), generation);
            }
        });
        assert_eq!(shared.analysis_generation(), generation);
    }

    #[test]
    fn concurrent_identical_publications_preserve_snapshot_identity_after_one_change() {
        let shared = Imager::new().shared();
        let generation = shared.analysis_generation();
        let replacement = DisplayPreferences {
            mel_scale: true,
            ..DisplayPreferences::default()
        };
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let shared = &shared;
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    for _ in 0..1024 {
                        assert!(shared.set_display_preferences(replacement));
                    }
                });
            }
        });
        assert_eq!(shared.analysis_generation(), generation + GENERATION_STEP);
        let retained = shared.monitoring.preference_snapshot();
        assert!(shared.set_display_preferences(replacement));
        assert!(shared.monitoring.preferences_match(&retained));
        assert!(!shared.set_display_preferences(DisplayPreferences {
            contrast: f32::NAN,
            ..replacement
        }));
        assert!(shared.monitoring.preferences_match(&retained));
        assert_eq!(shared.analysis_generation(), generation + GENERATION_STEP);
    }
}
