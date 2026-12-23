//! The trait through which a plugin describes itself to the host adapters, with the plain data that it consists of.

use std::ffi::CStr;
#[cfg(feature = "editor")]
use std::ffi::c_void;
use std::ops::Deref;
#[cfg(feature = "editor")]
use std::rc::Rc;
use std::sync::Arc;

#[cfg(feature = "editor")]
use crate::binding::EditorBinding;
#[cfg(feature = "editor")]
use crate::geometry::LogicalSize;
use crate::{EditorGeometry, EditorSizes, Instance, ParameterOffsets, ParameterStore, SoundSchema, StateError};

/// Names and identifiers that hosts show and store. None of them may change after a release.
pub struct PluginIdentity {
    /// Product name shared by every format.
    pub name: &'static str,
    /// Bundle identifier, which is also the CLAP plugin id.
    pub bundle_id: &'static str,
    /// Manufacturer name.
    pub vendor: &'static str,
    /// Version of the package.
    pub version: &'static str,
    /// Product page.
    pub url: &'static str,
    /// Contact address that the VST3 factory reports.
    pub email: &'static str,
    /// One-line description of the effect.
    pub description: &'static str,
    /// VST3 class id, as four big-endian groups.
    pub component_id: [u32; 4],
    /// VST3 subcategories, separated by vertical bars.
    pub vst3_categories: &'static str,
    /// CLAP feature tags.
    pub clap_features: &'static [&'static CStr],
    /// Four-character code that the Audio Unit component checks before it uses the callback table.
    pub audio_unit_table_magic: u32,
}

/// Main input and output of one supported arrangement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusLayout {
    /// Channels of the main input.
    pub input: ChannelLayout,
    /// Channels of the main output.
    pub output: ChannelLayout,
}

/// Stopped preparation of a processor, whose arrangement is one of the plugin's bus layouts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preparation {
    /// Sample rate in hertz as the host announced it, which can be zero, negative, or not finite.
    pub sample_rate: f64,
    /// Supported arrangement.
    pub layout: BusLayout,
    /// Whether the host renders without a deadline.
    pub offline: bool,
}

/// Host-visible sample counts from one successful stopped preparation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PreparedProcessing {
    /// Input-to-output delay, unchanged by bypass.
    pub latency_samples: u32,
    /// Finite ringing beyond the latency-compensated endpoint.
    pub tail_samples: u32,
}

/// Newly created parts of one plugin instance.
pub struct PluginParts<P: PluginDescription> {
    /// Parameters at their defaults.
    pub parameters: P::Parameters,
    /// Processing targets and analysis transport that the processor reads.
    pub shared: Arc<P::Shared>,
    /// Unprepared processor.
    pub processor: P::Processor,
}

/// One plugin as the host adapters see it: identity, parameters, bus layouts, processing, state, and editor.
///
/// Processing functions run under exclusive admission, never concurrently for the same instance.
/// `publish`, `begin_block`, and `process_frame` run on the audio thread and must not allocate, lock, or wait.
/// The other processing functions run while the host has stopped processing.
pub trait PluginDescription: Sized + 'static {
    /// Authoritative parameters, which may carry further remembered choices of the plugin.
    type Parameters: Deref<Target = ParameterStore> + Send + Sync + 'static;
    /// Processing targets and analysis transport shared by audio, editors, and state callbacks.
    type Shared: Send + Sync + 'static;
    /// Mutable processing history, owned by the admitted caller.
    type Processor: Send + 'static;
    /// Native editor.
    #[cfg(feature = "editor")]
    type Editor: NativeEditor<Self>;

    /// Names and identifiers of the plugin.
    const IDENTITY: PluginIdentity;
    /// Parameters, saved sound versions, and preset library.
    const SCHEMA: &'static SoundSchema;
    /// Parameter that hosts treat as the plugin's bypass.
    const BYPASS_PARAMETER: u32;
    /// Supported main bus arrangements.
    const BUS_LAYOUTS: &'static [BusLayout];
    /// Default, smallest, and largest editor over all of its layouts.
    const EDITOR_SIZES: &'static EditorSizes;

    /// Allocates the parts of an instance before any host interface exposes it.
    fn create() -> PluginParts<Self>;

    /// Gives a closed editor the size and the limits of the layout that it would open with now.
    ///
    /// Adapters call it on the UI thread before they read the size of an editor that a host is about to open.
    /// A plugin whose editor height or width follows its parameters or preferences overrides this,
    /// because those may change while no editor is open.
    fn prepare_editor(_parameters: &Self::Parameters, _geometry: &EditorGeometry) {}

    /// Samples the parameters into the processing targets.
    fn publish(parameters: &Self::Parameters, shared: &Self::Shared);
    /// Changes the arrangement of a stopped processor without preparing it again.
    fn set_layout(processor: &mut Self::Processor, layout: BusLayout);
    /// Selects realtime or offline operation of a stopped processor.
    fn set_offline(processor: &mut Self::Processor, offline: bool);
    /// Allocates and designs everything that processing needs.
    ///
    /// A plugin either returns `None` for a sample rate that it cannot use, which the host sees as a failed setup,
    /// or falls back to a rate that it can.
    fn prepare(processor: &mut Self::Processor, preparation: Preparation) -> Option<PreparedProcessing>;
    /// Returns the latency and tail that prepared processing has with the current parameter values,
    /// where `prepared` is the result of the last successful preparation.
    ///
    /// A plugin whose parameters change the latency overrides this,
    /// and the adapters then report every change to the host.
    /// Any thread may ask, including the audio thread, so this must neither allocate, lock, nor wait.
    #[must_use]
    fn current_processing(_parameters: &Self::Parameters, prepared: PreparedProcessing) -> PreparedProcessing {
        prepared
    }
    /// Settles the current targets and clears the processing history.
    fn reset(processor: &mut Self::Processor);
    /// Frees the prepared resources, keeping the shared transport that an open editor observes.
    fn release(processor: &mut Self::Processor);
    /// Starts a block, where each changed parameter starts its ramp at its own offset.
    fn begin_block(processor: &mut Self::Processor, offsets: &ParameterOffsets);
    /// Processes one frame. Mono inputs arrive in both lanes.
    fn process_frame(processor: &mut Self::Processor, input: [f32; 2]) -> [f32; 2];

    /// Tells the monitoring whether the host processes audio.
    fn set_processing_active(shared: &Self::Shared, active: bool);
    /// Tells the monitoring the largest block that the host announced.
    fn set_maximum_block_frames(shared: &Self::Shared, frames: u32);
    /// Discards monitoring results that belong to earlier audio.
    fn invalidate_monitoring(shared: &Self::Shared);

    /// Serializes the instance without waiting for the editor.
    ///
    /// # Errors
    ///
    /// Returns an error when serialization fails or the document would exceed the state limit.
    fn save_state(instance: &Instance<Self>) -> Result<Vec<u8>, StateError>;
    /// Validates a complete document before it publishes any part of it.
    ///
    /// # Errors
    ///
    /// Returns an error for a malformed, oversized, unsupported, or invalid document, which changes nothing.
    fn restore_state(instance: &Instance<Self>, bytes: &[u8]) -> Result<(), StateError>;
}

/// Window dimensions in macOS points or Windows physical pixels.
#[cfg(feature = "editor")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeDimensions {
    /// Horizontal extent.
    pub width: u32,
    /// Vertical extent.
    pub height: u32,
}

/// Everything a new editor needs from its host adapter.
#[cfg(feature = "editor")]
pub struct EditorAttachment<P: PluginDescription> {
    /// Host-owned `NSView` or `HWND`.
    pub parent: *mut c_void,
    /// Size of the child window.
    pub size: InitialSize,
    /// Display scale that the host reported, used where the platform has no own answer.
    pub fallback_scale: f64,
    /// Parameters of the instance.
    pub parameters: Arc<P::Parameters>,
    /// Shared processing targets and analysis transport of the instance.
    pub shared: Arc<P::Shared>,
    /// Editor scale and accepted content size of the instance.
    pub geometry: Arc<EditorGeometry>,
    /// Route of the editor's edits to the host.
    pub binding: Rc<dyn EditorBinding>,
}

/// Embedded native child window that shows a plugin's editor. Every call runs on the UI thread that attached it.
#[cfg(feature = "editor")]
pub trait NativeEditor<P: PluginDescription>: Sized + 'static {
    /// Failure of a native window operation.
    type Error: std::error::Error + 'static;

    /// Attaches a child window to the host's parent.
    ///
    /// # Errors
    ///
    /// Reports an invalid parent or size, a call off the parent's UI thread, or a native window or GPU failure.
    ///
    /// # Safety
    ///
    /// The parent must be a live native view that stays valid until the editor is closed or dropped,
    /// and the host must not destroy it during a binding callback.
    #[expect(unsafe_code, reason = "the native parent pointer comes from the host")]
    unsafe fn attach(attachment: EditorAttachment<P>) -> Result<Self, Self::Error>;
    /// Applies a size that the host accepted, without asking the host again.
    ///
    /// # Errors
    ///
    /// Reports an invalid size, a closed editor, or a native failure.
    fn resize(&self, size: NativeDimensions) -> Result<(), Self::Error>;
    /// Reads the size of the child window.
    ///
    /// # Errors
    ///
    /// Reports a closed editor.
    fn native_size(&self) -> Result<NativeDimensions, Self::Error>;
    /// Reads the display scale of the child window.
    ///
    /// # Errors
    ///
    /// Reports a closed editor.
    fn scale_factor(&self) -> Result<f64, Self::Error>;
    /// Suggests a display scale, which the platform's own scale overrides.
    ///
    /// # Errors
    ///
    /// Reports an invalid scale, a closed editor, or a native failure.
    fn set_scale_factor(&self, scale: f64) -> Result<(), Self::Error>;
    /// Shows or hides the child window without destroying it.
    ///
    /// # Errors
    ///
    /// Reports a closed editor or a native failure.
    fn set_visible(&self, visible: bool) -> Result<(), Self::Error>;
    /// Detaches the child window and joins the editor's workers. Closing again does nothing.
    ///
    /// # Errors
    ///
    /// Reports a call off the UI thread or a child window that stays attached.
    fn close(&self) -> Result<(), Self::Error>;
}

/// Channels of one main bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelLayout {
    /// One channel.
    Mono,
    /// Left and right.
    Stereo,
}

/// Size of a new editor window.
#[cfg(feature = "editor")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InitialSize {
    /// Size that the host chose, in macOS points or Windows physical pixels.
    Native(NativeDimensions),
    /// Remembered size, independent of the display scale.
    Logical(LogicalSize),
}

impl BusLayout {
    /// Mono in and out.
    pub const MONO: Self = Self {
        input: ChannelLayout::Mono,
        output: ChannelLayout::Mono,
    };
    /// Stereo in and out.
    pub const STEREO: Self = Self {
        input: ChannelLayout::Stereo,
        output: ChannelLayout::Stereo,
    };
    /// Mono input spread over a stereo output.
    pub const MONO_TO_STEREO: Self = Self {
        input: ChannelLayout::Mono,
        output: ChannelLayout::Stereo,
    };

    /// Returns the arrangement of a new instance, which is stereo where the plugin supports it.
    #[must_use]
    pub fn default_of<P: PluginDescription>() -> Self {
        P::BUS_LAYOUTS
            .iter()
            .copied()
            .find(|layout| *layout == Self::STEREO)
            .or_else(|| P::BUS_LAYOUTS.first().copied())
            .unwrap_or(Self::STEREO)
    }
}

impl ChannelLayout {
    /// Returns the layout with that many channels.
    #[must_use]
    pub const fn from_channels(channels: u32) -> Option<Self> {
        match channels {
            1 => Some(Self::Mono),
            2 => Some(Self::Stereo),
            _ => None,
        }
    }

    /// Returns the number of channels.
    #[must_use]
    pub const fn channels(self) -> u32 {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }
}
