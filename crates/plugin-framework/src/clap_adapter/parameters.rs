//! Plain-unit CLAP metadata, bounded block-sampled automation, and the shared detached state codec.

use std::ffi::CStr;
use std::fmt::Write as _;
use std::io::{Read, Write};

use clack_extensions::params::{
    HostParams, ParamDisplayWriter, ParamInfo, ParamInfoFlags, ParamInfoWriter, ParamRescanFlags,
    PluginAudioProcessorParams, PluginMainThreadParams,
};
use clack_extensions::state::PluginStateImpl;
use clack_plugin::events::event_types::ParamValueEvent;
use clack_plugin::prelude::*;
use clack_plugin::stream::{InputStream, OutputStream};
use clack_plugin::utils::Cookie;

use super::{AudioProcessor, MainThread};
use crate::description::PluginDescription;
use crate::parameter::ParameterSpec;
use crate::sound::MAXIMUM_STATE_BYTES;
use crate::store::ParameterStore;
use crate::values::{MAXIMUM_PARAMETERS, ParameterOffsets};

/// Maximum inspected events in one process or parameter-flush callback.
/// This policy bounds work even for pathological hosts independently of their block size.
pub(super) const MAXIMUM_INPUT_EVENTS: usize = 4096;

impl<P: PluginDescription> PluginMainThreadParams for MainThread<'_, P> {
    /// Reports the fixed append-only registry size.
    fn count(&self) -> u32 {
        P::SCHEMA.parameters.len() as u32
    }

    /// Writes stable numeric ids and plain-unit ranges, rather than VST3 normalized host values.
    fn get_info(&self, index: u32, writer: &mut ParamInfoWriter) {
        if let Some(spec) = P::SCHEMA.parameter(index) {
            writer.set(&info(spec, P::BYPASS_PARAMETER));
        }
    }

    /// Reads independent parameter atomics without borrowing processing or GUI state.
    fn get_value(&self, id: ClapId) -> Option<f64> {
        let spec = P::SCHEMA.parameter(id.get())?;
        Some(spec.normalized_to_plain(self.shared.instance.parameters.get(id.get())?))
    }

    /// Uses the same units, muted-gain labels, and signed pan labels as the existing editor.
    fn value_to_text(&self, id: ClapId, value: f64, writer: &mut ParamDisplayWriter) -> std::fmt::Result {
        let spec = P::SCHEMA
            .parameter(id.get())
            .filter(|_| value.is_finite())
            .ok_or(std::fmt::Error)?;
        writer.write_str(&spec.format(spec.plain_to_normalized(value)))
    }

    /// Parses finite range-checked text using the shared registry and returns CLAP plain units.
    fn text_to_value(&self, id: ClapId, text: &CStr) -> Option<f64> {
        let spec = P::SCHEMA.parameter(id.get())?;
        Some(spec.normalized_to_plain(spec.parse(text.to_str().ok()?)?))
    }

    /// Applies stopped automation without touching unprepared processing history.
    fn flush(&self, input: &InputEvents, output: &mut OutputEvents) {
        let _ = apply_events(&self.shared.instance.parameters, input, None);
        #[cfg(feature = "editor")]
        self.shared.edits.flush(output, &self.shared.instance.parameters);
        #[cfg(not(feature = "editor"))]
        let _ = output;
        self.publish_latency();
    }
}

impl<P: PluginDescription> PluginAudioProcessorParams for AudioProcessor<'_, P> {
    /// Applies active flushes through atomics only, with the next audio block sampling the new targets.
    fn flush(&mut self, input: &InputEvents, output: &mut OutputEvents) {
        let _ = apply_events(&self.shared.instance.parameters, input, None);
        #[cfg(feature = "editor")]
        self.shared.edits.flush(output, &self.shared.instance.parameters);
        #[cfg(not(feature = "editor"))]
        let _ = output;
        self.shared.activation.observe(self.host);
    }
}

impl<P: PluginDescription> PluginStateImpl for MainThread<'_, P> {
    /// Serializes the common versioned JSON document without a format-specific envelope.
    fn save(&self, output: &mut OutputStream) -> Result<(), PluginError> {
        let bytes = P::save_state(&self.shared.instance)?;
        write_state(output, &bytes)
    }

    /// Validates the entire bounded payload before atomically publishing independent sound/display fields.
    fn load(&self, input: &mut InputStream) -> Result<(), PluginError> {
        let bytes = read_state(input)?;
        P::restore_state(&self.shared.instance, &bytes)?;
        if let Some(params) = self.host.get_extension::<HostParams>() {
            params.rescan(&self.host, ParamRescanFlags::VALUES);
        }
        self.publish_latency();
        Ok(())
    }
}

/// Converts only finite plain-unit host values, never permitting NaN to enter the registry conversion.
pub(super) fn apply_plain(parameters: &ParameterStore, id: u32, value: f64) -> bool {
    let Some(spec) = parameters.schema().parameter(id).filter(|_| value.is_finite()) else {
        return false;
    };
    parameters.set(id, spec.plain_to_normalized(value))
}

/// Visits a bounded event prefix and keeps each parameter's last valid global value at block rate.
/// Returns each applied value's event time within the block, which is zero for flushes without a block.
/// Per-note events and modulation are unsupported and never advertised by metadata.
pub(super) fn apply_events(parameters: &ParameterStore, events: &InputEvents, frames: Option<u32>) -> ParameterOffsets {
    let mut final_values = [None; MAXIMUM_PARAMETERS];
    for index in 0..events.len().min(MAXIMUM_INPUT_EVENTS as u32) {
        let Some(event) = events.get(index) else {
            continue;
        };
        let Some(value) = event.as_event::<ParamValueEvent>() else {
            continue;
        };
        if !value.pckn().matches_all() || !value.value().is_finite() {
            continue;
        }
        if frames.is_some_and(|frames| {
            if frames == 0 {
                value.header().time() != 0
            } else {
                value.header().time() >= frames
            }
        }) {
            continue;
        }
        if let Some(slot) = value.param_id().and_then(|id| final_values.get_mut(id.get() as usize)) {
            *slot = Some((value.value(), value.header().time()));
        }
    }
    let mut offsets = ParameterOffsets::default();
    for (id, value) in final_values.into_iter().enumerate() {
        if let Some((value, time)) = value
            && apply_plain(parameters, id as u32, value)
        {
            offsets.record(id as u32, if frames.is_some() { time } else { 0 });
        }
    }
    offsets
}

/// Constructs metadata from the authoritative parameter registry without duplicating any parameter ranges.
pub(super) fn info(spec: ParameterSpec, bypass: u32) -> ParamInfo<'static> {
    let mut flags = ParamInfoFlags::REQUIRES_PROCESS;
    flags.set(ParamInfoFlags::IS_AUTOMATABLE, spec.automatable);
    flags.set(ParamInfoFlags::IS_STEPPED, spec.step_count() > 0);
    flags.set(ParamInfoFlags::IS_ENUM, !spec.choices().is_empty());
    flags.set(ParamInfoFlags::IS_BYPASS, spec.id == bypass);
    ParamInfo {
        id: ClapId::new(spec.id),
        flags,
        cookie: Cookie::empty(),
        name: spec.title.as_bytes(),
        module: b"",
        min_value: spec.normalized_to_plain(0.0),
        max_value: spec.normalized_to_plain(1.0),
        default_value: spec.normalized_to_plain(spec.default_normalized),
    }
}

/// Writes bounded progress explicitly because CLAP hosts may transfer partial stream chunks.
fn write_state(output: &mut impl Write, bytes: &[u8]) -> Result<(), PluginError> {
    let mut remaining = bytes;
    while !remaining.is_empty() {
        let written = output.write(remaining)?;
        if written == 0 || written > remaining.len() {
            return Err(PluginError::Message("CLAP state stream made invalid write progress"));
        }
        remaining = remaining
            .get(written..)
            .ok_or(PluginError::Message("Invalid CLAP state write length"))?;
    }
    Ok(())
}

/// Reads at most one bounded payload plus one overflow sentinel before admitting detached state.
fn read_state(input: &mut impl Read) -> Result<Vec<u8>, PluginError> {
    let mut bytes = vec![0; MAXIMUM_STATE_BYTES + 1];
    let mut length = 0;
    while length < bytes.len() {
        let remaining = bytes
            .get_mut(length..)
            .ok_or(PluginError::Message("Invalid CLAP state read length"))?;
        let count = input.read(remaining)?;
        if count > bytes.len() - length {
            return Err(PluginError::Message("CLAP state stream made invalid read progress"));
        }
        if count == 0 {
            break;
        }
        length += count;
    }
    if length == 0 || length > MAXIMUM_STATE_BYTES {
        return Err(PluginError::Message("CLAP state exceeds its bounded payload"));
    }
    bytes.truncate(length);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parameter::ParameterKind;
    use crate::test_schema::{ADDED_WIDTH, BYPASS, GAIN, LISTEN, MODE, SCHEMA};

    /// Every id's plain metadata and default come from the one stable registry.
    #[test]
    fn metadata_is_stable_plain_units_with_stepped_switches_and_choices() {
        for id in 0..SCHEMA.parameters.len() as u32 {
            let spec = SCHEMA.parameter(id).expect("stable id");
            let metadata = info(spec, BYPASS);
            assert_eq!(metadata.id.get(), id);
            assert_eq!(
                metadata.flags.contains(ParamInfoFlags::IS_STEPPED),
                spec.kind == ParameterKind::Switch || !spec.choices().is_empty()
            );
            assert_eq!(
                metadata.flags.contains(ParamInfoFlags::IS_ENUM),
                [MODE, LISTEN].contains(&id)
            );
            assert_eq!(metadata.flags.contains(ParamInfoFlags::IS_AUTOMATABLE), id != MODE);
            assert_eq!(metadata.flags.contains(ParamInfoFlags::IS_BYPASS), id == BYPASS);
            assert_eq!(
                metadata.default_value.to_bits(),
                spec.normalized_to_plain(spec.default_normalized).to_bits()
            );
            assert!(metadata.min_value <= metadata.default_value && metadata.default_value <= metadata.max_value);
        }
        let gain = info(SCHEMA.parameter(GAIN).expect("gain"), BYPASS);
        assert_eq!((gain.min_value, gain.max_value), (-24.0, 12.0));
        let width = info(SCHEMA.parameter(ADDED_WIDTH).expect("width"), BYPASS);
        assert_eq!((width.min_value, width.max_value), (0.0, 2.0));
        let listen = info(SCHEMA.parameter(LISTEN).expect("listen"), BYPASS);
        assert_eq!((listen.min_value, listen.max_value), (0.0, 2.0));
    }

    /// The final valid global point wins, with unsupported targets and non-finite values ignored.
    #[test]
    fn automation_is_finite_block_sampled_and_bounded() {
        let parameters = ParameterStore::new(&SCHEMA);
        let event = |time, id, value| ParamValueEvent::new(time, ClapId::new(id), Pckn::match_all(), value);
        let events = [
            event(0, 0, -12.0),
            event(3, 0, 6.0),
            event(4, 0, f64::NAN),
            event(5, 0, 12.0),
        ];
        let offsets = apply_events(&parameters, &InputEvents::from_buffer(&events), Some(5));
        assert_eq!(offsets.get(0), 3, "the applied value's event time is its ramp start");
        assert_eq!(
            offsets.get(1),
            0,
            "a parameter without an event starts at the block start"
        );
        assert_eq!(
            parameters.get(0),
            Some(
                SCHEMA
                    .parameter(0)
                    .expect("valid contract input")
                    .plain_to_normalized(6.0)
            )
        );
        let before = parameters.get(0);
        assert!(!apply_plain(&parameters, 0, f64::INFINITY));
        assert!(!apply_plain(&parameters, SCHEMA.parameters.len() as u32, 0.0));
        assert_eq!(parameters.get(0), before);
        let events = vec![event(0, 0, -24.0); MAXIMUM_INPUT_EVENTS + 1];
        let mut events = events;
        events[MAXIMUM_INPUT_EVENTS] = event(0, 0, 12.0);
        let _ = apply_events(&parameters, &InputEvents::from_buffer(&events), Some(0));
        assert_eq!(parameters.get(0), Some(0.0));
        let targeted = [ParamValueEvent::new(
            0,
            ClapId::new(0),
            Pckn::new(0u16, 0u16, 60u16, 1u32),
            12.0,
        )];
        let _ = apply_events(&parameters, &InputEvents::from_buffer(&targeted), None);
        assert_eq!(parameters.get(0), Some(0.0));
    }

    /// Partial progress is supported, while zero writes, empty reads, and oversized payloads fail.
    #[test]
    fn state_streams_are_bounded_and_support_partial_progress() {
        /// Writer that accepts one byte per call to exercise partial progress.
        struct Partial(Vec<u8>);
        impl Write for Partial {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.push(bytes[0]);
                Ok(1)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut output = Partial(Vec::new());
        write_state(&mut output, b"state").expect("valid contract input");
        assert_eq!(output.0, b"state");
        assert_eq!(
            read_state(&mut output.0.as_slice()).expect("valid contract input"),
            b"state"
        );
        assert!(write_state(&mut [].as_mut_slice(), b"state").is_err());
        assert!(read_state(&mut std::io::empty()).is_err());
        assert!(read_state(&mut vec![0; MAXIMUM_STATE_BYTES + 1].as_slice()).is_err());
    }
}
