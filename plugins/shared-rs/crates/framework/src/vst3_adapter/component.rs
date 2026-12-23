//! Single-component VST3 lifecycle, block-rate automation, and alias-safe raw host sample access.
//!
//! Mutable processing has exclusive atomic admission. Sound state uses independent atomics,
//! and detached window geometry uses a separate short lock that audio processing never enters.

#![expect(
    unsafe_code,
    reason = "implements VST3 lifecycle and the raw audio-buffer ABI boundary"
)]

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use vst3::Steinberg::Vst::{
    BusDirections_, BusInfo, BusInfo_::BusFlags_, BusTypes_, IAudioProcessor, IAudioProcessorTrait, IComponent,
    IComponentHandler, IComponentTrait, IEditController, IParamValueQueueTrait as _, IParameterChanges,
    IParameterChangesTrait as _, IProcessContextRequirements, IProcessContextRequirementsTrait, IoMode, MediaTypes_,
    ProcessData, ProcessModes_, ProcessSetup, RoutingInfo, SpeakerArr, SpeakerArrangement, SymbolicSampleSizes_,
};
use vst3::Steinberg::{
    FUnknown, IBStream, IPluginBaseTrait, TBool, TUID, kInternalError, kInvalidArgument, kNotImplemented, kResultFalse,
    kResultOk, kResultTrue, tresult,
};
use vst3::{Class, ComPtr, ComRef};

use super::enums::{to_i32, to_u32};
use super::notifications::LatencyNotifications;
use super::state;
use super::text::write_utf16;
use crate::description::{BusLayout, ChannelLayout, PluginDescription};
use crate::runtime::{BlockAudio, BlockOutcome, Instance, contain_panic};
use crate::values::ParameterOffsets;

#[cfg(test)]
#[path = "component_tests.rs"]
mod component_tests;

/// Bounds queue traversal independently of malformed host counts.
const MAXIMUM_PARAMETER_QUEUES: i32 = 1024;

/// One COM object implements both processor and controller with a shared parameter allocation.
pub struct Component<P: PluginDescription> {
    /// Format-independent sound, monitoring, geometry, and exclusive processing ownership.
    instance: Instance<P>,
    /// UI-only shared COM owner. Arc copies execute no host reference-count callbacks under the lock.
    /// Installation, replacement, termination, and UI calls release COM owners outside this mutex.
    pub(super) handler: Arc<Mutex<Option<Arc<ComPtr<IComponentHandler>>>>>,
    /// Coalesced host restart requests, delivered only by SDK-defined UI lifecycle calls.
    latency_notifications: LatencyNotifications,
    /// Position of the current arrangement in the plugin's list.
    layout: AtomicUsize,
    /// Largest accepted host block, zero before setup.
    maximum_frames: AtomicI32,
    /// Prepared latency readable without entering DSP.
    latency_samples: AtomicU32,
    /// Prepared finite ringing beyond the latency-compensated endpoint.
    tail_samples: AtomicU32,
    /// Whether the host activated the audio component.
    active: AtomicBool,
}

/// Raw channel pointers of one validated VST3 block, holding no Rust references into host buffers.
///
/// Only `process` constructs it, after checking these invariants for the block's frame count:
/// every output pointer of an active channel is non-null and writable,
/// and every input pointer of an active, non-silent channel is non-null and readable.
/// Inputs and outputs may alias, which the frame-at-a-time read-then-write order supports.
struct RawBlock {
    /// First input channel, unread when `left_silent` is set.
    left_input: *mut f32,
    /// Second input channel, unread for a mono input or when `right_silent` is set.
    right_input: *mut f32,
    /// First output channel.
    left_output: *mut f32,
    /// Second output channel, unused for a mono output.
    right_output: *mut f32,
    /// The host marked the first input channel silent.
    left_silent: bool,
    /// The host marked the second input channel silent.
    right_silent: bool,
    /// Whether the activated arrangement has two input channels.
    stereo_input: bool,
    /// Whether the activated arrangement has two output channels.
    stereo_output: bool,
}

impl<P: PluginDescription> std::ops::Deref for Component<P> {
    type Target = Instance<P>;

    /// Shares format-independent fields without duplicating parameter or DSP ownership.
    fn deref(&self) -> &Instance<P> {
        &self.instance
    }
}

impl<P: PluginDescription> Class for Component<P> {
    type Interfaces = (
        IComponent,
        IAudioProcessor,
        IEditController,
        IProcessContextRequirements,
    );
}

impl<P: PluginDescription> Component<P> {
    /// Allocates transport and controls before exposing any COM interface to the host.
    /// The arrangement starts at stereo when the plugin supports it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            instance: Instance::new(),
            handler: Arc::new(Mutex::new(None)),
            latency_notifications: LatencyNotifications::new(),
            layout: AtomicUsize::new(layout_position::<P>(BusLayout::default_of::<P>()).unwrap_or_default()),
            maximum_frames: AtomicI32::new(0),
            latency_samples: AtomicU32::new(0),
            tail_samples: AtomicU32::new(0),
            active: AtomicBool::new(false),
        }
    }

    /// Flushes detached latency restart requests without retaining mutable DSP or handler-lock ownership.
    ///
    /// # Safety
    /// The caller must be a host UI-thread callback, as annotated in the native VST3 SDK.
    pub(super) unsafe fn flush_latency_notifications(&self) {
        // SAFETY: the caller provides the SDK UI-thread context. No mutable DSP admission is held here.
        unsafe { self.latency_notifications.flush(&self.handler) };
    }

    /// Returns the current arrangement.
    fn layout(&self) -> BusLayout {
        P::BUS_LAYOUTS
            .get(self.layout.load(Ordering::Relaxed))
            .copied()
            .unwrap_or(BusLayout::STEREO)
    }

    /// Applies each queue's final finite point at block rate, including zero-sample flushes,
    /// and returns the points' sample offsets, clamped to the block.
    fn apply_automation(&self, changes: *mut IParameterChanges, frames: i32) -> ParameterOffsets {
        let mut offsets = ParameterOffsets::default();
        // SAFETY: VST3 provides a valid changes object for this callback, or null.
        let Some(changes) = (unsafe { ComRef::from_raw(changes) }) else {
            return offsets;
        };
        // SAFETY: the changes object remains alive until process returns.
        let count = unsafe { changes.getParameterCount() }.clamp(0, MAXIMUM_PARAMETER_QUEUES);
        for index in 0..count {
            // SAFETY: the requested queue is within the host-reported count.
            let Some(queue) = (unsafe { ComRef::from_raw(changes.getParameterData(index)) }) else {
                continue;
            };
            // SAFETY: queue metadata is valid for this processing call.
            let (id, count) = unsafe { (queue.getParameterId(), queue.getPointCount()) };
            if count <= 0 {
                continue;
            }
            let mut offset = 0;
            let mut value = 0.0;
            // SAFETY: the final point index is in range and both output slots are writable.
            if unsafe { queue.getPoint(count - 1, &raw mut offset, &raw mut value) } == kResultOk
                && self.parameters.set(id, value)
            {
                offsets.record(id, offset.clamp(0, (frames - 1).max(0)).cast_unsigned());
            }
        }
        offsets
    }
}

impl<P: PluginDescription> IProcessContextRequirementsTrait for Component<P> {
    unsafe fn getProcessContextRequirements(&self) -> u32 {
        // Audio processing needs no transport, musical-position, or clock context.
        0
    }
}

impl<P: PluginDescription> Default for Component<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: PluginDescription> IPluginBaseTrait for Component<P> {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        self.active.store(false, Ordering::Release);
        P::set_processing_active(&self.shared, false);
        P::invalidate_monitoring(&self.shared);
        self.latency_notifications.clear();
        let old = self
            .handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(old);
        kResultOk
    }
}

impl<P: PluginDescription> IComponentTrait for Component<P> {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        // The controller is obtained through queryInterface on this same object.
        kNotImplemented
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, media: i32, direction: i32) -> i32 {
        i32::from(valid_bus(media, direction, 0))
    }

    unsafe fn getBusInfo(&self, media: i32, direction: i32, index: i32, bus: *mut BusInfo) -> tresult {
        if !valid_bus(media, direction, index) || bus.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the host provides one writable bus description.
        let bus = unsafe { &mut *bus };
        bus.mediaType = media;
        bus.direction = direction;
        let input = direction == to_i32(BusDirections_::kInput);
        bus.channelCount = bus_channels(self.layout(), input).channels().cast_signed();
        write_utf16(if input { "Input" } else { "Output" }, &mut bus.name);
        bus.busType = to_i32(BusTypes_::kMain);
        bus.flags = to_u32(BusFlags_::kDefaultActive);
        kResultOk
    }

    unsafe fn getRoutingInfo(&self, _input: *mut RoutingInfo, _output: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(&self, media: i32, direction: i32, index: i32, _state: TBool) -> tresult {
        if valid_bus(media, direction, index) {
            kResultOk
        } else {
            kInvalidArgument
        }
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        if state != 0 && self.maximum_frames.load(Ordering::Relaxed) <= 0 {
            return kResultFalse;
        }
        if state != 0 && !self.instance.reset() {
            return kResultFalse;
        }
        self.active.store(state != 0, Ordering::Release);
        if state == 0 {
            P::set_processing_active(&self.shared, false);
        }
        P::invalidate_monitoring(&self.shared);
        kResultOk
    }

    unsafe fn setState(&self, stream: *mut IBStream) -> tresult {
        contain_panic(kInternalError, || {
            // SAFETY: the host supplies a live stream for this non-audio callback, or null.
            if unsafe { state::restore(stream, &self.instance) }.is_ok() {
                kResultOk
            } else {
                kResultFalse
            }
        })
    }

    unsafe fn getState(&self, stream: *mut IBStream) -> tresult {
        contain_panic(kInternalError, || {
            // SAFETY: the host supplies a writable stream for this non-audio callback, or null.
            if unsafe { state::save(stream, &self.instance) }.is_ok() {
                kResultOk
            } else {
                kResultFalse
            }
        })
    }
}

impl<P: PluginDescription> IAudioProcessorTrait for Component<P> {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        input_count: i32,
        outputs: *mut SpeakerArrangement,
        output_count: i32,
    ) -> tresult {
        if self.active.load(Ordering::Relaxed)
            || input_count != 1
            || output_count != 1
            || inputs.is_null()
            || outputs.is_null()
        {
            return kResultFalse;
        }
        // SAFETY: the host provides one readable arrangement in each non-null array.
        let (input, output) = unsafe { (inputs.read(), outputs.read()) };
        let (Some(input), Some(output)) = (channel_layout(input), channel_layout(output)) else {
            return kResultFalse;
        };
        let layout = BusLayout { input, output };
        let Some(position) = layout_position::<P>(layout) else {
            return kResultFalse;
        };
        if self
            .audio
            .try_with(|processor| P::set_layout(processor, layout))
            .is_none()
        {
            return kResultFalse;
        }
        self.layout.store(position, Ordering::Relaxed);
        kResultTrue
    }

    unsafe fn getBusArrangement(&self, direction: i32, index: i32, arrangement: *mut SpeakerArrangement) -> tresult {
        if !valid_bus(to_i32(MediaTypes_::kAudio), direction, index) || arrangement.is_null() {
            return kInvalidArgument;
        }
        let channels = bus_channels(self.layout(), direction == to_i32(BusDirections_::kInput));
        // SAFETY: the host provides one writable arrangement output.
        unsafe { arrangement.write(speaker_arrangement(channels)) };
        kResultOk
    }

    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size == to_i32(SymbolicSampleSizes_::kSample32) {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn getLatencySamples(&self) -> u32 {
        self.latency_samples.load(Ordering::Relaxed)
    }

    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        if setup.is_null() || self.active.load(Ordering::Relaxed) {
            return kInvalidArgument;
        }
        // SAFETY: the host provides a readable setup for this lifecycle call.
        let setup = unsafe { &*setup };
        if !setup.sampleRate.is_finite()
            || setup.sampleRate <= 0.0
            || setup.maxSamplesPerBlock <= 0
            || setup.symbolicSampleSize != to_i32(SymbolicSampleSizes_::kSample32)
            || ![
                to_i32(ProcessModes_::kRealtime),
                to_i32(ProcessModes_::kPrefetch),
                to_i32(ProcessModes_::kOffline),
            ]
            .contains(&setup.processMode)
        {
            return kResultFalse;
        }
        // Preparation may allocate and design kernels, but occurs before real-time callbacks begin.
        let Some(prepared) = self.instance.prepare(
            setup.sampleRate,
            self.layout(),
            setup.processMode == to_i32(ProcessModes_::kOffline),
            setup.maxSamplesPerBlock as u32,
        ) else {
            return kResultFalse;
        };
        let previous_latency = self.latency_samples.swap(prepared.latency_samples, Ordering::Relaxed);
        self.tail_samples.store(prepared.tail_samples, Ordering::Relaxed);
        self.maximum_frames.store(setup.maxSamplesPerBlock, Ordering::Relaxed);
        if previous_latency != prepared.latency_samples {
            self.latency_notifications.request();
        }
        // SAFETY: ivstaudioprocessor.h annotates setupProcessing as UI-thread, matching restartComponent.
        // Preparation has released mutable DSP admission and every prepared report is published before reentry.
        unsafe { self.flush_latency_notifications() };
        kResultOk
    }

    unsafe fn setProcessing(&self, state: TBool) -> tresult {
        // Both transitions participate in admission so reset never aliases an overlapping callback.
        let admitted = if state != 0 {
            self.instance.reset()
        } else {
            self.audio.try_with(|_| ()).is_some()
        };
        if admitted {
            P::set_processing_active(&self.shared, state != 0);
            P::invalidate_monitoring(&self.shared);
            kResultOk
        } else {
            kResultFalse
        }
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        if data.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the host provides process metadata valid until callback return.
        let data = unsafe { &*data };
        if data.numSamples < 0
            || data.numSamples > self.maximum_frames.load(Ordering::Relaxed)
            || data.symbolicSampleSize != to_i32(SymbolicSampleSizes_::kSample32)
        {
            return kInvalidArgument;
        }
        let offsets = self.apply_automation(data.inputParameterChanges, data.numSamples);
        if data.numSamples == 0 {
            return kResultOk;
        }
        if !self.active.load(Ordering::Relaxed)
            || data.numInputs != 1
            || data.numOutputs != 1
            || data.inputs.is_null()
            || data.outputs.is_null()
        {
            return kInvalidArgument;
        }
        // Copy bus metadata by value, creating no Rust references that could alias in-place bus writes.
        // SAFETY: the host supplies one initialized input and output bus. They may be the same allocation.
        let (input, output) = unsafe { (data.inputs.read(), data.outputs.read()) };
        let layout = self.layout();
        if input.numChannels != layout.input.channels().cast_signed()
            || output.numChannels != layout.output.channels().cast_signed()
        {
            return kInvalidArgument;
        }
        // SAFETY: validated sample32 buses select the channelBuffers32 union member.
        let (inputs, outputs) = unsafe { (input.__field0.channelBuffers32, output.__field0.channelBuffers32) };
        if inputs.is_null() || outputs.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: each channel array contains at least the declared first channel.
        let (left_input, left_output) = unsafe { (inputs.read(), outputs.read()) };
        let stereo_input = layout.input == ChannelLayout::Stereo;
        let stereo_output = layout.output == ChannelLayout::Stereo;
        let right_input = if stereo_input {
            // SAFETY: a stereo input array contains two channel entries.
            unsafe { inputs.add(1).read() }
        } else {
            std::ptr::null_mut()
        };
        let right_output = if stereo_output {
            // SAFETY: a stereo output array contains two channel entries.
            unsafe { outputs.add(1).read() }
        } else {
            std::ptr::null_mut()
        };
        let left_silent = input.silenceFlags & 1 != 0;
        let right_silent = input.silenceFlags & 2 != 0;
        if left_output.is_null()
            || (!left_silent && left_input.is_null())
            || (stereo_output && right_output.is_null())
            || (stereo_input && !right_silent && right_input.is_null())
        {
            return kInvalidArgument;
        }
        // The checks above establish every `RawBlock` invariant for numSamples frames.
        let mut block = RawBlock {
            left_input,
            right_input,
            left_output,
            right_output,
            left_silent,
            right_silent,
            stereo_input,
            stereo_output,
        };
        let silence_flags = match self
            .instance
            .process_block(&mut block, data.numSamples as usize, &offsets)
        {
            BlockOutcome::Processed => 0,
            BlockOutcome::Rejected => (1_u64 << layout.output.channels()) - 1,
        };
        // SAFETY: the host grants writable output bus metadata, and bus copies hold no references into it.
        unsafe { (*data.outputs).silenceFlags = silence_flags };
        kResultOk
    }

    unsafe fn getTailSamples(&self) -> u32 {
        self.tail_samples.load(Ordering::Relaxed)
    }
}

impl BlockAudio for RawBlock {
    /// Reads both inputs by value before any output of the frame is written.
    fn read_frame(&self, index: usize) -> [f32; 2] {
        let left = if self.left_silent {
            0.0
        } else {
            // SAFETY: non-silent channel buffers cover the block's readable samples.
            unsafe { self.left_input.add(index).read() }
        };
        if !self.stereo_input {
            return [left, left];
        }
        let right = if self.right_silent {
            0.0
        } else {
            // SAFETY: the second non-silent channel covers the block's readable samples.
            unsafe { self.right_input.add(index).read() }
        };
        [left, right]
    }

    /// Writes the active output channels without creating sample references.
    fn write_frame(&mut self, index: usize, frame: [f32; 2]) {
        // SAFETY: output channels cover the block's writable samples, with no live Rust sample references.
        unsafe {
            self.left_output.add(index).write(frame[0]);
            if self.stereo_output {
                self.right_output.add(index).write(frame[1]);
            }
        }
    }
}

/// Returns the channels of one direction of an arrangement.
const fn bus_channels(layout: BusLayout, input: bool) -> ChannelLayout {
    if input { layout.input } else { layout.output }
}

/// Returns the supported channels of an SDK arrangement.
const fn channel_layout(arrangement: SpeakerArrangement) -> Option<ChannelLayout> {
    match arrangement {
        SpeakerArr::kMono => Some(ChannelLayout::Mono),
        SpeakerArr::kStereo => Some(ChannelLayout::Stereo),
        _ => None,
    }
}

/// Returns the SDK arrangement of a bus.
const fn speaker_arrangement(channels: ChannelLayout) -> SpeakerArrangement {
    match channels {
        ChannelLayout::Mono => SpeakerArr::kMono,
        ChannelLayout::Stereo => SpeakerArr::kStereo,
    }
}

/// Finds an arrangement in the plugin's list.
fn layout_position<P: PluginDescription>(layout: BusLayout) -> Option<usize> {
    P::BUS_LAYOUTS.iter().position(|supported| *supported == layout)
}

/// Validates supported main audio buses and rejects MIDI, auxiliary, and invalid direction queries.
fn valid_bus(media: i32, direction: i32, index: i32) -> bool {
    media == to_i32(MediaTypes_::kAudio)
        && index == 0
        && (direction == to_i32(BusDirections_::kInput) || direction == to_i32(BusDirections_::kOutput))
}
