//! Restart requests of a CLAP plugin after latency changes on both thread classes, without a GUI.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use clack_extensions::latency::HostLatencyImpl;
use clack_host::entry::PluginEntry;
use clack_host::events::event_types::ParamValueEvent;
use clack_host::host::{HostExtensions, HostHandlers, HostInfo, MainThreadHandler, SharedHandler};
use clack_host::plugin::PluginInstance;
use clack_host::process::audio_buffers::{InputAudioBuffers, OutputAudioBuffers};
use clack_host::process::{PluginAudioConfiguration, StoppedPluginAudioProcessor};

use super::*;
use crate::test_plugin::TestPlugin;
use crate::test_schema::{MODE, SECOND_VERSION_STATE};

/// Host that counts the requests of the plugin.
struct RecordingHost;

/// Requests from any thread.
#[derive(Clone, Default)]
struct Requests {
    /// Requested restarts.
    restarts: Arc<AtomicUsize>,
    /// Requested main-thread calls.
    callbacks: Arc<AtomicUsize>,
    /// Latency reports during activation.
    latency_reports: Arc<AtomicUsize>,
}

/// Main-thread side of the host.
struct HostMainThread(Requests);

/// Live plugin with the requests that its host received.
struct Fixture {
    /// Plugin under test.
    instance: PluginInstance<RecordingHost>,
    /// Requests so far.
    requests: Requests,
}

impl HostHandlers for RecordingHost {
    type AudioProcessor<'a> = ();
    type MainThread<'a> = HostMainThread;
    type Shared<'a> = Requests;

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Self::Shared<'_>) {
        builder.register::<HostLatency>();
    }
}

impl SharedHandler<'_> for Requests {
    fn request_restart(&self) {
        self.restarts.fetch_add(1, Ordering::Relaxed);
    }

    fn request_process(&self) {}

    fn request_callback(&self) {
        self.callbacks.fetch_add(1, Ordering::Relaxed);
    }
}

impl MainThreadHandler<'_> for HostMainThread {}

impl HostLatencyImpl for HostMainThread {
    fn changed(&self) {
        self.0.latency_reports.fetch_add(1, Ordering::Relaxed);
    }
}

impl Fixture {
    /// Loads the test plugin in this process.
    fn new() -> Self {
        let entry = PluginEntry::load_from_clack::<SinglePluginEntry<ClapPlugin<TestPlugin>>>(c"plugin-latency-test")
            .expect("in-process entry");
        let host = HostInfo::new("Latency test", "Example", "https://example.invalid", "1").expect("host metadata");
        let requests = Requests::default();
        let instance = PluginInstance::new(
            |()| requests.clone(),
            |_| HostMainThread(requests.clone()),
            &entry,
            c"com.example.test-plugin",
            &host,
        )
        .expect("in-process plugin");
        Self { instance, requests }
    }

    /// Activates the plugin at 48 kHz.
    fn activate(&mut self) -> StoppedPluginAudioProcessor<RecordingHost> {
        self.instance
            .activate(
                |_, _| (),
                PluginAudioConfiguration {
                    sample_rate: 48_000.0,
                    min_frames_count: 1,
                    max_frames_count: 64,
                },
            )
            .expect("activation")
    }

    /// Returns the latency that the plugin reports.
    fn latency(&mut self) -> u32 {
        let handle = self.instance.plugin_handle();
        let extension = handle.get_extension::<PluginLatency>().expect("latency extension");
        extension.get(&handle)
    }

    /// Changes the mode through a parameter flush on the main thread.
    fn flush_mode(&mut self, mode: f64) {
        let events = mode_event(mode);
        let mut handle = self.instance.inactive_plugin_handle().expect("inactive plugin");
        let extension = handle.get_extension::<PluginParams>().expect("params extension");
        extension.flush(
            &mut handle,
            &InputEvents::from_buffer(&events),
            &mut OutputEvents::void(),
        );
    }

    /// Restores a state document on the main thread.
    fn load(&mut self, mut document: &[u8]) -> bool {
        let handle = self.instance.plugin_handle();
        let extension = handle.get_extension::<PluginState>().expect("state extension");
        extension.load(&handle, &mut document).is_ok()
    }

    /// Returns the number of restart requests so far.
    fn restarts(&self) -> usize {
        self.requests.restarts.load(Ordering::Relaxed)
    }

    /// Returns the number of requested main-thread calls so far.
    fn callbacks(&self) -> usize {
        self.requests.callbacks.load(Ordering::Relaxed)
    }
}

/// Returns one global change of the mode at the start of a block.
fn mode_event(mode: f64) -> [ParamValueEvent; 1] {
    [ParamValueEvent::new(0, ClapId::new(MODE), Pckn::match_all(), mode)]
}

/// An inactive plugin needs no restart, because its next activation announces the new latency.
#[test]
fn inactive_changes_are_announced_by_the_next_activation() {
    let mut fixture = Fixture::new();
    let processor = fixture.activate();
    assert_eq!(fixture.latency(), 480);
    fixture.instance.deactivate(processor);
    fixture.flush_mode(1.0);
    assert_eq!(fixture.latency(), 0);
    assert_eq!(fixture.restarts(), 0);
    let processor = fixture.activate();
    assert_eq!(fixture.latency(), 0);
    assert_eq!(fixture.requests.latency_reports.load(Ordering::Relaxed), 2);
    fixture.instance.deactivate(processor);
}

/// A restored state of an active plugin asks for a restart, and keeps the announced latency until then.
#[test]
fn restored_states_request_a_restart() {
    let mut fixture = Fixture::new();
    fixture.flush_mode(1.0);
    let processor = fixture.activate();
    assert_eq!(fixture.latency(), 0);
    assert!(!fixture.load(b"{\"version\":999}"));
    assert_eq!(fixture.restarts(), 0);
    assert!(fixture.load(SECOND_VERSION_STATE));
    assert_eq!(fixture.restarts(), 1);
    assert_eq!(fixture.latency(), 0, "an active plugin keeps its latency");
    assert!(fixture.load(SECOND_VERSION_STATE));
    assert_eq!(fixture.restarts(), 1, "the same latency needs no second restart");
    fixture.instance.deactivate(processor);
    let processor = fixture.activate();
    assert_eq!(fixture.latency(), 480);
    fixture.instance.deactivate(processor);
}

/// The audio thread only asks for a main-thread call, which requests the restart.
/// A change that was taken back before that call needs none.
#[test]
fn audio_thread_changes_are_delivered_on_the_main_thread() {
    let mut fixture = Fixture::new();
    let mut processor = fixture.activate();
    for (mode, restarts) in [(1.0, 1), (0.0, 1), (1.0, 2)] {
        let callbacks = fixture.callbacks();
        processor = thread::spawn(move || {
            let mut started = processor.start_processing().expect("started processor");
            started
                .process(
                    &InputAudioBuffers::empty(),
                    &mut OutputAudioBuffers::empty(),
                    &InputEvents::from_buffer(&mode_event(mode)),
                    &mut OutputEvents::void(),
                    None,
                    None,
                )
                .expect("empty block");
            started.stop_processing()
        })
        .join()
        .expect("audio thread");
        assert_eq!(fixture.callbacks(), callbacks + 1);
        fixture.instance.call_on_main_thread_callback();
        assert_eq!(fixture.restarts(), restarts);
        fixture.instance.call_on_main_thread_callback();
        assert_eq!(fixture.restarts(), restarts, "one change is reported once");
    }
    fixture.instance.deactivate(processor);
}

/// A parameter flush of an active plugin runs on the audio thread and is delivered the same way.
#[test]
fn active_parameter_flushes_are_delivered_on_the_main_thread() {
    let mut fixture = Fixture::new();
    let mut processor = fixture.activate();
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut handle = processor.plugin_handle();
            let extension = handle.get_extension::<PluginParams>().expect("params extension");
            let events = mode_event(1.0);
            extension.flush_active(
                &mut handle,
                &InputEvents::from_buffer(&events),
                &mut OutputEvents::void(),
            );
        });
    });
    assert_eq!((fixture.callbacks(), fixture.restarts()), (1, 0));
    fixture.instance.call_on_main_thread_callback();
    assert_eq!(fixture.restarts(), 1);
    fixture.instance.deactivate(processor);
}
