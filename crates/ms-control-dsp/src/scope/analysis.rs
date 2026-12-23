//! The whole analysis of the scope, from the queue of the processor to particles, the histogram, and the history.

use std::sync::Arc;

use plugin_shared_dsp::{ANALYSIS_QUEUE_CAPACITY, AnalysisLayout, SpatialAnalyzer};

use super::ScopeDisplay;
use super::colors::{DEFAULT_ALERT_COLOR, ScopeColors};
use super::gain::{ScopeGain, ScopeGainChoice};
use super::histogram::ScopeHistogram;
use super::history::{ScopeHistory, spectral_center_frequency};
use super::particles::{ScopeDrawing, ScopeParticle, ScopeParticleBuilder, ScopeTrace};
use super::projection::{ScopeViewport, project_lissajous};
use super::spectral_particles::{LevelRange, ScopeSpectralDrawing, append_spectral_particles};
use crate::{ScopeStream, SharedState};

/// Frames read from the queue at a time. The automatic gain holds one value over a block, about 10 ms.
const BLOCK_FRAMES: usize = 512;
/// Persistence in seconds at which the particles have their named weights.
const DEFAULT_PERSISTENCE_SECONDS: f64 = 0.3;
/// Time without audio after which the host counts as stopped, longer than the gap between two large host blocks.
const STOPPED_SECONDS: f64 = 0.25;

/// One display and the part of the plot that it draws in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScopePane {
    /// What the pane shows.
    pub display: ScopeDisplay,
    /// The rectangle of the pane.
    pub viewport: ScopeViewport,
}

/// Everything that decides what the scope computes.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeSettings {
    /// The shown panes.
    pub panes: Vec<ScopePane>,
    /// The property that colors the particles.
    pub colors: ScopeColors,
    /// Color of the loudest samples and bins in the level colors, in linear light, which follows the editor's theme.
    pub alert_color: [f32; 3],
    /// Whether the sample displays connect their samples.
    pub trace: ScopeTrace,
    /// Gain of the sample displays.
    pub gain: ScopeGainChoice,
    /// The levels at the ends of the level displays.
    pub level_range: LevelRange,
    /// Time constant of the fade of the picture in seconds.
    pub persistence_seconds: f64,
}

/// Reads the scope queue and runs only what the shown panes need.
///
/// That is the gain and the particles of each sample display, one spectral analysis for all displays that use it,
/// one position histogram, and one Mid/Side history.
///
/// It belongs to one non-audio thread and must be the only reader of its queue.
pub struct ScopeAnalysis {
    /// State of the processor that holds the queue.
    shared: Arc<SharedState>,
    /// What to compute.
    settings: ScopeSettings,
    /// The stream being shown, or nothing before the first one.
    stream: Option<ScopeStream>,
    /// Calculations at the sample rate of the stream, or nothing before the first one.
    state: Option<StreamState>,
    /// Particles since the start of the current update.
    particles: Vec<ScopeParticle>,
    /// Frames of the block being read.
    frames: Vec<[f32; 2]>,
    /// Display time since the last audio.
    seconds_without_audio: f64,
}

/// Calculations that restart with every stream.
struct StreamState {
    /// Sample rate of the stream in hertz.
    sample_rate: f32,
    /// Automatic gain of the sample displays.
    gain: ScopeGain,
    /// Level over the stereo position.
    histogram: ScopeHistogram,
    /// Mid/Side history.
    history: ScopeHistory,
    /// Spectral analysis with one window length, which is enough for displays without a frequency axis.
    /// It exists only while a pane needs it, and at the sample rates that the analyzer supports.
    analyzer: Option<SpatialAnalyzer>,
    /// One particle builder for each pane. Those of the other displays stay unused.
    builders: Vec<ScopeParticleBuilder>,
}

impl Default for ScopeSettings {
    /// Shows a connected Lissajous figure in the level colors over the whole of a square plot.
    fn default() -> Self {
        Self {
            panes: vec![ScopePane::default()],
            colors: ScopeColors::default(),
            alert_color: DEFAULT_ALERT_COLOR,
            trace: ScopeTrace::default(),
            gain: ScopeGainChoice::default(),
            level_range: LevelRange::default(),
            persistence_seconds: DEFAULT_PERSISTENCE_SECONDS,
        }
    }
}

impl ScopeSettings {
    /// Returns whether a pane draws samples.
    fn needs_samples(&self) -> bool {
        self.panes.iter().any(|pane| pane.display.shows_samples())
    }

    /// Returns whether a pane shows a display.
    fn shows(&self, display: ScopeDisplay) -> bool {
        self.panes.iter().any(|pane| pane.display == display)
    }

    /// Returns whether a pane shows analyzed bins or colors the history by its center frequency.
    fn needs_spectrum(&self) -> bool {
        self.panes.iter().any(|pane| pane.display.shows_spectrum())
            || (self.shows(ScopeDisplay::MidSideHistory) && self.colors == ScopeColors::Frequency)
    }

    /// Returns the factor of the particle weights for the persistence.
    ///
    /// A picture that fades slowly collects more particles, so each one weighs less.
    /// The square root leaves a long persistence somewhat brighter, because it also shows more of the signal.
    fn persistence_weight(&self) -> f64 {
        (DEFAULT_PERSISTENCE_SECONDS / self.persistence_seconds).sqrt()
    }

    /// Returns whether both settings show the same displays in the same order, whatever their size.
    fn shows_same_displays(&self, other: &Self) -> bool {
        self.panes
            .iter()
            .map(|pane| pane.display)
            .eq(other.panes.iter().map(|pane| pane.display))
    }
}

impl ScopeAnalysis {
    /// Starts without a stream on the queue of a processor.
    #[must_use]
    pub fn new(shared: Arc<SharedState>, settings: ScopeSettings) -> Self {
        Self {
            shared,
            settings,
            stream: None,
            state: None,
            particles: Vec::new(),
            frames: Vec::with_capacity(BLOCK_FRAMES),
            seconds_without_audio: 0.0,
        }
    }

    /// Returns what the scope computes.
    #[must_use]
    pub const fn settings(&self) -> &ScopeSettings {
        &self.settings
    }

    /// Returns the stream that the latest update showed. The picture of another stream does not continue it.
    #[must_use]
    pub const fn stream(&self) -> Option<ScopeStream> {
        self.stream
    }

    /// Returns the position histogram, which is empty while no pane shows it, or nothing before the first stream.
    #[must_use]
    pub fn histogram(&self) -> Option<&ScopeHistogram> {
        self.state.as_ref().map(|state| &state.histogram)
    }

    /// Returns the Mid/Side history, or nothing before the first stream.
    #[must_use]
    pub fn history(&self) -> Option<&ScopeHistory> {
        self.state.as_ref().map(|state| &state.history)
    }

    /// Reads the audio queued since the last call, which was `elapsed_seconds` ago, and returns its particles.
    /// The histogram averages over audio time, so it fades by the display time when a stopped host sends no audio.
    ///
    /// Frames of an earlier stream are dropped, and a new stream restarts every calculation.
    /// While the scope queue is switched off, the histogram and the history stay as they are,
    /// and there are no particles.
    /// One call reads at most one full queue, so a fast producer cannot hold the thread.
    pub fn update(&mut self, elapsed_seconds: f64) -> &[ScopeParticle] {
        self.particles.clear();
        let stream = self.shared.scope_stream();
        if !stream.is_capturing() {
            return &self.particles;
        }
        if self.read_queue(stream) {
            self.seconds_without_audio = 0.0;
            return &self.particles;
        }
        self.seconds_without_audio += elapsed_seconds;
        if self.seconds_without_audio >= STOPPED_SECONDS
            && let Some(state) = &mut self.state
        {
            state.histogram.decay(elapsed_seconds);
        }
        &self.particles
    }

    /// Changes what to compute. A calculation that starts again after a pause starts empty,
    /// and a new size of a pane keeps the state of every calculation.
    pub fn set_settings(&mut self, settings: ScopeSettings) {
        let previous = std::mem::replace(&mut self.settings, settings);
        let Some(state) = &mut self.state else {
            return;
        };
        if !previous.shows_same_displays(&self.settings) || previous.colors != self.settings.colors {
            state.create_builders(&self.settings);
        }
        for builder in &mut state.builders {
            builder.set_alert_color(self.settings.alert_color);
        }
        state.histogram.set_persistence(self.settings.persistence_seconds);
        if !self.settings.shows(ScopeDisplay::PositionHistogram) {
            state.histogram.clear();
        }
        if self.settings.shows(ScopeDisplay::MidSideHistory) && !previous.shows(ScopeDisplay::MidSideHistory) {
            state.history.clear();
        }
        if self.settings.needs_spectrum() != previous.needs_spectrum() {
            state.create_analyzer(&self.settings);
            state.history.set_center_frequency(None);
        }
    }

    /// Processes the queued audio of a stream, and returns whether there was any.
    fn read_queue(&mut self, stream: ScopeStream) -> bool {
        if self.stream != Some(stream) {
            self.stream = Some(stream);
            // Without a preparation there is no sample rate to measure time with.
            self.state = (stream.sample_rate() > 0.0).then(|| StreamState::new(stream.sample_rate(), &self.settings));
        }
        let mut has_audio = false;
        let mut remaining = ANALYSIS_QUEUE_CAPACITY;
        while remaining > 0 {
            let limit = remaining.min(BLOCK_FRAMES);
            let taken = self.shared.read_scope_frames(stream, limit, &mut self.frames);
            has_audio |= taken > 0;
            if let Some(state) = &mut self.state {
                state.process(&self.frames, &self.settings, &mut self.particles);
            }
            if taken < limit {
                break;
            }
            remaining -= taken;
        }
        has_audio
    }
}

impl StreamState {
    /// Starts every calculation at a positive sample rate in hertz.
    fn new(sample_rate: f32, settings: &ScopeSettings) -> Self {
        let mut state = Self {
            sample_rate,
            gain: ScopeGain::new(f64::from(sample_rate)),
            histogram: ScopeHistogram::default(),
            history: ScopeHistory::new(f64::from(sample_rate)),
            analyzer: None,
            builders: Vec::new(),
        };
        state.histogram.set_persistence(settings.persistence_seconds);
        state.create_builders(settings);
        state.create_analyzer(settings);
        state
    }

    /// Creates an empty spectral analysis when a pane needs one and the analyzer supports the sample rate.
    fn create_analyzer(&mut self, settings: &ScopeSettings) {
        self.analyzer = settings
            .needs_spectrum()
            .then(|| SpatialAnalyzer::with_layout(self.sample_rate, AnalysisLayout::SingleTier).ok())
            .flatten();
    }

    /// Creates one particle builder for each pane in the selected colors.
    fn create_builders(&mut self, settings: &ScopeSettings) {
        self.builders.clear();
        self.builders.extend(settings.panes.iter().map(|_| {
            let mut builder = ScopeParticleBuilder::new(f64::from(self.sample_rate), settings.colors);
            builder.set_alert_color(settings.alert_color);
            builder
        }));
    }

    /// Feeds one block of the stream to the calculations that the panes need.
    /// The spectrum comes first, so a history bucket that ends in the block takes its center frequency.
    fn process(&mut self, frames: &[[f32; 2]], settings: &ScopeSettings, particles: &mut Vec<ScopeParticle>) {
        if settings.needs_samples() {
            self.append_samples(frames, settings, particles);
        }
        self.append_spectrum(frames, settings, particles);
        if settings.shows(ScopeDisplay::MidSideHistory) {
            for &frame in frames {
                self.history.follow(frame);
            }
        }
    }

    /// Follows the gain and appends the particles of every sample display.
    /// The builders carry their traces from block to block, so each pane has its own.
    fn append_samples(&mut self, frames: &[[f32; 2]], settings: &ScopeSettings, particles: &mut Vec<ScopeParticle>) {
        for point in frames.iter().copied().filter_map(project_lissajous) {
            self.gain.follow(point);
        }
        let gain = self.gain.gain(settings.gain);
        for (pane, builder) in settings.panes.iter().zip(&mut self.builders) {
            if pane.display.shows_samples() {
                let drawing = ScopeDrawing {
                    viewport: pane.viewport,
                    display: pane.display,
                    trace: settings.trace,
                    gain,
                    weight: settings.persistence_weight(),
                };
                builder.append(frames, &drawing, particles);
            }
        }
    }

    /// Analyzes the block once for every Polar level display and the histogram,
    /// and gives the center frequency to the history.
    fn append_spectrum(&mut self, frames: &[[f32; 2]], settings: &ScopeSettings, particles: &mut Vec<ScopeParticle>) {
        let Some(analyzer) = &mut self.analyzer else {
            return;
        };
        let (histogram, history) = (&mut self.histogram, &mut self.history);
        let shows_histogram = settings.shows(ScopeDisplay::PositionHistogram);
        // The streaming interface reports no errors after a successful construction.
        let _ = analyzer.push_frames(frames, |points, frame| {
            let polar = |pane: &&ScopePane| pane.display == ScopeDisplay::PolarLevel;
            for pane in settings.panes.iter().filter(polar) {
                let drawing = ScopeSpectralDrawing {
                    viewport: pane.viewport,
                    colors: settings.colors,
                    alert_color: settings.alert_color,
                    level_range: settings.level_range,
                    weight: settings.persistence_weight(),
                };
                append_spectral_particles(points, frame.frame_seconds, &drawing, particles);
            }
            if shows_histogram {
                histogram.add_frame(points, frame.frame_seconds);
            }
            history.set_center_frequency(spectral_center_frequency(points));
        });
    }
}
