//! Bounded single-producer, single-consumer transport of audio frames from the callback to an analysis worker.

use rtrb::{Consumer, Producer, RingBuffer};

/// Fixed transport capacity in frames, independent of the host's block size.
pub const ANALYSIS_QUEUE_CAPACITY: usize = 32_768;

/// One copyable queue item. Source identity is captured before selecting its audio tap.
#[derive(Clone, Copy, Debug)]
pub struct AnalysisSample {
    /// Left and right samples of the selected tap.
    pub frame: [f32; 2],
    /// Identity of the stream the frame belongs to, so a worker can drop frames of an earlier one.
    pub generation: u64,
}

/// Both ends of one queue, separated once into their audio and worker owners.
/// The audio thread drops frames when the storage is full instead of waiting.
#[derive(Debug)]
pub struct AnalysisQueue {
    /// End that only the audio thread pushes to.
    pub producer: Producer<AnalysisSample>,
    /// End that only the analysis worker pops from.
    pub consumer: Consumer<AnalysisSample>,
}

impl AnalysisQueue {
    /// Allocates the fixed storage outside the processing callback.
    #[must_use]
    pub fn new() -> Self {
        let (producer, consumer) = RingBuffer::new(ANALYSIS_QUEUE_CAPACITY);
        Self { producer, consumer }
    }
}

impl Default for AnalysisQueue {
    fn default() -> Self {
        Self::new()
    }
}
