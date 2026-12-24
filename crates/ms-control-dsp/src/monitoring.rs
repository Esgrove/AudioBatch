//! Output meters and the queue that carries the final output to an open stereo scope.
//!
//! The editor switches both on and off through atomics, and the audio thread samples the switches once per block.
//! Neither changes the audio, and the audio thread never waits for the editor.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use plugin_shared_dsp::{AnalysisQueue, AnalysisSample, StereoMoments};
use rtrb::{Consumer, Producer};

/// Flag of the metering state that is set while an editor reads the meters.
const METERING_FLAG: u32 = 1;
/// Increment of the metering state that starts a new measurement and keeps its flag.
const METERING_STEP: u32 = 2;
/// Flag of a scope stream that is set while the scope is open.
const CAPTURE_FLAG: u64 = 1 << 32;
/// Increment of a scope stream that gives it a new identity and keeps its flag and sample rate.
const STREAM_STEP: u64 = 1 << 33;
/// Bits of a scope stream that hold its sample rate.
const RATE_MASK: u64 = u32::MAX as u64;

/// Readings of the output since the previous read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutputMeters {
    /// Highest magnitude of Mid, the half sum of the output channels, as a linear amplitude.
    pub mid_peak: f32,
    /// Highest magnitude of Side, the half difference of the output channels, which is zero for a mono output.
    pub side_peak: f32,
    /// Latest correlation of the output channels from minus one to one,
    /// or none for a mono output and while a channel is silent.
    pub correlation: Option<f32>,
    /// Latest ratio of the Side to the Mid level, which is infinite for Side alone,
    /// or none for a mono output and during silence.
    pub width: Option<f32>,
}

/// One uninterrupted stretch of output that a scope may show.
/// Opening the scope, a new sample rate, and invalidated monitoring each start another one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScopeStream(u64);

/// Switches, readings, and the reading end of the scope queue, shared by the audio thread and the editor.
#[derive(Debug)]
pub struct Monitoring {
    /// Number of the current measurement with [`METERING_FLAG`].
    metering: AtomicU32,
    /// Bits of the highest Mid magnitude since the previous read.
    mid_peak: AtomicU32,
    /// Bits of the highest Side magnitude since the previous read.
    side_peak: AtomicU32,
    /// Bits of the latest correlation, which is not a number while there is none.
    correlation: AtomicU32,
    /// Bits of the latest width, which is not a number while there is none.
    width: AtomicU32,
    /// Current scope stream. A single value keeps its number, flag, and sample rate consistent.
    stream: AtomicU64,
    /// Reading end of the scope queue, which only readers of the scope lock.
    consumer: Mutex<Consumer<AnalysisSample>>,
}

/// Audio-thread side of the meters and the scope queue.
pub struct OutputMonitor {
    /// Writing end of the scope queue.
    producer: Producer<AnalysisSample>,
    /// Correlation and width of the output.
    moments: StereoMoments<1>,
    /// Highest Mid magnitude since the previous publication.
    mid_peak: f32,
    /// Highest Side magnitude since the previous publication.
    side_peak: f32,
    /// Metering state that the current block began with.
    metering: u32,
    /// Scope stream that the current block began with.
    stream: ScopeStream,
}

impl ScopeStream {
    /// Returns whether the scope is open, so the audio thread queues the output.
    #[must_use]
    pub const fn is_capturing(self) -> bool {
        self.0 & CAPTURE_FLAG != 0
    }

    /// Returns the sample rate of the output in hertz, or zero before the first preparation.
    #[must_use]
    pub const fn sample_rate(self) -> f32 {
        f32::from_bits((self.0 & RATE_MASK) as u32)
    }
}

impl Monitoring {
    /// Starts switched off with the reading end of the scope queue.
    pub const fn new(consumer: Consumer<AnalysisSample>) -> Self {
        Self {
            metering: AtomicU32::new(0),
            mid_peak: AtomicU32::new(0),
            side_peak: AtomicU32::new(0),
            correlation: AtomicU32::new(f32::NAN.to_bits()),
            width: AtomicU32::new(f32::NAN.to_bits()),
            stream: AtomicU64::new(0),
            consumer: Mutex::new(consumer),
        }
    }

    /// Switches the meters on or off. Either starts without readings.
    pub fn set_metering(&self, enabled: bool) {
        self.restart_metering(|state| {
            if enabled {
                state | METERING_FLAG
            } else {
                state & !METERING_FLAG
            }
        });
    }

    /// Returns the readings, and starts the next peak interval at zero.
    pub fn take_meters(&self) -> OutputMeters {
        let reading = |slot: &AtomicU32| {
            let value = f32::from_bits(slot.load(Ordering::Relaxed));
            (!value.is_nan()).then_some(value)
        };
        OutputMeters {
            mid_peak: f32::from_bits(self.mid_peak.swap(0, Ordering::Relaxed)),
            side_peak: f32::from_bits(self.side_peak.swap(0, Ordering::Relaxed)),
            correlation: reading(&self.correlation),
            width: reading(&self.width),
        }
    }

    /// Opens or closes the scope queue. Either starts a new stream,
    /// so neither queued frames nor a block already in progress belong to a scope that opens again.
    pub fn set_capture(&self, enabled: bool) {
        self.restart_stream(|stream| {
            if enabled {
                stream | CAPTURE_FLAG
            } else {
                stream & !CAPTURE_FLAG
            }
        });
    }

    /// Publishes the sample rate of the output, and starts a new stream when it changes.
    pub fn set_sample_rate(&self, sample_rate: f32) {
        if self.stream().sample_rate().to_bits() != sample_rate.to_bits() {
            self.restart_stream(|stream| (stream & !RATE_MASK) | u64::from(sample_rate.to_bits()));
        }
    }

    /// Clears the readings and starts a new stream, because the following audio does not continue the previous one.
    pub fn invalidate(&self) {
        self.restart_metering(|state| state);
        self.restart_stream(|stream| stream);
    }

    /// Returns the current scope stream.
    pub fn stream(&self) -> ScopeStream {
        ScopeStream(self.stream.load(Ordering::Acquire))
    }

    /// Takes frames from the scope queue, keeps those of a stream, and returns how many it took.
    pub fn read_frames(&self, stream: ScopeStream, limit: usize, frames: &mut Vec<[f32; 2]>) -> usize {
        frames.clear();
        let mut consumer = self.consumer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut taken = 0;
        while taken < limit
            && let Ok(sample) = consumer.pop()
        {
            taken += 1;
            if sample.generation == stream.0 {
                frames.push(sample.frame);
            }
        }
        taken
    }

    /// Changes the metering state, gives it a new number, and clears the readings.
    fn restart_metering(&self, change: impl Fn(u32) -> u32) {
        let _ = self.metering.try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
            Some(change(state).wrapping_add(METERING_STEP))
        });
        self.mid_peak.store(0, Ordering::Relaxed);
        self.side_peak.store(0, Ordering::Relaxed);
        self.correlation.store(f32::NAN.to_bits(), Ordering::Relaxed);
        self.width.store(f32::NAN.to_bits(), Ordering::Relaxed);
    }

    /// Changes the scope stream and gives it a new number.
    fn restart_stream(&self, change: impl Fn(u64) -> u64) {
        let _ = self.stream.try_update(Ordering::AcqRel, Ordering::Acquire, |stream| {
            Some(change(stream).wrapping_add(STREAM_STEP))
        });
    }
}

impl OutputMonitor {
    /// Allocates the scope queue, and returns the shared side and the audio-thread side.
    pub fn new(sample_rate: f32) -> (Monitoring, Self) {
        let AnalysisQueue { producer, consumer } = AnalysisQueue::new();
        let monitor = Self {
            producer,
            moments: StereoMoments::new(sample_rate),
            mid_peak: 0.0,
            side_peak: 0.0,
            metering: 0,
            stream: ScopeStream(0),
        };
        (Monitoring::new(consumer), monitor)
    }

    /// Takes the sample rate of a new preparation in hertz.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.moments = StereoMoments::new(sample_rate);
    }

    /// Publishes the readings of the previous block and samples the switches for the next one.
    ///
    /// The audio thread is the only one that raises the peaks, so a load and a store suffice.
    /// A reading that races a read or a restart shows for one display frame at most.
    pub fn begin_block(&mut self, monitoring: &Monitoring) {
        let metering = monitoring.metering.load(Ordering::Acquire);
        if metering != self.metering {
            self.metering = metering;
            self.moments.reset();
        } else if self.is_metering() {
            self.moments.publish();
            let [correlation] = self.moments.correlations();
            let [width] = self.moments.widths();
            for (slot, peak) in [
                (&monitoring.mid_peak, self.mid_peak),
                (&monitoring.side_peak, self.side_peak),
            ] {
                if peak > f32::from_bits(slot.load(Ordering::Relaxed)) {
                    slot.store(peak.to_bits(), Ordering::Relaxed);
                }
            }
            monitoring.correlation.store(correlation.to_bits(), Ordering::Relaxed);
            monitoring.width.store(width.to_bits(), Ordering::Relaxed);
        }
        self.mid_peak = 0.0;
        self.side_peak = 0.0;
        self.stream = monitoring.stream();
    }

    /// Records one final output frame for whichever of the meters and the scope are on.
    /// A mono output has no Side to show, so it does not reach the scope.
    ///
    /// Listen Side plays Side on both channels, which would look like Mid in the scope.
    /// The scope gets the right channel turned back to the opposite polarity by the share of the solo in the output.
    #[inline]
    pub fn record(&mut self, output: [f32; 2], stereo: bool, side_solo_share: f32) {
        if self.is_metering() {
            self.measure(output, stereo);
        }
        if stereo && self.stream.is_capturing() {
            let [left, right] = output;
            // A full queue drops the frame, because the audio thread never waits for the scope.
            let _ = self.producer.push(AnalysisSample {
                frame: [left, right * 2.0f32.mul_add(-side_solo_share, 1.0)],
                generation: self.stream.0,
            });
        }
    }

    /// Returns whether an editor read the meters when the block began.
    const fn is_metering(&self) -> bool {
        self.metering & METERING_FLAG != 0
    }

    /// Raises the peaks and accumulates the correlation of one frame.
    #[inline(never)]
    fn measure(&mut self, [left, right]: [f32; 2], stereo: bool) {
        self.mid_peak = self.mid_peak.max(left.midpoint(right).abs());
        if stereo {
            self.side_peak = self.side_peak.max(left.midpoint(-right).abs());
            self.moments.push(0, left, right);
        }
    }
}
