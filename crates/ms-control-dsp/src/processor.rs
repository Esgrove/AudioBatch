//! The strip processor as a host adapter drives it: lifecycle, bus layouts, block controls, and frames.

use std::sync::Arc;

use plugin_shared_dsp::{CrossoverError, PhaseMode, PhaseSelection, PhaseSwitch};

use crate::controls::{DEFAULT_SAMPLE_RATE, StripControls};
use crate::linear_phase::LinearPhaseStrip;
use crate::minimum_phase::MinimumPhaseStrip;
use crate::monitoring::OutputMonitor;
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
    /// Processing with linear phase and latency, from preparation until release.
    linear_phase: Option<LinearPhaseStrip>,
    /// Fade between the phase modes and slopes.
    phase: PhaseSwitch,
    /// Meters and scope queue of the final output.
    monitor: OutputMonitor,
    /// Whether the host renders offline.
    offline: bool,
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
        let requested = StripParameters::default();
        let (monitoring, monitor) = OutputMonitor::new(DEFAULT_SAMPLE_RATE);
        Self {
            shared: Arc::new(SharedState::new(monitoring)),
            monitor,
            requested,
            pending: None,
            controls: StripControls::new(),
            minimum_phase: MinimumPhaseStrip::new(DEFAULT_SAMPLE_RATE),
            linear_phase: None,
            phase: PhaseSwitch::new(DEFAULT_SAMPLE_RATE, phase_selection(&requested)),
            offline: false,
            layout: StripLayout::default(),
        }
    }

    /// Returns the state shared with the host adapter and the editor.
    #[must_use]
    pub fn shared(&self) -> Arc<SharedState> {
        Arc::clone(&self.shared)
    }

    /// Prepares for a sample rate in hertz and a layout, with every control settled at its published value,
    /// and returns the latency and tail of the published phase mode.
    /// An invalid rate falls back to 48 kHz.
    ///
    /// # Errors
    ///
    /// Returns an error when the kernel design thread cannot start.
    /// The processor then still processes with minimum phase, and is silent with linear phase.
    pub fn prepare(&mut self, sample_rate: f64, layout: StripLayout) -> Result<PreparedProcessing, CrossoverError> {
        let sample_rate = if (1.0..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            sample_rate as f32
        } else {
            DEFAULT_SAMPLE_RATE
        };
        self.controls.set_sample_rate(sample_rate);
        self.minimum_phase = MinimumPhaseStrip::new(sample_rate);
        self.phase = PhaseSwitch::new(sample_rate, self.phase.active());
        self.monitor.prepare(sample_rate);
        self.shared.monitoring().set_sample_rate(sample_rate);
        self.apply_layout(layout);
        self.release();
        self.reset();
        let mut linear_phase = LinearPhaseStrip::new(&self.controls, sample_rate)?;
        linear_phase.set_offline(self.offline)?;
        self.shared.set_linear_processing(PreparedProcessing {
            latency_samples: linear_phase.latency_samples() as u32,
            tail_samples: linear_phase.tail_samples() as u32,
        });
        self.linear_phase = Some(linear_phase);
        Ok(self.shared.prepared_processing())
    }

    /// Stops the kernel design thread and frees the linear-phase buffers.
    /// Linear-phase processing is silent until the next preparation, and minimum-phase processing keeps working.
    pub fn release(&mut self) {
        self.linear_phase = None;
        self.shared.set_linear_processing(PreparedProcessing::default());
    }

    /// Selects offline rendering of a stopped processor.
    /// It designs crossover kernels on the processing thread, so the output does not depend on the design thread.
    ///
    /// # Errors
    ///
    /// Returns an error when the design of a waiting crossover change fails.
    pub fn set_offline(&mut self, offline: bool) -> Result<(), CrossoverError> {
        self.offline = offline;
        self.linear_phase
            .as_mut()
            .map_or(Ok(()), |linear_phase| linear_phase.set_offline(offline))
    }

    /// Changes the layout of a stopped processor and clears its history.
    pub fn set_layout(&mut self, layout: StripLayout) {
        self.apply_layout(layout);
        self.reset();
    }

    /// Settles every control at its published value and clears the history, such as after a seek.
    pub fn reset(&mut self) {
        self.requested = self.shared.parameters();
        self.pending = None;
        self.apply_requested();
        self.phase.settle();
        self.switch_path();
    }

    /// Samples the published parameters at the start of a host block.
    ///
    /// Each changed parameter starts to glide at its offset within the block,
    /// which gives the same output as a block that starts there.
    pub fn begin_block(&mut self, offsets: &StripOffsets) {
        self.monitor.begin_block(self.shared.monitoring());
        let parameters = self.shared.parameters();
        self.requested.take_due(&parameters, offsets, 0);
        self.apply_requested();
        self.pending = offsets.next_after(0).map(|next| PendingAutomation {
            parameters,
            offsets: *offsets,
            position: 0,
            next,
        });
        if self.phase.active().mode == PhaseMode::Minimum
            && let Some(linear_phase) = &mut self.linear_phase
        {
            linear_phase.follow_crossovers(&self.controls);
        }
    }

    /// Processes one frame. A mono input is read from the first channel, and a mono output is on both.
    #[must_use]
    pub fn process_frame(&mut self, input: [f32; 2]) -> [f32; 2] {
        if self.pending.is_some() {
            self.advance_automation();
        }
        self.controls.advance();
        // The fades take whole segments of a block. Segments of one frame make them independent of its size.
        let _ = self.phase.begin_segment(1);
        let mut segment = [input];
        self.phase.fade_input(&mut segment);
        for frame in &mut segment {
            *frame = match self.phase.active().mode {
                PhaseMode::Minimum => self.process_minimum_phase(*frame),
                PhaseMode::Linear => self.process_linear_phase(*frame),
            };
        }
        self.phase.fade_output(&mut segment);
        if self.phase.advance(1) {
            self.switch_path();
        }
        let [output] = segment;
        let values = self.controls.values();
        self.monitor
            .record(output, self.layout != StripLayout::Mono, values.side * values.wet);
        output
    }

    /// Processes one frame with zero latency.
    #[inline]
    fn process_minimum_phase(&mut self, input: [f32; 2]) -> [f32; 2] {
        let [first, _] = input;
        let dry = match self.layout {
            StripLayout::Stereo => input,
            StripLayout::Mono | StripLayout::MonoToStereo => [first; 2],
        };
        let values = self.controls.values();
        if self.controls.is_neutral() {
            self.minimum_phase.silence_bands();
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

    /// Processes one frame behind the latency of the linear-phase bank. It is silent while the bank is not prepared.
    #[inline]
    fn process_linear_phase(&mut self, input: [f32; 2]) -> [f32; 2] {
        let Some(linear_phase) = &mut self.linear_phase else {
            return [0.0; 2];
        };
        let [first, _] = input;
        match self.layout {
            StripLayout::Mono => [linear_phase.process_mono(&self.controls, first); 2],
            StripLayout::Stereo => linear_phase.process_stereo(&self.controls, input),
            StripLayout::MonoToStereo => linear_phase.process_stereo(&self.controls, [first; 2]),
        }
    }

    /// Takes the layout of the next frames and publishes it for the editor.
    fn apply_layout(&mut self, layout: StripLayout) {
        self.layout = layout;
        self.shared.set_layout(layout);
    }

    /// Starts both paths without history and with settled controls, for the active phase mode and slope.
    fn switch_path(&mut self) {
        self.controls.settle();
        self.minimum_phase.restart(self.phase.active().slope);
        if let Some(linear_phase) = &mut self.linear_phase {
            linear_phase.follow_crossovers(&self.controls);
            linear_phase.reset(&self.controls);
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

    /// Starts the glides and the phase change to the requested parameters. A mono input has no Side to recover.
    fn apply_requested(&mut self) {
        let mut targets = self.requested;
        if self.layout != StripLayout::Stereo {
            targets.recover_percent = 0.0;
            for band in &mut targets.bands {
                band.swap = false;
                band.invert_left = false;
                band.invert_right = false;
            }
        }
        self.controls.set_targets(&targets);
        self.phase.request(phase_selection(&self.requested));
    }
}

impl Default for StripProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl StripLayout {
    /// Every layout in the order of their indices.
    const ALL: [Self; 3] = [Self::Mono, Self::Stereo, Self::MonoToStereo];

    /// Returns the layout at an index, or stereo for any other index.
    pub(crate) fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    /// Returns whether the main input has one channel.
    #[must_use]
    pub const fn has_mono_input(self) -> bool {
        matches!(self, Self::Mono | Self::MonoToStereo)
    }

    /// Returns whether the main output has one channel.
    #[must_use]
    pub const fn has_mono_output(self) -> bool {
        matches!(self, Self::Mono)
    }
}

/// Returns the phase mode and slope of parameters.
const fn phase_selection(parameters: &StripParameters) -> PhaseSelection {
    PhaseSelection {
        mode: parameters.phase_mode,
        slope: parameters.slope,
    }
}
