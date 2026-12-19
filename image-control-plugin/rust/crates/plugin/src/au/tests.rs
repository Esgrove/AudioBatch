//! Contracts of the AU callback table, exercised through its function pointers as the component calls them.

use std::mem::{offset_of, size_of};
use std::sync::atomic::Ordering;

use super::*;

/// Owns one table instance for a test and destroys it on drop.
struct TestInstance(*const AuInstance);

impl TestInstance {
    /// Creates one instance through the table and requires a live handle.
    fn new() -> Self {
        // SAFETY: creation has no preconditions.
        let instance = unsafe { (table().create)() };
        assert!(!instance.is_null());
        Self(instance)
    }

    /// Prepares the instance at 48 kHz and returns the reported preparation.
    fn prepare(&self, channels: u32, maximum_frames: u32) -> AuPrepared {
        let mut prepared = AuPrepared::default();
        // SAFETY: the handle is live and the output is writable.
        let status = unsafe { (table().prepare)(self.0, 48_000.0, channels, maximum_frames, &raw mut prepared) };
        assert_eq!(status, STATUS_OK);
        prepared
    }

    /// Renders one block through the table from channel slices and returns its status.
    fn render(&self, inputs: &[&[f32]], outputs: &mut [&mut [f32]], events: &[AuParameterEvent]) -> i32 {
        let input_pointers: Vec<*const f32> = inputs.iter().map(|channel| channel.as_ptr()).collect();
        let frames = outputs.first().map_or(0, |channel| channel.len()) as u32;
        let output_pointers: Vec<*mut f32> = outputs.iter_mut().map(|channel| channel.as_mut_ptr()).collect();
        // SAFETY: every channel pointer covers `frames` samples and stays alive for the call.
        unsafe {
            (table().render)(
                self.0,
                input_pointers.as_ptr(),
                output_pointers.as_ptr(),
                output_pointers.len() as u32,
                frames,
                events.as_ptr(),
                events.len() as u32,
            )
        }
    }

    /// Reads one parameter through the table and requires success.
    fn get(&self, parameter: u32) -> f64 {
        let mut value = f64::NAN;
        // SAFETY: the handle is live and the output is writable.
        let status = unsafe { (table().get_parameter)(self.0, parameter, &raw mut value) };
        assert_eq!(status, STATUS_OK);
        value
    }

    /// Saves the state through the table, copies it, and releases the table-owned bytes.
    fn save(&self) -> Vec<u8> {
        let mut bytes = AuBytes {
            data: std::ptr::null_mut(),
            length: 0,
        };
        // SAFETY: the handle is live and the output is writable.
        assert_eq!(unsafe { (table().save_state)(self.0, &raw mut bytes) }, STATUS_OK);
        // SAFETY: `save_state` returned `length` initialized bytes.
        let saved = unsafe { std::slice::from_raw_parts(bytes.data, bytes.length) }.to_vec();
        // SAFETY: the bytes came from `save_state` and are released once.
        unsafe { (table().free_bytes)(bytes) };
        saved
    }

    /// Restores saved bytes through the table and returns its status.
    fn restore(&self, bytes: &[u8]) -> i32 {
        // SAFETY: the handle is live and the bytes stay alive for the call.
        unsafe { (table().restore_state)(self.0, bytes.as_ptr(), bytes.len()) }
    }

    /// Borrows the live instance behind the handle for direct state checks.
    fn instance(&self) -> &AuInstance {
        // SAFETY: the handle stays live until drop.
        unsafe { &*self.0 }
    }
}

impl Drop for TestInstance {
    fn drop(&mut self) {
        // SAFETY: the handle is destroyed once, after every other call.
        unsafe { (table().destroy)(self.0) };
    }
}

/// Calls the exported table, as the component does after loading the bundle.
fn table() -> &'static AuTable {
    // SAFETY: the export returns a pointer to a static table.
    unsafe { &*image_control_au_table() }
}

/// The component checks these exact sizes and offsets with `static_assert` in `ImageControlAUTable.h`.
#[test]
fn abi_layout_matches_the_c_header() {
    let table = table();
    assert_eq!(table.magic, TABLE_MAGIC);
    assert_eq!(table.version, TABLE_VERSION);
    assert_eq!(table.size as usize, size_of::<AuTable>());
    assert_eq!(table.parameter_count, 31);
    assert_eq!(size_of::<AuTable>(), 160);
    assert_eq!(offset_of!(AuTable, create), 16);
    assert_eq!(offset_of!(AuTable, render), 72);
    assert_eq!(offset_of!(AuTable, editor_close), 152);
    assert_eq!(size_of::<AuPrepared>(), 8);
    assert_eq!(size_of::<AuParameterInfo>(), 104);
    assert_eq!(offset_of!(AuParameterInfo, minimum), 64);
    assert_eq!(offset_of!(AuParameterInfo, kind), 96);
    assert_eq!(size_of::<AuParameterEvent>(), 16);
    assert_eq!(offset_of!(AuParameterEvent, value), 8);
    assert_eq!(size_of::<AuBytes>(), 16);
    assert_eq!(size_of::<AuHost>(), 32);
}

/// Metadata covers every stable id in plain units with the same names as VST3 and CLAP.
#[test]
fn parameter_metadata_uses_plain_units() {
    let mut info = AuParameterInfo {
        name: [0; PARAMETER_NAME_BYTES],
        minimum: 0.0,
        maximum: 0.0,
        default_value: 0.0,
        step: 0.0,
        kind: u32::MAX,
    };
    for parameter in 0..31 {
        // SAFETY: the output is writable.
        assert_eq!(unsafe { (table().parameter_info)(parameter, &raw mut info) }, STATUS_OK);
        let spec = parameter_spec(parameter).expect("stable id");
        // SAFETY: `parameter_info` writes a zero-terminated name.
        let name = unsafe { std::ffi::CStr::from_ptr(info.name.as_ptr()) };
        assert_eq!(name.to_str(), Ok(spec.title));
        assert!(info.minimum < info.maximum);
        assert!((info.minimum..=info.maximum).contains(&info.default_value));
    }
    // SAFETY: the output is writable.
    assert_eq!(unsafe { (table().parameter_info)(0, &raw mut info) }, STATUS_OK);
    assert_eq!((info.minimum, info.maximum, info.default_value), (-24.0, 12.0, 0.0));
    assert_eq!(info.kind, PARAMETER_KIND_DECIBELS);
    // SAFETY: the output is writable.
    assert_eq!(unsafe { (table().parameter_info)(1, &raw mut info) }, STATUS_OK);
    assert_eq!(info.kind, PARAMETER_KIND_HERTZ);
    // SAFETY: an unknown id is rejected before the output is written.
    let status = unsafe { (table().parameter_info)(31, &raw mut info) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
}

/// Plain values round trip, and non-finite or unknown values leave the parameter unchanged.
#[test]
fn plain_parameters_round_trip_and_reject_invalid_values() {
    let instance = TestInstance::new();
    // SAFETY: the handle is live.
    unsafe {
        assert_eq!((table().set_parameter)(instance.0, 0, -6.0), STATUS_OK);
        assert_eq!(
            (table().set_parameter)(instance.0, 0, f64::NAN),
            STATUS_INVALID_ARGUMENT
        );
        assert_eq!((table().set_parameter)(instance.0, 31, 0.0), STATUS_INVALID_ARGUMENT);
    }
    assert!((instance.get(0) + 6.0).abs() < 1.0e-9);
}

/// State saves and restores before preparation, and a rejected state changes nothing.
#[test]
fn state_round_trips_before_preparation_and_rejects_malformed_bytes() {
    let source = TestInstance::new();
    // SAFETY: the handle is live.
    assert_eq!(unsafe { (table().set_parameter)(source.0, 0, 6.0) }, STATUS_OK);
    let saved = source.save();
    let target = TestInstance::new();
    assert_eq!(target.restore(&saved), STATUS_OK);
    assert!((target.get(0) - 6.0).abs() < 1.0e-9);
    assert_eq!(target.restore(b"{\"version\":999}"), STATUS_INVALID_STATE);
    assert_eq!(target.restore(&[]), STATUS_INVALID_STATE);
    assert!((target.get(0) - 6.0).abs() < 1.0e-9);
}

/// An unprepared render outputs silence instead of stale buffer contents.
#[test]
fn unprepared_renders_output_silence() {
    let instance = TestInstance::new();
    let input = [0.5_f32; 8];
    let mut output = [1.0_f32; 8];
    assert_eq!(
        instance.render(&[&input], &mut [&mut output], &[]),
        STATUS_INVALID_STATE
    );
    assert!(output.iter().all(|sample| sample.to_bits() == 0));
}

/// A slice longer than the prepared maximum outputs silence without allocating.
#[test]
#[cfg_attr(miri, ignore = "full FIR preparation is verified natively")]
fn oversized_renders_output_silence() {
    let instance = TestInstance::new();
    instance.prepare(1, 4);
    let input = [0.5_f32; 8];
    let mut output = [1.0_f32; 8];
    assert_eq!(
        instance.render(&[&input], &mut [&mut output], &[]),
        STATUS_INVALID_STATE
    );
    assert!(output.iter().all(|sample| sample.to_bits() == 0));
}

/// Prepared neutral stereo is the input delayed by the reported latency, bit for bit, in place.
#[test]
#[cfg_attr(miri, ignore = "full FIR preparation is verified natively")]
fn prepared_neutral_render_is_bit_exact_in_place() {
    let instance = TestInstance::new();
    // SAFETY: the handle is live, and the offline selection precedes preparation.
    assert_eq!(unsafe { (table().set_offline)(instance.0, true) }, STATUS_OK);
    let prepared = instance.prepare(2, 4608);
    assert_eq!(
        prepared,
        AuPrepared {
            latency_samples: 4352,
            tail_samples: 4096,
        }
    );
    let source_left: Vec<f32> = (0..4608).map(|index| ((index as f32) * 0.013).sin() * 0.25).collect();
    let source_right: Vec<f32> = source_left.iter().map(|sample| -sample * 0.5).collect();
    let mut left = source_left.clone();
    let mut right = source_right.clone();
    let input_pointers = [left.as_ptr(), right.as_ptr()];
    let output_pointers = [left.as_mut_ptr(), right.as_mut_ptr()];
    // SAFETY: both aliased channels cover 4608 samples, as legal in-place AU buffers do.
    let status = unsafe {
        (table().render)(
            instance.0,
            input_pointers.as_ptr(),
            output_pointers.as_ptr(),
            2,
            4608,
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(status, STATUS_OK);
    for index in 4352..4608 {
        assert_eq!(left[index].to_bits(), source_left[index - 4352].to_bits());
        assert_eq!(right[index].to_bits(), source_right[index - 4352].to_bits());
    }
}

/// Render reads the stored values. An event never overrides a value stored after it, such as a state restore.
#[test]
#[cfg_attr(miri, ignore = "full FIR preparation is verified natively")]
fn render_keeps_stored_values_over_stale_events() {
    let instance = TestInstance::new();
    instance.prepare(1, 64);
    // SAFETY: the handle is live.
    assert_eq!(unsafe { (table().set_parameter)(instance.0, 0, -12.0) }, STATUS_OK);
    let input = [0.0_f32; 64];
    let mut output = [0.0_f32; 64];
    let stale = [AuParameterEvent {
        parameter: 0,
        offset: 3,
        value: 6.0,
    }];
    assert_eq!(instance.render(&[&input], &mut [&mut output], &stale), STATUS_OK);
    assert!((instance.get(0) + 12.0).abs() < 1.0e-9);
}

/// A render that overlaps a lifecycle call outputs silence and reports contention without waiting.
#[test]
#[cfg_attr(miri, ignore = "full FIR preparation is verified natively")]
fn contended_render_outputs_silence_without_waiting() {
    let instance = TestInstance::new();
    instance.prepare(1, 8);
    let input = [0.5_f32; 8];
    let mut output = [1.0_f32; 8];
    let status = instance
        .instance()
        .instance
        .audio
        .try_with(|_| instance.render(&[&input], &mut [&mut output], &[]))
        .expect("outer admission");
    assert_eq!(status, STATUS_BUSY);
    assert!(output.iter().all(|sample| sample.to_bits() == 0));
    // SAFETY: the handle is live.
    unsafe {
        assert_eq!(
            instance
                .instance()
                .instance
                .audio
                .try_with(|_| (table().reset)(instance.0))
                .expect("outer admission"),
            STATUS_BUSY
        );
        assert_eq!((table().reset)(instance.0), STATUS_OK);
    }
}

/// A panic inside processing outputs silence through the table instead of unwinding into the component.
#[test]
#[cfg_attr(miri, ignore = "full FIR preparation is verified natively")]
fn panicking_render_outputs_silence() {
    let instance = TestInstance::new();
    instance.prepare(1, 8);
    instance
        .instance()
        .instance
        .inject_block_panic
        .store(true, Ordering::Relaxed);
    let input = [0.5_f32; 8];
    let mut output = [1.0_f32; 8];
    assert_eq!(instance.render(&[&input], &mut [&mut output], &[]), STATUS_BUSY);
    assert!(output.iter().all(|sample| sample.to_bits() == 0));
}

/// Destroying an instance invalidates its token for editor calls.
#[test]
fn destroyed_tokens_no_longer_resolve() {
    let instance = TestInstance::new();
    // SAFETY: the handle is live.
    let token = unsafe { (table().token)(instance.0) };
    assert_ne!(token, 0);
    let (mut width, mut height) = (0, 0);
    // SAFETY: both outputs are writable.
    let status = unsafe { (table().editor_size)(token, &raw mut width, &raw mut height) };
    assert_eq!(status, STATUS_OK);
    assert!(width > 0 && height > 0);
    drop(instance);
    // SAFETY: both outputs are writable, and the destroyed token is rejected.
    let status = unsafe { (table().editor_size)(token, &raw mut width, &raw mut height) };
    assert_eq!(status, STATUS_INVALID_STATE);
}
