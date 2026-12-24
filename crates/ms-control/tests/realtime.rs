//! Realtime contracts of the audio callback in every channel layout and phase mode.
//!
//! An allocator that counts per thread finds every allocation and release inside the callback on any platform.
//! A build with `--cfg audiobatch_rtsan` also marks the callback for `RealtimeSanitizer`,
//! which finds locks and blocking system calls.

#![cfg_attr(audiobatch_rtsan, feature(sanitize))]
#![expect(
    unsafe_code,
    reason = "a global allocator forwards its calls to the system allocator"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::thread;

use ms_control_plugin_rs::params::{
    BAND_COUNT_PARAMETER, BAND_PARAMETERS, BYPASS_PARAMETER, CROSSOVER_PARAMETERS, DELTA_PARAMETER,
    INVERT_LEFT_PARAMETER, LISTEN_PARAMETER, MID_PARAMETER, MONO_PARAMETER, OUTPUT_GAIN_PARAMETER, PAN_LAW_PARAMETER,
    PAN_PARAMETER, PHASE_PARAMETER, RECOVER_PARAMETER, SIDE_PARAMETER, SLOPE_PARAMETER, SWAP_PARAMETER,
    WIDTH_PARAMETER,
};
use ms_control_plugin_rs::{COMPONENT_ID, MsControl, PLUGIN_NAME, factory};
use plugin_shared_dsp::ANALYSIS_QUEUE_CAPACITY;
use plugin_shared_framework::{
    BlockAudio, BlockOutcome, BusLayout, ParameterOffsets, PluginDescription as _, PreparedProcessing,
};
use vst3_host::{ClassId, Module, PluginInstance, ProcessMode, ProcessorHandle, UiThread};

/// Host block sizes in turn, from single frames to the largest announced block.
const BLOCK_SIZES: [usize; 5] = [1, 37, 64, 511, LARGEST_BLOCK];
/// Largest block that the host announces.
const LARGEST_BLOCK: usize = 2048;
/// Frames of one stage, which outlast the linear-phase latency, the glides, and the fades of a phase switch.
const STAGE_FRAMES: usize = 9000;
/// Sample rate of every case.
const SAMPLE_RATE: f64 = 48_000.0;

/// Normalized Linear of the Phase choice.
const LINEAR: f64 = 0.0;
/// Normalized Minimum of the Phase choice.
const MINIMUM: f64 = 1.0;

thread_local! {
    /// Whether this thread runs a callback.
    static IN_CALLBACK: Cell<bool> = const { Cell::new(false) };
    /// Number of allocations and releases inside the callbacks of this thread.
    static HEAP_CALLS: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Instance of this plugin.
type Instance = plugin_shared_framework::Instance<MsControl>;

/// Forwards to the system allocator, and counts the calls inside a callback.
struct CountingAllocator;

/// Preallocated frames of one host block. A layout with one channel uses the left samples.
struct Block {
    /// Input frames.
    inputs: Vec<[f32; 2]>,
    /// Output frames.
    outputs: Vec<[f32; 2]>,
    /// Whether the input has two channels.
    stereo_input: bool,
}

// SAFETY: every call goes to the system allocator with unchanged arguments, and counting neither allocates nor unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_heap_call();
        // SAFETY: the caller keeps the contract of this method, which is the same.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count_heap_call();
        // SAFETY: the caller keeps the contract of this method, which is the same.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_heap_call();
        // SAFETY: the caller keeps the contract of this method, which is the same.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_heap_call();
        // SAFETY: the caller keeps the contract of this method, which is the same.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

impl Block {
    /// Creates a block with a broadband signal that differs between the channels.
    fn new(layout: BusLayout) -> Self {
        let sample = |index: usize, step: usize| (((index * step + step) % 101) as f32).mul_add(0.005, -0.25);
        Self {
            inputs: (0..LARGEST_BLOCK)
                .map(|index| [sample(index, 3), sample(index, 4)])
                .collect(),
            outputs: vec![[0.0; 2]; LARGEST_BLOCK],
            stereo_input: layout.input.channels() == 2,
        }
    }
}

impl BlockAudio for Block {
    /// Duplicates a mono input.
    fn read_frame(&self, index: usize) -> [f32; 2] {
        let [left, right] = self.inputs.get(index).copied().unwrap_or_default();
        [left, if self.stereo_input { right } else { left }]
    }

    fn write_frame(&mut self, index: usize, frame: [f32; 2]) {
        if let Some(output) = self.outputs.get_mut(index) {
            *output = frame;
        }
    }
}

/// Counts a heap call inside a callback. A thread that ends has no callback left to count for.
fn count_heap_call() {
    if IN_CALLBACK.try_with(Cell::get).unwrap_or(false) {
        let _ = HEAP_CALLS.try_with(|calls| calls.set(calls.get() + 1));
    }
}

/// Runs a callback and requires that it left the heap alone.
fn without_heap_calls<R>(callback: impl FnOnce() -> R) -> R {
    HEAP_CALLS.set(0);
    IN_CALLBACK.set(true);
    let result = callback();
    IN_CALLBACK.set(false);
    assert_eq!(HEAP_CALLS.get(), 0, "the callback allocates or releases memory");
    result
}

/// Allocates inside a marked callback, which an active sanitizer reports.
#[cfg(audiobatch_rtsan)]
#[sanitize(realtime = "nonblocking")]
#[inline(never)]
fn allocation_region() -> Box<[u8; 4096]> {
    std::hint::black_box(Box::new([std::hint::black_box(7); 4096]))
}

/// Marks the block core that every plugin format calls.
#[cfg_attr(audiobatch_rtsan, sanitize(realtime = "nonblocking"))]
#[inline(never)]
fn block_region(instance: &Instance, block: &mut Block, frames: usize, offsets: &ParameterOffsets) -> BlockOutcome {
    instance.process_block(block, frames, offsets)
}

/// Marks the VST3 processing call with the host side of its buffers and parameter queues.
#[cfg_attr(audiobatch_rtsan, sanitize(realtime = "nonblocking"))]
#[inline(never)]
fn host_region(processor: &mut ProcessorHandle, frames: usize) -> bool {
    processor.process(frames).is_ok()
}

/// Processes blocks of every size until the latest changes have settled.
fn stage(instance: &Instance, block: &mut Block) {
    let offsets = ParameterOffsets::default();
    let mut frames = 0;
    for size in BLOCK_SIZES.into_iter().cycle() {
        let outcome = without_heap_calls(|| block_region(instance, block, size, &offsets));
        assert_eq!(outcome, BlockOutcome::Processed);
        assert!(block.outputs.iter().flatten().all(|sample| sample.is_finite()));
        frames += size;
        if frames >= STAGE_FRAMES {
            break;
        }
    }
}

/// Sets parameters, which a host does on another thread or before the block.
fn set(instance: &Instance, values: &[(u32, f64)]) {
    for &(id, value) in values {
        assert!(instance.parameters.set(id, value), "parameter {id}");
    }
}

/// Moves every gain, Width, and Pan away from neutral, with Width below one while recovery runs and above it otherwise.
fn activate(instance: &Instance, recovery: bool) {
    set(
        instance,
        &[
            (MID_PARAMETER, 0.6),
            (SIDE_PARAMETER, 0.4),
            (WIDTH_PARAMETER, if recovery { 0.25 } else { 0.7 }),
            (RECOVER_PARAMETER, if recovery { 0.5 } else { 0.0 }),
            (PAN_PARAMETER, 0.35),
            (OUTPUT_GAIN_PARAMETER, 0.6),
        ],
    );
    for (ids, width) in BAND_PARAMETERS.iter().zip([0.4, 0.5, 0.6, 0.7]) {
        set(
            instance,
            &[
                (ids.mid, 0.45),
                (ids.side, 0.55),
                (ids.width, width),
                (ids.swap, 1.0),
                (ids.invert_left, f64::from(recovery)),
                (ids.invert_right, f64::from(!recovery)),
            ],
        );
    }
}

/// Prepares realtime processing in each layout and phase mode, and runs the stages on an audio thread of their own.
fn for_every_mode(prepare: impl Fn(&Instance), stages: impl Fn(&Instance, &mut Block, BusLayout) + Sync) {
    for layout in MsControl::BUS_LAYOUTS.iter().copied() {
        for phase in [MINIMUM, LINEAR] {
            let instance = Instance::new();
            set(&instance, &[(PHASE_PARAMETER, phase)]);
            prepare(&instance);
            let expected = PreparedProcessing {
                latency_samples: 4352,
                tail_samples: 4096,
            };
            let prepared = instance.prepare(SAMPLE_RATE, layout, false, LARGEST_BLOCK as u32);
            assert_eq!(
                prepared,
                Some(if phase == LINEAR {
                    expected
                } else {
                    PreparedProcessing::default()
                })
            );
            thread::scope(|scope| {
                scope.spawn(|| {
                    let mut block = Block::new(layout);
                    stage(&instance, &mut block);
                    stages(&instance, &mut block, layout);
                });
            });
        }
    }
}

/// The counter itself notices an allocation and its release, so a silent counter cannot pass the other tests.
#[test]
fn the_counter_notices_the_heap() {
    HEAP_CALLS.set(0);
    IN_CALLBACK.set(true);
    drop(std::hint::black_box(Box::new([0_u8; 64])));
    IN_CALLBACK.set(false);
    assert_eq!(HEAP_CALLS.get(), 2);
}

/// The sanitizer itself notices an allocation, so a build without an active one cannot pass the other tests as clean.
#[cfg(audiobatch_rtsan)]
#[test]
#[ignore = "the sanitizer reports the allocation and ends the process"]
fn allocation_control() {
    drop(allocation_region());
    panic!("the sanitizer reported no allocation");
}

#[test]
fn neutral_and_active_blocks_leave_the_heap_alone() {
    for_every_mode(
        |instance| instance.shared.set_metering_enabled(true),
        |instance, block, _| {
            for recovery in [true, false] {
                activate(instance, recovery);
                for band_count in [0.0, 0.5, 1.0] {
                    set(instance, &[(BAND_COUNT_PARAMETER, band_count)]);
                    stage(instance, block);
                }
            }
            assert!(instance.shared.take_output_meters().mid_peak > 0.0);
        },
    );
}

#[test]
fn every_transition_leaves_the_heap_alone() {
    let first_solo = BAND_PARAMETERS[0].solo;
    for_every_mode(
        |_| {},
        |instance, block, _| {
            activate(instance, true);
            let changes: [&[(u32, f64)]; 14] = [
                &[(BAND_COUNT_PARAMETER, 1.0)],
                &[(WIDTH_PARAMETER, 0.6), (BAND_COUNT_PARAMETER, 0.0)],
                &[(WIDTH_PARAMETER, 0.15), (PAN_LAW_PARAMETER, 1.0), (SWAP_PARAMETER, 1.0)],
                &[(INVERT_LEFT_PARAMETER, 1.0), (LISTEN_PARAMETER, 1.0 / 3.0)],
                &[(LISTEN_PARAMETER, 2.0 / 3.0)],
                &[(LISTEN_PARAMETER, 1.0)],
                &[(LISTEN_PARAMETER, 0.0), (DELTA_PARAMETER, 1.0), (first_solo, 1.0)],
                &[(MONO_PARAMETER, 1.0)],
                &[
                    (DELTA_PARAMETER, 0.0),
                    (first_solo, 0.0),
                    (MONO_PARAMETER, 0.0),
                    (BYPASS_PARAMETER, 1.0),
                ],
                &[(BYPASS_PARAMETER, 0.0)],
                &[(CROSSOVER_PARAMETERS[0], 0.45), (CROSSOVER_PARAMETERS[1], 0.83)],
                &[(SLOPE_PARAMETER, 1.0)],
                &[(PHASE_PARAMETER, LINEAR)],
                &[(PHASE_PARAMETER, MINIMUM)],
            ];
            for change in changes {
                set(instance, change);
                stage(instance, block);
            }
        },
    );
}

/// The scope queue takes frames, drops them once it is full, and takes them again after the editor read it.
#[test]
fn a_drained_and_a_full_scope_queue_leave_the_heap_alone() {
    for_every_mode(
        |instance| instance.shared.set_scope_enabled(true),
        |instance, block, layout| {
            activate(instance, true);
            let stereo = layout.output.channels() == 2;
            let mut frames = Vec::with_capacity(ANALYSIS_QUEUE_CAPACITY);
            let mut drain = || {
                frames.clear();
                let stream = instance.shared.scope_stream();
                instance
                    .shared
                    .read_scope_frames(stream, ANALYSIS_QUEUE_CAPACITY, &mut frames)
            };
            stage(instance, block);
            assert_eq!(drain() > 0, stereo);
            for _ in 0..=ANALYSIS_QUEUE_CAPACITY / STAGE_FRAMES {
                stage(instance, block);
            }
            assert_eq!(drain(), if stereo { ANALYSIS_QUEUE_CAPACITY } else { 0 });
            stage(instance, block);
            assert_eq!(drain() > 0, stereo);
        },
    );
}

/// Automation reaches the VST3 callback through the host's queues.
/// A Phase change there only raises a flag, and the interface thread reports the latency.
#[test]
fn vst3_automation_leaves_the_heap_alone_and_reports_latency_elsewhere() {
    let ui = UiThread::register_current().expect("host UI thread");
    let module = Module::from_factory(&ui, PLUGIN_NAME, factory());
    for channels in [1, 2] {
        let mut instance =
            PluginInstance::create(&ui, &module, ClassId::from_tuid(&COMPONENT_ID), None).expect("plugin");
        instance.configure_main_buses(&ui, channels).expect("main buses");
        instance
            .setup(&ui, ProcessMode::Realtime, SAMPLE_RATE, LARGEST_BLOCK)
            .expect("setup");
        instance.activate(&ui).expect("activation");
        let mut processor = instance.processor(&ui).expect("processor");
        for (phase, width, latency) in [(LINEAR, 0.2, 4352), (MINIMUM, 0.8, 0), (LINEAR, 0.5, 4352)] {
            for (id, value) in [
                (PHASE_PARAMETER, phase),
                (WIDTH_PARAMETER, width),
                (RECOVER_PARAMETER, 0.5),
                (BAND_COUNT_PARAMETER, 1.0),
            ] {
                instance.set_parameter(&ui, id, value).expect("automation");
            }
            processor = thread::spawn(move || {
                for size in BLOCK_SIZES.into_iter().cycle().take(20) {
                    for channel in 0..channels {
                        processor.input_channel_mut(channel).expect("input").fill(0.25);
                    }
                    assert!(without_heap_calls(|| host_region(&mut processor, size)));
                }
                processor
            })
            .join()
            .expect("audio thread");
            assert_eq!(instance.latency_samples(&ui), latency);
        }
        drop(processor);
        instance.deactivate(&ui).expect("stop");
    }
}
