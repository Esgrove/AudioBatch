//! Entry points for the cargo-fuzz targets in `rust/fuzz` that reach the private readers of this crate.
//!
//! The module only exists with the `fuzzing` feature and is hidden from the documentation,
//! so the readers keep their narrow visibility in every other build.
//! Each entry point takes arbitrary bytes, never touches the file system, and panics when an invariant breaks.

use crate::factory::ClassId;
use crate::module_info::parse_module_info;

/// Reads arbitrary text as the `moduleinfo.json` file of an untrusted bundle.
///
/// Every class id of an accepted file must write back to text that parses to the same id.
///
/// # Panics
///
/// Panics when an accepted class id does not round-trip.
pub fn module_info(input: &[u8]) {
    let Ok(text) = std::str::from_utf8(input) else {
        return;
    };
    let Some(classes) = parse_module_info(text) else {
        return;
    };
    for class in classes {
        let reread: ClassId = class.id.to_string().parse().expect("a written class id parses");
        assert_eq!(reread, class.id, "the class id does not round-trip");
    }
}
