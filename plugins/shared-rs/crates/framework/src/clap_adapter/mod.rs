//! Clack-owned CLAP ABI lifecycle and format-independent prepared processing.
//!
//! Clack contains unwinding at every exported callback and enforces the CLAP thread classes.
//! The audio path uses bounded event traversal and the shared runtime's single-attempt processing admission.

mod activation;
#[cfg(feature = "editor")]
mod edits;
#[cfg(feature = "editor")]
mod gui;
#[cfg(feature = "editor")]
mod host_menu;
#[cfg(test)]
mod latency_tests;
mod parameters;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clack_extensions::audio_ports::{
    AudioPortFlags, AudioPortInfo, AudioPortInfoWriter, AudioPortType, PluginAudioPorts, PluginAudioPortsImpl,
};
use clack_extensions::configurable_audio_ports::{
    AudioPortRequest, PluginConfigurableAudioPorts, PluginConfigurableAudioPortsImpl,
};
use clack_extensions::latency::{HostLatency, PluginLatency, PluginLatencyImpl};
use clack_extensions::params::PluginParams;
use clack_extensions::render::{PluginRender, PluginRenderImpl, RenderMode};
use clack_extensions::state::PluginState;
use clack_extensions::tail::{PluginTail, PluginTailImpl, TailLength};
use clack_plugin::prelude::*;
use clack_plugin::process::audio::ChannelPair;

#[doc(hidden)]
pub use clack_plugin;

use self::activation::Activation;
use crate::description::{BusLayout, ChannelLayout, PluginDescription};
use crate::runtime::{BlockAudio, BlockOutcome, Instance};

/// CLAP form of a plugin, which `export_clap` exports.
pub struct ClapPlugin<P>(PhantomData<fn() -> P>);

/// Stable instance storage and cross-thread lifecycle reports, never replaced while active.
pub struct Shared<P: PluginDescription> {
    /// Processing and state ownership common to every native format.
    instance: Instance<P>,
    /// Activation state and its latency, readable without entering mutable processing history.
    /// Prepared activation prevents configuration changes while processing is available.
    activation: Arc<Activation<P>>,
    /// Offline policy is sampled only by the exclusive audio owner.
    offline: AtomicBool,
    /// Bounded UI-to-host automation transport, independent of mutable processing history.
    #[cfg(feature = "editor")]
    edits: Arc<edits::EditQueue>,
}

/// CLAP main-thread state contains no mutable audio history.
pub struct MainThread<'a, P: PluginDescription> {
    /// CLAP guarantees all main-thread operations stay on this host handle's thread.
    host: HostMainThreadHandle<'a>,
    /// Shared state remains live until both main and audio components have been retired.
    shared: &'a Shared<P>,
    /// Bus arrangement, configurable only while inactive.
    layout: Cell<BusLayout>,
    /// Native editor attachment and UI-only parameter binding.
    #[cfg(feature = "editor")]
    gui: gui::Gui<'a, P>,
}

/// Activated processor borrows stable storage and holds its fixed layout and block-size contract.
pub struct AudioProcessor<'a, P: PluginDescription> {
    /// Accepts requests for a main-thread call from the audio thread.
    host: HostSharedHandle<'a>,
    /// No Arc reference-count operations are needed inside processing callbacks.
    shared: &'a Shared<P>,
    /// Bus arrangement fixed for this activation.
    layout: BusLayout,
    /// Maximum block size accepted at activation.
    maximum_frames: u32,
}

/// Clack channel pairs of one validated CLAP block.
/// Each frame's inputs are read before either output write, retaining legal in-place operation.
struct ClapBlock<'pair, 'buffer> {
    /// First channel pair.
    left: &'pair mut ChannelPair<'buffer, f32>,
    /// Second channel pair, absent for a mono output.
    right: Option<&'pair mut ChannelPair<'buffer, f32>>,
    /// Whether the second pair carries an input. Both lanes read the first input otherwise.
    stereo_input: bool,
}

impl<P: PluginDescription> Plugin for ClapPlugin<P> {
    type AudioProcessor<'a> = AudioProcessor<'a, P>;
    type Shared<'a> = Shared<P>;
    type MainThread<'a> = MainThread<'a, P>;

    /// Declares only the contracts implemented by this adapter, without installing host-global hooks.
    fn declare_extensions(builder: &mut PluginExtensions<Self>, _shared: Option<&Shared<P>>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginConfigurableAudioPorts>()
            .register::<PluginLatency>()
            .register::<PluginTail>()
            .register::<PluginParams>()
            .register::<PluginRender>()
            .register::<PluginState>();
        // The shared editor synchronously retires its native child during CLAP's void destroy callback.
        #[cfg(all(feature = "editor", any(target_os = "macos", windows)))]
        builder.register::<clack_extensions::gui::PluginGui>();
    }
}

impl<P: PluginDescription> DefaultPluginFactory for ClapPlugin<P> {
    /// Allocates immutable discovery metadata outside processing.
    fn get_descriptor() -> PluginDescriptor {
        PluginDescriptor::new(P::IDENTITY.bundle_id, P::IDENTITY.name)
            .with_vendor(P::IDENTITY.vendor)
            .with_version(P::IDENTITY.version)
            .with_description(P::IDENTITY.description)
            .with_features(P::IDENTITY.clap_features.iter().copied())
    }

    /// Constructs one independent runtime before any host interface is published.
    fn new_shared(_host: HostSharedHandle<'_>) -> Result<Shared<P>, PluginError> {
        let instance = Instance::new();
        Ok(Shared {
            activation: Arc::new(Activation::new(Arc::clone(&instance.timing))),
            instance,
            offline: AtomicBool::new(false),
            #[cfg(feature = "editor")]
            edits: Arc::new(edits::EditQueue::new(P::SCHEMA.parameters.len())),
        })
    }

    /// Retains only lifetime-checked host handles and thread-affine GUI storage.
    fn new_main_thread<'a>(
        host: HostMainThreadHandle<'a>,
        shared: &'a Shared<P>,
    ) -> Result<MainThread<'a, P>, PluginError> {
        Ok(MainThread {
            host,
            shared,
            layout: Cell::new(BusLayout::default_of::<P>()),
            #[cfg(feature = "editor")]
            gui: gui::Gui::new(host, shared),
        })
    }
}

impl<P: PluginDescription> PluginShared<'_> for Shared<P> {}
impl<'a, P: PluginDescription> PluginMainThread<'a, Shared<P>> for MainThread<'a, P> {
    /// Delivers a latency change that the audio thread observed.
    fn on_main_thread(&self) {
        self.publish_latency();
    }
}

impl<P: PluginDescription> MainThread<'_, P> {
    /// Asks the host for a restart when the parameters now have another latency than the activation.
    fn publish_latency(&self) {
        self.shared.activation.publish(self.host.shared());
    }
}

impl<P: PluginDescription> PluginLatencyImpl for MainThread<'_, P> {
    /// Queries an atomic report without borrowing audio-owned history.
    fn get(&self) -> u32 {
        self.shared.activation.latency_samples()
    }
}

impl<P: PluginDescription> PluginRenderImpl for MainThread<'_, P> {
    /// Processing can run both asynchronously in realtime and synchronously for deterministic offline renders.
    fn has_hard_realtime_requirement(&self) -> bool {
        false
    }

    /// Applies potentially allocating render-mode transitions on the main thread under bounded processing admission.
    /// A concurrent callback rejects the change rather than deferring offline resource destruction to realtime audio.
    fn set(&self, mode: RenderMode) -> Result<(), PluginError> {
        let offline = mode == RenderMode::Offline;
        if self.shared.offline.load(Ordering::Acquire) == offline {
            return Ok(());
        }
        if self.shared.activation.is_active() {
            return Err(PluginError::Message("Deactivate before changing the CLAP render mode"));
        }
        self.shared
            .instance
            .audio
            .try_with(|processor| {
                P::set_offline(processor, offline);
                self.shared.offline.store(offline, Ordering::Release);
            })
            .ok_or(PluginError::Message(
                "Concurrent audio callback prevents render-mode change",
            ))?;
        Ok(())
    }
}

impl<P: PluginDescription> PluginAudioPortsImpl for MainThread<'_, P> {
    /// Exposes exactly one main port in either direction.
    fn count(&self, _is_input: bool) -> u32 {
        1
    }

    /// Uses stable per-direction ids and allows in-place processing where both directions have the same channels.
    fn get(&self, index: u32, is_input: bool, writer: &mut AudioPortInfoWriter) {
        if index != 0 {
            return;
        }
        let layout = self.layout.get();
        let channels = if is_input { layout.input } else { layout.output };
        writer.set(&AudioPortInfo {
            id: ClapId::new(0),
            name: if is_input { b"Input" } else { b"Output" },
            channel_count: channels.channels(),
            flags: AudioPortFlags::IS_MAIN,
            port_type: Some(port_type(channels)),
            in_place_pair: (layout.input == layout.output).then(|| ClapId::new(0)),
        });
    }
}

impl<P: PluginDescription> PluginConfigurableAudioPortsImpl for MainThread<'_, P> {
    /// Accepts only a complete arrangement that the plugin supports, while inactive.
    fn can_apply_configuration(&self, list: &[AudioPortRequest<'_>]) -> bool {
        !self.shared.activation.is_active() && requested_layout::<P>(self.layout.get(), list).is_some()
    }

    /// Publishes the validated pair together, with the processor's configuration deferred to activation.
    fn apply_configuration(&self, list: &[AudioPortRequest<'_>]) -> bool {
        if self.shared.activation.is_active() {
            return false;
        }
        let Some(layout) = requested_layout::<P>(self.layout.get(), list) else {
            return false;
        };
        self.layout.set(layout);
        true
    }
}

impl<'a, P: PluginDescription> PluginAudioProcessor<'a, Shared<P>, MainThread<'a, P>> for AudioProcessor<'a, P> {
    /// Makes every processing allocation on the main thread before admitting realtime callbacks.
    fn activate(
        host: HostAudioProcessorHandle<'a>,
        main_thread: &MainThread<'a, P>,
        shared: &'a Shared<P>,
        config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        if config.min_frames_count == 0 || config.min_frames_count > config.max_frames_count {
            return Err(PluginError::Message("Invalid CLAP block-size range"));
        }
        let layout = main_thread.layout.get();
        let prepared = shared
            .instance
            .prepare(
                config.sample_rate,
                layout,
                shared.offline.load(Ordering::Relaxed),
                config.max_frames_count,
            )
            .ok_or(PluginError::Message("Could not prepare audio processing"))?;
        shared.activation.begin(prepared.latency_samples);
        if let Some(extension) = main_thread.host.get_extension::<HostLatency>() {
            extension.changed(&main_thread.host);
        }
        Ok(Self {
            host: host.shared(),
            shared,
            layout,
            maximum_frames: config.max_frames_count,
        })
    }

    /// Samples the final finite global event per parameter at block start, then processes paired native buffers.
    fn process(&mut self, _process: Process, mut audio: Audio, events: Events) -> Result<ProcessStatus, PluginError> {
        let offsets = parameters::apply_events(
            &self.shared.instance.parameters,
            events.input,
            Some(audio.frames_count()),
        );
        self.shared.activation.observe(self.host);
        #[cfg(feature = "editor")]
        self.shared.edits.flush(events.output, &self.shared.instance.parameters);
        let frames = audio.frames_count();
        if frames > self.maximum_frames {
            return Err(PluginError::Message("CLAP block exceeds the activated maximum"));
        }
        if frames == 0 {
            return Ok(ProcessStatus::Continue);
        }
        if audio.input_port_count() != 1 || audio.output_port_count() != 1 {
            return Err(PluginError::Message(
                "The plugin requires one input and one output port",
            ));
        }
        let mut port = audio
            .port_pair(0)
            .ok_or(PluginError::Message("Missing main audio port"))?;
        let mut channels = port
            .channels()?
            .into_f32()
            .ok_or(PluginError::Message("The plugin requires 32-bit audio"))?;
        if channels.input_channel_count() != self.layout.input.channels() as usize
            || channels.output_channel_count() != self.layout.output.channels() as usize
        {
            return Err(PluginError::Message(
                "CLAP audio layout differs from the activated layout",
            ));
        }
        let mut left = channels
            .channel_pair(0)
            .ok_or(PluginError::Message("Missing left channel"))?;
        let mut right = if self.layout.output == ChannelLayout::Stereo {
            channels.channel_pair(1)
        } else {
            None
        };
        let mut block = ClapBlock {
            left: &mut left,
            right: right.as_mut(),
            stereo_input: self.layout.input == ChannelLayout::Stereo,
        };
        // A rejected block is silence, which CLAP reports as constant output channels.
        let constant_channels = match self
            .shared
            .instance
            .process_block(&mut block, frames as usize, &offsets)
        {
            BlockOutcome::Processed => 0,
            BlockOutcome::Rejected => (1_u64 << self.layout.output.channels()) - 1,
        };
        if let Some(mut output) = port.output() {
            output.set_constant_mask(clack_plugin::process::ConstantMask::from_bits(constant_channels));
        }
        Ok(ProcessStatus::Continue)
    }

    /// Settles current saved targets and clears delay history without allocating or entering GUI state.
    fn reset(&mut self) {
        let _ = self.shared.instance.reset();
    }

    /// Publishes monitoring activity separately from preparation and GUI visibility.
    fn start_processing(&mut self) -> Result<(), PluginError> {
        P::set_processing_active(&self.shared.instance.shared, true);
        Ok(())
    }

    /// Stops optional monitoring without altering saved parameters or processing ownership.
    fn stop_processing(&mut self) {
        P::set_processing_active(&self.shared.instance.shared, false);
        P::invalidate_monitoring(&self.shared.instance.shared);
    }

    /// Retires the prepared worker and histories on the main thread, never in the last audio callback.
    fn deactivate(self, _main_thread: &MainThread<'a, P>) {
        self.shared.activation.end();
        P::set_processing_active(&self.shared.instance.shared, false);
        P::invalidate_monitoring(&self.shared.instance.shared);
        // Release only prepared history, preserving the stable monitoring allocation used by an open editor.
        let _ = self.shared.instance.audio.try_with(P::release);
    }
}

impl<P: PluginDescription> PluginTailImpl for AudioProcessor<'_, P> {
    /// Reports the ringing beyond latency compensation, independent of bypass.
    fn get(&self) -> TailLength {
        TailLength::Finite(self.shared.activation.tail_samples())
    }
}

impl BlockAudio for ClapBlock<'_, '_> {
    /// Duplicates a mono input into both lanes.
    fn read_frame(&self, index: usize) -> [f32; 2] {
        let left = read_sample(self.left, index);
        let right = self
            .right
            .as_deref()
            .filter(|_| self.stereo_input)
            .map_or(left, |channel| read_sample(channel, index));
        [left, right]
    }

    /// Writes the second lane only when a second channel exists.
    fn write_frame(&mut self, index: usize, frame: [f32; 2]) {
        write_sample(self.left, index, frame[0]);
        if let Some(channel) = self.right.as_deref_mut() {
            write_sample(channel, index, frame[1]);
        }
    }
}

/// Borrows only for this sample read, rather than extending a channel-pair borrow over the block.
#[expect(
    clippy::indexing_slicing,
    reason = "Clack guarantees frame-count-long channel slices"
)]
const fn read_sample(channel: &ChannelPair<'_, f32>, index: usize) -> f32 {
    match channel {
        ChannelPair::InputOnly(input) | ChannelPair::InputOutput(input, _) => input[index],
        ChannelPair::InPlace(buffer) => buffer[index],
        ChannelPair::OutputOnly(_) => 0.0,
    }
}

/// Writes one output after both input samples have been captured.
#[expect(
    clippy::indexing_slicing,
    reason = "Clack guarantees frame-count-long channel slices"
)]
const fn write_sample(channel: &mut ChannelPair<'_, f32>, index: usize, value: f32) {
    match channel {
        ChannelPair::OutputOnly(output) | ChannelPair::InputOutput(_, output) | ChannelPair::InPlace(output) => {
            output[index] = value;
        }
        ChannelPair::InputOnly(_) => {}
    }
}

/// Validates a whole bounded configuration transaction before publishing either direction.
fn requested_layout<P: PluginDescription>(current: BusLayout, requests: &[AudioPortRequest<'_>]) -> Option<BusLayout> {
    if requests.len() > 2 {
        return None;
    }
    let mut layout = current;
    let mut seen = [false; 2];
    for request in requests {
        let direction = usize::from(!request.is_input());
        let details = request.details();
        let channels = ChannelLayout::from_channels(details.channel_count())?;
        if request.port_index() != 0
            || seen.get(direction).copied().unwrap_or(true)
            || details.port_type().is_some_and(|kind| kind != port_type(channels))
            || !details.raw_details().is_null()
        {
            return None;
        }
        *seen.get_mut(direction)? = true;
        if request.is_input() {
            layout.input = channels;
        } else {
            layout.output = channels;
        }
    }
    P::BUS_LAYOUTS.contains(&layout).then_some(layout)
}

/// Returns the CLAP port type of a bus.
const fn port_type(channels: ChannelLayout) -> AudioPortType<'static> {
    match channels {
        ChannelLayout::Mono => AudioPortType::MONO,
        ChannelLayout::Stereo => AudioPortType::STEREO,
    }
}

/// Exports the CLAP entry symbol of a plugin from the crate that builds the module.
#[macro_export]
macro_rules! export_clap {
    ($description:ty) => {
        $crate::clap_adapter::clack_plugin::clack_export_entry!(
            $crate::clap_adapter::clack_plugin::entry::SinglePluginEntry<
                $crate::clap_adapter::ClapPlugin<$description>,
            >
        );
    };
}
