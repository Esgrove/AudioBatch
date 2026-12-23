//! The production editor state behind the real VST3 host binding: recalled edits and non-sound dirty state.

#![expect(unsafe_code, reason = "tests drive the component through a live host COM handler")]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::io::{Cursor, Read as _};
use std::rc::Rc;
use std::sync::Arc;
use std::thread::{self, ThreadId};

use plugin_shared_framework::vst3_adapter::component::Component as FrameworkComponent;
use plugin_shared_framework::vst3_adapter::view::DetachedBinding;
use vst3::Steinberg::Vst::{
    IComponentHandler, IComponentHandler2, IComponentHandler2Trait, IComponentHandlerTrait, IComponentTrait,
    IEditControllerTrait as _,
};
use vst3::Steinberg::{
    FIDString, IBStream, IBStreamTrait, TBool, kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, tresult,
};
use vst3::{Class, ComWrapper};

use crate::editor::{EditorState, Message};
use crate::params::{GAIN_PARAMETER, Parameters, Snapshot, band_parameter_id};
use crate::plugin::ImageControl;
use plugin_shared_ui::sound_editor::ControlMessage;

/// Component of this plugin.
type Component = FrameworkComponent<ImageControl>;

/// A bounded read-only host stream supplies independently authored state through the production component ABI.
struct StateStream(RefCell<Cursor<Vec<u8>>>);

/// Host observations remain accessible after every temporary COM owner has been released.
#[derive(Default)]
struct Evidence {
    events: RefCell<Vec<(u32, Option<f64>, bool)>>,
    dirty: Cell<usize>,
    dirty_threads: RefCell<Vec<ThreadId>>,
    restore_at: Cell<Option<RestoreAt>>,
}

/// A real COM host supports dirty notifications separately from sound gestures.
struct Handler {
    component: std::rc::Weak<Component>,
    evidence: Rc<Evidence>,
}

/// Keeps the host editor state and its native update owner alive without a child window or GPU.
struct EditorFixture {
    /// Editor state exercised by the host callback tests.
    editor: EditorState,
    /// Keeps the host binding open.
    detached: DetachedBinding<ImageControl>,
}

/// Selects one synchronous host callback for a single valid component recall.
#[derive(Clone, Copy, Eq, PartialEq)]
enum RestoreAt {
    Begin(u32),
    Perform(u32),
    End(u32),
}

impl Class for StateStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for StateStream {
    unsafe fn read(&self, buffer: *mut c_void, count: i32, read: *mut i32) -> tresult {
        let Ok(count) = usize::try_from(count) else {
            return kInvalidArgument;
        };
        if buffer.is_null() || count > 4096 || read.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the component supplies count writable bytes and a writable transfer count for this call.
        let bytes = unsafe { std::slice::from_raw_parts_mut(buffer.cast::<u8>(), count) };
        let count = self.0.borrow_mut().read(bytes).expect("in-memory stream read");
        // SAFETY: the validated transfer slot remains writable and count is bounded above.
        unsafe { read.write(i32::try_from(count).expect("bounded state transfer")) };
        kResultOk
    }
    unsafe fn write(&self, _: *mut c_void, _: i32, _: *mut i32) -> tresult {
        kNotImplemented
    }
    unsafe fn seek(&self, _: i64, _: i32, _: *mut i64) -> tresult {
        kNotImplemented
    }
    unsafe fn tell(&self, _: *mut i64) -> tresult {
        kNotImplemented
    }
}

impl Handler {
    /// Consumes the scripted recall before entering production state code, allowing recursive host callbacks.
    fn restore_at(&self, phase: RestoreAt) {
        if self.evidence.restore_at.get() == Some(phase) {
            self.evidence.restore_at.set(None);
            restore(&self.component.upgrade().expect("live component"));
        }
    }
}

impl Class for Handler {
    type Interfaces = (IComponentHandler, IComponentHandler2);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, id: u32) -> tresult {
        self.evidence.events.borrow_mut().push((id, None, true));
        self.restore_at(RestoreAt::Begin(id));
        kResultOk
    }
    unsafe fn performEdit(&self, id: u32, value: f64) -> tresult {
        self.evidence.events.borrow_mut().push((id, Some(value), false));
        self.restore_at(RestoreAt::Perform(id));
        kResultOk
    }
    unsafe fn endEdit(&self, id: u32) -> tresult {
        self.evidence.events.borrow_mut().push((id, None, false));
        self.restore_at(RestoreAt::End(id));
        kResultOk
    }
    unsafe fn restartComponent(&self, _: i32) -> tresult {
        kResultOk
    }
}

impl IComponentHandler2Trait for Handler {
    unsafe fn setDirty(&self, state: TBool) -> tresult {
        assert_eq!(state, 1);
        self.evidence.dirty.set(self.evidence.dirty.get() + 1);
        self.evidence.dirty_threads.borrow_mut().push(thread::current().id());
        kResultOk
    }
    unsafe fn requestOpenEditor(&self, _: FIDString) -> tresult {
        kResultFalse
    }
    unsafe fn startGroupEdit(&self) -> tresult {
        kResultOk
    }
    unsafe fn finishGroupEdit(&self) -> tresult {
        kResultOk
    }
}

/// Restores a valid independently authored state without closing the editor or calling a test-only parameter model.
fn restore(component: &Component) {
    let json = br#"{"version":1,"parameters":{"gain":0.25,"bands":[{"mid":0.5,"side":0.25},{},{},{}]}}"#;
    let mut bytes = u32::try_from(json.len()).expect("bounded state").to_le_bytes().to_vec();
    bytes.extend_from_slice(json);
    let stream = ComWrapper::new(StateStream(RefCell::new(Cursor::new(bytes))));
    let stream = stream.to_com_ptr::<IBStream>().expect("stream interface");
    // SAFETY: the component and readable stream remain live on this non-audio UI test thread.
    let result = unsafe { IComponentTrait::setState(component, stream.as_ptr()) };
    assert_eq!(result, kResultOk);
}

/// Builds the actual host binding and editor update state without requiring a native child or GPU.
fn editor(component: &Rc<Component>, evidence: &Rc<Evidence>) -> EditorFixture {
    let host = ComWrapper::new(Handler {
        component: Rc::downgrade(component),
        evidence: Rc::clone(evidence),
    });
    let handler = host.to_com_ptr::<IComponentHandler>().expect("host handler");
    // SAFETY: handler installation retains this live host interface outside every plugin mutex.
    assert_eq!(unsafe { component.setComponentHandler(handler.as_ptr()) }, kResultOk);
    let detached = DetachedBinding::new(component);
    EditorFixture {
        editor: EditorState::for_host_test(
            Arc::clone(&component.parameters),
            Arc::clone(&component.shared),
            Rc::clone(&detached.binding),
        ),
        detached,
    }
}

/// Every opened participant must finish exactly once, even when recall occurs inside a host callback.
fn expect_balanced(evidence: &Evidence) {
    let events = evidence.events.borrow();
    for id in 0..crate::PARAMETER_COUNT as u32 {
        assert_eq!(
            events.iter().filter(|event| **event == (id, None, true)).count(),
            events.iter().filter(|event| **event == (id, None, false)).count(),
            "gesture {id}"
        );
    }
}

#[test]
fn recall_inside_real_begin_perform_and_end_callbacks_cannot_publish_stale_linked_values() {
    let mid = band_parameter_id(0, 0).expect("Mid");
    let side = band_parameter_id(0, 1).expect("Side");
    for phase in [
        RestoreAt::Begin(mid),
        RestoreAt::Begin(side),
        RestoreAt::Perform(mid),
        RestoreAt::End(side),
    ] {
        let component = Rc::new(Component::new());
        let evidence = Rc::new(Evidence::default());
        let EditorFixture {
            mut editor,
            detached: _detached,
        } = editor(&component, &evidence);
        let _ = editor.update(Message::Link(0, true));
        evidence.restore_at.set(Some(phase));
        let _ = editor.update(Message::Control(ControlMessage::NumericDraft(mid, "-6 dB".into())));
        let _ = editor.update(Message::Control(ControlMessage::NumericCommit(mid)));
        assert_eq!(component.parameters.get(mid), Some(0.5));
        assert_eq!(component.parameters.get(side), Some(0.25));
        if phase == RestoreAt::Perform(mid) {
            assert!(
                !evidence
                    .events
                    .borrow()
                    .iter()
                    .any(|event| event.0 == side && event.1.is_some())
            );
        }
        // An acknowledged recall also ends the native numeric draft: a late Enter cannot replay its contents.
        let before = component.parameters.snapshot();
        let _ = editor.update(Message::Control(ControlMessage::NumericCommit(mid)));
        assert_eq!(
            serde_json::to_vec(&component.parameters.snapshot()).expect("after"),
            serde_json::to_vec(&before).expect("before")
        );
        assert!(evidence.restore_at.get().is_none());
        expect_balanced(&evidence);
        assert_eq!(evidence.dirty.get(), 0);
    }
}

#[test]
fn recall_during_first_slider_change_cannot_be_revived_by_its_later_raw_press() {
    let component = Rc::new(Component::new());
    let evidence = Rc::new(Evidence::default());
    let EditorFixture {
        mut editor,
        detached: _detached,
    } = editor(&component, &evidence);
    evidence.restore_at.set(Some(RestoreAt::Begin(GAIN_PARAMETER)));
    let _ = editor.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.8)));
    // Native slider messages precede the listen_raw subscription for this same pointer press.
    let _ = editor.update(Message::Control(ControlMessage::Hold));
    let _ = editor.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.9)));
    assert_eq!(component.parameters.get(GAIN_PARAMETER), Some(0.25));
    let _ = editor.update(Message::Control(ControlMessage::EndGesture));
    let _ = editor.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.75)));
    let _ = editor.update(Message::Control(ControlMessage::EndGesture));
    assert_eq!(component.parameters.get(GAIN_PARAMETER), Some(0.75));
    expect_balanced(&evidence);
}

#[test]
fn recall_inside_toggle_begin_never_overwrites_the_recalled_switch() {
    let component = Rc::new(Component::new());
    let evidence = Rc::new(Evidence::default());
    let EditorFixture {
        mut editor,
        detached: _detached,
    } = editor(&component, &evidence);
    evidence
        .restore_at
        .set(Some(RestoreAt::Begin(crate::params::MONO_PARAMETER)));
    let _ = editor.update(Message::Control(ControlMessage::Toggle(crate::params::MONO_PARAMETER)));
    assert_eq!(component.parameters.get(crate::params::MONO_PARAMETER), Some(0.0));
    assert!(!evidence.events.borrow().iter().any(|event| event.1.is_some()));
    expect_balanced(&evidence);
}

#[test]
fn recall_cancels_a_dirty_draft_and_remaining_held_drag_before_the_next_refresh() {
    let component = Rc::new(Component::new());
    let evidence = Rc::new(Evidence::default());
    let EditorFixture {
        mut editor,
        detached: _detached,
    } = editor(&component, &evidence);
    let _ = editor.update(Message::Control(ControlMessage::NumericDraft(
        GAIN_PARAMETER,
        "6 dB".into(),
    )));
    restore(&component);
    let _ = editor.update(Message::Control(ControlMessage::NumericCommit(GAIN_PARAMETER)));
    assert_eq!(component.parameters.get(GAIN_PARAMETER), Some(0.25));
    assert!(evidence.events.borrow().is_empty());
    let _ = editor.update(Message::Control(ControlMessage::Hold));
    let _ = editor.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.8)));
    restore(&component);
    let _ = editor.update(Message::Refresh);
    let _ = editor.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.9)));
    assert_eq!(component.parameters.get(GAIN_PARAMETER), Some(0.25));
    let _ = editor.update(Message::Control(ControlMessage::EndGesture));
    let _ = editor.update(Message::Control(ControlMessage::Hold));
    let _ = editor.update(Message::Control(ControlMessage::Change(GAIN_PARAMETER, 0.75)));
    let _ = editor.update(Message::Control(ControlMessage::EndGesture));
    assert_eq!(component.parameters.get(GAIN_PARAMETER), Some(0.75));
    expect_balanced(&evidence);
}

#[test]
fn changed_persisted_preferences_dirty_the_host_without_sound_gestures_or_restore_notifications() {
    let component = Rc::new(Component::new());
    let evidence = Rc::new(Evidence::default());
    let EditorFixture {
        mut editor,
        detached: _detached,
    } = editor(&component, &evidence);
    for message in [
        Message::Tap(image_control_dsp::AnalysisTap::Pre),
        Message::Persistence(1.25),
        Message::Contrast(0.25),
        Message::Colour(image_control_dsp::ColourMode::Phase),
        Message::ResetAppearance,
    ] {
        let before = evidence.dirty.get();
        let _ = editor.update(message.clone());
        assert_eq!(evidence.dirty.get(), before + 1);
        let _ = editor.update(message);
        assert_eq!(evidence.dirty.get(), before + 1);
    }
    let before = evidence.dirty.get();
    let _ = editor.update(Message::Contrast(f32::NAN));
    let _ = editor.update(Message::Correlation);
    assert_eq!(evidence.dirty.get(), before + 1);
    let before = evidence.dirty.get();
    std::thread::scope(|scope| {
        let component = &*component;
        scope
            .spawn(move || restore(component))
            .join()
            .expect("detached state restore");
    });
    let _ = editor.update(Message::Refresh);
    assert_eq!(evidence.dirty.get(), before);
    assert!(evidence.events.borrow().is_empty());
    assert!(
        evidence
            .dirty_threads
            .borrow()
            .iter()
            .all(|owner| *owner == thread::current().id())
    );
}

#[test]
fn unsuccessful_parameter_restore_does_not_advance_editor_recall_generation() {
    let parameters = Parameters::new();
    assert!(parameters.set(GAIN_PARAMETER, 0.5));
    assert_eq!(parameters.restore_generation(), 0);
    let invalid = Snapshot {
        gain: f64::NAN,
        ..Snapshot::default()
    };
    assert!(!parameters.restore(invalid));
    assert_eq!(parameters.restore_generation(), 0);
    assert!(parameters.restore(Snapshot::default()));
    assert_eq!(parameters.restore_generation(), 1);
}
