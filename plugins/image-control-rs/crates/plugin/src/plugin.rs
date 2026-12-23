//! The description that connects `ImageControl` RS to the shared host adapters.

use image_control_dsp::{Imager, PhaseMode, SharedState};
use plugin_shared_framework::{
    BusLayout, EditorDimensions, EditorSizes, Instance, ParameterOffsets, PluginDescription, PluginIdentity,
    PluginParts, Preparation, PreparedProcessing, SoundSchema, StateError,
};

use crate::params::{BYPASS_PARAMETER, Parameters, SOUND_SCHEMA, control_offsets};

/// Class id groups of the VST3 component, unrelated to the state and class of every other implementation.
pub const COMPONENT_GROUPS: [u32; 4] = [0xA76D_95C1, 0x49E2_4D8A, 0xB3F1_617C, 0x8A2E_3904];
/// Editor limits. The minimum keeps the four bands usable.
pub static EDITOR_SIZES: EditorSizes = EditorSizes {
    default: EditorDimensions {
        width: 1000,
        height: 764,
    },
    minimum: EditorDimensions {
        width: 760,
        height: 600,
    },
    maximum: EditorDimensions {
        width: 4096,
        height: 4096,
    },
};

/// Marker type of this plugin.
pub struct ImageControl;

impl PluginDescription for ImageControl {
    type Parameters = Parameters;
    type Shared = SharedState;
    type Processor = Imager;
    #[cfg(feature = "editor")]
    type Editor = plugin_shared_ui::Editor<Self>;

    const IDENTITY: PluginIdentity = PluginIdentity {
        name: crate::PLUGIN_NAME,
        bundle_id: crate::BUNDLE_ID,
        vendor: crate::PLUGIN_VENDOR,
        version: crate::PLUGIN_VERSION,
        url: "https://github.com/Esgrove/AudioBatch",
        email: "esgrove@outlook.com",
        description: "Multiband mid/side stereo imaging",
        component_id: COMPONENT_GROUPS,
        vst3_categories: "Fx|Spatial",
        clap_features: &[c"audio-effect", c"utility", c"mono", c"stereo"],
        // Spells `Egir`.
        audio_unit_table_magic: 0x4567_6972,
    };
    const SCHEMA: &'static SoundSchema = &SOUND_SCHEMA;
    const BYPASS_PARAMETER: u32 = BYPASS_PARAMETER;
    const BUS_LAYOUTS: &'static [BusLayout] = &[BusLayout::MONO, BusLayout::STEREO];
    const EDITOR_SIZES: &'static EditorSizes = &EDITOR_SIZES;

    fn create() -> PluginParts<Self> {
        let processor = Imager::new();
        PluginParts {
            parameters: Parameters::new(),
            shared: processor.shared(),
            processor,
        }
    }

    fn publish(parameters: &Parameters, shared: &SharedState) {
        parameters.publish(shared);
    }

    fn set_layout(processor: &mut Imager, layout: BusLayout) {
        processor.set_channels(layout.input.channels() as usize);
    }

    fn set_offline(processor: &mut Imager, offline: bool) {
        processor.set_offline(offline);
    }

    fn prepare(processor: &mut Imager, preparation: Preparation) -> Option<PreparedProcessing> {
        Self::set_layout(processor, preparation.layout);
        processor.set_offline(preparation.offline);
        processor
            .prepare(preparation.sample_rate as f32)
            .then(|| linear_phase_lengths(processor))
    }

    /// Minimum-phase bands report neither a latency nor a tail.
    fn current_processing(parameters: &Parameters, prepared: PreparedProcessing) -> PreparedProcessing {
        match parameters.phase_mode() {
            PhaseMode::Linear => prepared,
            PhaseMode::Minimum => PreparedProcessing::default(),
        }
    }

    fn reset(processor: &mut Imager) {
        processor.reset();
    }

    fn release(processor: &mut Imager) {
        processor.release();
    }

    fn begin_block(processor: &mut Imager, offsets: &ParameterOffsets) {
        processor.begin_block_at(&control_offsets(offsets));
    }

    fn process_frame(processor: &mut Imager, input: [f32; 2]) -> [f32; 2] {
        processor.process_frame(input)
    }

    fn set_processing_active(shared: &SharedState, active: bool) {
        shared.set_processing_active(active);
    }

    fn set_maximum_block_frames(shared: &SharedState, frames: u32) {
        shared.set_maximum_block_frames(frames);
    }

    fn invalidate_monitoring(shared: &SharedState) {
        shared.invalidate_monitoring();
    }

    fn save_state(instance: &Instance<Self>) -> Result<Vec<u8>, StateError> {
        crate::state::save_bytes(instance)
    }

    fn restore_state(instance: &Instance<Self>, bytes: &[u8]) -> Result<(), StateError> {
        crate::state::restore_bytes(instance, bytes)
    }
}

/// Returns the latency and tail of the linear-phase mode, whichever mode is published.
///
/// The processor reports the lengths of the published mode only.
/// The caller owns the stopped processor, so nothing processes or publishes while this selects the linear mode.
fn linear_phase_lengths(processor: &Imager) -> PreparedProcessing {
    let shared = processor.shared();
    let published = shared.phase().mode;
    shared.set_phase_mode(PhaseMode::Linear);
    let lengths = PreparedProcessing {
        latency_samples: processor.latency_samples(),
        tail_samples: processor.tail_samples(),
    };
    shared.set_phase_mode(published);
    lengths
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::params::PHASE_PARAMETER;

    /// Deactivation retires processing resources without disconnecting an already-open editor.
    #[test]
    fn release_and_reprepare_preserve_shared_transport_identity() {
        let instance = Instance::<ImageControl>::new();
        let expected = Some(PreparedProcessing {
            latency_samples: 4352,
            tail_samples: 4096,
        });
        let same_transport = |latency| {
            instance
                .audio
                .try_with(|imager| {
                    assert!(Arc::ptr_eq(&instance.shared, &imager.shared()));
                    assert_eq!(imager.latency_samples(), latency);
                })
                .expect("idle processor");
        };
        assert_eq!(instance.prepare(48_000.0, BusLayout::STEREO, false, 256), expected);
        instance.audio.try_with(ImageControl::release).expect("stopped release");
        same_transport(0);
        assert_eq!(instance.prepare(48_000.0, BusLayout::MONO, true, 256), expected);
        same_transport(4352);
        assert_eq!(instance.prepare(48_000.0, BusLayout::MONO_TO_STEREO, true, 256), None);
    }

    /// The report follows the Phase choice before the processor has seen it,
    /// and a preparation in either mode keeps the lengths that the other one needs.
    #[test]
    fn the_phase_choice_selects_the_reported_lengths() {
        let instance = Instance::<ImageControl>::new();
        let linear = PreparedProcessing {
            latency_samples: 4352,
            tail_samples: 4096,
        };
        assert!(instance.parameters.set(PHASE_PARAMETER, 1.0));
        assert_eq!(
            instance.prepare(48_000.0, BusLayout::STEREO, false, 256),
            Some(PreparedProcessing::default())
        );
        assert_eq!(instance.shared.phase().mode, PhaseMode::Minimum);
        assert!(instance.parameters.set(PHASE_PARAMETER, 0.0));
        assert_eq!(instance.timing.current(), linear);
        assert_eq!(
            instance.shared.phase().mode,
            PhaseMode::Minimum,
            "only the audio owner publishes"
        );
        assert_eq!(instance.prepare(48_000.0, BusLayout::STEREO, false, 256), Some(linear));
        assert_eq!(instance.shared.phase().mode, PhaseMode::Linear);
        assert!(instance.parameters.set(PHASE_PARAMETER, 1.0));
        assert_eq!(instance.timing.current(), PreparedProcessing::default());
    }
}
