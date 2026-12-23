//! The description that connects MS Control RS to the shared host adapters.

use ms_control_dsp::{PhaseMode, SharedState, StripLayout, StripProcessor};
use plugin_shared_framework::{
    BusLayout, EditorDimensions, EditorSizes, Instance, ParameterOffsets, PluginDescription, PluginIdentity,
    PluginParts, Preparation, PreparedProcessing, SoundSchema, StateError,
};

use crate::params::{BYPASS_PARAMETER, Parameters, SOUND_SCHEMA, strip_offsets};

/// Class id groups of the VST3 component.
pub const COMPONENT_GROUPS: [u32; 4] = [0x9846_B402, 0x395D_87E2, 0x64C7_3830, 0x24EC_F704];
/// Sizes of the editor content.
///
/// The height follows the band count: 456 for two bands and 512 for four.
/// The largest width holds the widest controls with the open scope of four bands beside them.
pub static EDITOR_SIZES: EditorSizes = EditorSizes {
    default: EditorDimensions {
        width: 800,
        height: 456,
    },
    minimum: EditorDimensions {
        width: 740,
        height: 456,
    },
    maximum: EditorDimensions {
        width: 2022,
        height: 512,
    },
};

/// Marker type of this plugin.
pub struct MsControl;

impl PluginDescription for MsControl {
    type Parameters = Parameters;
    type Shared = SharedState;
    type Processor = StripProcessor;
    #[cfg(feature = "editor")]
    type Editor = plugin_shared_ui::Editor<Self>;

    const IDENTITY: PluginIdentity = PluginIdentity {
        name: crate::PLUGIN_NAME,
        bundle_id: crate::BUNDLE_ID,
        vendor: crate::PLUGIN_VENDOR,
        version: crate::PLUGIN_VERSION,
        url: "https://github.com/Esgrove/AudioBatch",
        email: "esgrove@outlook.com",
        description: "Mid/Side control for single tracks",
        component_id: COMPONENT_GROUPS,
        vst3_categories: "Fx|Spatial",
        clap_features: &[c"audio-effect", c"utility", c"mono", c"stereo"],
        // Spells `Emsr`.
        audio_unit_table_magic: 0x456D_7372,
    };
    const SCHEMA: &'static SoundSchema = &SOUND_SCHEMA;
    const BYPASS_PARAMETER: u32 = BYPASS_PARAMETER;
    const BUS_LAYOUTS: &'static [BusLayout] = &[BusLayout::MONO, BusLayout::STEREO, BusLayout::MONO_TO_STEREO];
    const EDITOR_SIZES: &'static EditorSizes = &EDITOR_SIZES;

    /// Gives the window the size of the restored layout before a host asks for it.
    #[cfg(feature = "editor")]
    fn prepare_editor(parameters: &Parameters, geometry: &plugin_shared_framework::EditorGeometry) {
        crate::editor::prepare(parameters, geometry);
    }

    fn create() -> PluginParts<Self> {
        let processor = StripProcessor::new();
        PluginParts {
            parameters: Parameters::new(),
            shared: processor.shared(),
            processor,
        }
    }

    fn publish(parameters: &Parameters, shared: &SharedState) {
        parameters.publish(shared);
    }

    fn set_layout(processor: &mut StripProcessor, layout: BusLayout) {
        processor.set_layout(strip_layout(layout));
    }

    fn set_offline(processor: &mut StripProcessor, offline: bool) {
        // A crossover change whose kernels cannot be designed keeps the kernels that play.
        let _ = processor.set_offline(offline);
    }

    /// Returns the lengths of the linear-phase mode, from which [`Self::current_processing`] selects.
    /// The processor replaces a sample rate that it cannot use with 48 kHz.
    fn prepare(processor: &mut StripProcessor, preparation: Preparation) -> Option<PreparedProcessing> {
        Self::set_offline(processor, preparation.offline);
        let _ = processor
            .prepare(preparation.sample_rate, strip_layout(preparation.layout))
            .ok()?;
        let linear = processor.shared().linear_processing();
        Some(PreparedProcessing {
            latency_samples: linear.latency_samples,
            tail_samples: linear.tail_samples,
        })
    }

    /// Minimum-phase bands report neither a latency nor a tail.
    fn current_processing(parameters: &Parameters, prepared: PreparedProcessing) -> PreparedProcessing {
        match parameters.phase_mode() {
            PhaseMode::Linear => prepared,
            PhaseMode::Minimum => PreparedProcessing::default(),
        }
    }

    fn reset(processor: &mut StripProcessor) {
        processor.reset();
    }

    fn release(processor: &mut StripProcessor) {
        processor.release();
    }

    fn begin_block(processor: &mut StripProcessor, offsets: &ParameterOffsets) {
        processor.begin_block(&strip_offsets(offsets));
    }

    fn process_frame(processor: &mut StripProcessor, input: [f32; 2]) -> [f32; 2] {
        processor.process_frame(input)
    }

    /// The meters and the scope queue follow the processed audio alone.
    fn set_processing_active(_shared: &SharedState, _active: bool) {}

    /// The capacity of the scope queue does not depend on the host.
    fn set_maximum_block_frames(_shared: &SharedState, _frames: u32) {}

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

/// Returns the processor's name of a bus arrangement, which is one of the plugin's three.
fn strip_layout(layout: BusLayout) -> StripLayout {
    if layout == BusLayout::MONO {
        StripLayout::Mono
    } else if layout == BusLayout::MONO_TO_STEREO {
        StripLayout::MonoToStereo
    } else {
        StripLayout::Stereo
    }
}
