//! Parameter metadata and text conversion as a VST3 host reads them.

#![expect(unsafe_code, reason = "calls the controller interface with live output structures")]

use vst3::Steinberg::Vst::{IEditControllerTrait as _, ParameterInfo, ParameterInfo_::ParameterFlags_};
use vst3::Steinberg::{kInvalidArgument, kResultFalse, kResultOk};

use super::Component;
use crate::test_plugin::TestPlugin;
use crate::test_schema::{BYPASS, GAIN, LISTEN, LISTEN_CHOICES, MODE, MODE_CHOICES, MONO, SCHEMA};

/// Reads the metadata at a host index.
fn parameter_info(component: &Component<TestPlugin>, index: u32) -> ParameterInfo {
    // SAFETY: the structure consists of integers, floats, and character arrays, which are valid when zeroed.
    let mut info: ParameterInfo = unsafe { std::mem::zeroed() };
    // SAFETY: the output is writable.
    let result = unsafe { component.getParameterInfo(index.cast_signed(), &raw mut info) };
    assert_eq!(result, kResultOk);
    info
}

/// Decodes a terminated UTF-16 field.
fn decode(field: &[u16]) -> String {
    let length = field.iter().position(|unit| *unit == 0).expect("terminated text");
    String::from_utf16(&field[..length]).expect("valid text")
}

/// Parses text through the controller, starting from a value that only an accepted text replaces.
fn parse(component: &Component<TestPlugin>, id: u32, text: &str) -> Option<f64> {
    let mut units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut value = -1.0;
    // SAFETY: the text is terminated and the output is writable.
    let result = unsafe { component.getParamValueByString(id, units.as_mut_ptr(), &raw mut value) };
    if result == kResultOk {
        return Some(value);
    }
    assert_eq!(result, kResultFalse);
    assert!((value + 1.0).abs() < f64::EPSILON, "rejected text writes no value");
    None
}

/// Host indices are the stable ids, and the flags and steps follow the registry.
#[test]
fn metadata_reports_steps_lists_and_automation() {
    let component = Component::<TestPlugin>::new();
    for (index, spec) in (0..).zip(SCHEMA.parameters) {
        let info = parameter_info(&component, index);
        assert_eq!(info.id, spec.id);
        assert_eq!(decode(&info.title), spec.title);
        let choice = [MODE, LISTEN].contains(&spec.id);
        assert_eq!(info.flags & ParameterFlags_::kCanAutomate != 0, spec.id != MODE);
        assert_eq!(info.flags & ParameterFlags_::kIsList != 0, choice);
        assert_eq!(info.flags & ParameterFlags_::kIsBypass != 0, spec.id == BYPASS);
    }
    for (id, steps) in [(GAIN, 0), (MONO, 1), (BYPASS, 1), (MODE, 1), (LISTEN, 2)] {
        assert_eq!(parameter_info(&component, id).stepCount, steps);
    }
    // SAFETY: an index past the last parameter is rejected before the null output is used.
    let result =
        unsafe { component.getParameterInfo((SCHEMA.parameters.len() as u32).cast_signed(), std::ptr::null_mut()) };
    assert_eq!(result, kInvalidArgument);
}

/// Choices show and accept their names, and invalid text and values keep the previous value.
#[test]
fn choices_convert_text_and_reject_invalid_input() {
    let component = Component::<TestPlugin>::new();
    for (id, choices) in [(MODE, MODE_CHOICES), (LISTEN, LISTEN_CHOICES)] {
        for (index, name) in choices.iter().enumerate() {
            let normalized = index as f64 / (choices.len() - 1) as f64;
            let mut shown = [0; 128];
            // SAFETY: the output is one writable fixed text field.
            let result = unsafe { component.getParamStringByValue(id, normalized, &raw mut shown) };
            assert_eq!(result, kResultOk);
            assert_eq!(decode(&shown), *name);
            assert_eq!(parse(&component, id, name), Some(normalized));
        }
        assert_eq!(parse(&component, id, "Neither"), None);
    }
    // SAFETY: these calls take no pointers.
    unsafe {
        assert_eq!(component.setParamNormalized(LISTEN, 0.5), kResultOk);
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(component.setParamNormalized(LISTEN, invalid), kInvalidArgument);
        }
        assert_eq!(component.getParamNormalized(LISTEN).to_bits(), 0.5_f64.to_bits());
    }
}
