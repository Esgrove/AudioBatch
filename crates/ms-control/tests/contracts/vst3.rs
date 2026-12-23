//! VST3 host contracts through the COM interfaces of the factory and the in-process VST3 host.

#![expect(
    unsafe_code,
    reason = "tests call the host-facing COM interfaces with bounded test-owned storage"
)]

use std::ffi::c_void;

use ms_control_plugin_rs::params::{BYPASS_PARAMETER, OUTPUT_GAIN_PARAMETER, PHASE_PARAMETER, SIDE_PARAMETER};
use ms_control_plugin_rs::{COMPONENT_ID, PLUGIN_NAME, factory};
use plugin_shared_framework::vst3_adapter::enums::to_i32;
use plugin_shared_framework::{BusLayout, ChannelLayout};
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, IAudioProcessor, IAudioProcessorTrait as _, IComponent,
    IComponentTrait as _, IEditController, IEditControllerTrait as _, ParameterInfo, ParameterInfo_::ParameterFlags_,
    ProcessData, ProcessModes_, ProcessSetup, SpeakerArr, SymbolicSampleSizes_,
};
use vst3::Steinberg::{IPluginFactoryTrait as _, kInvalidArgument, kResultFalse, kResultOk};
use vst3::{ComPtr, Interface};
use vst3_host::{ClassId, Module, PluginInstance, ProcessMode, UiThread};

use crate::signal::PlanarBlock;
use crate::table::{EXPECTED, PARAMETER_COUNT};

/// Largest block of the tests.
const FRAMES: usize = 512;
/// Latency of linear phase at 48 kHz: half of the kernel and one partition.
const LINEAR_LATENCY: usize = 4352;
/// Tail of linear phase at 48 kHz.
const LINEAR_TAIL: u32 = 4096;
/// Every layout of the plugin.
const LAYOUTS: [BusLayout; 3] = [BusLayout::MONO, BusLayout::STEREO, BusLayout::MONO_TO_STEREO];

/// One plugin instance through the interfaces that a host uses.
struct Plugin {
    /// Component interface.
    component: ComPtr<IComponent>,
    /// Audio interface of the same object.
    processor: ComPtr<IAudioProcessor>,
    /// Parameter interface of the same object.
    controller: ComPtr<IEditController>,
}

impl Plugin {
    /// Creates an instance through the factory.
    fn new() -> Self {
        let factory = factory();
        let mut pointer: *mut c_void = std::ptr::null_mut();
        // SAFETY: both ids cover 16 bytes, and the pointer is one writable output.
        let result =
            unsafe { factory.createInstance(COMPONENT_ID.as_ptr(), IComponent::IID.as_ptr().cast(), &raw mut pointer) };
        assert_eq!(result, kResultOk);
        // SAFETY: a successful call transfers one owned reference of the requested interface.
        let component: ComPtr<IComponent> = unsafe { ComPtr::from_raw(pointer.cast()) }.expect("component");
        Self {
            processor: component.cast().expect("audio interface"),
            controller: component.cast().expect("parameter interface"),
            component,
        }
    }

    /// Asks for a pair of speaker arrangements.
    fn arrange(&self, mut input: u64, mut output: u64) -> i32 {
        // SAFETY: both arrangements are live for the call.
        unsafe { self.processor.setBusArrangements(&raw mut input, 1, &raw mut output, 1) }
    }

    /// Selects a layout, prepares it, and starts processing.
    fn start(&self, layout: BusLayout, sample_rate: f64) {
        assert_eq!(self.arrange(speakers(layout.input), speakers(layout.output)), kResultOk);
        let mut setup = ProcessSetup {
            processMode: to_i32(ProcessModes_::kOffline),
            symbolicSampleSize: to_i32(SymbolicSampleSizes_::kSample32),
            maxSamplesPerBlock: i32::try_from(FRAMES).expect("small block"),
            sampleRate: sample_rate,
        };
        // SAFETY: the setup is live for the call, and the calls follow the order of a host.
        unsafe {
            assert_eq!(self.processor.setupProcessing(&raw mut setup), kResultOk);
            assert_eq!(self.component.setActive(1), kResultOk);
            assert_eq!(self.processor.setProcessing(1), kResultOk);
        }
    }

    /// Processes a block with separate input and output buffers and returns the result code.
    fn process(&self, block: &mut PlanarBlock) -> i32 {
        let mut inputs: Vec<*mut f32> = block.inputs.iter_mut().map(Vec::as_mut_ptr).collect();
        let mut outputs: Vec<*mut f32> = block.outputs.iter_mut().map(Vec::as_mut_ptr).collect();
        let mut input = bus(&mut inputs);
        let mut output = bus(&mut outputs);
        let mut data = ProcessData {
            processMode: to_i32(ProcessModes_::kOffline),
            symbolicSampleSize: to_i32(SymbolicSampleSizes_::kSample32),
            numSamples: i32::try_from(block.frames).expect("small block"),
            numInputs: 1,
            numOutputs: 1,
            inputs: &raw mut input,
            outputs: &raw mut output,
            inputParameterChanges: std::ptr::null_mut(),
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: std::ptr::null_mut(),
        };
        // SAFETY: every channel holds the frames of the block, and all storage outlives the call.
        unsafe { self.processor.process(&raw mut data) }
    }

    /// Changes a parameter from the host.
    fn set(&self, id: u32, value: f64) {
        // SAFETY: the call takes scalars only.
        assert_eq!(unsafe { self.controller.setParamNormalized(id, value) }, kResultOk);
    }

    /// Returns the reported latency in samples.
    fn latency(&self) -> u32 {
        // SAFETY: the call takes no arguments.
        unsafe { self.processor.getLatencySamples() }
    }

    /// Returns the reported tail in samples.
    fn tail(&self) -> u32 {
        // SAFETY: the call takes no arguments.
        unsafe { self.processor.getTailSamples() }
    }
}

impl Drop for Plugin {
    /// Stops an instance that may still be active, as a host does before it releases it.
    fn drop(&mut self) {
        // SAFETY: both calls take scalars only and are valid in every state.
        unsafe {
            self.processor.setProcessing(0);
            self.component.setActive(0);
        }
    }
}

/// Returns the speaker arrangement of one side of a layout.
const fn speakers(layout: ChannelLayout) -> u64 {
    match layout {
        ChannelLayout::Mono => SpeakerArr::kMono,
        ChannelLayout::Stereo => SpeakerArr::kStereo,
    }
}

/// Describes the channels of one bus.
fn bus(channels: &mut [*mut f32]) -> AudioBusBuffers {
    AudioBusBuffers {
        numChannels: i32::try_from(channels.len()).expect("one or two channels"),
        silenceFlags: 0,
        __field0: AudioBusBuffers__type0 {
            channelBuffers32: channels.as_mut_ptr(),
        },
    }
}

/// Decodes a zero-terminated text of the SDK.
fn text(units: &[u16]) -> String {
    let units: Vec<u16> = units.iter().copied().take_while(|unit| *unit != 0).collect();
    String::from_utf16(&units).expect("UTF-16 text")
}

/// The controller reports the literal parameter table.
#[test]
fn metadata_matches_the_literal_table() {
    let plugin = Plugin::new();
    let controller = &plugin.controller;
    // SAFETY: every output is one writable value of its SDK type.
    unsafe {
        assert_eq!(controller.getParameterCount(), PARAMETER_COUNT.cast_signed());
        for (id, expected) in (0_u32..).zip(EXPECTED) {
            let mut info: ParameterInfo = std::mem::zeroed();
            assert_eq!(controller.getParameterInfo(id.cast_signed(), &raw mut info), kResultOk);
            assert_eq!(info.id, id);
            assert_eq!(text(&info.title), expected.title);
            assert_eq!(text(&info.units), expected.units);
            assert_eq!(info.stepCount, expected.steps.cast_signed(), "{id}");
            assert_eq!(
                info.flags & ParameterFlags_::kCanAutomate != 0,
                expected.automatable,
                "{id}"
            );
            assert_eq!(
                info.flags & ParameterFlags_::kIsBypass != 0,
                id == BYPASS_PARAMETER,
                "{id}"
            );
            let default = controller.normalizedParamToPlain(id, info.defaultNormalizedValue);
            assert!(
                (default - expected.default).abs() <= expected.default.abs() * 1e-13,
                "{id}"
            );
        }
        assert_eq!(
            controller.getParameterInfo(PARAMETER_COUNT.cast_signed(), std::ptr::null_mut()),
            kInvalidArgument
        );
    }
}

/// Mono, stereo, and mono to stereo are accepted, and every other pair is refused without a change.
#[test]
fn only_the_three_layouts_are_accepted() {
    let plugin = Plugin::new();
    let (mono, stereo, surround) = (SpeakerArr::kMono, SpeakerArr::kStereo, SpeakerArr::k51);
    for (input, output) in [(mono, mono), (stereo, stereo), (mono, stereo)] {
        assert_eq!(plugin.arrange(input, output), kResultOk);
        for (refused_input, refused_output) in [
            (stereo, mono),
            (surround, surround),
            (stereo, surround),
            (SpeakerArr::kEmpty, stereo),
        ] {
            assert_eq!(plugin.arrange(refused_input, refused_output), kResultFalse);
        }
        let mut current = [0; 2];
        let [current_input, current_output] = &mut current;
        // SAFETY: both arrangements are writable.
        unsafe {
            assert_eq!(
                plugin.processor.getBusArrangement(0, 0, &raw mut *current_input),
                kResultOk
            );
            assert_eq!(
                plugin.processor.getBusArrangement(1, 0, &raw mut *current_output),
                kResultOk
            );
        }
        assert_eq!(current, [input, output]);
    }
}

/// A new instance passes every layout through bit for bit without a latency, bypassed or not.
#[test]
fn every_layout_is_bit_exact_at_neutral() {
    for layout in LAYOUTS {
        for bypass in [0.0, 1.0] {
            let plugin = Plugin::new();
            plugin.set(BYPASS_PARAMETER, bypass);
            plugin.start(layout, 48_000.0);
            assert_eq!((plugin.latency(), plugin.tail()), (0, 0));
            for frames in [1, 17, 256, FRAMES] {
                let mut block = PlanarBlock::new(layout, frames);
                assert_eq!(plugin.process(&mut block), kResultOk);
                block.assert_neutral(0);
            }
        }
    }
}

/// Linear phase delays every layout by exactly the reported latency and otherwise keeps its bits.
#[test]
fn every_layout_is_bit_exact_in_linear_phase() {
    for layout in LAYOUTS {
        let plugin = Plugin::new();
        plugin.set(PHASE_PARAMETER, 0.0);
        plugin.start(layout, 48_000.0);
        assert_eq!((plugin.latency(), plugin.tail()), (LINEAR_LATENCY as u32, LINEAR_TAIL));
        let whole = PlanarBlock::new(layout, LINEAR_LATENCY + 4 * FRAMES);
        let mut collected = whole.clone();
        for start in (0..whole.frames).step_by(FRAMES) {
            let frames = FRAMES.min(whole.frames - start);
            let mut block = PlanarBlock::new(layout, frames);
            for (input, source) in block.inputs.iter_mut().zip(&whole.inputs) {
                input.copy_from_slice(source.get(start..start + frames).expect("input section"));
            }
            assert_eq!(plugin.process(&mut block), kResultOk);
            for (output, section) in collected.outputs.iter_mut().zip(block.outputs()) {
                output
                    .get_mut(start..start + frames)
                    .expect("output section")
                    .copy_from_slice(section);
            }
        }
        collected.assert_neutral(LINEAR_LATENCY);
    }
}

/// A host with an unusable sample rate gets the processing of 48 kHz.
#[test]
fn invalid_sample_rates_are_accepted() {
    for sample_rate in [0.0, -48_000.0, f64::NAN] {
        for layout in LAYOUTS {
            let plugin = Plugin::new();
            plugin.set(PHASE_PARAMETER, 0.0);
            plugin.start(layout, sample_rate);
            assert_eq!(plugin.latency(), LINEAR_LATENCY as u32);
            let mut block = PlanarBlock::new(layout, FRAMES);
            assert_eq!(plugin.process(&mut block), kResultOk);
            block.assert_finite();
        }
    }
}

/// A block before the setup is refused and leaves the buffers of every layout alone.
#[test]
fn blocks_before_the_setup_write_nothing() {
    for layout in LAYOUTS {
        let plugin = Plugin::new();
        assert_eq!(
            plugin.arrange(speakers(layout.input), speakers(layout.output)),
            kResultOk
        );
        let mut block = PlanarBlock::new(layout, FRAMES);
        let before = block.outputs.clone();
        assert_eq!(plugin.process(&mut block), kInvalidArgument);
        assert_eq!(block.outputs, before);
    }
}

/// Groups the cases of the VST3 host, which needs one UI thread for all of them.
#[test]
fn the_vst3_host_follows_automation_and_latency() {
    let ui = UiThread::register_current().expect("host UI thread");
    let module = Module::from_factory(&ui, PLUGIN_NAME, factory());
    let class = module.classes().first().expect("effect class");
    assert_eq!(class.name, "MS Control RS");
    assert_eq!(class.subcategories, "Fx|Spatial");
    assert_eq!(class.vendor, "Esgrove");
    assert_eq!(class.id, ClassId::from_tuid(&COMPONENT_ID));
    let mut instance = PluginInstance::create(&ui, &module, class.id, None).expect("plugin");
    instance.configure_main_buses(&ui, 2).expect("stereo buses");
    instance
        .setup(&ui, ProcessMode::Offline, 48_000.0, 2048)
        .expect("setup");
    instance.activate(&ui).expect("activation");
    automation_settles_at_plain_values(&instance, &ui);
    phase_changes_report_their_latency(&mut instance, &ui);
}

/// The output follows Side and Output Gain to levels that follow from their plain values.
fn automation_settles_at_plain_values(instance: &PluginInstance, ui: &UiThread) {
    let mut processor = instance.processor(ui).expect("processor");
    let mut settle = || {
        for (channel, level) in [(0, 0.5), (1, 0.25)] {
            processor.input_channel_mut(channel).expect("input").fill(level);
        }
        for _ in 0..8 {
            processor.process(2048).expect("block");
        }
        [0, 1].map(|channel| {
            *processor
                .output_channel(channel)
                .and_then(<[f32]>::last)
                .expect("output")
        })
    };
    let is_near = |actual: [f32; 2], expected: [f32; 2]| {
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - expected).abs() < 1e-6)
    };
    assert!(is_near(settle(), [0.5, 0.25]));
    instance
        .set_parameter(ui, SIDE_PARAMETER, 0.0)
        .expect("Side at -inf dB");
    assert!(is_near(settle(), [0.375; 2]));
    instance
        .set_parameter(ui, OUTPUT_GAIN_PARAMETER, 0.5)
        .expect("Output Gain at -6 dB");
    let level = 0.375 * 10.0_f32.powf(-0.3);
    assert!(is_near(settle(), [level; 2]));
}

/// A Phase change reports its latency and tail at once, and a restored state brings its own back.
fn phase_changes_report_their_latency(instance: &mut PluginInstance, ui: &UiThread) {
    let minimum = instance.state(ui).expect("minimum-phase state");
    let _ = instance.take_restart_flags();
    assert_eq!((instance.latency_samples(ui), instance.tail_samples(ui)), (0, 0));
    instance.set_parameter(ui, PHASE_PARAMETER, 0.0).expect("Linear");
    assert!(instance.take_restart_flags().latency_changed());
    assert_eq!(
        (instance.latency_samples(ui), instance.tail_samples(ui)),
        (LINEAR_LATENCY as u32, LINEAR_TAIL)
    );
    instance.deactivate(ui).expect("stop");
    assert!(instance.set_state(ui, &minimum).expect("restore"));
    assert!(instance.take_restart_flags().latency_changed());
    assert_eq!(instance.latency_samples(ui), 0);
    instance
        .setup(ui, ProcessMode::Offline, 96_000.0, 2048)
        .expect("rate change");
    assert_eq!(instance.latency_samples(ui), 0);
    instance.set_parameter(ui, PHASE_PARAMETER, 0.0).expect("Linear");
    assert_eq!((instance.latency_samples(ui), instance.tail_samples(ui)), (8448, 8192));
}
