//! The order in which an embedded CLAP editor is opened, observed by a plugin that records its GUI calls.
//!
//! The Win32 window opens on the UI thread of the test process and is never shown.
//! `AppKit` windows need the main thread of the process, which the test harness does not give to a test.

use std::cell::Cell;
use std::sync::{Mutex, PoisonError};

use audiobatch_test_clap_plugin::clack_plugin::prelude::*;
use clack_extensions::gui::{GuiApiType, GuiConfiguration, GuiSize, HostGui, PluginGui, PluginGuiImpl, Window};
use clack_host::entry::PluginEntry;
use plugin_host_core::WindowSize;

use crate::{EditorWindow, Module, PluginInstance, UiThread};

/// Editor width the plugin reports before it knows the display scale.
const UNSCALED_WIDTH: u32 = 300;
/// Editor width the plugin reports once it knows the display scale.
const SCALED_WIDTH: u32 = 450;
/// Editor height, which does not depend on the scale.
const HEIGHT: u32 = 200;

/// GUI calls of the only editor this test process opens, in the order the plugin received them.
static CALLS: Mutex<Vec<GuiCall>> = Mutex::new(Vec::new());

/// Effect whose editor has another size once it knows the display scale.
struct ScaledEditorPlugin;

/// Main-thread state of the plugin, which remembers whether the host has told it the scale.
struct EditorMainThread<'a> {
    host: HostSharedHandle<'a>,
    scaled: Cell<bool>,
}

/// One call from the host that opens the editor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GuiCall {
    Create,
    SetScale,
    GetSize,
    SetParent,
    Show,
}

impl Plugin for ScaledEditorPlugin {
    type AudioProcessor<'a> = ();
    type Shared<'a> = ();
    type MainThread<'a> = EditorMainThread<'a>;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&()>) {
        builder.register::<PluginGui>();
    }
}

impl DefaultPluginFactory for ScaledEditorPlugin {
    fn get_descriptor() -> PluginDescriptor {
        PluginDescriptor::new("com.audiobatch.tests.clap.scaled-editor", "Scaled Editor")
            .with_features([c"audio-effect"])
    }

    fn new_shared(_host: HostSharedHandle<'_>) -> Result<(), PluginError> {
        Ok(())
    }

    fn new_main_thread<'a>(
        host: HostMainThreadHandle<'a>,
        _shared: &'a (),
    ) -> Result<EditorMainThread<'a>, PluginError> {
        Ok(EditorMainThread {
            host: host.shared(),
            scaled: Cell::new(false),
        })
    }
}

impl<'a> PluginMainThread<'a, ()> for EditorMainThread<'a> {}

impl PluginGuiImpl for EditorMainThread<'_> {
    fn is_api_supported(&self, configuration: GuiConfiguration) -> bool {
        configuration.api_type == GuiApiType::WIN32 && !configuration.is_floating
    }

    fn get_preferred_api(&self) -> Option<GuiConfiguration<'_>> {
        None
    }

    fn create(&self, _configuration: GuiConfiguration) -> Result<(), PluginError> {
        record(GuiCall::Create);
        Ok(())
    }

    fn destroy(&self) {}

    fn set_scale(&self, _scale: f64) -> Result<(), PluginError> {
        record(GuiCall::SetScale);
        self.scaled.set(true);
        Ok(())
    }

    fn get_size(&self) -> Option<GuiSize> {
        record(GuiCall::GetSize);
        Some(GuiSize {
            width: if self.scaled.get() {
                SCALED_WIDTH
            } else {
                UNSCALED_WIDTH
            },
            height: HEIGHT,
        })
    }

    fn set_size(&self, _size: GuiSize) -> Result<(), PluginError> {
        Ok(())
    }

    fn set_parent(&self, _window: Window) -> Result<(), PluginError> {
        record(GuiCall::SetParent);
        Ok(())
    }

    fn set_transient(&self, _window: Window) -> Result<(), PluginError> {
        Ok(())
    }

    /// Reports the editor as closed, so the host never shows the window of this test.
    fn show(&self) -> Result<(), PluginError> {
        record(GuiCall::Show);
        if let Some(extension) = self.host.get_extension::<HostGui>() {
            extension.closed(&self.host, false);
        }
        Ok(())
    }

    fn hide(&self) -> Result<(), PluginError> {
        Ok(())
    }
}

#[test]
fn the_plugin_knows_the_display_scale_before_the_host_asks_for_its_size() {
    let size = UiThread::spawn_dedicated()
        .expect("UI thread")
        .call(
            |ui| {
                let entry =
                    PluginEntry::load_from_clack::<SinglePluginEntry<ScaledEditorPlugin>>(c"scaled-editor.clap")
                        .expect("entry");
                let module = Module::from_entry(ui, "in-process", entry).expect("module");
                let class = module.classes(ui).first().expect("descriptor");
                let instance = PluginInstance::create(ui, &module, &class.id, None).expect("instance");
                let editor = EditorWindow::open(ui, &instance, "Display scale contract", None, None).expect("editor");
                assert!(editor.is_closed());
                let observation = editor
                    .window
                    .as_ref()
                    .expect("window")
                    .observation()
                    .expect("window size");
                assert!(!observation.visible);
                observation.physical_size
            },
            &|| false,
        )
        .expect("UI job");
    let calls = std::mem::take(&mut *CALLS.lock().unwrap_or_else(PoisonError::into_inner));
    assert_eq!(
        calls,
        [
            GuiCall::Create,
            GuiCall::SetScale,
            GuiCall::GetSize,
            GuiCall::SetParent,
            GuiCall::Show
        ]
    );
    let expected = WindowSize {
        width: SCALED_WIDTH.cast_signed(),
        height: HEIGHT.cast_signed(),
    };
    assert_eq!(size, expected);
}

/// Notes a call from the host.
fn record(call: GuiCall) {
    CALLS.lock().unwrap_or_else(PoisonError::into_inner).push(call);
}
