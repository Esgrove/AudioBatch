//! A small complete plugin for the tests of the host adapters: a gain with a known delay, without GUI dependencies.

#[cfg(feature = "editor")]
use std::cell::Cell;
use std::collections::VecDeque;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::description::{BusLayout, PluginDescription, PluginIdentity, PluginParts, Preparation, PreparedProcessing};
#[cfg(feature = "editor")]
use crate::description::{EditorAttachment, NativeDimensions, NativeEditor};
use crate::geometry::{EditorDimensions, EditorGeometry, EditorLimits, EditorSizes, LogicalSize};
use crate::runtime::{BlockAudio, Instance};
use crate::store::ParameterStore;
use crate::test_schema::{BYPASS, GAIN, MODE, SCHEMA};
use crate::values::{NormalizedValues, ParameterOffsets};
use crate::{MAXIMUM_STATE_BYTES, StateError};

/// Editor limits of the test plugin.
pub static EDITOR_SIZES: EditorSizes = EditorSizes {
    default: EditorDimensions {
        width: 1000,
        height: 764,
    },
    minimum: EditorDimensions {
        width: 760,
        height: 600,
    },
    maximum: EditorDimensions {
        width: 4096,
        height: 4096,
    },
};

/// Editor limits of the direct mode, whose layout has a fixed height.
pub const DIRECT_LIMITS: EditorLimits = EditorLimits {
    minimum: EditorDimensions {
        width: 800,
        height: 640,
    },
    maximum: EditorDimensions {
        width: 1400,
        height: 640,
    },
};

/// Marker of the test plugin.
pub struct TestPlugin;

/// Parameters of the test plugin, which remember nothing beyond the store.
pub struct TestParameters(ParameterStore);

/// Targets of the test processor and the notifications that adapters sent.
#[derive(Default)]
pub struct TestShared {
    /// Linear gain as `f32` bits.
    gain: AtomicU32,
    /// Whether audio skips the delay.
    direct: AtomicBool,
    /// Whether the next block panics.
    panic_requested: AtomicBool,
    /// Whether the host processes audio.
    pub processing: AtomicBool,
    /// Largest announced block.
    pub maximum_frames: AtomicU32,
    /// Number of monitoring invalidations.
    pub invalidations: AtomicU64,
}

/// Delay line behind a gain, which the direct mode skips. Unprepared, it passes audio through without delay.
pub struct TestProcessor {
    /// Targets of the gain.
    shared: Arc<TestShared>,
    /// Frames that wait for the end of the delay.
    delay: VecDeque<[f32; 2]>,
    /// Gain of the current block.
    gain: f32,
    /// Whether the current block skips the delay.
    direct: bool,
    /// Arrangement of the last preparation or layout change.
    pub layout: BusLayout,
    /// Whether the host renders without a deadline.
    pub offline: bool,
    /// Offset of the gain in the last block.
    pub gain_offset: u32,
}

/// Sample storage for driving the block core directly.
pub struct TestBlock {
    /// Input frames read by the core.
    pub input: Vec<[f32; 2]>,
    /// Output frames written by the core.
    pub output: Vec<[f32; 2]>,
}

/// Editor without a native window, which only remembers what the adapters asked for.
#[cfg(feature = "editor")]
pub struct TestEditor {
    /// Size of the pretended window.
    pub size: Cell<NativeDimensions>,
    /// Whether the window would be visible.
    pub visible: Cell<bool>,
    /// Route of the edits to the host, closed with the editor.
    pub binding: std::rc::Rc<dyn crate::EditorBinding>,
}

/// Saved document of the test plugin.
#[derive(Deserialize, Serialize)]
struct TestState {
    /// Version of the sound.
    version: u32,
    /// Every parameter value.
    parameters: NormalizedValues,
    /// Editor size.
    geometry: LogicalSize,
}

impl PluginDescription for TestPlugin {
    type Parameters = TestParameters;
    type Shared = TestShared;
    type Processor = TestProcessor;
    #[cfg(feature = "editor")]
    type Editor = TestEditor;

    const IDENTITY: PluginIdentity = PluginIdentity {
        name: "Test Plugin",
        bundle_id: "com.example.test-plugin",
        vendor: "Example",
        version: "1.2.3",
        url: "https://example.com",
        email: "plugins@example.com",
        description: "Delayed gain",
        component_id: [1, 2, 3, 4],
        vst3_categories: "Fx",
        clap_features: &[c"audio-effect"],
        audio_unit_table_magic: 0x5465_7374,
    };
    const SCHEMA: &'static crate::SoundSchema = &SCHEMA;
    const BYPASS_PARAMETER: u32 = BYPASS;
    const BUS_LAYOUTS: &'static [BusLayout] = &[BusLayout::MONO, BusLayout::STEREO, BusLayout::MONO_TO_STEREO];
    const EDITOR_SIZES: &'static EditorSizes = &EDITOR_SIZES;

    fn create() -> PluginParts<Self> {
        let shared = Arc::new(TestShared::default());
        PluginParts {
            parameters: TestParameters(ParameterStore::new(&SCHEMA)),
            shared: Arc::clone(&shared),
            processor: TestProcessor {
                shared,
                delay: VecDeque::new(),
                gain: 1.0,
                direct: false,
                layout: BusLayout::STEREO,
                offline: false,
                gain_offset: 0,
            },
        }
    }

    /// The direct mode has a layout of its own.
    fn prepare_editor(parameters: &TestParameters, geometry: &EditorGeometry) {
        let limits = if is_direct(parameters) {
            DIRECT_LIMITS
        } else {
            EDITOR_SIZES.limits()
        };
        geometry.set_limits(limits);
        geometry.publish(geometry.snapshot().clamped(&limits));
    }

    fn publish(parameters: &TestParameters, shared: &TestShared) {
        let decibels = SCHEMA
            .parameter(GAIN)
            .zip(parameters.get(GAIN))
            .map_or(0.0, |(spec, value)| spec.normalized_to_plain(value));
        let gain = 10.0_f64.powf(decibels * 0.05) as f32;
        shared.gain.store(gain.to_bits(), Ordering::Relaxed);
        shared.direct.store(is_direct(parameters), Ordering::Relaxed);
    }

    fn set_layout(processor: &mut TestProcessor, layout: BusLayout) {
        processor.layout = layout;
    }

    fn set_offline(processor: &mut TestProcessor, offline: bool) {
        processor.offline = offline;
    }

    /// Reports ten milliseconds of latency for the delayed mode, and twice that as its tail.
    fn prepare(processor: &mut TestProcessor, preparation: Preparation) -> Option<PreparedProcessing> {
        if !(1.0..=1_000_000.0).contains(&preparation.sample_rate) {
            return None;
        }
        let latency = (preparation.sample_rate * 0.01) as u32;
        processor.layout = preparation.layout;
        processor.offline = preparation.offline;
        processor.delay = std::iter::repeat_n([0.0; 2], latency as usize).collect();
        Some(PreparedProcessing {
            latency_samples: latency,
            tail_samples: 2 * latency,
        })
    }

    /// The direct mode has neither latency nor a tail.
    fn current_processing(parameters: &TestParameters, prepared: PreparedProcessing) -> PreparedProcessing {
        if is_direct(parameters) {
            PreparedProcessing::default()
        } else {
            prepared
        }
    }

    fn reset(processor: &mut TestProcessor) {
        processor.delay.iter_mut().for_each(|frame| *frame = [0.0; 2]);
    }

    fn release(processor: &mut TestProcessor) {
        processor.delay = VecDeque::new();
    }

    fn begin_block(processor: &mut TestProcessor, offsets: &ParameterOffsets) {
        assert!(
            !processor.shared.panic_requested.swap(false, Ordering::Relaxed),
            "requested block panic"
        );
        processor.gain = f32::from_bits(processor.shared.gain.load(Ordering::Relaxed));
        processor.direct = processor.shared.direct.load(Ordering::Relaxed);
        processor.gain_offset = offsets.get(GAIN);
    }

    fn process_frame(processor: &mut TestProcessor, input: [f32; 2]) -> [f32; 2] {
        processor.delay.push_back(input);
        let delayed = processor.delay.pop_front().unwrap_or(input);
        let output = if processor.direct { input } else { delayed };
        output.map(|sample| sample * processor.gain)
    }

    fn set_processing_active(shared: &TestShared, active: bool) {
        shared.processing.store(active, Ordering::Relaxed);
    }

    fn set_maximum_block_frames(shared: &TestShared, frames: u32) {
        shared.maximum_frames.store(frames, Ordering::Relaxed);
    }

    fn invalidate_monitoring(shared: &TestShared) {
        shared.invalidations.fetch_add(1, Ordering::Relaxed);
    }

    fn save_state(instance: &Instance<Self>) -> Result<Vec<u8>, StateError> {
        Ok(serde_json::to_vec(&TestState {
            version: SCHEMA.version(),
            parameters: instance.parameters.values(),
            geometry: instance.geometry.snapshot(),
        })?)
    }

    fn restore_state(instance: &Instance<Self>, bytes: &[u8]) -> Result<(), StateError> {
        if bytes.len() > MAXIMUM_STATE_BYTES {
            return Err(StateError::Invalid);
        }
        let state: TestState = serde_json::from_slice(bytes)?;
        let recalled = SCHEMA.recalled_sound(state.version, state.parameters, None)?;
        if !state.geometry.is_within(&EDITOR_SIZES) {
            return Err(StateError::Invalid);
        }
        instance.parameters.recall(recalled);
        instance.geometry.publish(state.geometry);
        Ok(())
    }
}

impl Deref for TestParameters {
    type Target = ParameterStore;

    fn deref(&self) -> &ParameterStore {
        &self.0
    }
}

impl TestShared {
    /// Makes the next processed block panic.
    pub fn request_panic(&self) {
        self.panic_requested.store(true, Ordering::Relaxed);
    }
}

impl TestBlock {
    /// Starts with a silent output of the input's length.
    pub fn new(input: Vec<[f32; 2]>) -> Self {
        let output = vec![[0.0; 2]; input.len()];
        Self { input, output }
    }
}

impl BlockAudio for TestBlock {
    fn read_frame(&self, index: usize) -> [f32; 2] {
        self.input[index]
    }

    fn write_frame(&mut self, index: usize, frame: [f32; 2]) {
        self.output[index] = frame;
    }
}

#[cfg(feature = "editor")]
impl NativeEditor<TestPlugin> for TestEditor {
    type Error = std::io::Error;

    #[expect(
        unsafe_code,
        reason = "implements the trait's native attachment without using its pointer"
    )]
    unsafe fn attach(attachment: EditorAttachment<TestPlugin>) -> Result<Self, Self::Error> {
        let size = match attachment.size {
            crate::description::InitialSize::Native(size) => size,
            crate::description::InitialSize::Logical(size) => {
                let (width, height) = size.native(attachment.fallback_scale);
                NativeDimensions {
                    width: width as u32,
                    height: height as u32,
                }
            }
        };
        Ok(Self {
            size: Cell::new(size),
            visible: Cell::new(true),
            binding: attachment.binding,
        })
    }

    fn resize(&self, size: NativeDimensions) -> Result<(), Self::Error> {
        self.size.set(size);
        Ok(())
    }

    fn native_size(&self) -> Result<NativeDimensions, Self::Error> {
        Ok(self.size.get())
    }

    fn scale_factor(&self) -> Result<f64, Self::Error> {
        Ok(1.0)
    }

    fn set_scale_factor(&self, _scale: f64) -> Result<(), Self::Error> {
        Ok(())
    }

    fn set_visible(&self, visible: bool) -> Result<(), Self::Error> {
        self.visible.set(visible);
        Ok(())
    }

    fn close(&self) -> Result<(), Self::Error> {
        self.binding.close();
        Ok(())
    }
}

/// Whether the mode parameter selects the direct mode.
fn is_direct(parameters: &ParameterStore) -> bool {
    parameters.get(MODE).is_some_and(|mode| mode >= 0.5)
}
