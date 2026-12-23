//! CLAP host contracts through an in-process host.

use std::ffi::CString;
use std::thread;

use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::configurable_audio_ports::{
    AudioPortRequest, AudioPortRequestDetails, PluginConfigurableAudioPorts,
};
use clack_extensions::latency::PluginLatency;
use clack_extensions::params::{ParamInfoBuffer, ParamInfoFlags, PluginParams};
use clack_extensions::state::PluginState;
use clack_host::entry::PluginEntry;
use clack_host::events::Pckn;
use clack_host::events::event_types::ParamValueEvent;
use clack_host::prelude::*;
use clack_host::process::audio_buffers::{AudioPortBuffer, AudioPortBufferType, AudioPorts, InputChannel};
use clack_host::utils::ClapId;
use ms_control_plugin_rs::MsControl;
use ms_control_plugin_rs::params::{BYPASS_PARAMETER, OUTPUT_GAIN_PARAMETER, PHASE_PARAMETER};
use plugin_shared_framework::clap_adapter::ClapPlugin;
use plugin_shared_framework::clap_adapter::clack_plugin::entry::SinglePluginEntry;
use plugin_shared_framework::{BusLayout, ChannelLayout};

use crate::signal::{PlanarBlock, channels};
use crate::table::{EXPECTED, PARAMETER_COUNT};

/// Largest block of the tests.
const FRAMES: usize = 512;
/// Every layout of the plugin.
const LAYOUTS: [BusLayout; 3] = [BusLayout::MONO, BusLayout::STEREO, BusLayout::MONO_TO_STEREO];

/// Host without any extension.
struct PlainHost;

/// Thread-independent side of the host, which ignores every request.
struct IgnoredRequests;

impl HostHandlers for PlainHost {
    type AudioProcessor<'a> = ();
    type MainThread<'a> = ();
    type Shared<'a> = IgnoredRequests;
}

impl SharedHandler<'_> for IgnoredRequests {
    fn request_restart(&self) {}

    fn request_process(&self) {}

    fn request_callback(&self) {}
}

/// Loads the plugin in this process.
fn load() -> PluginInstance<PlainHost> {
    let entry = PluginEntry::load_from_clack::<SinglePluginEntry<ClapPlugin<MsControl>>>(c"ms-control-test")
        .expect("in-process entry");
    let host = HostInfo::new("Contract test", "Example", "https://example.invalid", "1").expect("host metadata");
    PluginInstance::new(|()| IgnoredRequests, |_| (), &entry, c"com.esgrove.mscontrol-rs", &host)
        .expect("in-process plugin")
}

/// Returns the port request of one side of a layout.
const fn port(layout: ChannelLayout) -> AudioPortRequestDetails<'static> {
    match layout {
        ChannelLayout::Mono => AudioPortRequestDetails::mono(),
        ChannelLayout::Stereo => AudioPortRequestDetails::stereo(),
    }
}

/// Asks the inactive plugin for ports and returns whether it took them.
fn configure(
    instance: &mut PluginInstance<PlainHost>,
    input: AudioPortRequestDetails<'_>,
    output: AudioPortRequestDetails<'_>,
) -> bool {
    let mut handle = instance.inactive_plugin_handle().expect("inactive plugin");
    let extension = handle
        .get_extension::<PluginConfigurableAudioPorts>()
        .expect("configurable ports");
    let requests = [
        AudioPortRequest::new(true, 0, input),
        AudioPortRequest::new(false, 0, output),
    ];
    let possible = extension.can_apply_configuration(&mut handle, &requests);
    let applied = extension.apply_configuration(&mut handle, &requests);
    assert_eq!(possible, applied);
    applied
}

/// Changes a parameter of the inactive plugin to a plain value.
fn set(instance: &mut PluginInstance<PlainHost>, id: u32, plain: f64) {
    let events = [ParamValueEvent::new(0, ClapId::new(id), Pckn::match_all(), plain)];
    let mut handle = instance.inactive_plugin_handle().expect("inactive plugin");
    let extension = handle.get_extension::<PluginParams>().expect("parameters");
    extension.flush(
        &mut handle,
        &InputEvents::from_buffer(&events),
        &mut OutputEvents::void(),
    );
}

/// Returns the plain value of a parameter.
fn value(instance: &mut PluginInstance<PlainHost>, id: u32) -> f64 {
    let handle = instance.plugin_handle();
    let extension = handle.get_extension::<PluginParams>().expect("parameters");
    extension.get_value(&handle, ClapId::new(id)).expect("value")
}

/// Activates the plugin, processes the blocks in order on an audio thread, and deactivates it.
/// The events belong to the first block.
fn process(
    instance: &mut PluginInstance<PlainHost>,
    sample_rate: f64,
    blocks: &mut [PlanarBlock],
    events: &[ParamValueEvent],
) {
    let processor = instance
        .activate(
            |_, ()| (),
            PluginAudioConfiguration {
                sample_rate,
                min_frames_count: 1,
                max_frames_count: FRAMES as u32,
            },
        )
        .expect("activation");
    let processor = thread::scope(|scope| {
        scope
            .spawn(move || {
                let mut started = processor.start_processing().expect("started processor");
                for (index, block) in blocks.iter_mut().enumerate() {
                    let events = if index == 0 { events } else { &[] };
                    process_block(&mut started, block, events);
                }
                started.stop_processing()
            })
            .join()
            .expect("audio thread")
    });
    instance.deactivate(processor);
}

/// Processes one block with separate input and output buffers.
fn process_block(
    started: &mut StartedPluginAudioProcessor<PlainHost>,
    block: &mut PlanarBlock,
    events: &[ParamValueEvent],
) {
    let frames = block.frames;
    let mut input_ports = AudioPorts::with_capacity(2, 1);
    let mut output_ports = AudioPorts::with_capacity(2, 1);
    let inputs = input_ports.with_input_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_input_only(block.inputs.iter_mut().map(|channel| InputChannel {
            buffer: channel.as_mut_slice(),
            is_constant: false,
        })),
    }]);
    let mut outputs = output_ports.with_output_buffers([AudioPortBuffer {
        latency: 0,
        channels: AudioPortBufferType::f32_output_only(
            block
                .outputs
                .iter_mut()
                .map(|channel| channel.get_mut(..frames).expect("block frames")),
        ),
    }]);
    started
        .process(
            &inputs,
            &mut outputs,
            &InputEvents::from_buffer(&events),
            &mut OutputEvents::void(),
            None,
            None,
        )
        .expect("processed block");
}

/// The parameters extension reports the literal table in plain units, with texts that parse back.
#[test]
fn metadata_matches_the_literal_table() {
    let mut instance = load();
    let handle = instance.plugin_handle();
    let extension = handle.get_extension::<PluginParams>().expect("parameters");
    assert_eq!(extension.count(&handle), PARAMETER_COUNT);
    let mut scratch = ParamInfoBuffer::new();
    let mut text = [0; 64];
    for (id, expected) in (0..).zip(EXPECTED) {
        let info = extension.get_info(&handle, id, &mut scratch).expect("metadata");
        assert_eq!(info.id.get(), id);
        assert_eq!(info.name, expected.title.as_bytes());
        assert_eq!((info.min_value, info.max_value), (expected.minimum, expected.maximum));
        assert!((info.default_value - expected.default).abs() <= expected.default.abs() * 1e-13);
        for (flag, set) in [
            (ParamInfoFlags::IS_AUTOMATABLE, expected.automatable),
            (ParamInfoFlags::IS_STEPPED, expected.steps > 0),
            (ParamInfoFlags::IS_BYPASS, id == BYPASS_PARAMETER),
            (ParamInfoFlags::IS_MODULATABLE, false),
        ] {
            assert_eq!(info.flags.contains(flag), set, "{id}: {flag:?}");
        }
        for plain in [expected.minimum, expected.default, expected.maximum] {
            let shown = extension
                .value_to_text(&handle, ClapId::new(id), plain, &mut text)
                .expect("text");
            let shown = CString::new(shown.to_vec()).expect("text without zeros");
            let parsed = extension
                .text_to_value(&handle, ClapId::new(id), &shown)
                .expect("shown text parses");
            assert!((parsed - plain).abs() <= plain.abs().max(1.0) * 1e-6, "{id}: {shown:?}");
        }
    }
    assert!(extension.get_info(&handle, PARAMETER_COUNT, &mut scratch).is_none());
}

/// Mono, stereo, and mono to stereo are accepted and published, and every other pair is refused without a change.
#[test]
fn only_the_three_layouts_are_accepted() {
    let mut instance = load();
    for layout in LAYOUTS {
        assert!(configure(&mut instance, port(layout.input), port(layout.output)));
        let (mono, stereo) = (AudioPortRequestDetails::mono(), AudioPortRequestDetails::stereo());
        let surround = AudioPortRequestDetails::untyped(6);
        for (input, output) in [(stereo, mono), (surround, surround), (stereo, surround)] {
            assert!(!configure(&mut instance, input, output));
        }
        let handle = instance.plugin_handle();
        let ports = handle.get_extension::<PluginAudioPorts>().expect("ports");
        for (is_input, side) in [(true, layout.input), (false, layout.output)] {
            assert_eq!(ports.count(&handle, is_input), 1);
            let mut scratch = AudioPortInfoBuffer::new();
            let info = ports.get(&handle, 0, is_input, &mut scratch).expect("port");
            assert_eq!(info.channel_count as usize, channels(side));
        }
    }
}

/// A new instance passes every layout through bit for bit, bypassed or not.
#[test]
fn every_layout_is_bit_exact_at_neutral() {
    for layout in LAYOUTS {
        for bypass in [0.0, 1.0] {
            let mut instance = load();
            assert!(configure(&mut instance, port(layout.input), port(layout.output)));
            set(&mut instance, BYPASS_PARAMETER, bypass);
            let mut blocks = [1, 17, 256, FRAMES].map(|frames| PlanarBlock::new(layout, frames));
            process(&mut instance, 48_000.0, &mut blocks, &[]);
            for block in &blocks {
                block.assert_neutral(0);
            }
        }
    }
}

/// An event in the middle of a block leaves the samples before it alone and then glides to its plain value.
#[test]
fn automation_starts_at_its_event() {
    const OFFSET: usize = 200;
    for layout in LAYOUTS {
        let mut instance = load();
        assert!(configure(&mut instance, port(layout.input), port(layout.output)));
        let mut blocks: Vec<_> = (0..24).map(|_| PlanarBlock::new(layout, FRAMES)).collect();
        for block in &mut blocks {
            for channel in &mut block.inputs {
                channel.fill(0.5);
            }
        }
        let event = ParamValueEvent::new(
            OFFSET as u32,
            ClapId::new(OUTPUT_GAIN_PARAMETER),
            Pckn::match_all(),
            -6.0,
        );
        process(&mut instance, 48_000.0, &mut blocks, &[event]);
        let settled = 0.5 * 10.0_f32.powf(-0.3);
        for output in blocks.first().expect("first block").outputs() {
            let (before, after) = output.split_at(OFFSET);
            assert!(before.iter().all(|sample| sample.to_bits() == 0.5_f32.to_bits()));
            let last = *after.last().expect("glide");
            assert!(last < 0.5 && last > settled - 1e-6, "{last}");
        }
        for output in blocks.last().expect("last block").outputs() {
            assert!(output.iter().all(|sample| (sample - settled).abs() < 1e-6));
        }
        assert_eq!(value(&mut instance, OUTPUT_GAIN_PARAMETER), -6.0);
    }
}

/// The latency follows Phase, and an unusable sample rate has the one of 48 kHz.
#[test]
fn latency_follows_phase_and_falls_back() {
    for (phase, sample_rate, latency) in [
        (1.0, 48_000.0, 0),
        (0.0, 48_000.0, 4352),
        (0.0, 96_000.0, 8448),
        (0.0, 0.0, 4352),
        (0.0, f64::NAN, 4352),
    ] {
        let mut instance = load();
        set(&mut instance, PHASE_PARAMETER, phase);
        let mut block = [PlanarBlock::new(BusLayout::STEREO, FRAMES)];
        process(&mut instance, sample_rate, &mut block, &[]);
        block[0].assert_finite();
        let handle = instance.plugin_handle();
        let extension = handle.get_extension::<PluginLatency>().expect("latency");
        assert_eq!(extension.get(&handle), latency, "phase {phase} at {sample_rate} Hz");
    }
}

/// A saved state moves every parameter to another instance.
#[test]
fn states_move_between_instances() {
    let mut source = load();
    for (id, expected) in (0..).zip(EXPECTED) {
        set(&mut source, id, expected.maximum);
    }
    let mut bytes = Vec::new();
    let handle = source.plugin_handle();
    let extension = handle.get_extension::<PluginState>().expect("state");
    extension.save(&handle, &mut bytes).expect("save");
    let mut destination = load();
    let handle = destination.plugin_handle();
    let extension = handle.get_extension::<PluginState>().expect("state");
    assert!(extension.load(&handle, &mut b"{}".as_slice()).is_err());
    extension.load(&handle, &mut bytes.as_slice()).expect("load");
    for (id, expected) in (0..).zip(EXPECTED) {
        assert_eq!(value(&mut destination, id), expected.maximum, "{id}");
    }
}
