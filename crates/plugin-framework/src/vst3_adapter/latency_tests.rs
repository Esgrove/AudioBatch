//! Latency reports to a VST3 host after changes on every kind of thread, always without an open editor.

#![expect(unsafe_code, reason = "calls the component as a host does, with live host objects")]

use std::cell::RefCell;
use std::io::{Cursor, Read as _, Write as _};
use std::rc::Rc;
use std::thread;
#[cfg(all(windows, feature = "editor"))]
use std::time::{Duration, Instant};

#[cfg(all(windows, feature = "editor"))]
use vst3::Steinberg::IPluginBaseTrait as _;
use vst3::Steinberg::Vst::{
    IAudioProcessorTrait as _, IComponentTrait, IEditControllerTrait as _, IParamValueQueue, IParamValueQueueTrait,
    IParameterChanges, IParameterChangesTrait, ParamID, ParamValue,
};
use vst3::Steinberg::{IBStream, IBStreamTrait, kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, tresult};
use vst3::{Class, ComPtr, ComWrapper};

use super::component_tests::{
    Component, RestartEvidence, assert_restart_safety, offline_setup, process_data, recording_handler,
};
#[cfg(all(windows, feature = "editor"))]
use crate::test_pump::pump_until;
use crate::test_schema::{MODE, SCHEMA, SECOND_VERSION_STATE};

/// Component with a recording host, prepared at 48 kHz with a latency of 480 samples.
struct Host {
    /// Component under test.
    component: Rc<Component>,
    /// Restarts that the host received.
    evidence: Rc<RestartEvidence>,
}

/// In-memory stream of a state document.
struct MemoryStream(RefCell<Cursor<Vec<u8>>>);

/// One automation point at the start of a block.
struct Automation {
    /// Automated parameter.
    id: ParamID,
    /// Normalized value.
    value: ParamValue,
}

/// Automation of one parameter.
struct AutomationQueue(Automation);

/// Automation of one block.
struct AutomationChanges(ComPtr<IParamValueQueue>);

impl Host {
    /// Installs the handler and prepares the component on this thread, which becomes the interface thread.
    fn new() -> Self {
        let component = Rc::new(Component::new());
        let evidence = Rc::new(RestartEvidence::default());
        let handler = recording_handler(&component, &evidence);
        let mut setup = offline_setup(48_000.0);
        // SAFETY: the handler and the setup are live, and this thread is the host's interface thread.
        unsafe {
            assert_eq!(component.setComponentHandler(handler.as_ptr()), kResultOk);
            assert_eq!(component.setupProcessing(&raw mut setup), kResultOk);
        }
        evidence.events.borrow_mut().clear();
        Self { component, evidence }
    }

    /// Returns the latencies of all restarts so far.
    fn restarts(&self) -> Vec<u32> {
        self.evidence
            .events
            .borrow()
            .iter()
            .map(|event| event.latency)
            .collect()
    }

    /// Selects the direct or the delayed mode through the controller.
    fn set_mode(&self, mode: f64) {
        // SAFETY: the call takes no pointers.
        assert_eq!(unsafe { self.component.setParamNormalized(MODE, mode) }, kResultOk);
    }

    /// Restores a state document through the component and returns its result.
    fn restore(&self, document: &[u8]) -> tresult {
        let stream = MemoryStream::containing(document);
        // SAFETY: the stream stays alive for the call.
        unsafe { IComponentTrait::setState(&*self.component, stream.as_ptr()) }
    }

    /// Delivers what other threads left for the interface thread.
    /// The native timer does it where a test thread can have one, and an interface call elsewhere.
    fn deliver(&self, restarts: usize) {
        #[cfg(all(windows, feature = "editor"))]
        assert!(
            crate::test_pump::pump_until(|| self.restarts().len() >= restarts),
            "the timer delivers the change"
        );
        #[cfg(not(all(windows, feature = "editor")))]
        {
            let handler = self.component.handler.lock().expect("handler lock").clone();
            let handler = handler.expect("installed handler");
            // SAFETY: the handler is live, and this thread is the host's interface thread.
            let result = unsafe { self.component.setComponentHandler(handler.as_ptr()) };
            assert_eq!(result, kResultOk);
            assert_eq!(self.restarts().len(), restarts);
        }
    }
}

impl MemoryStream {
    /// Holds a document behind its length, as the component stores it.
    fn containing(document: &[u8]) -> ComPtr<IBStream> {
        let mut bytes = (document.len() as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(document);
        ComWrapper::new(Self(RefCell::new(Cursor::new(bytes))))
            .to_com_ptr()
            .expect("stream interface")
    }

    /// Saves the state of a component and returns the document without its length.
    fn saved(component: &Component) -> Vec<u8> {
        let stream = ComWrapper::new(Self(RefCell::new(Cursor::new(Vec::new()))));
        let interface = stream.to_com_ptr::<IBStream>().expect("stream interface");
        // SAFETY: the stream stays alive for the call.
        let result = unsafe { IComponentTrait::getState(component, interface.as_ptr()) };
        assert_eq!(result, kResultOk);
        stream.0.borrow().get_ref()[size_of::<u32>()..].to_vec()
    }
}

impl Class for MemoryStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemoryStream {
    unsafe fn read(&self, buffer: *mut std::ffi::c_void, count: i32, read: *mut i32) -> tresult {
        // SAFETY: the component passes `count` writable bytes and a writable transfer count.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(buffer.cast::<u8>(), count.cast_unsigned() as usize);
            let count = self.0.borrow_mut().read(bytes).expect("in-memory read");
            read.write(i32::try_from(count).expect("bounded read"));
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut std::ffi::c_void, count: i32, written: *mut i32) -> tresult {
        // SAFETY: the component passes `count` readable bytes and a writable transfer count.
        unsafe {
            let bytes = std::slice::from_raw_parts(buffer.cast::<u8>(), count.cast_unsigned() as usize);
            let count = self.0.borrow_mut().write(bytes).expect("in-memory write");
            written.write(i32::try_from(count).expect("bounded write"));
        }
        kResultOk
    }

    unsafe fn seek(&self, _: i64, _: i32, _: *mut i64) -> tresult {
        kNotImplemented
    }

    unsafe fn tell(&self, _: *mut i64) -> tresult {
        kNotImplemented
    }
}

impl Class for AutomationQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for AutomationQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.0.id
    }

    unsafe fn getPointCount(&self) -> i32 {
        1
    }

    unsafe fn getPoint(&self, _: i32, offset: *mut i32, value: *mut ParamValue) -> tresult {
        // SAFETY: the component passes writable outputs.
        unsafe {
            offset.write(0);
            value.write(self.0.value);
        }
        kResultOk
    }

    unsafe fn addPoint(&self, _: i32, _: ParamValue, _: *mut i32) -> tresult {
        kInvalidArgument
    }
}

impl AutomationChanges {
    /// Automates one parameter.
    fn automating(id: ParamID, value: ParamValue) -> ComPtr<IParameterChanges> {
        let queue = ComWrapper::new(AutomationQueue(Automation { id, value }))
            .to_com_ptr()
            .expect("queue interface");
        ComWrapper::new(Self(queue)).to_com_ptr().expect("changes interface")
    }
}

impl Class for AutomationChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for AutomationChanges {
    unsafe fn getParameterCount(&self) -> i32 {
        1
    }

    unsafe fn getParameterData(&self, _: i32) -> *mut IParamValueQueue {
        self.0.as_ptr()
    }

    unsafe fn addParameterData(&self, _: *const ParamID, _: *mut i32) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

/// A change on the interface thread restarts the host before the call returns, and only when the latency changes.
#[test]
fn interface_thread_changes_are_reported_at_once() {
    let host = Host::new();
    host.set_mode(1.0);
    assert_eq!(host.restarts(), [0]);
    // SAFETY: the report getters take no pointers.
    unsafe {
        assert_eq!(host.component.getLatencySamples(), 0);
        assert_eq!(host.component.getTailSamples(), 0);
    }
    host.set_mode(0.75);
    assert_eq!(host.restarts(), [0], "the same entry is no change");
    // SAFETY: the call takes no pointers.
    let rejected = unsafe { host.component.setParamNormalized(MODE, f64::NAN) };
    assert_eq!(rejected, kInvalidArgument);
    host.set_mode(0.0);
    assert_eq!(host.restarts(), [0, 480]);
    assert_restart_safety(&host.evidence);
}

/// A restored state reports its own latency, also when it comes from a version without the mode.
/// A rejected state reports nothing.
#[test]
fn restored_states_report_their_latency() {
    let host = Host::new();
    host.set_mode(1.0);
    let direct = MemoryStream::saved(&host.component);
    assert_eq!(host.restore(SECOND_VERSION_STATE), kResultOk);
    assert_eq!(
        host.component.parameters.get(MODE),
        SCHEMA.parameter(MODE).map(|spec| spec.default_normalized)
    );
    assert_eq!(host.restarts(), [0, 480]);
    assert_eq!(host.restore(&direct), kResultOk);
    assert_eq!(host.restarts(), [0, 480, 0]);
    assert_eq!(host.restore(b"{\"version\":999}"), kResultFalse);
    let stream = MemoryStream::containing(SECOND_VERSION_STATE);
    // SAFETY: the stream stays alive for the call.
    assert_eq!(unsafe { host.component.setComponentState(stream.as_ptr()) }, kResultOk);
    assert_eq!(host.restarts(), [0, 480, 0, 480]);
    assert_restart_safety(&host.evidence);
}

/// Automation on the audio thread calls no host code there, and the interface thread reports it later.
#[test]
fn audio_thread_changes_wait_for_the_interface_thread() {
    let host = Host::new();
    let component = &*host.component;
    thread::scope(|scope| {
        scope.spawn(|| {
            let changes = AutomationChanges::automating(MODE, 1.0);
            let mut data = process_data(std::ptr::null_mut(), 0);
            data.inputParameterChanges = changes.as_ptr();
            // SAFETY: a parameter flush without samples uses only the live changes.
            assert_eq!(unsafe { component.process(&raw mut data) }, kResultOk);
        });
    });
    assert_eq!(host.restarts(), [0; 0], "the audio thread must not call the host");
    assert!(component.latency_notifications.is_pending());
    host.deliver(1);
    assert_eq!(host.restarts(), [0]);
    assert_restart_safety(&host.evidence);
}

/// Preparations and restores on a worker wait too, and the later report has the newest latency.
#[test]
fn worker_preparations_and_restores_report_only_the_newest_latency() {
    let host = Host::new();
    let component = &*host.component;
    thread::scope(|scope| {
        scope.spawn(|| {
            // SAFETY: the setup and the stream are live for the calls.
            unsafe {
                for rate in [96_000.0, 192_000.0] {
                    let mut setup = offline_setup(rate);
                    assert_eq!(component.setupProcessing(&raw mut setup), kResultOk);
                }
                assert_eq!(component.setParamNormalized(MODE, 1.0), kResultOk);
                let stream = MemoryStream::containing(SECOND_VERSION_STATE);
                assert_eq!(IComponentTrait::setState(component, stream.as_ptr()), kResultOk);
            }
        });
    });
    assert_eq!(host.restarts(), [0; 0], "a worker must not call the host");
    host.deliver(1);
    assert_eq!(host.restarts(), [1920]);
    assert_restart_safety(&host.evidence);
}

/// An interface call delivers a waiting change without the timer.
#[test]
fn the_next_interface_call_delivers_a_waiting_change() {
    let host = Host::new();
    let component = &*host.component;
    thread::scope(|scope| {
        scope.spawn(|| {
            // SAFETY: the call takes no pointers.
            assert_eq!(unsafe { component.setParamNormalized(MODE, 1.0) }, kResultOk);
        });
    });
    assert_eq!(host.restarts(), [0; 0]);
    let mut setup = offline_setup(96_000.0);
    // SAFETY: the setup is live for the call.
    assert_eq!(unsafe { component.setupProcessing(&raw mut setup) }, kResultOk);
    assert_eq!(host.restarts(), [0]);
    assert_restart_safety(&host.evidence);
}

/// Edits of an open editor report their latency after the edit itself.
#[cfg(all(feature = "editor", feature = "test-support"))]
#[test]
fn editor_edits_are_reported_at_once() {
    let host = Host::new();
    let detached = super::super::view::DetachedBinding::new(&host.component);
    detached.binding.begin_edit(MODE);
    assert!(detached.binding.publish_value(&host.component.parameters, MODE, 1.0));
    detached.binding.end_edit(MODE);
    assert_eq!(host.restarts(), [0]);
    assert_restart_safety(&host.evidence);
}

/// A terminated component stops its timer, and a released component leaves nothing behind that could fire.
#[cfg(all(windows, feature = "editor"))]
#[test]
fn termination_stops_the_timer() {
    let host = Host::new();
    let component = &*host.component;
    // SAFETY: the call takes no pointers.
    assert_eq!(unsafe { component.terminate() }, kResultOk);
    thread::scope(|scope| {
        scope.spawn(|| {
            // SAFETY: the call takes no pointers.
            assert_eq!(unsafe { component.setParamNormalized(MODE, 1.0) }, kResultOk);
        });
    });
    let start = Instant::now();
    assert!(pump_until(|| start.elapsed() > Duration::from_millis(150)));
    assert_eq!(host.restarts(), [0; 0]);
}
