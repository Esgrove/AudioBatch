//! Format-independent instance ownership, stopped preparation, and the block core shared by host adapters.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use image_control_dsp::{Imager, SharedState};

use crate::editor_geometry::EditorGeometry;
use crate::host::audio::AudioState;
use crate::params::{ParameterOffsets, Parameters, control_offsets};

/// Host-visible sample counts from one successful stopped preparation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreparedProcessing {
    /// Input-to-output FIR delay, unchanged by bypass.
    pub(super) latency_samples: u32,
    /// Finite FIR ring beyond the latency-compensated endpoint.
    pub(super) tail_samples: u32,
}

/// Format-specific sample access for one host block, implemented by each plugin format adapter.
///
/// Implementations read both input channels of a frame before any output write of that frame,
/// so hosts may legally alias input and output buffers.
/// Mono adapters duplicate the input into both lanes and write only the first output lane.
pub trait BlockAudio {
    /// Reads one input frame. Channels the host marks silent read as zero.
    fn read_frame(&self, index: usize) -> [f32; 2];
    /// Writes one processed output frame after its input frame has been read.
    fn write_frame(&mut self, index: usize, frame: [f32; 2]);

    /// Writes zeros to every output sample of the block.
    fn write_silence(&mut self, frames: usize) {
        for index in 0..frames {
            self.write_frame(index, [0.0; 2]);
        }
    }
}

/// Stable parameter, monitoring, geometry, and exclusively admitted DSP ownership.
pub struct Instance {
    /// Authoritative sound controls, independent of mutable processing history.
    pub(super) parameters: Arc<Parameters>,
    /// DSP targets and analysis transport, never replaced while callbacks run.
    pub(super) shared: Arc<SharedState>,
    /// Coherent logical geometry survives native view destruction.
    pub(super) geometry: Arc<EditorGeometry>,
    /// Mutable DSP history, accessed only through bounded admission.
    pub(super) audio: AudioState,
    /// Set when processing panicked, so later blocks output silence
    /// instead of using processing history that the panic may have left inconsistent.
    /// A successful preparation clears it.
    poisoned: AtomicBool,
    /// Test-only request to panic inside the next admitted block.
    #[cfg(test)]
    pub(super) inject_block_panic: AtomicBool,
}

/// Whether one host block reached the processor or was replaced by silence.
/// A block is rejected when admission overlaps a lifecycle call, when processing panics,
/// or while the instance stays poisoned after an earlier panic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockOutcome {
    Processed,
    Rejected,
}

impl Instance {
    /// Allocates controls and transport before exposing the instance to a host.
    pub(super) fn new() -> Self {
        let imager = Imager::new();
        Self {
            parameters: Arc::new(Parameters::new()),
            shared: imager.shared(),
            geometry: Arc::new(EditorGeometry::default()),
            audio: AudioState::new(imager),
            poisoned: AtomicBool::new(false),
            #[cfg(test)]
            inject_block_panic: AtomicBool::new(false),
        }
    }

    /// Prepares stopped processing outside realtime callbacks and returns its latency and finite tail.
    /// A panic during preparation poisons the instance and reports failure.
    /// Successful preparation rebuilds every processing history, so it clears an earlier poisoning.
    pub(super) fn prepare(
        &self,
        sample_rate: f64,
        channels: usize,
        offline: bool,
        maximum_frames: u32,
    ) -> Option<PreparedProcessing> {
        if !sample_rate.is_finite() || sample_rate <= 0.0 || ![1, 2].contains(&channels) || maximum_frames == 0 {
            return None;
        }
        let prepared = catch_unwind(AssertUnwindSafe(|| {
            self.audio.try_with(|imager| {
                self.parameters.publish(&self.shared);
                imager.set_channels(channels);
                imager.set_offline(offline);
                imager.prepare(sample_rate as f32).then(|| PreparedProcessing {
                    latency_samples: imager.latency_samples(),
                    tail_samples: imager.tail_samples(),
                })
            })
        }));
        let Ok(report) = prepared else {
            self.poisoned.store(true, Ordering::Relaxed);
            return None;
        };
        let report = report??;
        self.poisoned.store(false, Ordering::Relaxed);
        self.shared.set_maximum_block_frames(maximum_frames);
        self.shared.set_processing_active(false);
        self.shared.invalidate_monitoring();
        Some(report)
    }

    /// Processes one non-empty host block through single-attempt admission.
    ///
    /// Publishes the current controls, begins the block, and processes each frame in order.
    /// Runs on the audio thread without allocating, locking, or waiting.
    /// An overlapping lifecycle call rejects the block without touching processing history,
    /// and the block outputs silence so hosts never play stale or unwritten buffers.
    /// A panic is contained here, poisons the instance, and also outputs silence.
    /// Only that failure path allocates, when the panic payload is created and dropped.
    /// Each control that a host event changed starts its ramp at that event's offset within the block.
    pub(super) fn process_block(
        &self,
        audio: &mut impl BlockAudio,
        frames: usize,
        offsets: &ParameterOffsets,
    ) -> BlockOutcome {
        // Decaying histories reach the subnormal range after the input stops, so the block flushes them to zero.
        let _guard = image_control_dsp::DenormalGuard::new();
        if !self.poisoned.load(Ordering::Relaxed) {
            let processed = catch_unwind(AssertUnwindSafe(|| {
                self.audio.try_with(|imager| {
                    self.parameters.publish(&self.shared);
                    imager.begin_block_at(&control_offsets(offsets));
                    #[cfg(test)]
                    self.panic_if_injected();
                    for index in 0..frames {
                        let frame = audio.read_frame(index);
                        audio.write_frame(index, imager.process_frame(frame));
                    }
                })
            }));
            match processed {
                Ok(Some(())) => return BlockOutcome::Processed,
                Ok(None) => {}
                Err(_) => self.poisoned.store(true, Ordering::Relaxed),
            }
        }
        audio.write_silence(frames);
        BlockOutcome::Rejected
    }

    /// Panics inside an admitted block when a test requested it, exercising containment.
    #[cfg(test)]
    fn panic_if_injected(&self) {
        assert!(
            !self.inject_block_panic.swap(false, Ordering::Relaxed),
            "injected block panic"
        );
    }
}

/// Runs one host-facing callback body and returns `fallback` instead of unwinding into the host.
///
/// A panic unwinding across an `extern` callback boundary aborts the host process.
/// Containing it turns the failure into an error result for that call.
/// The non-panicking path neither allocates nor locks.
pub fn contain_panic<R>(fallback: R, operation: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(operation)).unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::{BlockAudio, BlockOutcome, Instance, ParameterOffsets, PreparedProcessing, contain_panic};

    /// Stereo sample storage for driving the block core directly.
    struct TestBlock {
        /// Input frames read by the core.
        input: Vec<[f32; 2]>,
        /// Output frames written by the core.
        output: Vec<[f32; 2]>,
    }

    impl BlockAudio for TestBlock {
        fn read_frame(&self, index: usize) -> [f32; 2] {
            self.input.get(index).copied().unwrap_or_default()
        }

        fn write_frame(&mut self, index: usize, frame: [f32; 2]) {
            if let Some(output) = self.output.get_mut(index) {
                *output = frame;
            }
        }
    }

    /// A panicking block outputs silence, releases admission, and keeps later blocks silent until preparation.
    #[test]
    #[cfg_attr(miri, ignore = "full FIR preparation is verified natively")]
    fn panicking_blocks_output_silence_until_the_next_preparation() {
        let instance = Instance::new();
        instance.prepare(48_000.0, 2, true, 64).expect("prepared");
        let mut block = TestBlock {
            input: vec![[0.5, -0.5]; 64],
            output: vec![[1.0, 1.0]; 64],
        };
        instance.inject_block_panic.store(true, Ordering::Relaxed);
        assert_eq!(
            instance.process_block(&mut block, 64, &ParameterOffsets::default()),
            BlockOutcome::Rejected
        );
        assert!(block.output.iter().flatten().all(|sample| sample.to_bits() == 0));
        assert!(instance.audio.try_with(|_| ()).is_some());
        block.output.fill([1.0, 1.0]);
        assert_eq!(
            instance.process_block(&mut block, 64, &ParameterOffsets::default()),
            BlockOutcome::Rejected
        );
        assert!(block.output.iter().flatten().all(|sample| sample.to_bits() == 0));
        instance.prepare(48_000.0, 2, true, 64).expect("prepared again");
        assert_eq!(
            instance.process_block(&mut block, 64, &ParameterOffsets::default()),
            BlockOutcome::Processed
        );
    }

    /// Containment returns the fallback for a panic and the result otherwise.
    #[test]
    fn contained_panics_return_the_fallback() {
        assert_eq!(contain_panic(1, || 2), 2);
        assert_eq!(
            contain_panic(1, || {
                assert!(std::hint::black_box(false), "injected callback panic");
                2
            }),
            1
        );
    }

    /// Deactivation retires processing resources without disconnecting an already-open editor.
    #[test]
    fn release_and_reprepare_preserve_shared_transport_identity() {
        let instance = Instance::new();
        assert_eq!(
            instance.prepare(48_000.0, 2, false, 256),
            Some(PreparedProcessing {
                latency_samples: 4352,
                tail_samples: 4096,
            })
        );
        instance
            .audio
            .try_with(image_control_dsp::Imager::release)
            .expect("stopped release");
        instance
            .audio
            .try_with(|imager| {
                assert!(std::sync::Arc::ptr_eq(&instance.shared, &imager.shared()));
                assert_eq!(imager.latency_samples(), 0);
            })
            .expect("same transport");
        assert_eq!(
            instance.prepare(48_000.0, 1, true, 256),
            Some(PreparedProcessing {
                latency_samples: 4352,
                tail_samples: 4096,
            })
        );
        instance
            .audio
            .try_with(|imager| {
                assert!(std::sync::Arc::ptr_eq(&instance.shared, &imager.shared()));
            })
            .expect("same transport after reactivation");
    }
}
