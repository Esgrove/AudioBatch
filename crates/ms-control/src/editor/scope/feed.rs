//! The analysis of an open scope, which runs once for every frame of the window while the picture moves.
//!
//! The audio thread only copies its final output into a bounded queue, and only while the feed runs.
//! Everything else happens on the thread of the editor, so a closed scope costs nothing.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ms_control_dsp::SharedState;
use ms_control_dsp::scope::{ScopeAnalysis, ScopeSettings};
use plugin_shared_ui::particles::ParticleAppearance;

use super::picture::{PictureConfiguration, ScopePicture};

/// Time over which the frame rate is measured in seconds.
const FRAME_RATE_WINDOW_SECONDS: f64 = 0.5;

/// Everything that decides what an open scope computes and draws.
pub struct FeedSettings {
    /// What the analysis computes.
    pub analysis: ScopeSettings,
    /// How the picture looks.
    pub appearance: ParticleAppearance,
    /// Whether the picture moves.
    pub running: bool,
}

/// Analysis and picture of one open scope.
pub struct ScopeFeed {
    /// State of the processor whose queue the feed switches on.
    shared: Arc<SharedState>,
    /// Particles, histogram, and history of the final output.
    analysis: ScopeAnalysis,
    /// Particles that wait for the renderer.
    picture: ScopePicture,
    /// Whether the picture moves.
    running: bool,
    /// Time of the latest frame, so that a frame is analyzed once.
    updated: Option<Instant>,
    /// Measured frame rate.
    frame_rate: FrameRate,
}

/// Frame rate that is measured twice a second.
#[derive(Clone, Copy, Debug, Default)]
struct FrameRate {
    /// Start of the present measurement.
    started: Option<Instant>,
    /// Frames since the start.
    frames: u32,
    /// Result of the last complete measurement in frames per second.
    measured: Option<f64>,
}

impl ScopeFeed {
    /// Starts a stopped feed with an empty picture.
    pub fn new(shared: Arc<SharedState>, settings: ScopeSettings, appearance: ParticleAppearance) -> Self {
        let picture = ScopePicture::new(picture_configuration(&settings, appearance));
        Self {
            analysis: ScopeAnalysis::new(Arc::clone(&shared), settings),
            shared,
            picture,
            running: false,
            updated: None,
            frame_rate: FrameRate::default(),
        }
    }

    /// Takes over the settings of the editor.
    /// Starting to run starts a new stream of the queue, so audio from before a pause never shows.
    pub fn follow(&mut self, settings: FeedSettings) {
        let FeedSettings {
            analysis,
            appearance,
            running,
        } = settings;
        self.picture.configure(picture_configuration(&analysis, appearance));
        self.analysis.set_settings(analysis);
        if self.running != running {
            self.running = running;
            self.updated = None;
            self.frame_rate = FrameRate::default();
            self.shared.set_scope_enabled(running);
            self.picture.set_running(running);
        }
    }

    /// Stops the queue of the audio thread and the picture.
    pub fn stop(&mut self) {
        self.running = false;
        self.picture.set_running(false);
        self.shared.set_scope_enabled(false);
    }

    /// Analyzes the audio since the last frame. A stopped feed does nothing, and a frame counts once.
    pub fn advance(&mut self, now: Instant) {
        if !self.running || self.updated == Some(now) {
            return;
        }
        let elapsed = self
            .updated
            .replace(now)
            .map_or(Duration::ZERO, |updated| now.saturating_duration_since(updated));
        self.frame_rate.count(now);
        let draws_particles = self.draws_particles();
        let particles = self.analysis.update(elapsed.as_secs_f64());
        if draws_particles {
            self.picture.queue(particles);
        }
    }

    /// Returns whether a shown display consists of particles.
    pub fn draws_particles(&self) -> bool {
        let panes = &self.analysis.settings().panes;
        panes.iter().any(|pane| pane.display.draws_particles())
    }

    /// Returns the analysis with its settings and its readings.
    pub const fn analysis(&self) -> &ScopeAnalysis {
        &self.analysis
    }

    /// Returns the picture for the renderer.
    pub const fn picture(&self) -> &ScopePicture {
        &self.picture
    }

    /// Returns whether the picture moves.
    pub const fn is_running(&self) -> bool {
        self.running
    }

    /// Returns the frames per second, or nothing before the first measurement and while the picture stands still.
    pub const fn frames_per_second(&self) -> Option<f64> {
        self.frame_rate.measured
    }
}

impl FrameRate {
    /// Counts a frame, and finishes the measurement after its window.
    fn count(&mut self, now: Instant) {
        let Some(started) = self.started else {
            self.started = Some(now);
            return;
        };
        self.frames += 1;
        let seconds = now.saturating_duration_since(started).as_secs_f64();
        if seconds >= FRAME_RATE_WINDOW_SECONDS {
            *self = Self {
                started: Some(now),
                frames: 0,
                measured: Some(f64::from(self.frames) / seconds),
            };
        }
    }
}

/// Returns what the picture needs to know about the settings.
fn picture_configuration(settings: &ScopeSettings, appearance: ParticleAppearance) -> PictureConfiguration {
    PictureConfiguration {
        displays: settings.panes.iter().map(|pane| pane.display).collect(),
        appearance,
    }
}

#[cfg(test)]
mod tests {
    use ms_control_dsp::scope::{ScopeDisplay, ScopePane, ScopeViewport};
    use ms_control_dsp::{StripLayout, StripOffsets, StripProcessor};
    use plugin_shared_ui::particles::{ParticleSource, ParticleUpload};

    use super::*;

    /// Look of the pictures of the tests.
    const APPEARANCE: ParticleAppearance = ParticleAppearance {
        persistence_seconds: 0.3,
        solid_rendering: false,
    };

    /// Processor with a feed.
    struct Playback {
        /// Processor that plays.
        processor: StripProcessor,
        /// Feed that shows it.
        feed: ScopeFeed,
        /// Time of the latest frame.
        now: Instant,
    }

    impl Playback {
        /// Prepares a stopped feed of a display.
        fn new(display: ScopeDisplay) -> Self {
            let mut processor = StripProcessor::new();
            processor.prepare(48_000.0, StripLayout::Stereo).expect("sample rate");
            Self {
                feed: ScopeFeed::new(processor.shared(), settings(display), APPEARANCE),
                processor,
                now: Instant::now(),
            }
        }

        /// Shows a display, running or not.
        fn follow(&mut self, display: ScopeDisplay, running: bool) {
            self.feed.follow(FeedSettings {
                analysis: settings(display),
                appearance: APPEARANCE,
                running,
            });
        }

        /// Plays a frame of a sine and draws it, and returns the number of its particles.
        fn draw(&mut self) -> usize {
            self.processor.begin_block(&StripOffsets::default());
            for sample in 0..800_u16 {
                let value = (f32::from(sample) * 0.05).sin();
                let _ = self.processor.process_frame([value * 0.5, value * 0.25]);
            }
            self.now += Duration::from_micros(16_667);
            self.feed.advance(self.now);
            self.waiting()
        }

        /// Takes the waiting particles as the renderer does, and returns their number.
        fn waiting(&self) -> usize {
            let picture = self.feed.picture();
            let mut upload = ParticleUpload::new();
            picture.take_particles(picture.generation(), &picture.configuration(), &mut upload);
            upload.len()
        }
    }

    /// Returns settings that show one display.
    fn settings(display: ScopeDisplay) -> ScopeSettings {
        ScopeSettings {
            panes: vec![ScopePane {
                display,
                viewport: ScopeViewport::default(),
            }],
            ..ScopeSettings::default()
        }
    }

    /// Returns whether the audio thread copies its output.
    fn is_capturing(playback: &Playback) -> bool {
        playback.processor.shared().scope_stream().is_capturing()
    }

    /// The audio thread copies its output only while the picture moves.
    #[test]
    fn the_queue_runs_only_while_the_picture_moves() {
        let mut playback = Playback::new(ScopeDisplay::Lissajous);
        assert!(!is_capturing(&playback));
        assert_eq!(playback.draw(), 0);
        playback.follow(ScopeDisplay::Lissajous, true);
        assert!(is_capturing(&playback) && playback.feed.picture().is_running());
        assert!(playback.draw() > 0);
        playback.follow(ScopeDisplay::Lissajous, false);
        assert!(!is_capturing(&playback) && !playback.feed.picture().is_running());
        assert_eq!(playback.draw(), 0);
        playback.follow(ScopeDisplay::Lissajous, true);
        assert!(playback.draw() > 0);
        playback.feed.stop();
        assert!(!is_capturing(&playback) && !playback.feed.picture().is_running());
    }

    /// A resumed picture starts with the audio that plays then, and drops what waited in the queue.
    #[test]
    fn a_resumed_picture_shows_no_earlier_audio() {
        let mut playback = Playback::new(ScopeDisplay::Lissajous);
        playback.follow(ScopeDisplay::Lissajous, true);
        assert!(playback.draw() > 0);
        playback.processor.begin_block(&StripOffsets::default());
        for _ in 0..4000 {
            let _ = playback.processor.process_frame([0.5, 0.25]);
        }
        playback.follow(ScopeDisplay::Lissajous, false);
        playback.follow(ScopeDisplay::Lissajous, true);
        playback.now += Duration::from_millis(10);
        playback.feed.advance(playback.now);
        assert_eq!(playback.waiting(), 0);
    }

    /// The history collects readings without any particles.
    #[test]
    fn the_history_needs_no_particles() {
        let mut playback = Playback::new(ScopeDisplay::MidSideHistory);
        playback.follow(ScopeDisplay::MidSideHistory, true);
        assert!(!playback.feed.draws_particles());
        for _ in 0..12 {
            assert_eq!(playback.draw(), 0);
        }
        let history = playback.feed.analysis().history().expect("history of the stream");
        assert!(history.now_seconds() > 0.15);
    }

    /// The histogram collects the output without any particles, and fades when the host stops.
    #[test]
    fn the_histogram_needs_no_particles() {
        let mut playback = Playback::new(ScopeDisplay::PositionHistogram);
        playback.follow(ScopeDisplay::PositionHistogram, true);
        assert!(!playback.feed.draws_particles());
        for _ in 0..12 {
            assert_eq!(playback.draw(), 0);
        }
        let peak = |playback: &Playback| {
            let histogram = playback.feed.analysis().histogram().expect("histogram of the stream");
            histogram.bins().iter().map(|bin| bin.power).fold(0.0, f32::max)
        };
        let level = peak(&playback);
        assert!(level > 0.0);
        playback.now += Duration::from_millis(300);
        playback.feed.advance(playback.now);
        assert!((peak(&playback) / level - (-1.0_f32).exp()).abs() < 1.0e-4);
    }

    /// The frame rate is the average over half a second, and a pause forgets it.
    #[test]
    fn the_frame_rate_averages_the_frames() {
        let mut playback = Playback::new(ScopeDisplay::Lissajous);
        playback.follow(ScopeDisplay::Lissajous, true);
        for _ in 0..30 {
            let _ = playback.draw();
            assert_eq!(playback.feed.frames_per_second(), None);
        }
        let _ = playback.draw();
        let rate = playback.feed.frames_per_second().expect("frame rate");
        assert!((rate - 60.0).abs() < 0.01, "{rate}");
        playback.follow(ScopeDisplay::Lissajous, false);
        assert_eq!(playback.feed.frames_per_second(), None);
    }
}
