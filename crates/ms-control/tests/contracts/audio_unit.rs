//! Contracts of the callback table that the native Audio Unit component loads.

#![expect(unsafe_code, reason = "calls the C table as the native component does")]

use ms_control_plugin_rs::MsControl;
use plugin_shared_framework::au_adapter::{AuEditorLimits, AuTable, STATUS_OK, table};

/// Table that the component of MS Control RS loads.
static TABLE: AuTable = table::<MsControl>();

/// The container view opens the editor at its default size, and the smallest one is smaller than any other plugin allows.
#[test]
fn the_editor_opens_at_its_default_size() {
    let mut limits = AuEditorLimits::default();
    let (mut width, mut height) = (0, 0);
    // SAFETY: the instance is live until its only destruction, and every output is writable.
    unsafe {
        let instance = (TABLE.create)();
        assert!(!instance.is_null());
        let token = (TABLE.token)(instance);
        assert_eq!((TABLE.editor_size)(token, &raw mut width, &raw mut height), STATUS_OK);
        assert_eq!((TABLE.editor_limits)(token, &raw mut limits), STATUS_OK);
        (TABLE.destroy)(instance);
    }
    assert_eq!((width, height), (1080, 512));
    let expected = AuEditorLimits {
        minimum_width: 740,
        minimum_height: 512,
        maximum_width: 2040,
        maximum_height: 1200,
    };
    assert_eq!(limits, expected);
}
