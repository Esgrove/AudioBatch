//! Fixed-size terminated text fields of the VST3 SDK structures.

/// Writes a terminated UTF-16 field and clears its unused entries.
pub(super) fn write_utf16(text: &str, output: &mut [u16]) {
    output.fill(0);
    let capacity = output.len().saturating_sub(1);
    for (target, unit) in output.iter_mut().take(capacity).zip(text.encode_utf16()) {
        *target = unit;
    }
}

/// Reads a terminated UTF-16 field, or a full one without a terminator, replacing invalid units.
#[cfg(feature = "editor")]
pub(super) fn read_utf16(field: &[u16]) -> String {
    let text = field.split(|unit| *unit == 0).next().unwrap_or_default();
    String::from_utf16_lossy(text)
}

/// Writes a terminated ASCII field and clears its unused entries.
pub(super) fn write_ascii(text: &str, output: &mut [std::ffi::c_char]) {
    output.fill(0);
    let capacity = output.len().saturating_sub(1);
    for (target, byte) in output.iter_mut().take(capacity).zip(text.bytes()) {
        *target = std::ffi::c_char::from_ne_bytes([byte]);
    }
}
