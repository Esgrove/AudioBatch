//! The strip processor as a host adapter drives it: lifecycle, bus layouts, block controls, and frames.

use std::sync::Arc;

use crate::controls::{DEFAULT_SAMPLE_RATE, StripControls};
use crate::minimum_phase::MinimumPhaseStrip;
use crate::parameters::{StripOffsets, StripParameters};
use crate::shared::SharedState;

/// Highest sample rate in hertz that the processor accepts. A host rate outside 1 Hz to this counts as invalid.
const MAX_SAMPLE_RATE: f64 = 2_822_400.0;

/// Sample counts that a host compensates and rings out after a preparation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PreparedProcessing {
    /// Delay from the input to the output, unchanged by Bypass.
    pub latency_samples: u32,
    /// Ringing beyond the latency-compensated end of the input.
    pub tail_samples: u32,
}

/// Processes one track, one frame at a time.
///
/// Creating, preparing, and releasing allocate, and run while the host has stopped processing.
/// [`Self::begin_block`] and [`Self::process_frame`] run on the audio thread, and never allocate, lock, wait, or log.
pub struct StripProcessor {
    /// Parameters shared with the host adapter and the editor.
    shared: Arc<SharedState>,
    /// Parameters that the glides currently head for.
    requested: StripParameters,
    /// Parameters of the current block that wait for their offsets.
    pending: Option<PendingAutomation>,
    /// Glides of every control.
    controls: StripControls,
    /// Processing with zero latency.
    minimum_phase: MinimumPhaseStrip,
    /// Channels of the main input and output.
    layout: StripLayout,
}

/// Parameter changes of one block that start after its first frame.
struct PendingAutomation {
    /// Parameters once every offset has been reached.
    parameters: StripParameters,
    /// Offset of each parameter.
    offsets: StripOffsets,
    /// Position of the next frame in the block.
    position: u32,
    /// Position of the next change.
    next: u32,
}

/// Channels of the main input and output.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StripLayout {
    /// One channel, which has no Side.
    Mono,
    /// Left and right.
    #[default]
    Stereo,
    /// One input channel that is processed as a stereo signal with identical channels.
    MonoToStereo,
}

impl StripProcessor {
    /// Creates a stereo processor with neutral parameters.
    /// It already processes, as if prepared for 48 kHz.
    #[must_use]
    pub fn new() -> Self {
        Self {
            shared: Arc::new(SharedState::new()),
            requested: StripParameters::default(),
            pending: None,
            controls: StripControls::new(),
            minimum_phase: MinimumPhaseStrip::new(DEFAULT_SAMPLE_RATE),
            layout: StripLayout::default(),
        }
    }

    /// Returns the state shared with the host adapter and the editor.
    #[must_use]
    pub fn shared(&self) -> Arc<SharedState> {
        Arc::clone(&self.shared)
    }

    /// Prepares for a sample rate in hertz and a layout, with every control settled at its published value.
    /// An invalid rate falls back to 48 kHz.
    pub fn prepare(&mut self, sample_rate: f64, layout: StripLayout) -> PreparedProcessing {
        let sample_rate = if (1.0..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            sample_rate as f32
        } else {
            DEFAULT_SAMPLE_RATE
        };
        self.controls.set_sample_rate(sample_rate);
        self.minimum_phase = MinimumPhaseStrip::new(sample_rate);
        self.layout = layout;
        self.reset();
        PreparedProcessing::default()
    }

    /// Changes the layout of a stopped processor and clears its history.
    pub fn set_layout(&mut self, layout: StripLayout) {
        self.layout = layout;
        self.reset();
    }

    /// Settles every control at its published value and clears the history, such as after a seek.
    pub fn reset(&mut self) {
        self.requested = self.shared.parameters();
        self.pending = None;
        self.apply_requested();
        self.controls.settle();
        self.minimum_phase.reset();
    }

    /// Samples the published parameters at the start of a host block.
    ///
    /// Each changed parameter starts to glide at its offset within the block,
    /// which gives the same output as a block that starts there.
    pub fn begin_block(&mut self, offsets: &StripOffsets) {
        let parameters = self.shared.parameters();
        self.requested.take_due(&parameters, offsets, 0);
        self.apply_requested();
        self.pending = offsets.next_after(0).map(|next| PendingAutomation {
            parameters,
            offsets: *offsets,
            position: 0,
            next,
        });
    }

    /// Processes one frame. A mono input is read from the first channel, and a mono output is on both.
    #[must_use]
    pub fn process_frame(&mut self, input: [f32; 2]) -> [f32; 2] {
        if self.pending.is_some() {
            self.advance_automation();
        }
        self.controls.advance();
        let [first, _] = input;
        let dry = match self.layout {
            StripLayout::Stereo => input,
            StripLayout::Mono | StripLayout::MonoToStereo => [first; 2],
        };
        let values = self.controls.values();
        if self.controls.is_neutral() {
            if self.layout != StripLayout::Mono {
                self.minimum_phase.advance(values, dry);
            }
            dry
        } else if self.layout == StripLayout::Mono {
            [self.minimum_phase.process_mono(values, first); 2]
        } else {
            self.minimum_phase.process_stereo(values, dry)
        }
    }

    /// Starts the glides whose offset is the next frame, and moves on to the frame after it.
    fn advance_automation(&mut self) {
        let Some(pending) = &mut self.pending else {
            return;
        };
        let position = pending.position;
        pending.position += 1;
        if position < pending.next {
            return;
        }
        self.requested.take_due(&pending.parameters, &pending.offsets, position);
        match pending.offsets.next_after(position) {
            Some(next) => pending.next = next,
            None => self.pending = None,
        }
        self.apply_requested();
    }

    /// Starts the glides to the requested parameters. A mono input has no Side to recover.
    fn apply_requested(&mut self) {
        let recover_percent = match self.layout {
            StripLayout::Stereo => self.requested.recover_percent,
            StripLayout::Mono | StripLayout::MonoToStereo => 0.0,
        };
        self.controls.set_targets(&StripParameters {
            recover_percent,
            ..self.requested
        });
    }
}

impl Default for StripProcessor {
    fn default() -> Self {
        Self::new()
    }
}
