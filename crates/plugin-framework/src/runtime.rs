//! Format-independent instance ownership, stopped preparation, and the block core shared by host adapters.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::audio::AudioState;
use crate::description::{BusLayout, PluginDescription, PluginParts, Preparation, PreparedProcessing};
use crate::geometry::EditorGeometry;
use crate::timing::Timing;
use crate::values::ParameterOffsets;

/// Format-specific sample access for one host block, implemented by each plugin format adapter.
///
/// Implementations read both input channels of a frame before any output write of that frame,
/// so hosts may legally alias input and output buffers.
/// A mono input is duplicated into both lanes, and a mono output takes only the first lane.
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

/// Parameters, monitoring, geometry, and exclusively admitted processing of one plugin instance.
pub struct Instance<P: PluginDescription> {
    /// Authoritative sound controls, independent of mutable processing history.
    pub parameters: Arc<P::Parameters>,
    /// Processing targets and analysis transport, never replaced while callbacks run.
    pub shared: Arc<P::Shared>,
    /// Coherent logical geometry survives native view destruction.
    pub geometry: Arc<EditorGeometry>,
    /// Mutable processing history, accessed only through bounded admission.
    pub audio: AudioState<P::Processor>,
    /// Latency and tail of the prepared processing, readable from any thread.
    pub timing: Arc<Timing<P>>,
    /// Set when processing panicked, so later blocks output silence
    /// instead of using processing history that the panic may have left inconsistent.
    /// A successful preparation clears it.
    poisoned: AtomicBool,
}

/// Whether one host block reached the processor or was replaced by silence.
///
/// A block is rejected when admission overlaps a lifecycle call, when processing panics,
/// or while the instance stays poisoned after an earlier panic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockOutcome {
    /// The processor wrote the output.
    Processed,
    /// The output is silence.
    Rejected,
}

impl<P: PluginDescription> Instance<P> {
    /// Allocates controls and transport before exposing the instance to a host.
    #[must_use]
    pub fn new() -> Self {
        let PluginParts {
            parameters,
            shared,
            processor,
        } = P::create();
        let parameters = Arc::new(parameters);
        Self {
            timing: Arc::new(Timing::new(Arc::clone(&parameters))),
            parameters,
            shared,
            geometry: Arc::new(EditorGeometry::new(P::EDITOR_SIZES)),
            audio: AudioState::new(processor),
            poisoned: AtomicBool::new(false),
        }
    }

    /// Prepares stopped processing outside realtime callbacks
    /// and returns the latency and finite tail that it has with the current parameters.
    /// The plugin decides whether it refuses an unusable sample rate or falls back to another one.
    /// A panic during preparation poisons the instance and reports failure.
    /// Successful preparation rebuilds every processing history, so it clears an earlier poisoning.
    pub fn prepare(
        &self,
        sample_rate: f64,
        layout: BusLayout,
        offline: bool,
        maximum_frames: u32,
    ) -> Option<PreparedProcessing> {
        if !P::BUS_LAYOUTS.contains(&layout) || maximum_frames == 0 {
            return None;
        }
        let prepared = catch_unwind(AssertUnwindSafe(|| {
            self.audio.try_with(|processor| {
                P::publish(&self.parameters, &self.shared);
                P::prepare(
                    processor,
                    Preparation {
                        sample_rate,
                        layout,
                        offline,
                    },
                )
            })
        }));
        let Ok(report) = prepared else {
            self.poisoned.store(true, Ordering::Relaxed);
            return None;
        };
        let report = report??;
        self.poisoned.store(false, Ordering::Relaxed);
        P::set_maximum_block_frames(&self.shared, maximum_frames);
        P::set_processing_active(&self.shared, false);
        P::invalidate_monitoring(&self.shared);
        self.timing.publish(report);
        Some(self.timing.current())
    }

    /// Publishes the current parameters and clears the processing history.
    /// Returns whether the instance was not processing at the same time.
    pub fn reset(&self) -> bool {
        self.audio
            .try_with(|processor| {
                P::publish(&self.parameters, &self.shared);
                P::reset(processor);
            })
            .is_some()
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
    pub fn process_block(
        &self,
        audio: &mut impl BlockAudio,
        frames: usize,
        offsets: &ParameterOffsets,
    ) -> BlockOutcome {
        // Decaying histories reach the subnormal range after the input stops, so the block flushes them to zero.
        let _guard = plugin_shared_dsp::DenormalGuard::new();
        if !self.poisoned.load(Ordering::Relaxed) {
            let processed = catch_unwind(AssertUnwindSafe(|| {
                self.audio.try_with(|processor| {
                    P::publish(&self.parameters, &self.shared);
                    P::begin_block(processor, offsets);
                    for index in 0..frames {
                        let frame = audio.read_frame(index);
                        audio.write_frame(index, P::process_frame(processor, frame));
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
}

impl<P: PluginDescription> Default for Instance<P> {
    fn default() -> Self {
        Self::new()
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
    use std::sync::Arc;

    use super::{BlockAudio, BlockOutcome, Instance, contain_panic};
    use crate::description::{BusLayout, PreparedProcessing};
    use crate::test_plugin::{TestBlock, TestPlugin};
    use crate::values::ParameterOffsets;

    /// A panicking block outputs silence, releases admission, and keeps later blocks silent until preparation.
    #[test]
    fn panicking_blocks_output_silence_until_the_next_preparation() {
        let instance = Instance::<TestPlugin>::new();
        let prepare = || {
            instance
                .prepare(48_000.0, BusLayout::STEREO, true, 64)
                .expect("prepared")
        };
        prepare();
        let mut block = TestBlock::new(vec![[0.5, -0.5]; 64]);
        instance.shared.request_panic();
        for _ in 0..2 {
            block.output.fill([1.0, 1.0]);
            assert_eq!(
                instance.process_block(&mut block, 64, &ParameterOffsets::default()),
                BlockOutcome::Rejected
            );
            assert!(block.output.iter().flatten().all(|sample| sample.to_bits() == 0));
            assert!(instance.audio.try_with(|_| ()).is_some());
        }
        prepare();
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

    /// Unsupported layouts, rates, and block sizes are refused without disturbing the prepared processing.
    #[test]
    fn invalid_preparations_are_refused() {
        let instance = Instance::<TestPlugin>::new();
        let expected = Some(PreparedProcessing {
            latency_samples: 480,
            tail_samples: 960,
        });
        assert_eq!(
            instance.prepare(48_000.0, BusLayout::MONO_TO_STEREO, false, 256),
            expected
        );
        for rate in [f64::NAN, f64::INFINITY, 0.0, -48_000.0, 3_000_000.0] {
            assert_eq!(instance.prepare(rate, BusLayout::STEREO, false, 256), None);
        }
        assert_eq!(instance.prepare(48_000.0, BusLayout::STEREO, false, 0), None);
        let unsupported = BusLayout {
            input: BusLayout::STEREO.input,
            output: BusLayout::MONO.output,
        };
        assert_eq!(instance.prepare(48_000.0, unsupported, false, 256), None);
        assert_eq!(instance.prepare(48_000.0, BusLayout::MONO, true, 256), expected);
        let shared = Arc::clone(&instance.shared);
        assert!(instance.reset());
        assert!(Arc::ptr_eq(&shared, &instance.shared));
        let mut block = TestBlock::new(vec![[0.5; 2]; 4]);
        block.write_silence(4);
        assert!(block.output.iter().flatten().all(|sample| sample.to_bits() == 0));
    }
}
