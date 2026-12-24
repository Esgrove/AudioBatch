//! Playback through a preview insert inside the audio callback.
//!
//! Frames are pulled from the ring buffer into preallocated stereo blocks,
//! the gain is applied, and the insert processes blocks no longer than it accepts.
//! Each start, seek, and insert change resets the insert.
//! Pausing preserves its buffered input, so resuming cannot skip frames that have not been heard.
//! With latency compensation on, the reset is followed by a silent pre-roll of the insert's latency,
//! while the playhead stays still, so what is heard lines up with the waveform.
//! The first frames after a reset fade in, and a pause fades out, so neither clicks.
//! At the end of the file, silence is fed through the insert for its latency and tail
//! while the playhead holds at the end, so delayed audio and decaying tails are heard to the end.
//! Output that is not finite stops playback, and the player reports it.

use std::sync::atomic::Ordering;

use rtrb::{Consumer, Producer};

use super::{NO_GENERATION, SharedState, drop_stale_frames, pop_current_frame, write_frame};
use crate::pipeline::Frame;
use crate::preview_insert::{InsertChange, PreviewInsert};

/// Length of the fade after a reset and of the fade when pausing, in frames.
pub const TRANSITION_FRAMES: usize = 64;

/// Duration of the linear ramp applied to live wet custom-gain changes, matching the C++ preview source.
const GAIN_RAMP_SECONDS: f32 = 0.005;

/// Most frames the insert processes in one call, whatever it accepts. The blocks are allocated up front.
const SCRATCH_FRAMES: usize = 4096;

/// The channel count and the sample rate of the output device.
#[derive(Debug, Clone, Copy)]
pub struct DeviceFormat {
    /// Interleaved channels per device frame.
    pub channels: usize,
    /// Frames per second.
    pub rate: u32,
}

/// The audio callback's side of the insert queues, and the playback through the current insert.
pub struct InsertRenderer {
    /// Receives each insert together with its tail storage.
    commands: Consumer<InsertChange>,
    /// Hands replaced inserts and their tail storage back to the player.
    retired: Producer<InsertChange>,
    /// The current insert change, including an explicit removal.
    insert: Option<InsertChange>,
    /// Left channel block.
    left: Vec<f32>,
    /// Right channel block.
    right: Vec<f32>,
    /// Where playback through the insert is.
    playback: InsertPlayback,
}

/// The fades of audible playback, so neither its start nor its end clicks.
/// It starts at the beginning of the fade-in.
#[derive(Debug, Default)]
pub struct TransitionFade {
    /// Frames of the fade-in already output.
    faded_in: usize,
    /// Frames of the fade-out still to output, while stopping.
    fade_out: Option<usize>,
}

/// The state of playback through the insert between callbacks.
#[derive(Debug, Default)]
struct InsertPlayback {
    /// True from a reset until playback stops, ends, or fails.
    active: bool,
    /// True while processing is suspended by a pause, with its buffered audio preserved.
    paused: bool,
    /// Generation the insert was last reset for.
    generation: u32,
    /// Set when the insert changed, so the next playing callback resets it.
    needs_reset: bool,
    /// Latency used for the last reset, so a changed latency triggers audible-position rebuffering.
    latency: usize,
    /// Compensation mode used for the last reset.
    compensate: bool,
    /// Frames of the silent pre-roll still to process.
    pre_roll: usize,
    /// The fade-in after a reset or a resume, and the fade-out while pausing.
    fade: TransitionFade,
    /// Frames of silence still to feed through after the end of the file, while draining.
    drain: Option<usize>,
    /// Source position of the first frame pulled after the reset.
    start_position: Option<u64>,
    /// Source position after the last frame pulled.
    end_position: u64,
    /// Frames output since the reset, after the pre-roll.
    emitted: u64,
    /// Current linear gain applied to pulled frames.
    current_gain: f32,
    /// Target linear gain of an active ramp.
    target_gain: f32,
    /// Per-frame linear gain step while ramping.
    gain_step: f32,
    /// Frames remaining in the current gain ramp.
    gain_ramp_remaining: usize,
}

impl InsertRenderer {
    /// Creates the audio callback's side of the insert queues, with blocks allocated for the largest insert block.
    pub(crate) fn new(commands: Consumer<InsertChange>, retired: Producer<InsertChange>) -> Self {
        Self {
            commands,
            retired,
            insert: None,
            left: vec![0.0; SCRATCH_FRAMES],
            right: vec![0.0; SCRATCH_FRAMES],
            playback: InsertPlayback::default(),
        }
    }

    /// Returns true when an insert is attached.
    pub fn has_insert(&self) -> bool {
        self.insert.as_ref().is_some_and(|change| change.insert.is_some())
    }

    /// Returns true while the output waits for the next insert.
    pub fn is_suspended(&self) -> bool {
        self.insert.as_ref().is_some_and(|change| change.suspended)
    }

    /// Makes the insert changes pending at entry, leaving later commands for the next callback.
    /// A change is only made while the retire queue has room for the insert it replaces,
    /// so an insert is never dropped on the audio thread.
    pub fn apply_changes(&mut self, shared: &SharedState) {
        let mut changed = false;
        let pending = self.commands.slots();
        for _ in 0..pending {
            if self.retired.slots() == 0 {
                break;
            }
            let Ok(next) = self.commands.pop() else {
                break;
            };
            if let Some(replaced) = self.insert.replace(next) {
                let _ = self.retired.push(replaced);
            }
            changed = true;
            shared.insert_changes_applied.fetch_add(1, Ordering::Release);
        }
        let configuration_changed = self
            .insert
            .as_ref()
            .and_then(|change| change.insert.as_ref())
            .is_some_and(|insert| {
                self.playback.latency != insert.latency_frames()
                    || self.playback.compensate != shared.latency_compensation.load(Ordering::Relaxed)
            });
        if changed || configuration_changed {
            self.playback.invalidate(shared);
        }
    }

    /// Fills an interleaved device buffer through the insert, converting each sample with `convert`.
    pub fn render<T: Copy>(
        &mut self,
        frames: &mut Consumer<Frame>,
        shared: &SharedState,
        output: &mut [T],
        device: DeviceFormat,
        convert: &impl Fn(f32) -> T,
    ) {
        for sample in output.iter_mut() {
            *sample = convert(0.0);
        }
        let Some(change) = &mut self.insert else {
            return;
        };
        let Some(insert) = change.insert.as_deref_mut() else {
            return;
        };
        let playback = &mut self.playback;
        let generation = shared.generation.load(Ordering::Acquire);
        if generation == NO_GENERATION {
            playback.active = false;
            return;
        }
        playback.follow_transport(insert, shared, frames, generation, device.rate);
        if !playback.active {
            drop_stale_frames(frames, generation);
            return;
        }

        let channels = device.channels.max(1);
        let total = output.len() / channels;
        let block_limit = insert.max_block_frames().clamp(1, SCRATCH_FRAMES);
        playback.update_gain_target(shared.insert_gain(), device.rate);
        let source_mono = shared.source_mono.load(Ordering::Relaxed);
        let mut offset = 0;
        let mut underrun = false;
        while offset < total && playback.active {
            let mut length = (total - offset).min(block_limit);
            if playback.pre_roll > 0 {
                length = length.min(playback.pre_roll);
            }
            if let Some(remaining) = playback.fade.fade_out {
                length = length.min(remaining);
            }
            let (Some(left), Some(right)) = (self.left.get_mut(..length), self.right.get_mut(..length)) else {
                break;
            };
            left.fill(0.0);
            right.fill(0.0);
            if let Some(remaining) = playback.drain {
                length = length.min(remaining);
                playback.drain = Some(remaining - length);
            } else {
                let pulled = playback.pull(frames, generation, left, right);
                if pulled < length {
                    if shared.finished_generation.load(Ordering::Acquire) == generation {
                        let drain = insert
                            .latency_frames()
                            .saturating_add(change.tail.load(Ordering::Relaxed));
                        let silence = (length - pulled).min(drain);
                        length = pulled + silence;
                        playback.drain = Some(drain - silence);
                    } else {
                        length = pulled;
                        underrun = true;
                    }
                }
            }
            let (Some(left), Some(right)) = (left.get_mut(..length), right.get_mut(..length)) else {
                break;
            };
            if length > 0 && !insert.process(left, right) {
                playback.fail(shared);
                for sample in output.iter_mut() {
                    *sample = convert(0.0);
                }
                return;
            }
            if source_mono {
                fold_to_mono(left, right);
            }
            if playback.pre_roll > 0 {
                playback.pre_roll -= length;
            } else if let Some(device_frames) = output.get_mut(offset * channels..(offset + length) * channels) {
                playback.write(device_frames, channels, left, right, convert);
            }
            offset += length;
            if playback.drain == Some(0) {
                if !playback.fade.is_stopping() {
                    playback.end(shared, generation);
                    return;
                }
                // A pause or stop whose fade reaches the end is not a natural end,
                // so it must not advance to the next file.
                // Resuming finds the drained input and ends then.
                playback.active = false;
                playback.paused = true;
                break;
            }
            if playback.fade.has_stopped() {
                playback.active = false;
                playback.paused = true;
            }
            if underrun || length == 0 {
                break;
            }
        }
        playback.publish_position(shared, device.rate);
        if underrun {
            shared.underruns.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl TransitionFade {
    /// Starts the fade-out, unless it has already started.
    pub fn stop(&mut self) {
        self.fade_out.get_or_insert(TRANSITION_FRAMES);
    }

    /// Returns true from the start of the fade-out.
    pub const fn is_stopping(&self) -> bool {
        self.fade_out.is_some()
    }

    /// Returns true once the fade-out has been output.
    pub const fn has_stopped(&self) -> bool {
        matches!(self.fade_out, Some(0))
    }

    /// Returns the gain of the next output frame and advances the fades by it.
    pub fn next_gain(&mut self) -> f32 {
        let mut gain = 1.0;
        if self.faded_in < TRANSITION_FRAMES {
            self.faded_in += 1;
            gain *= self.faded_in as f32 / TRANSITION_FRAMES as f32;
        }
        if let Some(remaining) = self.fade_out.as_mut() {
            gain *= *remaining as f32 / TRANSITION_FRAMES as f32;
            *remaining = remaining.saturating_sub(1);
        }
        gain
    }
}

impl InsertPlayback {
    /// Invalidates processing state and requests fresh input from the audible cursor if input was consumed.
    /// Playback that ran to the end has no unheard input, and its generation stays so the next play starts over.
    /// Only the callback advances this generation, and the decoder reads the request without a callback-side lock.
    fn invalidate(&mut self, shared: &SharedState) {
        let has_ended = shared.ended_generation.load(Ordering::Acquire) == self.generation;
        if !self.needs_reset && self.start_position.is_some() && self.latency > 0 && !has_ended {
            let next = self.generation.wrapping_add(1).max(1);
            if shared
                .generation
                .compare_exchange(self.generation, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                shared.rebuffer_generation.store(next, Ordering::Release);
            }
        }
        self.needs_reset = true;
        self.active = false;
        self.paused = false;
    }

    /// Follows the player's transport.
    /// Playing after a stop, a seek, or an insert change resets the insert,
    /// once the first frame to play has been decoded and tells where that is.
    /// Resuming preserves buffered audio, including a partially completed pre-roll.
    /// A pause fades out, except during the pre-roll, where nothing is heard yet, and after a seek.
    fn follow_transport(
        &mut self,
        insert: &mut dyn PreviewInsert,
        shared: &SharedState,
        frames: &mut Consumer<Frame>,
        generation: u32,
        device_rate: u32,
    ) {
        if shared.playing.load(Ordering::Relaxed) {
            if self.needs_reset || self.generation != generation || (!self.active && !self.paused) {
                let Some(position) = first_position(frames, shared, generation, device_rate) else {
                    self.active = false;
                    self.paused = false;
                    shared.underruns.fetch_add(1, Ordering::Relaxed);
                    return;
                };
                self.reset(
                    insert,
                    generation,
                    shared.latency_compensation.load(Ordering::Relaxed),
                    position,
                    shared.insert_gain(),
                );
            } else if !self.active || self.fade.is_stopping() {
                self.active = true;
                self.paused = false;
                self.fade = TransitionFade::default();
            }
        } else if self.active {
            if self.pre_roll > 0 || self.generation != generation {
                self.active = false;
                self.paused = true;
            } else {
                self.fade.stop();
            }
        }
    }

    /// Stops playback after the insert produced output that is not finite, for the player to report.
    fn fail(&mut self, shared: &SharedState) {
        self.active = false;
        shared.playing.store(false, Ordering::Relaxed);
        shared.insert_failed.store(true, Ordering::Release);
    }

    /// Ends playback after the latency and the tail were drained, with the playhead at the end.
    fn end(&mut self, shared: &SharedState, generation: u32) {
        self.active = false;
        if self.start_position.is_some() {
            shared.position.store(self.end_position, Ordering::Relaxed);
        }
        shared.playing.store(false, Ordering::Relaxed);
        shared.ended_generation.store(generation, Ordering::Release);
        shared.ended.store(true, Ordering::Release);
    }

    /// Resets the insert to start at `position` frames of the output rate,
    /// and starts playback through it for a generation with `initial_gain` applied immediately.
    fn reset(
        &mut self,
        insert: &mut dyn PreviewInsert,
        generation: u32,
        compensate: bool,
        position: u64,
        initial_gain: f32,
    ) {
        insert.reset(position);
        *self = Self {
            active: true,
            generation,
            latency: insert.latency_frames(),
            compensate,
            pre_roll: if compensate { insert.latency_frames() } else { 0 },
            current_gain: initial_gain,
            target_gain: initial_gain,
            ..Self::default()
        };
    }

    /// Starts or updates a 5 ms linear ramp when the shared insert gain changes during active playback.
    fn update_gain_target(&mut self, target_gain: f32, device_rate: u32) {
        if (target_gain - self.target_gain).abs() <= f32::EPSILON {
            return;
        }
        self.target_gain = target_gain;
        let ramp_frames = (GAIN_RAMP_SECONDS * device_rate as f32).round() as usize;
        if ramp_frames <= 1 {
            self.current_gain = target_gain;
            self.gain_step = 0.0;
            self.gain_ramp_remaining = 0;
        } else {
            self.gain_step = (target_gain - self.current_gain) / ramp_frames as f32;
            self.gain_ramp_remaining = ramp_frames;
        }
    }

    /// Pulls frames of the generation into the blocks with smoothed gain applied, and returns how many it pulled.
    fn pull(&mut self, frames: &mut Consumer<Frame>, generation: u32, left: &mut [f32], right: &mut [f32]) -> usize {
        let mut pulled = 0;
        for (left, right) in left.iter_mut().zip(right.iter_mut()) {
            let Some(frame) = pop_current_frame(frames, generation) else {
                break;
            };
            if self.gain_ramp_remaining > 0 {
                self.gain_ramp_remaining -= 1;
                if self.gain_ramp_remaining == 0 {
                    self.current_gain = self.target_gain;
                } else {
                    self.current_gain += self.gain_step;
                }
            }
            let gain = self.current_gain;
            *left = frame.left * gain;
            *right = frame.right * gain;
            self.start_position.get_or_insert(frame.position);
            self.end_position = frame.position.saturating_add(1);
            pulled += 1;
        }
        pulled
    }

    /// Writes processed frames to device frames, fading in after a reset and fading out while pausing.
    fn write<T: Copy>(
        &mut self,
        device_frames: &mut [T],
        channels: usize,
        left: &[f32],
        right: &[f32],
        convert: &impl Fn(f32) -> T,
    ) {
        for ((device_frame, &left), &right) in device_frames.chunks_mut(channels).zip(left).zip(right) {
            let gain = self.fade.next_gain();
            write_frame(device_frame, left * gain, right * gain, convert);
        }
        self.emitted += left.len() as u64;
    }

    /// Publishes the source position of the last frame output.
    /// Output frame `n` after the pre-roll is the input frame `n` after the reset,
    /// converted from device frames to source frames, and never past the last frame pulled.
    fn publish_position(&self, shared: &SharedState, device_rate: u32) {
        let source_rate = shared.source_rate.load(Ordering::Relaxed);
        if let (Some(start), true, true) = (
            self.start_position,
            self.emitted > 0,
            source_rate > 0 && device_rate > 0,
        ) {
            let audible = self
                .emitted
                .saturating_sub(if self.compensate { 0 } else { self.latency as u64 });
            let advanced = u64::try_from(u128::from(audible) * u128::from(source_rate) / u128::from(device_rate))
                .unwrap_or(u64::MAX);
            shared
                .position
                .store(start.saturating_add(advanced).min(self.end_position), Ordering::Relaxed);
        }
    }
}

/// Returns the position of the first frame to play in frames at the output rate, dropping stale frames before it.
/// It is `None` until the decode thread has delivered the frame, and the playhead when the file has none left.
/// The playhead of a loading file is unknown before that.
fn first_position(
    frames: &mut Consumer<Frame>,
    shared: &SharedState,
    generation: u32,
    device_rate: u32,
) -> Option<u64> {
    let has_finished = shared.finished_generation.load(Ordering::Acquire) == generation;
    drop_stale_frames(frames, generation);
    let position = match frames.peek() {
        Ok(frame) => frame.position,
        Err(_) if has_finished => shared.position.load(Ordering::Relaxed),
        Err(_) => return None,
    };
    let source_rate = shared.source_rate.load(Ordering::Relaxed);
    if source_rate == 0 {
        return Some(0);
    }
    Some((position as f64 * f64::from(device_rate) / f64::from(source_rate)).round() as u64)
}

/// Replaces both channels with their average, the way processing writes the output of a mono file.
fn fold_to_mono(left: &mut [f32], right: &mut [f32]) {
    for (left, right) in left.iter_mut().zip(right.iter_mut()) {
        let average = f32::midpoint(*left, *right);
        *left = average;
        *right = average;
    }
}

#[cfg(test)]
mod test_insert_playback {
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
    use std::sync::{Arc, Barrier};
    use std::thread::{self, ThreadId};

    use rtrb::RingBuffer;

    use super::*;
    use crate::output::OutputRenderer;
    use crate::preview_insert::{InsertControl, insert_channel};

    /// Device rate and source rate of the tests, equal so device frames are source frames.
    const RATE: u32 = 48_000;

    /// Most frames the fake insert accepts, small so blocks are split.
    const FAKE_BLOCK_FRAMES: usize = 32;

    /// What a fake insert recorded, readable after it moved into the renderer.
    #[derive(Clone, Default)]
    struct Probe {
        processed: Arc<AtomicUsize>,
        resets: Arc<AtomicUsize>,
        /// Position of the latest reset, in frames at the output rate.
        reset_position: Arc<AtomicU64>,
        dropped: Arc<AtomicBool>,
        drop_count: Arc<AtomicUsize>,
        dropped_off_control_thread: Arc<AtomicBool>,
        latency: Arc<AtomicUsize>,
    }

    /// An insert that delays its input by its latency and scales it,
    /// and can output NaN or silence the right channel instead.
    struct FakeInsert {
        gain: f32,
        tail: usize,
        non_finite: bool,
        mutes_right: bool,
        delay_left: Vec<f32>,
        delay_right: Vec<f32>,
        index: usize,
        control_thread: ThreadId,
        probe: Probe,
    }

    /// A renderer with a ring buffer to fill and the player's side of the insert queues.
    struct Harness {
        renderer: OutputRenderer,
        shared: Arc<SharedState>,
        control: InsertControl,
        frames: Producer<Frame>,
    }

    /// Callback-owned fake insert with an independent control-side observation handle.
    struct ProbedInsert {
        insert: Box<FakeInsert>,
        probe: Probe,
    }

    impl FakeInsert {
        /// Creates a fake insert with the latency and tail in frames, and the probe that observes it.
        fn with_probe(latency: usize, tail: usize) -> ProbedInsert {
            let probe = Probe::default();
            probe.latency.store(latency, Ordering::Relaxed);
            let insert = Self {
                gain: 1.0,
                tail,
                non_finite: false,
                mutes_right: false,
                delay_left: vec![0.0; latency],
                delay_right: vec![0.0; latency],
                index: 0,
                control_thread: thread::current().id(),
                probe: probe.clone(),
            };
            ProbedInsert {
                insert: Box::new(insert),
                probe,
            }
        }
    }

    impl PreviewInsert for FakeInsert {
        fn max_block_frames(&self) -> usize {
            FAKE_BLOCK_FRAMES
        }

        fn latency_frames(&self) -> usize {
            self.probe.latency.load(Ordering::Relaxed)
        }

        fn tail_frames(&self) -> usize {
            self.tail
        }

        fn reset(&mut self, position_frames: u64) {
            self.delay_left.fill(0.0);
            self.delay_right.fill(0.0);
            self.index = 0;
            self.probe.reset_position.store(position_frames, Ordering::Relaxed);
            self.probe.resets.fetch_add(1, Ordering::Relaxed);
        }

        fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
            self.probe.processed.fetch_add(left.len(), Ordering::Relaxed);
            if self.non_finite {
                left.fill(f32::NAN);
                return false;
            }
            let latency = self.latency_frames();
            for (left, right) in left.iter_mut().zip(right.iter_mut()) {
                if let (Some(delayed_left), Some(delayed_right)) = (
                    self.delay_left.get_mut(self.index),
                    self.delay_right.get_mut(self.index),
                ) {
                    *left = std::mem::replace(delayed_left, *left);
                    *right = std::mem::replace(delayed_right, *right);
                    self.index = (self.index + 1) % latency;
                }
                *left *= self.gain;
                *right *= self.gain;
            }
            if self.mutes_right {
                right.fill(0.0);
            }
            true
        }
    }

    impl Drop for FakeInsert {
        fn drop(&mut self) {
            self.probe.dropped.store(true, Ordering::Relaxed);
            self.probe.drop_count.fetch_add(1, Ordering::Relaxed);
            if thread::current().id() != self.control_thread {
                self.probe.dropped_off_control_thread.store(true, Ordering::Relaxed);
            }
        }
    }

    impl Harness {
        /// Creates a playing harness for generation 1 with an insert attached.
        fn with_insert(insert: Box<FakeInsert>) -> Self {
            let shared = Arc::new(SharedState::new());
            shared.generation.store(1, Ordering::Relaxed);
            shared.playing.store(true, Ordering::Relaxed);
            shared.source_rate.store(RATE, Ordering::Relaxed);
            let (producer, consumer) = RingBuffer::new(4096);
            let (mut control, insert_renderer) = insert_channel(Arc::clone(&shared));
            control.set(Some(insert)).expect("room for the insert");
            let device = DeviceFormat {
                channels: 2,
                rate: RATE,
            };
            Self {
                renderer: OutputRenderer::new(Arc::clone(&shared), consumer, device, insert_renderer),
                shared,
                control,
                frames: producer,
            }
        }

        /// Queues frames of generation 1 at consecutive positions from `start`, with values from `value`.
        fn push(&mut self, start: u64, count: u64, value: impl Fn(u64) -> f32) {
            let generation = self.shared.generation.load(Ordering::Acquire);
            for position in start..start + count {
                let sample = value(position - start);
                let frame = Frame {
                    generation,
                    position,
                    left: sample,
                    right: sample,
                };
                self.frames.push(frame).expect("ring buffer capacity");
            }
        }

        /// Renders a number of device frames and returns the left channel.
        fn render(&mut self, frames: usize) -> Vec<f32> {
            let mut output = vec![1.0_f32; frames * 2];
            #[cfg(audiobatch_rtsan)]
            thread::scope(|scope| {
                scope
                    .spawn(|| self.renderer.render(&mut output, |sample| sample))
                    .join()
                    .expect("cold callback completes");
            });
            #[cfg(not(audiobatch_rtsan))]
            self.renderer.render(&mut output, |sample| sample);
            output.chunks(2).filter_map(|frame| frame.first().copied()).collect()
        }

        /// Runs one callback on a thread distinct from the controlling test thread.
        fn render_on_callback_thread(&mut self) {
            let mut output = [1.0_f32; 2];
            thread::scope(|scope| {
                scope
                    .spawn(|| self.renderer.render(&mut output, |sample| sample))
                    .join()
                    .expect("callback completes");
            });
        }

        fn position(&self) -> u64 {
            self.shared.position.load(Ordering::Relaxed)
        }

        fn is_playing(&self) -> bool {
            self.shared.playing.load(Ordering::Relaxed)
        }
    }

    /// Returns the gain of the fade-in at an output frame after a reset.
    fn fade_in(frame: usize) -> f32 {
        ((frame + 1) as f32 / TRANSITION_FRAMES as f32).min(1.0)
    }

    /// Returns a value that identifies a frame of input.
    fn ramp(index: u64) -> f32 {
        (index + 1) as f32 / 1000.0
    }

    /// Asserts that two samples are equal within rounding, naming the context in the failure.
    fn assert_close(actual: f32, expected: f32, context: &str) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "{context}: {actual} is not {expected}"
        );
    }

    /// Exercises the complete cold typed callback with each production sample conversion and fake insert.
    fn full_callback<T>()
    where
        T: cpal::SizedSample + cpal::FromSample<f32> + Send,
        f32: cpal::FromSample<T>,
    {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(0, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 64, |_| 0.5);
        let renderer = crate::RendererAccess::new(harness.renderer);
        let epoch = renderer.advance_epoch();
        let mut output = [T::from_sample(0.0); 128];
        thread::scope(|scope| {
            scope
                .spawn(|| crate::render_typed_callback(&renderer, epoch, &mut output))
                .join()
                .expect("callback completes");
        });
        assert!(
            output
                .iter()
                .any(|&sample| <f32 as cpal::Sample>::from_sample(sample).abs() > f32::EPSILON)
        );
        drop(renderer.renderer.retire());
    }

    #[test]
    fn rtsan_full_callback_clean_all_formats() {
        full_callback::<f32>();
        full_callback::<f64>();
        full_callback::<i16>();
        full_callback::<cpal::I24>();
        full_callback::<i32>();
        full_callback::<u16>();
    }

    /// Checks cold contention and idle output without relying on one device sample representation.
    fn callback_silence<T>(contended: bool)
    where
        T: cpal::SizedSample + cpal::FromSample<f32> + Send,
        f32: cpal::FromSample<T>,
    {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(0, 0);
        let harness = Harness::with_insert(insert);
        harness.shared.playing.store(false, Ordering::Relaxed);
        let renderer = crate::RendererAccess::new(harness.renderer);
        let epoch = renderer.advance_epoch();
        let mut output = [T::from_sample(0.5); 126];
        let mut callback = || {
            thread::scope(|scope| {
                scope
                    .spawn(|| crate::render_typed_callback(&renderer, epoch, &mut output))
                    .join()
                    .expect("cold silent callback");
            });
        };
        if contended {
            renderer.renderer.with_control(|_| callback());
        } else {
            callback();
        }
        assert!(
            output
                .iter()
                .all(|&sample| <f32 as cpal::Sample>::from_sample(sample).abs() < f32::EPSILON)
        );
        assert_eq!(harness.shared.position.load(Ordering::Relaxed), 0);
        drop(renderer.renderer.retire());
    }

    #[test]
    fn rtsan_full_callback_silence_all_formats() {
        for contended in [false, true] {
            callback_silence::<f32>(contended);
            callback_silence::<f64>(contended);
            callback_silence::<i16>(contended);
            callback_silence::<cpal::I24>(contended);
            callback_silence::<i32>(contended);
            callback_silence::<u16>(contended);
        }
    }

    #[test]
    fn rtsan_full_callback_contended_silence() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(0, 0);
        let harness = Harness::with_insert(insert);
        let renderer = crate::RendererAccess::new(harness.renderer);
        let epoch = renderer.advance_epoch();
        let mut output = [1.0_f32; 128];
        renderer.renderer.with_control(|_| {
            thread::scope(|scope| {
                scope
                    .spawn(|| crate::render_typed_callback(&renderer, epoch, &mut output))
                    .join()
                    .expect("callback does not wait");
            });
        });
        assert!(output.iter().all(|sample| sample.abs() < f32::EPSILON));
        drop(renderer.renderer.retire());
    }

    #[test]
    fn rtsan_full_callback_idle_and_retired_silence() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(0, 0);
        let harness = Harness::with_insert(insert);
        harness.shared.playing.store(false, Ordering::Relaxed);
        let renderer = crate::RendererAccess::new(harness.renderer);
        let epoch = renderer.advance_epoch();
        let mut output = [1.0_f32; 126];
        thread::scope(|scope| {
            scope
                .spawn(|| crate::render_typed_callback(&renderer, epoch, &mut output))
                .join()
                .expect("cold idle callback");
        });
        assert!(output.iter().all(|sample| sample.abs() < f32::EPSILON));
        drop(renderer.renderer.retire());
        output.fill(1.0);
        thread::scope(|scope| {
            scope
                .spawn(|| crate::render_typed_callback(&renderer, epoch, &mut output))
                .join()
                .expect("retired callback");
        });
        assert!(output.iter().all(|sample| sample.abs() < f32::EPSILON));
    }

    #[cfg(audiobatch_rtsan)]
    #[test]
    fn rtsan_renderer_retirement_and_tail_storage() {
        let ProbedInsert {
            insert: first,
            probe: first_probe,
        } = FakeInsert::with_probe(5, 10);
        let mut harness = Harness::with_insert(first);
        harness.push(0, 128, |_| 0.5);
        let mut output = [0.0_f32; 64];
        thread::scope(|scope| {
            scope
                .spawn(|| harness.renderer.render(&mut output, |sample| sample))
                .join()
                .expect("callback");
        });
        let first_tail = Arc::downgrade(&harness.renderer.insert.insert.as_ref().expect("insert").tail);
        let ProbedInsert {
            insert: second,
            probe: second_probe,
        } = FakeInsert::with_probe(0, 20);
        harness.control.set(Some(second)).expect("replacement");
        harness.control.set_tail(30);
        thread::scope(|scope| {
            scope
                .spawn(|| harness.renderer.render(&mut output, |sample| sample))
                .join()
                .expect("callback");
        });
        let second_tail = Arc::downgrade(&harness.renderer.insert.insert.as_ref().expect("insert").tail);
        harness.control.set(None).expect("removal");
        thread::scope(|scope| {
            scope
                .spawn(|| harness.renderer.render(&mut output, |sample| sample))
                .join()
                .expect("callback");
        });
        assert!(!first_probe.dropped.load(Ordering::Relaxed));
        assert!(!second_probe.dropped.load(Ordering::Relaxed));
        assert!(first_tail.upgrade().is_some());
        assert!(second_tail.upgrade().is_some());
        drop(harness.control.take_retired());
        assert!(first_tail.upgrade().is_none());
        assert!(second_tail.upgrade().is_none());
        for probe in [first_probe, second_probe] {
            assert_eq!(probe.drop_count.load(Ordering::Relaxed), 1);
            assert!(!probe.dropped_off_control_thread.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn compensation_discards_exactly_the_latency() {
        for latency in [0, 5, 131, 511] {
            let ProbedInsert { insert, .. } = FakeInsert::with_probe(latency, 0);
            let mut harness = Harness::with_insert(insert);
            harness.push(0, 1000, ramp);
            let output = harness.render(latency + 200);
            let (pre_roll, heard) = output.split_at(latency);
            assert!(
                pre_roll.iter().all(|&sample| sample == 0.0),
                "latency {latency}: pre-roll is silent"
            );
            for (index, &sample) in heard.iter().enumerate() {
                let expected = ramp(index as u64) * fade_in(index);
                assert_close(sample, expected, &format!("latency {latency}, frame {index}"));
            }
            assert_eq!(harness.position(), 200, "latency {latency}");
        }
    }

    #[test]
    fn the_output_of_a_mono_file_is_folded_to_mono() {
        for source_mono in [false, true] {
            let ProbedInsert { mut insert, .. } = FakeInsert::with_probe(0, 0);
            insert.mutes_right = true;
            let mut harness = Harness::with_insert(insert);
            harness.shared.source_mono.store(source_mono, Ordering::Relaxed);
            harness.push(0, 200, ramp);
            let output = harness.render(100);
            let scale = if source_mono { 0.5 } else { 1.0 };
            for (index, &sample) in output.iter().enumerate() {
                let expected = ramp(index as u64) * fade_in(index) * scale;
                assert_close(sample, expected, &format!("mono {source_mono}, frame {index}"));
            }
        }
    }

    #[test]
    fn the_playhead_freezes_only_during_the_pre_roll() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(100, 0);
        let mut harness = Harness::with_insert(insert);
        harness.shared.position.store(1000, Ordering::Relaxed);
        harness.push(1000, 1000, |_| 0.5);
        harness.render(60);
        assert_eq!(harness.position(), 1000);
        harness.render(60);
        assert_eq!(harness.position(), 1020);
        harness.render(100);
        assert_eq!(harness.position(), 1120);
    }

    #[test]
    fn the_end_drains_the_latency_and_the_tail() {
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(10, 30);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 50, |_| 0.5);
        harness.shared.finished_generation.store(1, Ordering::Relaxed);
        harness.render(80);
        assert!(harness.is_playing());
        assert!(!harness.shared.ended.load(Ordering::Relaxed));
        assert_eq!(harness.position(), 50);
        let output = harness.render(50);
        assert_eq!(probe.processed.load(Ordering::Relaxed), 90);
        assert!(!harness.is_playing());
        assert!(harness.shared.ended.load(Ordering::Relaxed));
        assert_eq!(harness.position(), 50);
        assert!(output.iter().skip(10).all(|&sample| sample == 0.0));
    }

    #[test]
    fn non_finite_output_stops_playback() {
        let ProbedInsert { mut insert, .. } = FakeInsert::with_probe(0, 0);
        insert.non_finite = true;
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 100, |_| 0.5);
        let output = harness.render(64);
        assert!(output.iter().all(|&sample| sample == 0.0));
        assert!(!harness.is_playing());
        assert!(harness.shared.insert_failed.load(Ordering::Relaxed));
    }

    #[test]
    fn a_pause_fades_out_and_a_resume_preserves_unheard_input() {
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 1000, ramp);
        harness.render(131);
        harness.render(100);
        harness.shared.playing.store(false, Ordering::Relaxed);
        let output = harness.render(100);
        let (fade, silence) = output.split_at(TRANSITION_FRAMES);
        for (index, &sample) in fade.iter().enumerate() {
            let expected = ramp(100 + index as u64) * (TRANSITION_FRAMES - index) as f32 / TRANSITION_FRAMES as f32;
            assert_close(sample, expected, &format!("frame {index}"));
        }
        assert!(silence.iter().all(|&sample| sample == 0.0));
        assert_eq!(harness.position(), 164);
        assert_eq!(probe.resets.load(Ordering::Relaxed), 1);
        harness.shared.playing.store(true, Ordering::Relaxed);
        let output = harness.render(10);
        assert_eq!(probe.resets.load(Ordering::Relaxed), 1);
        for (index, &sample) in output.iter().enumerate() {
            assert_close(sample, ramp(164 + index as u64) * fade_in(index), "resumed frame");
        }
        assert_eq!(harness.position(), 174);
    }

    #[test]
    fn pausing_during_pre_roll_preserves_every_unheard_frame() {
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 1000, ramp);
        assert!(harness.render(53).iter().all(|sample| sample.abs() < f32::EPSILON));
        harness.shared.playing.store(false, Ordering::Relaxed);
        assert!(harness.render(100).iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(harness.position(), 0);
        harness.shared.playing.store(true, Ordering::Relaxed);
        let output = harness.render(78 + 100);
        assert!(output[..78].iter().all(|sample| sample.abs() < f32::EPSILON));
        for (index, &sample) in output[78..].iter().enumerate() {
            assert_close(sample, ramp(index as u64) * fade_in(index), "pre-roll resume");
        }
        assert_eq!(probe.resets.load(Ordering::Relaxed), 1);
        assert_eq!(harness.position(), 100);
    }

    #[test]
    fn underrun_then_eof_keeps_the_delayed_ramp_contiguous() {
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 53, ramp);
        assert!(harness.render(200).iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(harness.position(), 0);
        assert_eq!(harness.shared.underruns.load(Ordering::Relaxed), 1);
        harness.push(53, 147, |index| ramp(index + 53));
        harness.shared.finished_generation.store(1, Ordering::Release);
        let output = harness.render(78 + 220);
        for (index, &sample) in output[78..278].iter().enumerate() {
            assert_close(sample, ramp(index as u64) * fade_in(index), "underrun and EOF");
        }
        assert!(output[278..].iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(probe.processed.load(Ordering::Relaxed), 331);
        assert_eq!(harness.position(), 200);
        assert!(!harness.is_playing());
        assert!(harness.shared.ended.load(Ordering::Relaxed));
    }

    #[test]
    fn pausing_during_eof_drain_preserves_the_remaining_input() {
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 200, ramp);
        harness.shared.finished_generation.store(1, Ordering::Release);
        harness.render(231);
        harness.shared.playing.store(false, Ordering::Relaxed);
        harness.render(100);
        assert_eq!(harness.position(), 164);
        assert!(!harness.shared.ended.load(Ordering::Relaxed));
        harness.shared.playing.store(true, Ordering::Relaxed);
        let output = harness.render(100);
        for (index, &sample) in output[..36].iter().enumerate() {
            assert_close(sample, ramp(164 + index as u64) * fade_in(index), "resumed EOF frame");
        }
        assert!(output[36..].iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(probe.resets.load(Ordering::Relaxed), 1);
        assert_eq!(harness.position(), 200);
        assert!(harness.shared.ended.load(Ordering::Relaxed));
    }

    #[test]
    fn a_stop_that_fades_across_the_end_is_not_a_natural_end() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(0, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 100, |_| 0.5);
        harness.shared.finished_generation.store(1, Ordering::Release);
        harness.render(100 - TRANSITION_FRAMES / 2);
        harness.shared.playing.store(false, Ordering::Relaxed);
        harness.render(TRANSITION_FRAMES * 2);
        assert!(!harness.is_playing());
        assert!(
            !harness.shared.ended.load(Ordering::Relaxed),
            "a stop that reaches the end must not advance to the next file"
        );
        harness.shared.playing.store(true, Ordering::Relaxed);
        harness.render(TRANSITION_FRAMES);
        assert!(
            harness.shared.ended.load(Ordering::Relaxed),
            "resuming the drained input ends naturally"
        );
        assert_eq!(harness.position(), 100);
    }

    #[test]
    fn an_empty_eof_after_seek_keeps_the_target_position() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(17, 0);
        let mut harness = Harness::with_insert(insert);
        harness.shared.position.store(500, Ordering::Relaxed);
        harness.shared.finished_generation.store(1, Ordering::Release);
        let output = harness.render(100);
        assert!(output.iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(harness.position(), 500);
        assert!(harness.shared.ended.load(Ordering::Relaxed));
    }

    #[test]
    fn a_file_loaded_at_a_position_resets_the_insert_there() {
        const START: u32 = 12_000;
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        // The player clears these for a load, and the decode thread publishes them with the opened file.
        harness.shared.source_rate.store(0, Ordering::Relaxed);
        harness.shared.position.store(0, Ordering::Relaxed);
        harness.render(64);
        // Half the output rate, so a source frame is two output frames.
        harness.shared.source_rate.store(RATE / 2, Ordering::Relaxed);
        harness.shared.position.store(u64::from(START), Ordering::Relaxed);
        harness.push(u64::from(START), 200, |_| 0.5);
        harness.render(64);
        assert_eq!(probe.reset_position.load(Ordering::Relaxed), u64::from(START) * 2);
        assert_eq!(probe.resets.load(Ordering::Relaxed), 1);
        assert_eq!(harness.shared.underruns.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_seek_cancels_unheard_pre_roll_and_resets_at_the_target() {
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 1000, ramp);
        harness.render(53);
        harness.shared.advance_generation();
        harness.shared.position.store(500, Ordering::Relaxed);
        harness.push(500, 1000, |index| ramp(500 + index));
        let output = harness.render(231);
        assert!(output[..131].iter().all(|sample| sample.abs() < f32::EPSILON));
        for (index, &sample) in output[131..].iter().enumerate() {
            assert_close(sample, ramp(500 + index as u64) * fade_in(index), "seek frame");
        }
        assert_eq!(probe.resets.load(Ordering::Relaxed), 2);
        assert_eq!(harness.position(), 600);
    }

    #[test]
    fn swaps_and_compensation_changes_rebuffer_from_the_audible_cursor() {
        for transition in ["swap", "latency", "compensation"] {
            let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
            let mut harness = Harness::with_insert(insert);
            harness.push(0, 1000, ramp);
            harness.render(231);
            assert_eq!(harness.position(), 100);
            let latency = match transition {
                "swap" => {
                    let ProbedInsert { insert: next, .. } = FakeInsert::with_probe(17, 0);
                    harness.control.set(Some(next)).expect("room for replacement");
                    17
                }
                "latency" => {
                    probe.latency.store(17, Ordering::Relaxed);
                    17
                }
                _ => {
                    harness.shared.latency_compensation.store(false, Ordering::Relaxed);
                    131
                }
            };
            assert!(harness.render(64).iter().all(|sample| sample.abs() < f32::EPSILON));
            assert_eq!(harness.position(), 100);
            assert_eq!(harness.shared.rebuffer_generation.load(Ordering::Acquire), 2);
            harness.push(100, 1000, |index| ramp(index + 100));
            let output = harness.render(latency + 100);
            assert!(output[..latency].iter().all(|sample| sample.abs() < f32::EPSILON));
            for (index, &sample) in output[latency..].iter().enumerate() {
                let fade = if transition == "compensation" {
                    fade_in(index + latency)
                } else {
                    fade_in(index)
                };
                assert_close(sample, ramp(index as u64 + 100) * fade, "rebuffered frame");
            }
            assert_eq!(harness.position(), 200);
        }
    }

    #[test]
    fn a_chain_being_replaced_is_never_bypassed() {
        const GAIN: f32 = 0.1;
        const LEVEL: f32 = 0.5;
        // The processed level with room for rounding.
        const CEILING: f32 = 0.050_001;
        for latency in [0, 131] {
            let ProbedInsert { mut insert, .. } = FakeInsert::with_probe(latency, 0);
            insert.gain = GAIN;
            let mut harness = Harness::with_insert(insert);
            harness.push(0, 1000, |_| LEVEL);
            harness.render(latency + 200);
            assert_eq!(harness.position(), 200);

            harness.control.suspend().expect("room for the removal");
            for _ in 0..4 {
                let output = harness.render(64);
                assert!(
                    output.iter().all(|sample| sample.abs() <= CEILING),
                    "latency {latency}: unprocessed audio was heard"
                );
            }
            assert!(harness.control.is_settled());
            assert_eq!(harness.position(), 200, "latency {latency}: the playhead waits");

            let ProbedInsert { mut insert, .. } = FakeInsert::with_probe(latency, 0);
            insert.gain = GAIN;
            harness.control.set(Some(insert)).expect("room for the replacement");
            if latency > 0 {
                harness.push(200, 1000, |_| LEVEL);
            }
            let output = harness.render(latency + 200);
            assert!(output.iter().all(|sample| sample.abs() <= CEILING));
            assert_close(output[latency + 199], LEVEL * GAIN, "the replacement plays");
            assert_eq!(harness.position(), 400, "latency {latency}: no source frame is skipped");
        }
    }

    #[test]
    fn suspending_without_an_insert_keeps_direct_playback() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(0, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 1000, |_| 0.5);
        harness.control.set(None).expect("room for the removal");
        harness.control.suspend().expect("nothing to suspend");
        harness.render(100);
        assert_eq!(harness.position(), 100);
        harness.control.hold().expect("room for the hold");
        assert!(harness.render(100).iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(harness.position(), 100);
        assert_eq!(harness.shared.underruns.load(Ordering::Relaxed), 0);
        assert!(harness.is_playing());
        harness.control.set(None).expect("room for the release");
        harness.render(100);
        assert_eq!(harness.position(), 200);
    }

    #[test]
    fn a_chain_change_after_the_end_leaves_the_next_play_starting_over() {
        for transition in ["swap", "removal", "latency", "compensation"] {
            let ProbedInsert { insert, probe } = FakeInsert::with_probe(131, 0);
            let mut harness = Harness::with_insert(insert);
            harness.push(0, 200, ramp);
            harness.shared.finished_generation.store(1, Ordering::Release);
            harness.render(400);
            assert!(harness.shared.ended.load(Ordering::Relaxed));
            assert_eq!(harness.shared.restart_seconds(), Some(0.0));
            match transition {
                "swap" => {
                    let ProbedInsert { insert: next, .. } = FakeInsert::with_probe(17, 0);
                    harness.control.set(Some(next)).expect("room for replacement");
                }
                "removal" => harness.control.set(None).expect("room for removal"),
                "latency" => probe.latency.store(17, Ordering::Relaxed),
                _ => harness.shared.latency_compensation.store(false, Ordering::Relaxed),
            }
            harness.render(64);
            assert_eq!(
                harness.shared.restart_seconds(),
                Some(0.0),
                "{transition}: one play starts over"
            );
            assert_eq!(harness.shared.rebuffer_generation.load(Ordering::Acquire), 0);
            assert_eq!(harness.position(), 200, "{transition}");
        }
    }

    #[test]
    fn replacing_a_paused_insert_never_processes_its_stale_input() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 1000, ramp);
        harness.render(231);
        harness.shared.playing.store(false, Ordering::Relaxed);
        harness.render(100);
        assert_eq!(harness.position(), 164);
        let ProbedInsert { insert: next, probe } = FakeInsert::with_probe(17, 0);
        harness.control.set(Some(next)).expect("room for replacement");
        assert!(harness.render(100).iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(probe.processed.load(Ordering::Relaxed), 0);
        assert_eq!(harness.position(), 164);
        harness.push(164, 1000, |index| ramp(index + 164));
        harness.shared.playing.store(true, Ordering::Relaxed);
        let output = harness.render(117);
        for (index, &sample) in output[17..].iter().enumerate() {
            assert_close(sample, ramp(index as u64 + 164) * fade_in(index), "paused replacement");
        }
        assert_eq!(harness.position(), 264);
    }

    #[test]
    fn removing_a_delayed_insert_rebuffers_before_direct_playback() {
        let ProbedInsert { insert, .. } = FakeInsert::with_probe(131, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 1000, ramp);
        harness.render(231);
        harness.control.set(None).expect("room for removal");
        assert!(harness.render(64).iter().all(|sample| sample.abs() < f32::EPSILON));
        assert_eq!(harness.position(), 100);
        harness.push(100, 100, |index| ramp(index + 100));
        let output = harness.render(100);
        for (index, &sample) in output.iter().enumerate() {
            assert_close(sample, ramp(index as u64 + 100) * fade_in(index), "direct frame");
        }
        assert_eq!(harness.position(), 200);
    }

    #[test]
    fn a_swap_retires_the_old_insert_without_dropping_it() {
        let ProbedInsert {
            insert: first,
            probe: first_probe,
        } = FakeInsert::with_probe(0, 0);
        let mut harness = Harness::with_insert(first);
        harness.push(0, 100, |_| 0.5);
        harness.render(10);
        let ProbedInsert {
            insert: second,
            probe: second_probe,
        } = FakeInsert::with_probe(0, 0);
        harness.control.set(Some(second)).expect("room for the insert");
        assert!(!harness.control.is_settled());
        harness.render(10);
        assert!(harness.control.is_settled());
        assert_eq!(second_probe.resets.load(Ordering::Relaxed), 1);
        assert!(!first_probe.dropped.load(Ordering::Relaxed));
        let retired = harness.control.take_retired();
        assert_eq!(retired.len(), 1);
        assert!(!first_probe.dropped.load(Ordering::Relaxed));
        drop(retired);
        assert!(first_probe.dropped.load(Ordering::Relaxed));
    }

    #[test]
    fn a_full_retire_queue_stalls_changes_until_control_thread_collection() {
        let ProbedInsert {
            insert: first,
            probe: first_probe,
        } = FakeInsert::with_probe(0, 0);
        let mut harness = Harness::with_insert(first);
        harness.shared.playing.store(false, Ordering::Relaxed);
        let retire_capacity = harness.renderer.insert.retired.slots();
        let mut probes = vec![first_probe];
        harness.render_on_callback_thread();
        for _ in 0..retire_capacity {
            let ProbedInsert { insert: next, probe } = FakeInsert::with_probe(0, 0);
            probes.push(probe);
            harness.control.set(Some(next)).expect("room for replacement");
            harness.render_on_callback_thread();
            assert!(harness.control.is_settled());
        }
        let applied = harness.shared.insert_changes_applied.load(Ordering::Acquire);
        assert_eq!(applied, retire_capacity as u64 + 1);
        assert_eq!(harness.renderer.insert.retired.slots(), 0);

        let ProbedInsert { insert: next, probe } = FakeInsert::with_probe(0, 0);
        probes.push(probe);
        harness.control.set(Some(next)).expect("room for pending replacement");
        harness.control.set(None).expect("room for pending removal");
        for _ in 0..3 {
            harness.render_on_callback_thread();
            assert!(!harness.control.is_settled());
            assert_eq!(harness.shared.insert_changes_applied.load(Ordering::Acquire), applied);
            assert!(probes.iter().all(|probe| probe.drop_count.load(Ordering::Relaxed) == 0));
        }

        let retired = harness.control.take_retired();
        assert_eq!(retired.len(), retire_capacity);
        assert!(probes.iter().all(|probe| probe.drop_count.load(Ordering::Relaxed) == 0));
        assert!(!harness.control.is_settled());
        drop(retired);
        for (index, probe) in probes.iter().enumerate() {
            assert_eq!(
                probe.drop_count.load(Ordering::Relaxed),
                usize::from(index < retire_capacity)
            );
            assert!(!probe.dropped_off_control_thread.load(Ordering::Relaxed));
        }

        harness.render_on_callback_thread();
        assert!(harness.control.is_settled());
        assert_eq!(
            harness.shared.insert_changes_applied.load(Ordering::Acquire),
            applied + 2
        );
        assert!(!harness.renderer.insert.has_insert());
        let retired = harness.control.take_retired();
        assert_eq!(retired.len(), 2);
        assert!(
            probes
                .iter()
                .skip(retire_capacity)
                .all(|probe| probe.drop_count.load(Ordering::Relaxed) == 0)
        );
        drop(retired);
        drop(harness);
        for probe in probes {
            assert_eq!(probe.drop_count.load(Ordering::Relaxed), 1);
            assert!(!probe.dropped_off_control_thread.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn tail_updates_follow_only_the_latest_queued_insert() {
        for already_attached in [false, true] {
            let ProbedInsert { insert: first, .. } = FakeInsert::with_probe(0, 30);
            let mut harness = Harness::with_insert(first);
            harness.shared.playing.store(false, Ordering::Relaxed);
            harness.render(1);
            let ProbedInsert {
                insert: second,
                probe: second_probe,
            } = FakeInsert::with_probe(0, 2);
            harness.control.set(Some(second)).expect("room for replacement");
            if already_attached {
                harness.renderer.apply_insert_changes();
            }
            harness.control.set_tail(45);
            harness.push(0, 50, |_| 0.5);
            harness.shared.finished_generation.store(1, Ordering::Release);
            harness.shared.playing.store(true, Ordering::Relaxed);
            harness.render(60);
            assert!(harness.control.is_settled());
            assert!(harness.is_playing());
            harness.render(100);
            assert!(!harness.is_playing());
            assert_eq!(second_probe.processed.load(Ordering::Relaxed), 95);
        }
    }

    #[test]
    fn blocked_changes_preserve_the_active_inserts_tail() {
        for remove in [false, true] {
            let ProbedInsert { insert: first, .. } = FakeInsert::with_probe(0, 30);
            let mut harness = Harness::with_insert(first);
            harness.shared.playing.store(false, Ordering::Relaxed);
            harness.render(1);
            let retire_capacity = harness.renderer.insert.retired.slots();
            let mut active_probe = Probe::default();
            for _ in 0..retire_capacity {
                let ProbedInsert { insert: next, probe } = FakeInsert::with_probe(0, 30);
                active_probe = probe;
                harness.control.set(Some(next)).expect("room for replacement");
                harness.render(1);
            }
            assert_eq!(harness.renderer.insert.retired.slots(), 0);
            if remove {
                harness.control.set(None).expect("room for removal");
            } else {
                let ProbedInsert { insert: next, .. } = FakeInsert::with_probe(0, 2);
                harness.control.set(Some(next)).expect("room for queued replacement");
                harness.control.set_tail(7);
            }
            harness.push(0, 50, |_| 0.5);
            harness.shared.finished_generation.store(1, Ordering::Release);
            harness.shared.playing.store(true, Ordering::Relaxed);

            harness.render(60);
            assert!(!harness.control.is_settled());
            assert!(harness.is_playing(), "the active insert still has tail frames to drain");
            assert_eq!(active_probe.processed.load(Ordering::Relaxed), 60);
            harness.render(100);
            assert!(!harness.is_playing());
            assert_eq!(active_probe.processed.load(Ordering::Relaxed), 80);
            assert!(harness.shared.ended.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn concurrent_command_refills_wait_for_the_next_apply() {
        let shared = SharedState::new();
        let command_capacity = 8;
        let (mut commands, pending) = RingBuffer::new(command_capacity);
        let (retired, _retired_consumer) = RingBuffer::new(command_capacity * 2);
        let tail = Arc::new(AtomicUsize::new(0));
        for _ in 0..command_capacity {
            commands
                .push(InsertChange {
                    insert: None,
                    suspended: false,
                    tail: Arc::clone(&tail),
                })
                .expect("initial command capacity");
        }
        let mut renderer = InsertRenderer::new(pending, retired);
        let ready = Barrier::new(2);
        let refilled = thread::scope(|scope| {
            let producer = scope.spawn(|| {
                let mut refilled = 0;
                ready.wait();
                for _ in 0..command_capacity * 8 {
                    if commands
                        .push(InsertChange {
                            insert: None,
                            suspended: false,
                            tail: Arc::clone(&tail),
                        })
                        .is_ok()
                    {
                        refilled += 1;
                    }
                    thread::yield_now();
                }
                refilled
            });
            ready.wait();
            renderer.apply_changes(&shared);
            producer.join().expect("bounded command producer completes")
        });
        assert_eq!(
            shared.insert_changes_applied.load(Ordering::Acquire),
            command_capacity as u64,
            "one apply must consume only its initial command snapshot"
        );
        assert_eq!(renderer.commands.slots(), refilled);
        assert!(
            renderer.retired.slots() > 0,
            "retirement capacity must not be the bound"
        );
        renderer.apply_changes(&shared);
        assert_eq!(renderer.commands.slots(), 0);
        assert_eq!(
            shared.insert_changes_applied.load(Ordering::Acquire),
            (command_capacity + refilled) as u64
        );
    }

    #[test]
    fn removing_the_insert_returns_to_direct_playback() {
        let ProbedInsert { insert, probe } = FakeInsert::with_probe(0, 0);
        let mut harness = Harness::with_insert(insert);
        harness.push(0, 100, |_| 0.5);
        harness.render(10);
        harness.control.set(None).expect("room for the change");
        let output = harness.render(10);
        for (index, &sample) in output.iter().enumerate() {
            assert_close(sample, 0.5 * fade_in(index), "direct frame");
        }
        assert_eq!(probe.processed.load(Ordering::Relaxed), 10);
        assert_eq!(harness.control.take_retired().len(), 1);
    }
}
