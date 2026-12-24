//! Versioned C callback table that the native `AUv2` component of a plugin calls into.
//!
//! The Objective-C++ `AUEffectBase` subclass owns Audio Unit dispatch, stream formats, and the class-info container.
//! This table owns the plugin itself: parameters, state, processing, and the editor.
//! Every entry point contains Rust panics, so no unwind crosses the C boundary.
//! The layout is mirrored by the C++ header of the component, and both sides check it.
//! A plugin exports the table with `export_audio_unit`, which only macOS builds need.

#![expect(
    unsafe_code,
    reason = "implements the C ABI table and raw channel-pointer access for the native AU component"
)]

use std::any::Any;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::description::{BusLayout, ChannelLayout, PluginDescription, PreparedProcessing};
use crate::parameter::ParameterKind;
use crate::runtime::{BlockAudio, BlockOutcome, Instance, contain_panic};
use crate::values::ParameterOffsets;

#[cfg(feature = "editor")]
mod editor;

#[cfg(test)]
mod tests;

/// Incremented on every incompatible table or structure change. The component requires an exact match.
pub const TABLE_VERSION: u32 = 5;
/// Fixed byte length of a parameter or choice name, including the terminating zero.
pub const PARAMETER_NAME_BYTES: usize = 64;

/// Status codes returned by table functions. The component maps them to `OSStatus` values.
pub const STATUS_OK: i32 = 0;
/// An argument is null, out of range, or not finite.
pub const STATUS_INVALID_ARGUMENT: i32 = -1;
/// An overlapping lifecycle or processing call held processing admission.
pub const STATUS_BUSY: i32 = -2;
/// The call needs a prepared instance or rejected the supplied state.
pub const STATUS_INVALID_STATE: i32 = -3;
/// A Rust panic was contained. The instance is poisoned until the next preparation.
pub const STATUS_PANICKED: i32 = -4;

/// Unit classes of `AuParameterInfo::kind`, which the component maps to Audio Unit units and flags.
pub const PARAMETER_KIND_DECIBELS: u32 = 0;
/// Logarithmic frequency in hertz.
pub const PARAMETER_KIND_HERTZ: u32 = 1;
/// Dimensionless multiplier.
pub const PARAMETER_KIND_RATIO: u32 = 2;
/// Percentage.
pub const PARAMETER_KIND_PERCENT: u32 = 3;
/// Off/on switch.
pub const PARAMETER_KIND_SWITCH: u32 = 4;
/// Index of a named entry, which `parameter_choice` lists.
pub const PARAMETER_KIND_CHOICE: u32 = 5;

/// Bit of `AuParameterInfo::flags` that allows hosts to automate the parameter.
pub const PARAMETER_FLAG_AUTOMATABLE: u32 = 1;

/// Next editor token. Tokens start at one, so zero never names an instance.
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
/// Live instances by token. Locked only outside rendering, by creation, destruction, and editor lookups.
static REGISTRY: Mutex<Vec<RegisteredInstance>> = Mutex::new(Vec::new());

/// Opaque handle of an instance, which the component only passes back.
#[repr(C)]
pub struct AuHandle {
    /// Keeps the type opaque without a size.
    _private: [u8; 0],
}

/// Latency and tail of prepared processing with the current parameters.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AuPrepared {
    /// Input-to-output delay in samples.
    pub latency_samples: u32,
    /// Ringing beyond the latency-compensated endpoint in samples.
    pub tail_samples: u32,
}

/// Channels of the main input and output of one supported arrangement.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AuBusLayout {
    /// Number of input channels.
    pub input_channels: u32,
    /// Number of output channels.
    pub output_channels: u32,
}

/// Host-facing metadata of one parameter in plain units.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AuParameterInfo {
    /// Zero-terminated UTF-8 title.
    pub name: [c_char; PARAMETER_NAME_BYTES],
    /// Lowest plain value.
    pub minimum: f64,
    /// Highest plain value.
    pub maximum: f64,
    /// Plain value used for missing state and host resets.
    pub default_value: f64,
    /// Editing increment, or zero for continuous values.
    pub step: f64,
    /// Unit class, one of the `PARAMETER_KIND_*` values.
    pub kind: u32,
    /// Combination of the `PARAMETER_FLAG_*` bits.
    pub flags: u32,
}

/// Where in the next rendered slice the component received one parameter value, which it already stored.
/// Render starts that parameter's ramp at the offset while the parameter still holds the value.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AuParameterEvent {
    /// Stable parameter id.
    pub parameter: u32,
    /// Frame offset of the change within the rendered slice.
    pub offset: u32,
    /// Plain-unit value.
    pub value: f64,
}

/// Rust-owned bytes returned by `save_state` and released by `free_bytes`.
#[repr(C)]
#[derive(Debug)]
pub struct AuBytes {
    /// Start of the allocation, or null when empty.
    pub data: *mut u8,
    /// Number of initialized bytes.
    pub length: usize,
}

/// Smallest and largest size of an editor's container view in points.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AuEditorLimits {
    /// Smallest width.
    pub minimum_width: u32,
    /// Smallest height.
    pub minimum_height: u32,
    /// Largest width.
    pub maximum_width: u32,
    /// Largest height.
    pub maximum_height: u32,
}

/// Main-thread callbacks from the editor to the component, which forwards them to the host.
/// The component keeps `context` valid until `editor_close` returns for the same token.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AuHost {
    /// Component object that receives the callbacks.
    pub context: *mut c_void,
    /// Begins (`true`) or ends (`false`) an editor gesture on one parameter.
    pub gesture: Option<unsafe extern "C" fn(context: *mut c_void, parameter: u32, begin: bool)>,
    /// Reports an editor change of one parameter in plain units.
    pub changed: Option<unsafe extern "C" fn(context: *mut c_void, parameter: u32, value: f64)>,
    /// Asks the component to resize the editor's container view in points. Returns whether it accepted.
    pub request_resize: Option<unsafe extern "C" fn(context: *mut c_void, width: u32, height: u32) -> bool>,
}

/// Function table exported to the component. Field order and types are part of the versioned ABI.
#[repr(C)]
pub struct AuTable {
    /// Code of the plugin, so the component rejects an unrelated or corrupted export.
    pub magic: u32,
    /// Always `TABLE_VERSION`.
    pub version: u32,
    /// Byte size of this structure.
    pub size: u32,
    /// Number of stable parameter ids, which run from zero.
    pub parameter_count: u32,
    /// Creates an instance. Returns null only when a panic was contained.
    pub create: unsafe extern "C" fn() -> *const AuHandle,
    /// Destroys an instance after the component stops every other call on it.
    pub destroy: unsafe extern "C" fn(instance: *const AuHandle),
    /// Returns the instance's unique editor token, which stays invalid after `destroy`.
    pub token: unsafe extern "C" fn(instance: *const AuHandle) -> u64,
    /// Writes one supported arrangement, and rejects an index past the last one.
    pub bus_layout: unsafe extern "C" fn(index: u32, layout: *mut AuBusLayout) -> i32,
    /// Prepares processing of a supported arrangement outside the render thread.
    pub prepare: unsafe extern "C" fn(
        instance: *const AuHandle,
        sample_rate: f64,
        input_channels: u32,
        output_channels: u32,
        maximum_frames: u32,
        prepared: *mut AuPrepared,
    ) -> i32,
    /// Releases prepared processing outside the render thread.
    pub release: unsafe extern "C" fn(instance: *const AuHandle) -> i32,
    /// Clears processing history without waiting.
    pub reset: unsafe extern "C" fn(instance: *const AuHandle) -> i32,
    /// Selects synchronous offline kernel design outside the render thread.
    pub set_offline: unsafe extern "C" fn(instance: *const AuHandle, offline: bool) -> i32,
    /// Processes one slice on the render thread. Inputs and outputs may alias.
    pub render: unsafe extern "C" fn(
        instance: *const AuHandle,
        inputs: *const *const f32,
        outputs: *const *mut f32,
        input_channels: u32,
        output_channels: u32,
        frames: u32,
        events: *const AuParameterEvent,
        event_count: u32,
    ) -> i32,
    /// Fills static metadata of one parameter.
    pub parameter_info: unsafe extern "C" fn(parameter: u32, info: *mut AuParameterInfo) -> i32,
    /// Writes the zero-terminated name of one entry of a choice parameter into `PARAMETER_NAME_BYTES` bytes.
    /// Rejects an index past the last entry, and every index of the other parameters.
    pub parameter_choice: unsafe extern "C" fn(parameter: u32, index: u32, name: *mut c_char) -> i32,
    /// Reads one parameter in plain units without allocating or locking.
    pub get_parameter: unsafe extern "C" fn(instance: *const AuHandle, parameter: u32, value: *mut f64) -> i32,
    /// Writes one finite plain-unit parameter value without allocating or locking.
    pub set_parameter: unsafe extern "C" fn(instance: *const AuHandle, parameter: u32, value: f64) -> i32,
    /// Reads the latency and tail with the current parameters without allocating, locking, or waiting.
    /// The component compares them with what it last reported to the host.
    pub timing: unsafe extern "C" fn(instance: *const AuHandle, timing: *mut AuPrepared) -> i32,
    /// Saves the versioned state, which is valid before preparation.
    pub save_state: unsafe extern "C" fn(instance: *const AuHandle, bytes: *mut AuBytes) -> i32,
    /// Releases bytes returned by `save_state`.
    pub free_bytes: unsafe extern "C" fn(bytes: AuBytes),
    /// Restores a versioned state transactionally, which is valid before preparation.
    pub restore_state: unsafe extern "C" fn(instance: *const AuHandle, data: *const u8, length: usize) -> i32,
    /// Reads the editor's last accepted logical size in points.
    pub editor_size: unsafe extern "C" fn(token: u64, width: *mut u32, height: *mut u32) -> i32,
    /// Reads the sizes in points that the editor accepts at its chosen scale.
    pub editor_limits: unsafe extern "C" fn(token: u64, limits: *mut AuEditorLimits) -> i32,
    /// Attaches the editor to a live `NSView` on the main thread.
    pub editor_open:
        unsafe extern "C" fn(token: u64, parent: *mut c_void, width: u32, height: u32, host: *const AuHost) -> i32,
    /// Resizes an open editor to its container's new size on the main thread.
    pub editor_resize: unsafe extern "C" fn(token: u64, width: u32, height: u32) -> i32,
    /// Closes the editor on the main thread. Closing an absent editor does nothing.
    pub editor_close: unsafe extern "C" fn(token: u64),
}

/// One live instance of any plugin type, found by its token.
struct RegisteredInstance {
    /// Editor token of the instance.
    token: u64,
    /// The `AuInstance` of its plugin.
    instance: Weak<dyn Any + Send + Sync>,
}

/// Shared instance behind the opaque component handle.
struct AuInstance<P: PluginDescription> {
    /// Format-independent parameters, state, and processing.
    instance: Instance<P>,
    /// Unique, never reused identity for editor liveness checks.
    token: u64,
    /// Whether the host selected offline rendering, applied at preparation and on change.
    offline: AtomicBool,
    /// Whether processing is prepared and renders may run.
    prepared: AtomicBool,
    /// Prepared number of input channels, one or two.
    input_channels: AtomicU32,
    /// Prepared number of output channels, one or two.
    output_channels: AtomicU32,
    /// Prepared largest slice length.
    maximum_frames: AtomicU32,
}

/// Raw channel pointers of one validated AU slice, holding no Rust references into host buffers.
///
/// `render` constructs it only after checking that every pointer is non-null
/// and covers the slice's frames. Inputs and outputs may alias.
struct AuBlock {
    /// First input channel.
    left_input: *const f32,
    /// Second input channel, equal to the first for a mono input.
    right_input: *const f32,
    /// First output channel.
    left_output: *mut f32,
    /// Second output channel, unused for a mono output.
    right_output: *mut f32,
    /// Whether the output has two channels.
    stereo_output: bool,
}

impl From<PreparedProcessing> for AuPrepared {
    fn from(prepared: PreparedProcessing) -> Self {
        Self {
            latency_samples: prepared.latency_samples,
            tail_samples: prepared.tail_samples,
        }
    }
}

impl BlockAudio for AuBlock {
    /// Reads both inputs by value before any output of the frame is written.
    fn read_frame(&self, index: usize) -> [f32; 2] {
        // SAFETY: `render` checked that both input pointers cover the slice.
        unsafe { [self.left_input.add(index).read(), self.right_input.add(index).read()] }
    }

    /// Writes the active output channels without creating sample references.
    fn write_frame(&mut self, index: usize, frame: [f32; 2]) {
        // SAFETY: `render` checked that the active output pointers cover the slice.
        unsafe {
            self.left_output.add(index).write(frame[0]);
            if self.stereo_output {
                self.right_output.add(index).write(frame[1]);
            }
        }
    }
}

/// Builds the callback table of a plugin.
#[must_use]
pub const fn table<P: PluginDescription>() -> AuTable {
    AuTable {
        magic: P::IDENTITY.audio_unit_table_magic,
        version: TABLE_VERSION,
        size: size_of::<AuTable>() as u32,
        parameter_count: P::SCHEMA.parameters.len() as u32,
        create: create::<P>,
        destroy: destroy::<P>,
        token: token::<P>,
        bus_layout: bus_layout::<P>,
        prepare: prepare::<P>,
        release: release::<P>,
        reset: reset::<P>,
        set_offline: set_offline::<P>,
        render: render::<P>,
        parameter_info: parameter_info::<P>,
        parameter_choice: parameter_choice::<P>,
        get_parameter: get_parameter::<P>,
        set_parameter: set_parameter::<P>,
        timing: timing::<P>,
        save_state: save_state::<P>,
        free_bytes,
        restore_state: restore_state::<P>,
        editor_size: editor_size::<P>,
        editor_limits: editor_limits::<P>,
        editor_open: editor_open::<P>,
        editor_resize,
        editor_close,
    }
}

/// Exports the callback table of a plugin under the symbol that its component loads.
/// The component checks the table's magic, version, and size before it creates an instance.
#[macro_export]
macro_rules! export_audio_unit {
    ($description:ty, $symbol:ident) => {
        /// The table that the component loads.
        static AUDIO_UNIT_TABLE: $crate::au_adapter::AuTable = $crate::au_adapter::table::<$description>();

        /// Returns the static callback table of the Audio Unit.
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol() -> *const $crate::au_adapter::AuTable {
            &raw const AUDIO_UNIT_TABLE
        }
    };
}

/// Finds a live instance by token. Runs outside rendering.
fn lookup<P: PluginDescription>(token: u64) -> Option<Arc<AuInstance<P>>> {
    let instance = {
        let registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        registry.iter().find(|entry| entry.token == token)?.instance.upgrade()?
    };
    instance.downcast().ok()
}

/// Borrows the instance behind a component handle.
///
/// # Safety
/// `instance` must be null or a handle from `create` of the same plugin that `destroy` has not consumed.
const unsafe fn borrow<'a, P: PluginDescription>(instance: *const AuHandle) -> Option<&'a AuInstance<P>> {
    // SAFETY: the caller guarantees a live `Arc` allocation or null.
    unsafe { instance.cast::<AuInstance<P>>().as_ref() }
}

/// Allocates an instance and registers its token. Runs outside rendering.
unsafe extern "C" fn create<P: PluginDescription>() -> *const AuHandle {
    contain_panic(std::ptr::null(), || {
        let instance = Arc::new(AuInstance::<P> {
            instance: Instance::new(),
            token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
            offline: AtomicBool::new(false),
            prepared: AtomicBool::new(false),
            input_channels: AtomicU32::new(0),
            output_channels: AtomicU32::new(0),
            maximum_frames: AtomicU32::new(0),
        });
        let registered: Arc<dyn Any + Send + Sync> = Arc::clone(&instance) as _;
        REGISTRY
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(RegisteredInstance {
                token: instance.token,
                instance: Arc::downgrade(&registered),
            });
        Arc::into_raw(instance).cast()
    })
}

/// Unregisters the token, closes an editor this thread owns, and drops the component's reference.
///
/// # Safety
/// `instance` must come from `create`, and no other table call may use it during or after this call.
unsafe extern "C" fn destroy<P: PluginDescription>(instance: *const AuHandle) {
    if instance.is_null() {
        return;
    }
    contain_panic((), || {
        // SAFETY: the caller transfers the reference that `create` returned.
        let instance = unsafe { Arc::from_raw(instance.cast::<AuInstance<P>>()) };
        REGISTRY
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|entry| entry.token != instance.token);
        #[cfg(feature = "editor")]
        editor::close(instance.token);
        drop(instance);
    });
}

/// Returns the instance's editor token, or zero for null.
unsafe extern "C" fn token<P: PluginDescription>(instance: *const AuHandle) -> u64 {
    // SAFETY: the component passes a live handle or null.
    unsafe { borrow::<P>(instance) }.map_or(0, |instance| instance.token)
}

/// Writes the channel counts of one of the plugin's arrangements.
unsafe extern "C" fn bus_layout<P: PluginDescription>(index: u32, layout: *mut AuBusLayout) -> i32 {
    let Some(supported) = P::BUS_LAYOUTS.get(index as usize).filter(|_| !layout.is_null()) else {
        return STATUS_INVALID_ARGUMENT;
    };
    // SAFETY: checked non-null above, and the component owns the writable result.
    unsafe {
        layout.write(AuBusLayout {
            input_channels: supported.input.channels(),
            output_channels: supported.output.channels(),
        });
    }
    STATUS_OK
}

/// Prepares processing for one of the plugin's arrangements and reports latency and tail.
unsafe extern "C" fn prepare<P: PluginDescription>(
    instance: *const AuHandle,
    sample_rate: f64,
    input_channels: u32,
    output_channels: u32,
    maximum_frames: u32,
    prepared: *mut AuPrepared,
) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if prepared.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    contain_panic(STATUS_PANICKED, || {
        let (Some(input), Some(output)) = (
            ChannelLayout::from_channels(input_channels),
            ChannelLayout::from_channels(output_channels),
        ) else {
            return STATUS_INVALID_STATE;
        };
        let Some(report) = instance.instance.prepare(
            sample_rate,
            BusLayout { input, output },
            instance.offline.load(Ordering::Relaxed),
            maximum_frames,
        ) else {
            return STATUS_INVALID_STATE;
        };
        instance.input_channels.store(input_channels, Ordering::Relaxed);
        instance.output_channels.store(output_channels, Ordering::Relaxed);
        instance.maximum_frames.store(maximum_frames, Ordering::Relaxed);
        instance.prepared.store(true, Ordering::Release);
        P::set_processing_active(&instance.instance.shared, true);
        // SAFETY: checked non-null above, and the component owns the writable result.
        unsafe {
            prepared.write(report.into());
        }
        STATUS_OK
    })
}

/// Releases prepared histories while keeping parameters, state, and an open editor.
unsafe extern "C" fn release<P: PluginDescription>(instance: *const AuHandle) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    contain_panic(STATUS_PANICKED, || {
        instance.prepared.store(false, Ordering::Release);
        P::set_processing_active(&instance.instance.shared, false);
        P::invalidate_monitoring(&instance.instance.shared);
        if instance.instance.audio.try_with(P::release).is_some() {
            STATUS_OK
        } else {
            STATUS_BUSY
        }
    })
}

/// Settles current targets and clears histories through single-attempt admission.
unsafe extern "C" fn reset<P: PluginDescription>(instance: *const AuHandle) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    contain_panic(STATUS_PANICKED, || {
        if instance.instance.reset() {
            STATUS_OK
        } else {
            STATUS_BUSY
        }
    })
}

/// Stores the offline selection and applies it to prepared processing.
unsafe extern "C" fn set_offline<P: PluginDescription>(instance: *const AuHandle, offline: bool) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    contain_panic(STATUS_PANICKED, || {
        let previous = instance.offline.swap(offline, Ordering::Relaxed);
        if !instance.prepared.load(Ordering::Acquire) || previous == offline {
            return STATUS_OK;
        }
        if instance
            .instance
            .audio
            .try_with(|processor| P::set_offline(processor, offline))
            .is_some()
        {
            STATUS_OK
        } else {
            instance.offline.store(previous, Ordering::Relaxed);
            STATUS_BUSY
        }
    })
}

/// Processes one slice through the shared block core with the stored parameter values,
/// starting each changed control's ramp at its event's offset within the slice.
/// Runs on the render thread without allocating, locking, or waiting.
/// Invalid layouts, unprepared instances, and rejected or panicking blocks output silence.
unsafe extern "C" fn render<P: PluginDescription>(
    instance: *const AuHandle,
    inputs: *const *const f32,
    outputs: *const *mut f32,
    input_channels: u32,
    output_channels: u32,
    frames: u32,
    events: *const AuParameterEvent,
    event_count: u32,
) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if outputs.is_null() || !(1..=2).contains(&output_channels) {
        return STATUS_INVALID_ARGUMENT;
    }
    let stereo_output = output_channels == 2;
    // SAFETY: the component passes one output pointer per channel.
    let (left_output, right_output) = unsafe {
        (
            outputs.read(),
            if stereo_output {
                outputs.add(1).read()
            } else {
                std::ptr::null_mut()
            },
        )
    };
    if left_output.is_null() || (stereo_output && right_output.is_null()) {
        return STATUS_INVALID_ARGUMENT;
    }
    let mut silent = AuBlock {
        left_input: left_output,
        right_input: left_output,
        left_output,
        right_output,
        stereo_output,
    };
    // The component stores every value when it receives it, so a later restore or edit is never overridden here.
    // An event only places the stored value's ramp start, and only while the parameter still holds that value.
    let mut offsets = ParameterOffsets::default();
    if !events.is_null() {
        // SAFETY: the component passes `event_count` initialized events, or null.
        let events = unsafe { std::slice::from_raw_parts(events, event_count as usize) };
        for event in events {
            if stores(&instance.instance, event.parameter, event.value) {
                offsets.record(event.parameter, event.offset.min(frames.saturating_sub(1)));
            }
        }
    }
    let valid = instance.prepared.load(Ordering::Acquire)
        && input_channels == instance.input_channels.load(Ordering::Relaxed)
        && output_channels == instance.output_channels.load(Ordering::Relaxed)
        && frames <= instance.maximum_frames.load(Ordering::Relaxed)
        && !inputs.is_null();
    let block = valid
        .then(|| {
            // SAFETY: the component passes one input pointer per channel.
            let (left_input, right_input) = unsafe {
                (
                    inputs.read(),
                    if input_channels == 2 {
                        inputs.add(1).read()
                    } else {
                        inputs.read()
                    },
                )
            };
            (!left_input.is_null() && !right_input.is_null()).then_some(AuBlock {
                left_input,
                right_input,
                left_output,
                right_output,
                stereo_output,
            })
        })
        .flatten();
    let Some(mut block) = block else {
        silent.write_silence(frames as usize);
        return if valid {
            STATUS_INVALID_ARGUMENT
        } else {
            STATUS_INVALID_STATE
        };
    };
    match instance.instance.process_block(&mut block, frames as usize, &offsets) {
        BlockOutcome::Processed => STATUS_OK,
        BlockOutcome::Rejected => STATUS_BUSY,
    }
}

/// Whether a parameter currently holds the value that a plain-unit event stored.
fn stores<P: PluginDescription>(instance: &Instance<P>, parameter: u32, value: f64) -> bool {
    let (Some(spec), Some(current)) = (P::SCHEMA.parameter(parameter), instance.parameters.get(parameter)) else {
        return false;
    };
    value.is_finite() && spec.snap_normalized(spec.plain_to_normalized(value)).to_bits() == current.to_bits()
}

/// Stores one finite plain-unit value after converting it to the shared normalized domain.
fn apply_plain<P: PluginDescription>(instance: &Instance<P>, parameter: u32, value: f64) -> bool {
    let Some(spec) = P::SCHEMA.parameter(parameter).filter(|_| value.is_finite()) else {
        return false;
    };
    instance.parameters.set(parameter, spec.plain_to_normalized(value))
}

/// Maps the shared parameter kind to the component's unit class.
const fn kind_code(kind: ParameterKind) -> u32 {
    match kind {
        ParameterKind::OutputGain | ParameterKind::BandGain => PARAMETER_KIND_DECIBELS,
        ParameterKind::Crossover => PARAMETER_KIND_HERTZ,
        ParameterKind::Width => PARAMETER_KIND_RATIO,
        ParameterKind::Recovery | ParameterKind::Pan => PARAMETER_KIND_PERCENT,
        ParameterKind::Switch => PARAMETER_KIND_SWITCH,
        ParameterKind::Choice(_) => PARAMETER_KIND_CHOICE,
    }
}

/// Copies a title or choice name into the fixed zero-terminated text field of the component.
fn fixed_name(name: &str) -> [c_char; PARAMETER_NAME_BYTES] {
    let mut fixed = [0; PARAMETER_NAME_BYTES];
    for (target, byte) in fixed.iter_mut().zip(name.bytes().take(PARAMETER_NAME_BYTES - 1)) {
        *target = byte.cast_signed();
    }
    fixed
}

/// Fills plain-unit metadata from the shared parameter registry.
unsafe extern "C" fn parameter_info<P: PluginDescription>(parameter: u32, info: *mut AuParameterInfo) -> i32 {
    let Some(spec) = P::SCHEMA.parameter(parameter) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if info.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    contain_panic(STATUS_PANICKED, || {
        let range = spec.range();
        // SAFETY: checked non-null above, and the component owns the writable result.
        unsafe {
            info.write(AuParameterInfo {
                name: fixed_name(spec.title),
                minimum: range.minimum,
                maximum: range.maximum,
                default_value: spec.normalized_to_plain(spec.default_normalized),
                step: range.step,
                kind: kind_code(spec.kind),
                flags: if spec.automatable {
                    PARAMETER_FLAG_AUTOMATABLE
                } else {
                    0
                },
            });
        }
        STATUS_OK
    })
}

/// Writes the name of one entry of a choice parameter.
unsafe extern "C" fn parameter_choice<P: PluginDescription>(parameter: u32, index: u32, name: *mut c_char) -> i32 {
    let Some(choice) = P::SCHEMA
        .parameter(parameter)
        .and_then(|spec| spec.choices().get(index as usize))
    else {
        return STATUS_INVALID_ARGUMENT;
    };
    if name.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    // SAFETY: checked non-null above, and the component owns `PARAMETER_NAME_BYTES` writable bytes there.
    unsafe { name.cast::<[c_char; PARAMETER_NAME_BYTES]>().write(fixed_name(choice)) };
    STATUS_OK
}

/// Reads one parameter in plain units.
unsafe extern "C" fn get_parameter<P: PluginDescription>(
    instance: *const AuHandle,
    parameter: u32,
    value: *mut f64,
) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    let (Some(spec), Some(normalized)) = (
        P::SCHEMA.parameter(parameter),
        instance.instance.parameters.get(parameter),
    ) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if value.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    // SAFETY: checked non-null above, and the component owns the writable result.
    unsafe { value.write(spec.normalized_to_plain(normalized)) };
    STATUS_OK
}

/// Writes one finite plain-unit parameter value.
unsafe extern "C" fn set_parameter<P: PluginDescription>(instance: *const AuHandle, parameter: u32, value: f64) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if apply_plain(&instance.instance, parameter, value) {
        STATUS_OK
    } else {
        STATUS_INVALID_ARGUMENT
    }
}

/// Reads the latency and tail of the last preparation with the current parameters.
unsafe extern "C" fn timing<P: PluginDescription>(instance: *const AuHandle, timing: *mut AuPrepared) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if timing.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    // SAFETY: checked non-null above, and the component owns the writable result.
    unsafe { timing.write(instance.instance.timing.current().into()) };
    STATUS_OK
}

/// Serializes the versioned state into Rust-owned bytes.
unsafe extern "C" fn save_state<P: PluginDescription>(instance: *const AuHandle, bytes: *mut AuBytes) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if bytes.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    contain_panic(STATUS_PANICKED, || {
        let Ok(saved) = P::save_state(&instance.instance) else {
            return STATUS_INVALID_STATE;
        };
        let saved = Box::into_raw(saved.into_boxed_slice());
        // SAFETY: checked non-null above. `free_bytes` reconstructs the same boxed slice.
        unsafe {
            bytes.write(AuBytes {
                data: saved.cast::<u8>(),
                length: saved.len(),
            });
        }
        STATUS_OK
    })
}

/// Releases bytes returned by `save_state`.
unsafe extern "C" fn free_bytes(bytes: AuBytes) {
    if bytes.data.is_null() {
        return;
    }
    // SAFETY: `save_state` produced this pointer and length from a boxed slice that was not freed yet.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(bytes.data, bytes.length)) });
}

/// Restores the versioned state transactionally. A rejected state leaves the instance unchanged.
unsafe extern "C" fn restore_state<P: PluginDescription>(
    instance: *const AuHandle,
    data: *const u8,
    length: usize,
) -> i32 {
    // SAFETY: the component passes a live handle or null.
    let Some(instance) = (unsafe { borrow::<P>(instance) }) else {
        return STATUS_INVALID_ARGUMENT;
    };
    if data.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    contain_panic(STATUS_PANICKED, || {
        // SAFETY: the component passes `length` readable bytes that stay alive for this call.
        let bytes = unsafe { std::slice::from_raw_parts(data, length) };
        if P::restore_state(&instance.instance, bytes).is_ok() {
            STATUS_OK
        } else {
            STATUS_INVALID_STATE
        }
    })
}

/// Reads the last accepted logical editor size of a live instance.
unsafe extern "C" fn editor_size<P: PluginDescription>(token: u64, width: *mut u32, height: *mut u32) -> i32 {
    if width.is_null() || height.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    contain_panic(STATUS_PANICKED, || {
        let Some(instance) = lookup::<P>(token) else {
            return STATUS_INVALID_STATE;
        };
        let (native_width, native_height) = instance.instance.geometry.native_size(1.0);
        // SAFETY: both outputs were checked non-null and are owned by the component.
        unsafe {
            width.write(native_width as u32);
            height.write(native_height as u32);
        }
        STATUS_OK
    })
}

/// Reads the smallest and largest window of a live instance's editor, which follow the plugin and the chosen scale.
unsafe extern "C" fn editor_limits<P: PluginDescription>(token: u64, limits: *mut AuEditorLimits) -> i32 {
    if limits.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    contain_panic(STATUS_PANICKED, || {
        let Some(instance) = lookup::<P>(token) else {
            return STATUS_INVALID_STATE;
        };
        let bounds = instance.instance.geometry.native_bounds(1.0);
        // SAFETY: the output was checked non-null and is owned by the component.
        unsafe {
            limits.write(AuEditorLimits {
                minimum_width: bounds.minimum.0 as u32,
                minimum_height: bounds.minimum.1 as u32,
                maximum_width: bounds.maximum.0 as u32,
                maximum_height: bounds.maximum.1 as u32,
            });
        }
        STATUS_OK
    })
}

/// Attaches the editor to the component's container view.
unsafe extern "C" fn editor_open<P: PluginDescription>(
    token: u64,
    parent: *mut c_void,
    width: u32,
    height: u32,
    host: *const AuHost,
) -> i32 {
    // SAFETY: the component passes a live host callback table or null.
    let Some(host) = (unsafe { host.as_ref() }).copied() else {
        return STATUS_INVALID_ARGUMENT;
    };
    if parent.is_null() {
        return STATUS_INVALID_ARGUMENT;
    }
    contain_panic(STATUS_PANICKED, || {
        let Some(instance) = lookup::<P>(token) else {
            return STATUS_INVALID_STATE;
        };
        #[cfg(feature = "editor")]
        {
            // SAFETY: the component passes a live NSView that outlives `editor_close` for this token.
            unsafe { editor::open(&instance, parent, width, height, host) }
        }
        #[cfg(not(feature = "editor"))]
        {
            let _ = (instance, width, height, host);
            STATUS_INVALID_STATE
        }
    })
}

/// Applies the container's new size to an open editor.
unsafe extern "C" fn editor_resize(token: u64, width: u32, height: u32) -> i32 {
    contain_panic(STATUS_PANICKED, || {
        #[cfg(feature = "editor")]
        {
            editor::resize(token, width, height)
        }
        #[cfg(not(feature = "editor"))]
        {
            let _ = (token, width, height);
            STATUS_INVALID_STATE
        }
    })
}

/// Closes the editor of a token, balancing open gestures.
unsafe extern "C" fn editor_close(token: u64) {
    contain_panic((), || {
        #[cfg(feature = "editor")]
        editor::close(token);
        #[cfg(not(feature = "editor"))]
        let _ = token;
    });
}
