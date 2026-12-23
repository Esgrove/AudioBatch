//! Processing through the shared instance: before preparation, at unusable sample rates, and against the bare strip.

use ms_control_dsp::{BandParameters, StripLayout, StripOffsets, StripParameters, StripProcessor};
use ms_control_plugin_rs::MsControl;
use ms_control_plugin_rs::params::{
    BAND_COUNT_PARAMETER, BAND_PARAMETERS, PHASE_PARAMETER, RECOVER_PARAMETER, WIDTH_PARAMETER,
};
use plugin_shared_dsp::DenormalGuard;
use plugin_shared_framework::{BlockOutcome, BusLayout, ParameterOffsets, PluginDescription as _, PreparedProcessing};

use crate::signal::PlanarBlock;

/// Frames of a test block, which no partition size divides.
const FRAMES: usize = 511;

/// Instance of this plugin.
type Instance = plugin_shared_framework::Instance<MsControl>;

/// Processes a new block and returns it.
fn process(instance: &Instance, layout: BusLayout) -> PlanarBlock {
    let mut block = PlanarBlock::new(layout, FRAMES);
    assert_eq!(
        instance.process_block(&mut block, FRAMES, &ParameterOffsets::default()),
        BlockOutcome::Processed
    );
    block
}

/// Three widened bands with recovery, which exercise the splits and the quadrature filters.
fn set_active_sound(instance: &Instance) {
    for (id, value) in [
        (WIDTH_PARAMETER, 0.7),
        (RECOVER_PARAMETER, 0.5),
        (BAND_COUNT_PARAMETER, 0.5),
        (BAND_PARAMETERS[1].width, 0.25),
    ] {
        assert!(instance.parameters.set(id, value));
    }
}

/// The plugin has the three layouts of the C++ plugin with stereo as its default, and no other one.
#[test]
fn the_layouts_are_fixed() {
    assert_eq!(
        MsControl::BUS_LAYOUTS,
        [BusLayout::MONO, BusLayout::STEREO, BusLayout::MONO_TO_STEREO]
    );
    assert_eq!(BusLayout::default_of::<MsControl>(), BusLayout::STEREO);
}

/// A host that processes before it prepares gets neutral or finite audio inside its buffers in every layout.
#[test]
fn processing_before_preparation_stays_within_the_buffers() {
    for layout in MsControl::BUS_LAYOUTS.iter().copied() {
        for phase in [0.0, 1.0] {
            let instance = Instance::new();
            instance
                .audio
                .try_with(|processor| MsControl::set_layout(processor, layout))
                .expect("idle instance");
            instance.parameters.set(PHASE_PARAMETER, phase);
            process(&instance, layout).assert_finite();
            set_active_sound(&instance);
            for _ in 0..4 {
                process(&instance, layout).assert_finite();
            }
            instance
                .prepare(48_000.0, layout, true, FRAMES as u32)
                .expect("later preparation");
            process(&instance, layout).assert_finite();
        }
    }
}

/// An unusable sample rate prepares the lengths of 48 kHz and processes finite audio in both phase modes.
#[test]
fn invalid_sample_rates_fall_back_to_48_kilohertz() {
    for rate in [0.0, -48_000.0, f64::NAN, f64::INFINITY, 1e12] {
        for (phase, latency_samples, tail_samples) in [(0.0, 4352, 4096), (1.0, 0, 0)] {
            for layout in MsControl::BUS_LAYOUTS.iter().copied() {
                let instance = Instance::new();
                instance.parameters.set(PHASE_PARAMETER, phase);
                set_active_sound(&instance);
                let expected = PreparedProcessing {
                    latency_samples,
                    tail_samples,
                };
                assert_eq!(
                    instance.prepare(rate, layout, true, FRAMES as u32),
                    Some(expected),
                    "{rate} Hz"
                );
                for _ in 0..12 {
                    process(&instance, layout).assert_finite();
                }
            }
        }
    }
}

/// The wrapper only flushes subnormal numbers: both write the same bits for the same controls.
#[test]
fn the_wrapper_matches_the_bare_strip() {
    let mut bands = StripParameters::default().bands;
    bands[1] = BandParameters { width: 0.5, ..bands[1] };
    let parameters = StripParameters {
        width: 1.4,
        recover_percent: 100.0,
        band_count: 3,
        bands,
        ..StripParameters::default()
    };
    for (layout, strip_layout) in [
        (BusLayout::MONO, StripLayout::Mono),
        (BusLayout::STEREO, StripLayout::Stereo),
        (BusLayout::MONO_TO_STEREO, StripLayout::MonoToStereo),
    ] {
        let instance = Instance::new();
        set_active_sound(&instance);
        instance
            .prepare(44_100.0, layout, true, FRAMES as u32)
            .expect("preparation");
        let mut strip = StripProcessor::new();
        strip.shared().set_parameters(&parameters);
        strip.set_offline(true).expect("offline strip");
        strip.prepare(44_100.0, strip_layout).expect("prepared strip");
        for _ in 0..8 {
            let block = process(&instance, layout);
            let _flushed = DenormalGuard::new();
            strip.begin_block(&StripOffsets::default());
            let (inputs, outputs) = (&block.inputs, block.outputs());
            for index in 0..FRAMES {
                let sample = |channel: usize| inputs.get(channel).and_then(|samples| samples.get(index)).copied();
                let left = sample(0).expect("input sample");
                let expected = strip.process_frame([left, sample(1).unwrap_or(left)]);
                for (channel, expected) in outputs.iter().zip(expected) {
                    assert_eq!(
                        channel.get(index).map(|sample| sample.to_bits()),
                        Some(expected.to_bits())
                    );
                }
            }
        }
    }
}
