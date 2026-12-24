//! The transport of a player: which file is loaded, where it plays, and whether it plays.
//!
//! `Transport` changes the shared state and tells the decode thread about it.
//! It knows nothing about the output stream, which `Player` opens when the transport starts to play,
//! so it can be driven without an audio device.
//! `ResumePoint` carries the transport over to a player with another output configuration.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crossbeam_channel::Sender;

use crate::PlayheadHandle;
use crate::engine::Command;
use crate::output::SharedState;

/// Where a player was in its file, for continuing there on another player.
#[derive(Debug, Clone, PartialEq)]
pub struct ResumePoint {
    /// The loaded file.
    path: PathBuf,
    /// The playhead in seconds.
    seconds: f64,
    /// Whether the file was playing.
    playing: bool,
}

/// The loaded file with its playback state, on the control thread.
pub struct Transport {
    /// State shared with the decode thread and the audio callback.
    shared: Arc<SharedState>,
    /// Sends load, seek, and unload commands to the decode thread.
    commands: Sender<Command>,
    /// File most recently loaded, or `None` when nothing is loaded, so play and seek do nothing then.
    loaded_path: Option<PathBuf>,
    /// Target of the latest load or seek in seconds, the playhead until the decode thread has opened the file.
    requested_seconds: f64,
}

impl Transport {
    /// Creates the transport of a decode thread, with no file loaded.
    pub const fn new(shared: Arc<SharedState>, commands: Sender<Command>) -> Self {
        Self {
            shared,
            commands,
            loaded_path: None,
            requested_seconds: 0.0,
        }
    }

    /// Loads a file, starting at `start_seconds`, and plays it when `play` is set.
    pub fn load(&mut self, path: &Path, start_seconds: f64, play: bool) {
        let generation = self.clear(play);
        self.loaded_path = Some(path.to_path_buf());
        self.requested_seconds = start_seconds;
        let _ = self.commands.send(Command::Load {
            path: path.to_path_buf(),
            generation,
            start_seconds,
        });
    }

    /// Closes the current file and stops playback.
    pub fn unload(&mut self) {
        self.clear(false);
        self.loaded_path = None;
        let _ = self.commands.send(Command::Unload);
    }

    /// Starts or resumes playback, and returns false when no file is loaded.
    /// It starts over when the previous playback reached the end, and opens the file again after a failure.
    pub fn play(&mut self) -> bool {
        if self.loaded_path.is_none() {
            return false;
        }
        // A decoded EOF or a playhead near the end can still leave unheard insert latency or tail.
        // Only the callback's completed drain or a seek to the end means a new play should start over.
        if let Some(seconds) = self.shared.restart_seconds() {
            self.seek(seconds);
        }
        self.shared.playing.store(true, Ordering::Relaxed);
        true
    }

    /// Pauses playback at the current position.
    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
    }

    /// Moves playback to the given time in seconds, stopping at the end of the file.
    pub fn seek(&mut self, seconds: f64) {
        if self.loaded_path.is_none() || !seconds.is_finite() {
            return;
        }
        let seconds = self
            .playhead()
            .duration_seconds()
            .map_or(seconds, |duration| seconds.clamp(0.0, duration));
        self.requested_seconds = seconds;
        let generation = self.shared.begin_seek(seconds);
        let _ = self.commands.send(Command::Seek { seconds, generation });
    }

    /// Returns the most recently loaded file.
    pub fn loaded_path(&self) -> Option<&Path> {
        self.loaded_path.as_deref()
    }

    /// Returns a handle for reading the playhead.
    pub fn playhead(&self) -> PlayheadHandle {
        PlayheadHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Returns where the loaded file is, or `None` when nothing is loaded.
    pub fn resume_point(&self) -> Option<ResumePoint> {
        let is_open = self.shared.source_rate.load(Ordering::Relaxed) > 0;
        Some(ResumePoint {
            path: self.loaded_path.clone()?,
            seconds: if is_open {
                self.shared.position_seconds()
            } else {
                self.requested_seconds
            },
            playing: self.shared.playing.load(Ordering::Relaxed),
        })
    }

    /// Loads the file of a resume point at its position, and returns true when it plays on.
    pub fn resume(&mut self, point: &ResumePoint) -> bool {
        self.load(&point.path, point.seconds, point.playing);
        point.playing
    }

    /// Makes a new load current, forgets the properties of the previous file, and returns the load's generation.
    fn clear(&self, play: bool) -> u32 {
        let generation = self.shared.advance_generation();
        self.shared.load_generation.store(generation, Ordering::Release);
        self.shared.source_rate.store(0, Ordering::Relaxed);
        self.shared.source_frames.store(0, Ordering::Relaxed);
        self.shared.position.store(0, Ordering::Relaxed);
        self.shared.ended.store(false, Ordering::Relaxed);
        self.shared.playing.store(play, Ordering::Relaxed);
        generation
    }
}

#[cfg(test)]
mod test_resume {
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use crossbeam_channel::{Receiver, unbounded};
    use rtrb::RingBuffer;

    use super::*;
    use crate::PlayerEvent;
    use crate::engine::run_decode_thread;
    use crate::output::OutputRenderer;
    use crate::output::insert::DeviceFormat;
    use crate::preview_insert::insert_channel;

    /// Longest time a test waits for the decode thread.
    const TIMEOUT: Duration = Duration::from_secs(10);

    /// Device frames of one callback.
    const CALLBACK_FRAMES: usize = 256;

    /// A player without an output stream, whose callbacks the test makes.
    struct Output {
        transport: Transport,
        events: Receiver<PlayerEvent>,
        renderer: OutputRenderer,
        thread: JoinHandle<()>,
    }

    impl Output {
        /// Starts a decode thread for an output rate.
        fn start(rate: u32) -> Self {
            let shared = Arc::new(SharedState::new());
            let (producer, consumer) = RingBuffer::new(4096);
            let (_control, insert) = insert_channel(Arc::clone(&shared));
            let (commands, command_receiver) = unbounded();
            let (event_sender, events) = unbounded();
            let thread_shared = Arc::clone(&shared);
            let thread = std::thread::spawn(move || {
                run_decode_thread(producer, &command_receiver, &event_sender, &thread_shared, rate);
            });
            let device = DeviceFormat { channels: 2, rate };
            Self {
                renderer: OutputRenderer::new(Arc::clone(&shared), consumer, device, insert),
                transport: Transport::new(shared, commands),
                events,
                thread,
            }
        }

        /// Makes callbacks until the playhead has reached a time.
        fn render_until(&mut self, seconds: f64) {
            let deadline = Instant::now() + TIMEOUT;
            let mut output = [0.0_f32; CALLBACK_FRAMES * 2];
            loop {
                if self.transport.playhead().position_seconds() >= seconds {
                    return;
                }
                assert!(Instant::now() < deadline, "playback did not reach {seconds} seconds");
                self.renderer.render(&mut output, |sample| sample);
                std::thread::sleep(Duration::from_micros(200));
            }
        }

        /// Waits until the file is open and returns its playhead, which the decode thread publishes after the event.
        fn loaded_seconds(&self) -> f64 {
            let event = self.events.recv_timeout(TIMEOUT).expect("the file opens");
            assert!(matches!(event, PlayerEvent::Loaded { .. }), "{event:?}");
            let deadline = Instant::now() + TIMEOUT;
            loop {
                let seconds = self.transport.playhead().position_seconds();
                if seconds > 0.0 {
                    return seconds;
                }
                assert!(Instant::now() < deadline, "the file did not open at a position");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// Ends the decode thread.
        fn finish(self) {
            drop(self.transport);
            self.thread.join().expect("the decode thread ends");
        }
    }

    #[test]
    fn another_output_continues_a_playing_file_at_its_position() {
        let path = test_fixtures::fixture("sine_stereo_44100_16.wav");
        let mut previous = Output::start(44_100);
        previous.transport.load(&path, 0.0, true);
        previous.render_until(0.3);
        let point = previous.transport.resume_point().expect("a loaded file");
        let position = previous.transport.playhead().position_seconds();
        previous.finish();

        let mut next = Output::start(48_000);
        assert!(
            next.transport.resume(&point),
            "playback goes on, so the new output opens its stream"
        );
        assert!(next.transport.playhead().is_playing());
        assert!((next.loaded_seconds() - position).abs() < 1e-4);
        next.render_until(position + 0.1);
        assert_eq!(next.transport.loaded_path(), Some(path.as_path()));
        next.finish();
    }

    #[test]
    fn another_output_keeps_a_paused_file_paused_and_the_target_of_a_loading_one() {
        let path = test_fixtures::fixture("sine_stereo_44100_16.wav");
        let shared = Arc::new(SharedState::new());
        let (commands, _receiver) = unbounded();
        let mut loading = Transport::new(shared, commands);
        assert_eq!(loading.resume_point(), None);
        loading.load(&path, 0.25, false);
        let point = loading.resume_point().expect("a loading file");

        let mut next = Output::start(44_100);
        assert!(!next.transport.resume(&point));
        assert!((next.loaded_seconds() - 0.25).abs() < 1e-4);
        assert!(!next.transport.playhead().is_playing());
        next.finish();
    }
}
