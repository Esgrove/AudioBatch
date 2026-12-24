//! Contracts of the AU callback table, exercised through its function pointers as the component calls them.

use std::mem::{offset_of, size_of};

use super::*;
use crate::geometry::EditorScale;
use crate::test_plugin::TestPlugin;
use crate::test_schema::{BYPASS, GAIN, LISTEN, LISTEN_CHOICES, MODE, MODE_CHOICES, SCHEMA, SECOND_VERSION_STATE};

/// Table of the test plugin.
static TABLE: AuTable = super::table::<TestPlugin>();

/// Number of parameters of the test plugin.
const PARAMETER_COUNT: u32 = SCHEMA.parameters.len() as u32;

/// Owns one table instance for a test and destroys it on drop.
struct TestInstance(*const AuHandle);

impl TestInstance {
    /// Creates one instance through the table and requires a live handle.
    fn new() -> Self {
        // SAFETY: creation has no preconditions.
        let instance = unsafe { (table().create)() };
        assert!(!instance.is_null());
        Self(instance)
    }

    /// Prepares the instance with matching channels at 48 kHz and returns the reported preparation.
    fn prepare(&self, channels: u32, maximum_frames: u32) -> AuPrepared {
        let layout = AuBusLayout {
            input_channels: channels,
            output_channels: channels,
        };
        self.prepare_layout(layout, maximum_frames)
            .expect("supported arrangement")
    }

    /// Prepares the instance at 48 kHz and returns the reported preparation, or the status of a refusal.
    fn prepare_layout(&self, layout: AuBusLayout, maximum_frames: u32) -> Result<AuPrepared, i32> {
        let mut prepared = AuPrepared::default();
        // SAFETY: the handle is live and the output is writable.
        let status = unsafe {
            (table().prepare)(
                self.0,
                48_000.0,
                layout.input_channels,
                layout.output_channels,
                maximum_frames,
                &raw mut prepared,
            )
        };
        if status == STATUS_OK { Ok(prepared) } else { Err(status) }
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
                input_pointers.len() as u32,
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

    /// Writes one parameter through the table and returns its status.
    fn set(&self, parameter: u32, value: f64) -> i32 {
        // SAFETY: the handle is live.
        unsafe { (table().set_parameter)(self.0, parameter, value) }
    }

    /// Reads the current latency and tail through the table.
    fn timing(&self) -> AuPrepared {
        let mut timing = AuPrepared::default();
        // SAFETY: the handle is live and the output is writable.
        assert_eq!(unsafe { (table().timing)(self.0, &raw mut timing) }, STATUS_OK);
        timing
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
    fn instance(&self) -> &AuInstance<TestPlugin> {
        // SAFETY: the handle stays live until drop.
        unsafe { &*self.0.cast() }
    }
}

impl Drop for TestInstance {
    fn drop(&mut self) {
        // SAFETY: the handle is destroyed once, after every other call.
        unsafe { (table().destroy)(self.0) };
    }
}

/// Returns the table as the component reaches it after loading the bundle.
fn table() -> &'static AuTable {
    &TABLE
}

/// The component checks these exact sizes and offsets with `static_assert` in its table header.
#[test]
fn abi_layout_matches_the_c_header() {
    let table = table();
    assert_eq!(table.magic, TestPlugin::IDENTITY.audio_unit_table_magic);
    assert_eq!(table.version, TABLE_VERSION);
    assert_eq!(table.size as usize, size_of::<AuTable>());
    assert_eq!(table.parameter_count, PARAMETER_COUNT);
    assert_eq!(size_of::<AuTable>(), 192);
    assert_eq!(offset_of!(AuTable, create), 16);
    assert_eq!(offset_of!(AuTable, bus_layout), 40);
    assert_eq!(offset_of!(AuTable, render), 80);
    assert_eq!(offset_of!(AuTable, parameter_choice), 96);
    assert_eq!(offset_of!(AuTable, timing), 120);
    assert_eq!(offset_of!(AuTable, editor_limits), 160);
    assert_eq!(offset_of!(AuTable, editor_close), 184);
    assert_eq!(size_of::<AuEditorLimits>(), 16);
    assert_eq!(offset_of!(AuEditorLimits, maximum_width), 8);
    assert_eq!(size_of::<AuBusLayout>(), 8);
    assert_eq!(size_of::<AuPrepared>(), 8);
    assert_eq!(size_of::<AuParameterInfo>(), 104);
    assert_eq!(offset_of!(AuParameterInfo, minimum), 64);
    assert_eq!(offset_of!(AuParameterInfo, kind), 96);
    assert_eq!(offset_of!(AuParameterInfo, flags), 100);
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
        flags: u32::MAX,
    };
    for parameter in 0..PARAMETER_COUNT {
        // SAFETY: the output is writable.
        assert_eq!(unsafe { (table().parameter_info)(parameter, &raw mut info) }, STATUS_OK);
        let spec = SCHEMA.parameter(parameter).expect("stable id");
        // SAFETY: `parameter_info` writes a zero-terminated name.
        let name = unsafe { std::ffi::CStr::from_ptr(info.name.as_ptr()) };
        assert_eq!(name.to_str(), Ok(spec.title));
        assert!(info.minimum < info.maximum);
        assert!((info.minimum..=info.maximum).contains(&info.default_value));
        let automatable = if parameter == MODE {
            0
        } else {
            PARAMETER_FLAG_AUTOMATABLE
        };
        assert_eq!(info.flags, automatable);
    }
    // SAFETY: the output is writable.
    assert_eq!(unsafe { (table().parameter_info)(0, &raw mut info) }, STATUS_OK);
    assert_eq!((info.minimum, info.maximum, info.default_value), (-24.0, 12.0, 0.0));
    assert_eq!(info.kind, PARAMETER_KIND_DECIBELS);
    // SAFETY: the output is writable.
    assert_eq!(unsafe { (table().parameter_info)(BYPASS, &raw mut info) }, STATUS_OK);
    assert_eq!(info.kind, PARAMETER_KIND_SWITCH);
    // SAFETY: the output is writable.
    assert_eq!(unsafe { (table().parameter_info)(LISTEN, &raw mut info) }, STATUS_OK);
    assert_eq!((info.minimum, info.maximum, info.step), (0.0, 2.0, 1.0));
    assert_eq!(info.kind, PARAMETER_KIND_CHOICE);
    // SAFETY: an unknown id is rejected before the output is written.
    let status = unsafe { (table().parameter_info)(PARAMETER_COUNT, &raw mut info) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
}

/// A choice lists the names of its entries by index and nothing past them, and other parameters list none.
#[test]
fn choices_list_their_names_by_index() {
    let mut name = [c_char::MAX; PARAMETER_NAME_BYTES];
    for (parameter, choices) in [(MODE, MODE_CHOICES), (LISTEN, LISTEN_CHOICES)] {
        for (index, choice) in choices.iter().enumerate() {
            // SAFETY: the output covers the fixed name length.
            let status = unsafe { (table().parameter_choice)(parameter, index as u32, name.as_mut_ptr()) };
            assert_eq!(status, STATUS_OK);
            // SAFETY: `parameter_choice` writes a zero-terminated name.
            assert_eq!(unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }.to_str(), Ok(*choice));
        }
    }
    let written = name;
    for (parameter, index) in [(MODE, 2), (LISTEN, u32::MAX), (GAIN, 0), (PARAMETER_COUNT, 0)] {
        // SAFETY: a missing entry is rejected before the output is written.
        let status = unsafe { (table().parameter_choice)(parameter, index, name.as_mut_ptr()) };
        assert_eq!(status, STATUS_INVALID_ARGUMENT);
    }
    // SAFETY: a null output is rejected before it is written.
    let status = unsafe { (table().parameter_choice)(MODE, 0, std::ptr::null_mut()) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_eq!(name, written);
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
        assert_eq!(
            (table().set_parameter)(instance.0, PARAMETER_COUNT, 0.0),
            STATUS_INVALID_ARGUMENT
        );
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

/// The component lists the plugin's arrangements by index and nothing past them.
#[test]
fn arrangements_are_listed_by_index() {
    let mut layout = AuBusLayout::default();
    for (index, [input_channels, output_channels]) in [[1, 1], [2, 2], [1, 2]].into_iter().enumerate() {
        // SAFETY: the output is writable.
        let status = unsafe { (table().bus_layout)(index as u32, &raw mut layout) };
        assert_eq!(status, STATUS_OK);
        let expected = AuBusLayout {
            input_channels,
            output_channels,
        };
        assert_eq!(layout, expected);
    }
    // SAFETY: the missing entry and the null output are rejected before anything is written.
    unsafe {
        assert_eq!((table().bus_layout)(3, &raw mut layout), STATUS_INVALID_ARGUMENT);
        assert_eq!((table().bus_layout)(0, std::ptr::null_mut()), STATUS_INVALID_ARGUMENT);
    }
}

/// A mono input reaches both channels of a stereo output, and arrangements that the plugin lacks are refused.
#[test]
fn a_mono_input_fills_a_stereo_output() {
    let instance = TestInstance::new();
    for [input_channels, output_channels] in [[2, 1], [0, 1], [1, 3]] {
        let unsupported = AuBusLayout {
            input_channels,
            output_channels,
        };
        assert_eq!(instance.prepare_layout(unsupported, 64), Err(STATUS_INVALID_STATE));
    }
    let layout = AuBusLayout {
        input_channels: 1,
        output_channels: 2,
    };
    assert!(instance.prepare_layout(layout, 600).is_ok());
    let input: Vec<f32> = (0..600).map(|index| index as f32 / 1024.0).collect();
    let mut left = vec![1.0_f32; 600];
    let mut right = vec![1.0_f32; 600];
    assert_eq!(instance.render(&[&input], &mut [&mut left, &mut right], &[]), STATUS_OK);
    assert_eq!(left, right);
    assert!(left[..480].iter().all(|sample| sample.to_bits() == 0));
    assert_eq!(left[480..], input[..120]);
    // A slice with other channels than the prepared ones is silent.
    assert_eq!(
        instance.render(&[&input, &input], &mut [&mut left, &mut right], &[]),
        STATUS_INVALID_STATE
    );
    assert!(left.iter().chain(&right).all(|sample| sample.to_bits() == 0));
}

/// Prepared neutral stereo is the input delayed by the reported latency, bit for bit, in place.
#[test]
fn prepared_neutral_render_is_bit_exact_in_place() {
    let instance = TestInstance::new();
    // SAFETY: the handle is live, and the offline selection precedes preparation.
    assert_eq!(unsafe { (table().set_offline)(instance.0, true) }, STATUS_OK);
    let prepared = instance.prepare(2, 1000);
    assert_eq!(
        prepared,
        AuPrepared {
            latency_samples: 480,
            tail_samples: 960,
        }
    );
    let source_left: Vec<f32> = (0..1000).map(|index| ((index as f32) * 0.013).sin() * 0.25).collect();
    let source_right: Vec<f32> = source_left.iter().map(|sample| -sample * 0.5).collect();
    let mut left = source_left.clone();
    let mut right = source_right.clone();
    let input_pointers = [left.as_ptr(), right.as_ptr()];
    let output_pointers = [left.as_mut_ptr(), right.as_mut_ptr()];
    // SAFETY: both aliased channels cover 1000 samples, as legal in-place AU buffers do.
    let status = unsafe {
        (table().render)(
            instance.0,
            input_pointers.as_ptr(),
            output_pointers.as_ptr(),
            2,
            2,
            1000,
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(status, STATUS_OK);
    for index in 480..1000 {
        assert_eq!(left[index].to_bits(), source_left[index - 480].to_bits());
        assert_eq!(right[index].to_bits(), source_right[index - 480].to_bits());
    }
}

/// Render reads the stored values. An event never overrides a value stored after it, such as a state restore.
#[test]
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
fn panicking_render_outputs_silence() {
    let instance = TestInstance::new();
    instance.prepare(1, 8);
    instance.instance().instance.shared.request_panic();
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

/// The container view bounds its editor by the sizes of the plugin at the chosen scale, which every size fits.
#[test]
fn editor_limits_follow_the_plugin_and_its_scale() {
    let instance = TestInstance::new();
    // SAFETY: the handle is live.
    let token = unsafe { (table().token)(instance.0) };
    let sizes = TestPlugin::EDITOR_SIZES;
    let mut limits = AuEditorLimits::default();
    for (scale, factor) in [
        (EditorScale::Percent100, 1.0),
        (EditorScale::Percent150, 1.5),
        (EditorScale::Percent200, 2.0),
    ] {
        instance.instance().instance.geometry.set_scale(scale);
        // SAFETY: the output is writable.
        assert_eq!(unsafe { (table().editor_limits)(token, &raw mut limits) }, STATUS_OK);
        let scaled = |length: u32| (f64::from(length) * factor) as u32;
        let expected = AuEditorLimits {
            minimum_width: scaled(sizes.minimum.width),
            minimum_height: scaled(sizes.minimum.height),
            maximum_width: scaled(sizes.maximum.width),
            maximum_height: scaled(sizes.maximum.height),
        };
        assert_eq!(limits, expected);
        let (mut width, mut height) = (0, 0);
        // SAFETY: both outputs are writable.
        let status = unsafe { (table().editor_size)(token, &raw mut width, &raw mut height) };
        assert_eq!(status, STATUS_OK);
        assert!((limits.minimum_width..=limits.maximum_width).contains(&width));
        assert!((limits.minimum_height..=limits.maximum_height).contains(&height));
    }
    // SAFETY: a null output is rejected before it is written.
    let status = unsafe { (table().editor_limits)(token, std::ptr::null_mut()) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    drop(instance);
    // SAFETY: the output is writable, and the destroyed token is rejected.
    let status = unsafe { (table().editor_limits)(token, &raw mut limits) };
    assert_eq!(status, STATUS_INVALID_STATE);
}

/// The component polls the timing, which follows parameters, restores, and preparations from any thread.
#[test]
fn timing_follows_the_current_parameters_and_the_newest_preparation() {
    let instance = TestInstance::new();
    let delayed = AuPrepared {
        latency_samples: 480,
        tail_samples: 960,
    };
    assert_eq!(instance.timing(), AuPrepared::default());
    assert_eq!(instance.prepare(2, 64), delayed);
    assert_eq!(instance.timing(), delayed);
    assert_eq!(instance.set(MODE, 1.0), STATUS_OK);
    assert_eq!(instance.timing(), AuPrepared::default());
    assert_eq!(instance.prepare(2, 64), AuPrepared::default());
    assert_eq!(instance.restore(b"{\"version\":999}"), STATUS_INVALID_STATE);
    assert_eq!(instance.timing(), AuPrepared::default());
    assert_eq!(instance.restore(SECOND_VERSION_STATE), STATUS_OK);
    assert_eq!(instance.timing(), delayed);
    let shared = instance.instance();
    std::thread::scope(|scope| {
        scope.spawn(|| assert!(shared.instance.parameters.set(MODE, 1.0)));
    });
    assert_eq!(instance.timing(), AuPrepared::default());
}

/// Null arguments are refused without a report.
#[test]
fn timing_rejects_null_arguments() {
    let instance = TestInstance::new();
    let mut timing = AuPrepared::default();
    // SAFETY: the table documents both null cases as rejected.
    unsafe {
        assert_eq!(
            (table().timing)(std::ptr::null(), &raw mut timing),
            STATUS_INVALID_ARGUMENT
        );
        assert_eq!(
            (table().timing)(instance.0, std::ptr::null_mut()),
            STATUS_INVALID_ARGUMENT
        );
    }
}
