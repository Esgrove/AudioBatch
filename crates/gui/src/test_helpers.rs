//! Builders shared by the unit tests of several modules.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use audiobatch_plugins::{PluginDescription, PluginFormat};
use gpui_kit::{AnyWindowHandle, App, Entity, Render, TestAppContext, Window, WindowOptions};
use vst3_host::{ClassId, UiDispatcher, UiThread};

/// Shares the one legal plugin lifecycle thread between unit tests and nonvisual GUI workflows.
pub fn plugin_dispatcher() -> UiDispatcher {
    static DISPATCHER: OnceLock<UiDispatcher> = OnceLock::new();
    DISPATCHER
        .get_or_init(|| UiThread::spawn_dedicated().expect("test plugin UI thread"))
        .clone()
}

/// Opens a window with the production root and waits until it is open,
/// because `gpui_kit::open_window` opens windows asynchronously.
/// Returns the window and the content view that `build` created.
pub fn open_test_window<V: Render>(
    cx: &TestAppContext,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    let opened = Rc::new(RefCell::new(None));
    cx.update(|cx| {
        let opening = gpui_kit::open_window(options, cx, build);
        let opened = Rc::clone(&opened);
        cx.spawn(async move |_| *opened.borrow_mut() = Some(opening.await))
            .detach();
    });
    cx.run_until_parked();
    opened
        .take()
        .expect("the test window finished opening")
        .expect("opens the test window")
}

/// Returns a stereo effect of a vendor, in a bundle named after it.
pub fn effect(vendor: &str, name: &str) -> PluginDescription {
    PluginDescription {
        name: name.to_string(),
        vendor: vendor.to_string(),
        version: String::from("1.0"),
        category: String::from("Fx"),
        class_id: ClassId([1; 16]).into(),
        format: PluginFormat::Vst3,
        sdk_version: String::new(),
        bundle: PathBuf::from(format!("/plugins/{name}.vst3")),
        bundle_modified_ms: 0,
        is_instrument: false,
        main_input_channels: Some(2),
        main_output_channels: Some(2),
    }
}
