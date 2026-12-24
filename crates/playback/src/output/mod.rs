//! The realtime side of playback: shared state and the audio callback renderer.
//!
//! `SharedState` holds the atomics the GUI, the decode thread, and the audio callback communicate through.
//! `OutputRenderer` runs inside the cpal callback.
//! It never allocates, locks, or blocks:
//! it drops frames from older generations, writes the device channels,
//! and publishes the source position of the last played frame for the playhead.
//! Playback fades in when it starts and out when it is paused or stopped, so neither clicks.
//! While a preview insert is attached, playback goes through it instead, see `insert`,
//! and only then is the insert gain applied, before the insert.

pub mod insert;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use rtrb::Consumer;

use crate::pipeline::{Frame, source_frame};
use insert::{DeviceFormat, InsertRenderer, TransitionFade};

/// Generation value meaning that no file is loaded.
pub const NO_GENERATION: u32 = 0;

/// Bit pattern of a linear gain of 1.0 as an `f32`.
const UNITY_GAIN_BITS: u32 = 0x3F80_0000;

/// State shared between the GUI thread, the decode thread, and the audio callback.
#[derive(Debug)]
pub struct SharedState {
    /// Current load or seek. Frames of other generations are stale.
    pub generation: AtomicU32,
    /// Generation of the latest load. The decode thread skips older loads and does not publish their properties.
    pub load_generation: AtomicU32,
    /// Callback-requested generation to decode again from the audible position after an insert change.
    pub rebuffer_generation: AtomicU32,
    /// True while the user wants audio to play.
    pub playing: AtomicBool,
    /// Linear gain applied before the preview insert, stored as `f32` bits.
    pub insert_gain_bits: AtomicU32,
    /// Source position of the last played frame, or of the seek target until playback catches up.
    pub position: AtomicU64,
    /// Sample rate of the loaded file, 0 when nothing is loaded.
    pub source_rate: AtomicU32,
    /// Length of the loaded file in source frames, 0 when unknown.
    pub source_frames: AtomicU64,
    /// True when the loaded file has one channel,
    /// so the output of the preview insert is folded back to mono, the way processing writes the file.
    pub source_mono: AtomicBool,
    /// Generation whose decoding has reached the end of the file.
    pub finished_generation: AtomicU32,
    /// Set by the callback when playback ran to the end, cleared when read.
    pub ended: AtomicBool,
    /// Generation whose playback ran to the end, so playing again starts over.
    pub ended_generation: AtomicU32,
    /// Generation whose file could not be opened, seeked, or decoded, so playing again retries from the playhead.
    pub failed_generation: AtomicU32,
    /// Count of callbacks that ran out of buffered audio while playing.
    pub underruns: AtomicU64,
    /// Frames the last audio callback asked for, the device buffer size in practice, 0 before the first callback.
    pub callback_frames: AtomicU32,
    /// Number of insert changes the audio callback has made.
    pub insert_changes_applied: AtomicU64,
    /// Whether a reset insert is pre-rolled for its latency, so the output lines up with the playhead.
    pub latency_compensation: AtomicBool,
    /// Set by the callback when the insert produced output that is not finite, cleared when read.
    pub insert_failed: AtomicBool,
    /// Set by the stream error callback when the stream stopped for good, such as when its device went away,
    /// so the next play opens a new stream instead of reusing the dead one.
    pub stream_lost: AtomicBool,
}

/// Renders buffered frames into the device buffer inside the audio callback.
pub struct OutputRenderer {
    /// State shared with the player and the decode thread.
    shared: Arc<SharedState>,
    /// Frames that the decode thread has prepared.
    consumer: Consumer<Frame>,
    /// Channel count and sample rate of the device buffer.
    device: DeviceFormat,
    /// Renders through the preview insert while there is one.
    insert: InsertRenderer,
    /// Where playback without an insert is.
    direct: DirectPlayback,
}

/// The state of playback without an insert between callbacks.
#[derive(Debug, Default)]
struct DirectPlayback {
    /// True from the start of playback until it has faded out, reached the end, or gone through an insert.
    active: bool,
    /// Generation of the frames being played, which a stop that moves the playhead still fades out.
    generation: u32,
    /// The fade-in after a start or a seek, and the fade-out while pausing or stopping.
    fade: TransitionFade,
}

impl SharedState {
    /// Creates the state for an idle player with unity gain.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            generation: AtomicU32::new(NO_GENERATION),
            load_generation: AtomicU32::new(NO_GENERATION),
            rebuffer_generation: AtomicU32::new(NO_GENERATION),
            playing: AtomicBool::new(false),
            insert_gain_bits: AtomicU32::new(UNITY_GAIN_BITS),
            position: AtomicU64::new(0),
            source_rate: AtomicU32::new(0),
            source_frames: AtomicU64::new(0),
            source_mono: AtomicBool::new(false),
            finished_generation: AtomicU32::new(NO_GENERATION),
            ended: AtomicBool::new(false),
            ended_generation: AtomicU32::new(NO_GENERATION),
            failed_generation: AtomicU32::new(NO_GENERATION),
            callback_frames: AtomicU32::new(0),
            underruns: AtomicU64::new(0),
            insert_changes_applied: AtomicU64::new(0),
            latency_compensation: AtomicBool::new(true),
            insert_failed: AtomicBool::new(false),
            stream_lost: AtomicBool::new(false),
        }
    }

    /// Advances the shared generation without colliding with callback-requested rebuffering.
    pub fn advance_generation(&self) -> u32 {
        let previous = self
            .generation
            .try_update(Ordering::AcqRel, Ordering::Acquire, |generation| {
                Some(generation.wrapping_add(1).max(1))
            })
            .expect("generation updates always succeed");
        previous.wrapping_add(1).max(1)
    }

    /// Makes a seek the current generation with its target as the playhead, and returns the generation.
    /// A target at the end of the file stops playback there.
    pub fn begin_seek(&self, seconds: f64) -> u32 {
        let generation = self.advance_generation();
        let target = source_frame(seconds, self.source_rate.load(Ordering::Relaxed));
        let end = match self.source_frames.load(Ordering::Relaxed) {
            0 => u64::MAX,
            frames => frames,
        };
        self.position.store(target.min(end), Ordering::Relaxed);
        self.ended.store(false, Ordering::Relaxed);
        if target >= end {
            self.stop_at_end(generation);
        }
        generation
    }

    /// Returns where the next play has to seek first, or `None` when it continues from the buffered audio.
    /// A generation that ran to the end starts over, and one that failed is tried again from the playhead.
    pub fn restart_seconds(&self) -> Option<f64> {
        let generation = self.generation.load(Ordering::Acquire);
        if self.ended_generation.load(Ordering::Acquire) == generation {
            Some(0.0)
        } else if self.failed_generation.load(Ordering::Acquire) == generation {
            Some(self.position_seconds())
        } else {
            None
        }
    }

    /// Returns the playhead position in seconds, 0 when nothing is loaded.
    pub fn position_seconds(&self) -> f64 {
        let rate = self.source_rate.load(Ordering::Relaxed);
        if rate == 0 {
            return 0.0;
        }
        self.position.load(Ordering::Relaxed) as f64 / f64::from(rate)
    }

    /// Finishes a generation that starts at the end of the file.
    /// Playback stops without the event of a natural end, so a seek to the end never continues with the next file.
    pub fn stop_at_end(&self, generation: u32) {
        self.ended_generation.store(generation, Ordering::Release);
        self.stop_generation(generation);
    }

    /// Finishes a generation whose file could not be opened, seeked, or decoded.
    pub fn stop_after_failure(&self, generation: u32) {
        self.failed_generation.store(generation, Ordering::Release);
        self.stop_generation(generation);
    }

    /// Returns the linear gain applied before the preview insert.
    #[must_use]
    pub fn insert_gain(&self) -> f32 {
        f32::from_bits(self.insert_gain_bits.load(Ordering::Relaxed))
    }

    /// Stops playback of a generation that gets no more frames, unless a newer one is current.
    fn stop_generation(&self, generation: u32) {
        if self.generation.load(Ordering::Acquire) == generation {
            self.playing.store(false, Ordering::Relaxed);
        }
        self.finished_generation.store(generation, Ordering::Release);
    }
}

impl Default for SharedState {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputRenderer {
    /// Creates a renderer for a device format, receiving preview inserts through `insert`.
    #[must_use]
    pub fn new(
        shared: Arc<SharedState>,
        consumer: Consumer<Frame>,
        device: DeviceFormat,
        insert: InsertRenderer,
    ) -> Self {
        Self {
            shared,
            consumer,
            device,
            insert,
            direct: DirectPlayback::default(),
        }
    }

    /// Makes the insert changes the player sent, without rendering.
    pub fn apply_insert_changes(&mut self) {
        self.insert.apply_changes(&self.shared);
    }

    /// Fills an interleaved device buffer, converting each sample with `convert`.
    /// Outputs silence while paused, before the first frame of the current generation arrives, and after the end.
    /// It is silent and holds the playhead while an insert is being replaced too, so no frame is heard without it.
    /// Stale frames are dropped while paused too, so a paused seek leaves room for the new position.
    #[cfg_attr(audiobatch_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn render<T: Copy>(&mut self, output: &mut [T], convert: impl Fn(f32) -> T) {
        let channels = self.device.channels.max(1);
        self.shared.callback_frames.store(
            u32::try_from(output.len() / channels).unwrap_or(u32::MAX),
            Ordering::Relaxed,
        );
        self.insert.apply_changes(&self.shared);
        if self.insert.has_insert() {
            self.direct.active = false;
            self.insert
                .render(&mut self.consumer, &self.shared, output, self.device, &convert);
            return;
        }

        let generation = self.shared.generation.load(Ordering::Acquire);
        if self.insert.is_suspended() {
            self.direct.active = false;
            drop_stale_frames(&mut self.consumer, generation);
            output.fill(convert(0.0));
            return;
        }
        let playing = self.shared.playing.load(Ordering::Relaxed);
        self.direct.follow_transport(playing, generation);
        let mut last_position = None;
        let mut ran_out = false;
        for device_frame in output.chunks_mut(channels) {
            let frame = if playing {
                pop_current_frame(&mut self.consumer, generation)
            } else if self.direct.active {
                pop_fading_frame(&mut self.consumer, self.direct.generation)
            } else {
                None
            };
            let (left, right) = if let Some(frame) = frame {
                last_position = Some(frame.position + 1);
                let gain = self.direct.fade.next_gain();
                if self.direct.fade.has_stopped() {
                    self.direct.active = false;
                }
                (frame.left * gain, frame.right * gain)
            } else {
                ran_out = true;
                (0.0, 0.0)
            };
            write_frame(device_frame, left, right, &convert);
        }

        if let Some(position) = last_position
            && self.direct.generation == generation
        {
            self.shared.position.store(position, Ordering::Relaxed);
        }
        if !playing {
            if ran_out {
                self.direct.active = false;
            }
            if !self.direct.active {
                drop_stale_frames(&mut self.consumer, generation);
            }
        } else if ran_out {
            if self.shared.finished_generation.load(Ordering::Acquire) == generation && generation != NO_GENERATION {
                self.direct.active = false;
                self.shared.playing.store(false, Ordering::Relaxed);
                self.shared.ended_generation.store(generation, Ordering::Release);
                self.shared.ended.store(true, Ordering::Release);
            } else {
                self.shared.underruns.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl DirectPlayback {
    /// Follows the player's transport.
    /// Playing fades in after a start or a seek, and a pause or a stop fades out what was playing.
    fn follow_transport(&mut self, playing: bool, generation: u32) {
        if !playing {
            self.fade.stop();
        } else if !self.active || self.generation != generation || self.fade.is_stopping() {
            *self = Self {
                active: true,
                generation,
                fade: TransitionFade::default(),
            };
        }
    }
}

/// Pops the next frame of the current generation, discarding stale frames on the way.
fn pop_current_frame(consumer: &mut Consumer<Frame>, generation: u32) -> Option<Frame> {
    while let Ok(frame) = consumer.pop() {
        if frame.generation == generation {
            return Some(frame);
        }
    }
    None
}

/// Pops the next frame while it is of the generation that is fading out, leaving the frames after a seek in place.
fn pop_fading_frame(consumer: &mut Consumer<Frame>, generation: u32) -> Option<Frame> {
    let is_fading = consumer.peek().is_ok_and(|frame| frame.generation == generation);
    if is_fading { consumer.pop().ok() } else { None }
}

/// Drops the frames of older generations at the front of the buffer without consuming current ones.
fn drop_stale_frames(consumer: &mut Consumer<Frame>, generation: u32) {
    while consumer.peek().is_ok_and(|frame| frame.generation != generation) {
        let _ = consumer.pop();
    }
}

/// Writes one stereo frame to a device frame of any channel count.
/// Mono devices get the average, and channels past the first two stay silent.
fn write_frame<T: Copy>(device_frame: &mut [T], left: f32, right: f32, convert: &impl Fn(f32) -> T) {
    match device_frame {
        [mono] => *mono = convert(f32::midpoint(left, right)),
        [first, second, rest @ ..] => {
            *first = convert(left);
            *second = convert(right);
            for sample in rest {
                *sample = convert(0.0);
            }
        }
        [] => {}
    }
}

#[cfg(test)]
mod test_output_renderer {
    use super::*;

    #[cfg(audiobatch_rtsan)]
    use std::thread;

    use rtrb::RingBuffer;

    use super::insert::TRANSITION_FRAMES;
    use crate::preview_insert::insert_channel;

    /// Returns a stereo frame with the value on both channels.
    fn frame(generation: u32, position: u64, value: f32) -> Frame {
        Frame {
            generation,
            position,
            left: value,
            right: -value,
        }
    }

    /// Callback renderer and the control-side state used to drive it without hardware.
    struct RendererFixture {
        renderer: OutputRenderer,
        shared: Arc<SharedState>,
    }

    /// Creates a renderer for a device with the channel count, with the frames queued, and its shared state.
    fn renderer(frames: &[Frame], channels: usize) -> RendererFixture {
        let (mut producer, consumer) = RingBuffer::new(frames.len().max(64));
        for &value in frames {
            producer.push(value).expect("capacity");
        }
        let shared = Arc::new(SharedState::new());
        let (_control, insert) = insert_channel(Arc::clone(&shared));
        let device = DeviceFormat { channels, rate: 48_000 };
        RendererFixture {
            renderer: OutputRenderer::new(Arc::clone(&shared), consumer, device, insert),
            shared,
        }
    }

    /// Invokes the marked renderer with controller-owned output on a fresh callback thread in sanitizer builds.
    fn render_output(renderer: &mut OutputRenderer, output: &mut [f32]) {
        #[cfg(audiobatch_rtsan)]
        thread::scope(|scope| {
            scope
                .spawn(|| renderer.render(output, |sample| sample))
                .join()
                .expect("cold callback completes");
        });
        #[cfg(not(audiobatch_rtsan))]
        renderer.render(output, |sample| sample);
    }

    #[test]
    fn paused_output_is_silent() {
        let RendererFixture { mut renderer, shared } = renderer(&[frame(1, 0, 0.5)], 2);
        shared.generation.store(1, Ordering::Relaxed);
        let mut output = [1.0_f32; 4];
        render_output(&mut renderer, &mut output);
        assert_eq!(output, [0.0; 4]);
    }

    #[test]
    fn stale_frames_are_skipped_and_the_insert_gain_is_left_to_the_insert() {
        let RendererFixture { mut renderer, shared } =
            renderer(&[frame(1, 0, 0.9), frame(2, 100, 0.5), frame(2, 101, 0.25)], 2);
        shared.generation.store(2, Ordering::Relaxed);
        shared.playing.store(true, Ordering::Relaxed);
        shared.insert_gain_bits.store(0.5_f32.to_bits(), Ordering::Relaxed);
        let mut output = [0.0_f32; 4];
        render_output(&mut renderer, &mut output);
        let gains = [1.0, 2.0].map(|frame| frame / TRANSITION_FRAMES as f32);
        assert_eq!(
            output,
            [0.5 * gains[0], -0.5 * gains[0], 0.25 * gains[1], -0.25 * gains[1]]
        );
        assert_eq!(shared.position.load(Ordering::Relaxed), 102);
    }

    #[test]
    fn direct_playback_fades_when_it_starts_pauses_and_stops() {
        const LEVEL: f32 = 0.5;
        // The step of a linear ramp over the transition, with room for rounding.
        const LARGEST_STEP: f32 = LEVEL / TRANSITION_FRAMES as f32 + 1e-6;
        // Blocks that end inside a fade, at its end, and past it.
        for block in [50, TRANSITION_FRAMES, 200] {
            for stops in [false, true] {
                let queued: Vec<_> = (0..1000).map(|position| frame(1, position, LEVEL)).collect();
                let RendererFixture { mut renderer, shared } = renderer(&queued, 2);
                shared.generation.store(1, Ordering::Relaxed);
                shared.playing.store(true, Ordering::Relaxed);
                let mut heard = vec![0.0];
                let mut output = vec![0.0_f32; block * 2];
                let mut render = |callbacks: usize| {
                    for _ in 0..callbacks {
                        render_output(&mut renderer, &mut output);
                        heard.extend(output.iter().step_by(2));
                    }
                };
                render(2);
                shared.playing.store(false, Ordering::Relaxed);
                if stops {
                    shared.begin_seek(0.0);
                }
                render(3);
                let context = format!("block {block}, stops: {stops}");
                let largest = heard
                    .windows(2)
                    .map(|pair| (pair[1] - pair[0]).abs())
                    .fold(0.0, f32::max);
                assert!(largest <= LARGEST_STEP, "{context}: a step of {largest}");
                assert!(
                    (heard.iter().copied().fold(0.0, f32::max) - LEVEL).abs() < 1e-6,
                    "{context}"
                );
                assert!(
                    heard.last().is_some_and(|sample| sample.abs() < f32::EPSILON),
                    "{context}"
                );
                let audible = if stops { 0 } else { 2 * block + TRANSITION_FRAMES };
                assert_eq!(shared.position.load(Ordering::Relaxed), audible as u64, "{context}");
                assert!(!shared.ended.load(Ordering::Relaxed), "{context}");
            }
        }
    }

    #[test]
    fn end_of_file_stops_playback() {
        let RendererFixture { mut renderer, shared } = renderer(&[frame(3, 0, 0.5)], 2);
        shared.generation.store(3, Ordering::Relaxed);
        shared.finished_generation.store(3, Ordering::Relaxed);
        shared.playing.store(true, Ordering::Relaxed);
        let mut output = [0.0_f32; 4];
        render_output(&mut renderer, &mut output);
        assert!(!shared.playing.load(Ordering::Relaxed));
        assert!(shared.ended.load(Ordering::Relaxed));
        assert_eq!(shared.ended_generation.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn paused_output_drops_stale_frames_and_keeps_current_ones() {
        let RendererFixture { mut renderer, shared } =
            renderer(&[frame(1, 0, 0.9), frame(1, 1, 0.9), frame(2, 50, 0.5)], 2);
        shared.generation.store(2, Ordering::Relaxed);
        let mut output = [0.0_f32; 2];
        render_output(&mut renderer, &mut output);
        assert_eq!(output, [0.0; 2]);
        assert_eq!(renderer.consumer.slots(), 1);
        shared.playing.store(true, Ordering::Relaxed);
        render_output(&mut renderer, &mut output);
        let first = 0.5 / TRANSITION_FRAMES as f32;
        assert_eq!(output, [first, -first]);
    }

    #[test]
    fn empty_buffer_before_the_end_counts_an_underrun() {
        let RendererFixture { mut renderer, shared } = renderer(&[], 2);
        shared.generation.store(1, Ordering::Relaxed);
        shared.playing.store(true, Ordering::Relaxed);
        let mut output = [0.0_f32; 4];
        render_output(&mut renderer, &mut output);
        assert!(shared.playing.load(Ordering::Relaxed));
        assert_eq!(shared.underruns.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_seek_moves_the_playhead_and_stops_only_at_the_end() {
        let shared = SharedState::new();
        shared.source_rate.store(44_100, Ordering::Relaxed);
        shared.source_frames.store(44_100, Ordering::Relaxed);
        shared.playing.store(true, Ordering::Relaxed);
        assert_eq!(shared.begin_seek(0.25), 1);
        assert_eq!(shared.position.load(Ordering::Relaxed), 11_025);
        assert!(shared.playing.load(Ordering::Relaxed));
        assert_eq!(shared.restart_seconds(), None);

        assert_eq!(shared.begin_seek(1.0), 2);
        assert_eq!(shared.position.load(Ordering::Relaxed), 44_100);
        assert!(!shared.playing.load(Ordering::Relaxed));
        assert!(!shared.ended.load(Ordering::Relaxed), "a seek is not a natural end");
        assert_eq!(shared.restart_seconds(), Some(0.0));
    }

    #[test]
    fn a_failure_stops_only_its_own_generation_and_is_retried_from_the_playhead() {
        let shared = SharedState::new();
        shared.source_rate.store(44_100, Ordering::Relaxed);
        shared.source_frames.store(44_100, Ordering::Relaxed);
        shared.playing.store(true, Ordering::Relaxed);
        let failed = shared.begin_seek(0.5);
        let newer = shared.begin_seek(0.25);
        shared.stop_after_failure(failed);
        assert!(shared.playing.load(Ordering::Relaxed));
        assert_eq!(shared.restart_seconds(), None);
        shared.stop_after_failure(newer);
        assert!(!shared.playing.load(Ordering::Relaxed));
        assert_eq!(shared.restart_seconds(), Some(0.25));
    }

    #[test]
    fn new_state_has_unity_gain() {
        assert_eq!(UNITY_GAIN_BITS, 1.0_f32.to_bits());
        assert!((SharedState::new().insert_gain() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn device_channel_counts_are_mapped() {
        let mut mono = [0.0_f32; 1];
        write_frame(&mut mono, 0.5, 0.25, &|sample| sample);
        assert!((mono[0] - 0.375).abs() < f32::EPSILON);
        let mut surround = [1.0_f32; 4];
        write_frame(&mut surround, 0.5, 0.25, &|sample| sample);
        assert_eq!(surround, [0.5, 0.25, 0.0, 0.0]);
    }
}
