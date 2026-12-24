//! Linear-phase crossover filter bank with shared raw-input history and background kernel replacement.
//!
//! The bank delays the input by the kernel half-length and convolves its Mid and Side with the lowpass
//! and quadrature kernels of every crossover, so a plugin can form bands that telescope to the delayed input.
//! Construction and destruction require stopped callbacks. Pushing and computing partitions never allocate or lock.

use crate::convolver::{KernelSpectra, PartitionedConvolver};
use crate::crossover::{CrossoverError, PARTITION_SIZE, half_length, same_crossovers};
use crate::kernel_worker::{KernelWorker, design};

/// Which outputs of one partition the caller needs. The raw signal history advances either way.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BankRequest {
    /// Ordinary Mid lowpasses, and the Side lowpasses of stereo input.
    pub lowpasses: bool,
    /// Quadrature Side lowpasses and full-band signal for stereo recovery.
    pub quadrature: bool,
    /// Quadrature Mid for stereo bands whose polarity switches can route Mid into recovered Side.
    pub quadrature_mid: bool,
}

/// Ordinary, quadrature, and dry values for one sample of the output partition.
/// A band is the difference of neighbouring lowpasses, and the highest band is its reference minus the last lowpass.
#[derive(Clone, Copy, Debug)]
pub struct BankSample<const COUNT: usize> {
    /// Mid lowpass of each crossover.
    pub mid: [f32; COUNT],
    /// Side lowpass of each crossover.
    pub side: [f32; COUNT],
    /// Quadrature Side lowpass of each crossover, sharing the ordinary crossover delay.
    pub quadrature: [f32; COUNT],
    /// Fullband quadrature Side, the reference of the quadrature bands.
    pub quadrature_full: f32,
    /// Quadrature Mid lowpasses for bands with unequal channel polarities.
    pub quadrature_mid: [f32; COUNT],
    /// Full quadrature Mid, needed to form the highest band.
    pub quadrature_mid_full: f32,
    /// Input frame delayed by the kernel half-length.
    pub dry: [f32; 2],
}

/// Linear-phase crossovers of a mono or stereo signal, processed in whole partitions.
/// Push each partition, compute its outputs once they are needed, and complete it before the next push.
pub struct LinearBank<const COUNT: usize> {
    /// Background kernel designer that also retires replaced kernel allocations.
    worker: KernelWorker<COUNT>,
    /// Kernel spectra of the crossovers in use.
    kernels: Box<KernelSpectra<COUNT>>,
    /// Kernels designed synchronously in offline mode, installed at the next partition boundary.
    offline_pending: Option<Box<KernelSpectra<COUNT>>>,
    /// Kernels that the pushed partition crossfades to, installed when it completes.
    replacement: Option<Box<KernelSpectra<COUNT>>>,
    /// Ordered crossovers of the newest request, which the kernels in use may not match yet.
    requested_crossovers: [f32; COUNT],
    /// Convolver of the input Mid, shared by every band.
    mid_convolver: PartitionedConvolver,
    /// Convolver of the input Side, shared by every band and the quadrature outputs.
    side_convolver: PartitionedConvolver,
    /// Ring of input frames that delays the dry signal by the kernel half-length.
    delay: Vec<[f32; 2]>,
    /// Convolution results and the delayed dry frame of each partition sample.
    partition: [BankSample<COUNT>; PARTITION_SIZE],
    /// Index of the next frame within the dry delay ring.
    delay_position: usize,
    /// Kernel half-length in frames, the FIR part of the latency.
    half_length: usize,
    /// Outputs of the pushed partition that are already computed.
    computed: BankRequest,
    /// Whether the pushed partition carries a Side signal.
    stereo: bool,
    /// Whether the host renders offline, which designs kernels synchronously on the processing thread.
    offline: bool,
}

/// The active kernels and the replacement that one partition crossfades to.
struct KernelPair<'a, const COUNT: usize> {
    /// Kernels in use at the start of the partition.
    active: &'a KernelSpectra<COUNT>,
    /// Kernels in use at its end, when the crossovers changed.
    replacement: Option<&'a KernelSpectra<COUNT>>,
}

impl<const COUNT: usize> Default for BankSample<COUNT> {
    fn default() -> Self {
        Self {
            mid: [0.0; COUNT],
            side: [0.0; COUNT],
            quadrature: [0.0; COUNT],
            quadrature_full: 0.0,
            quadrature_mid: [0.0; COUNT],
            quadrature_mid_full: 0.0,
            dry: [0.0; 2],
        }
    }
}

impl<const COUNT: usize> LinearBank<COUNT> {
    /// Allocates all buffers, designs the initial kernels of ordered crossovers, and starts the design thread.
    /// Rates are bounded to 1 Hz through 2,822,400 Hz, with kernel geometry derived from the actual rate.
    ///
    /// # Errors
    ///
    /// Rejects invalid rates, operating-system thread creation failures, and design transform errors.
    pub fn new(crossovers: [f32; COUNT], sample_rate: f32) -> Result<Self, CrossoverError> {
        let half_length = half_length(sample_rate)?;
        let kernels = design(crossovers, sample_rate, half_length)?;
        let mid_convolver = PartitionedConvolver::new(kernels.partitions());
        let side_convolver = PartitionedConvolver::new(kernels.partitions());
        Ok(Self {
            worker: KernelWorker::new(crossovers, sample_rate, half_length)?,
            kernels,
            offline_pending: None,
            replacement: None,
            requested_crossovers: crossovers,
            mid_convolver,
            side_convolver,
            delay: vec![[0.0; 2]; half_length],
            partition: [BankSample::default(); PARTITION_SIZE],
            delay_position: 0,
            half_length,
            computed: BankRequest::default(),
            stereo: true,
            offline: false,
        })
    }

    /// Publishes a changed request of ordered crossovers with no real-time allocation or waiting.
    /// Explicit offline mode designs synchronously here, before the next partition boundary.
    /// Returns false for an offline design error, retaining the accepted request.
    pub fn set_crossovers(&mut self, ordered: [f32; COUNT]) -> bool {
        if same_crossovers(ordered, self.requested_crossovers) {
            return true;
        }
        if self.offline {
            let Ok(kernels) = self.worker.design_offline(ordered) else {
                return false;
            };
            self.offline_pending = Some(kernels);
        }
        self.requested_crossovers = ordered;
        self.worker.request(ordered);
        true
    }

    /// Switches explicit rendering mode outside real-time callback admission.
    /// Entering offline mode serializes with in-flight design and makes the latest request deterministic.
    ///
    /// # Errors
    ///
    /// Returns an offline transform failure before processing uses a replacement.
    pub fn set_offline(&mut self, offline: bool) -> Result<(), CrossoverError> {
        if self.offline == offline {
            return Ok(());
        }
        self.worker.set_offline(offline);
        self.offline = offline;
        // Mode changes run outside callback admission, so unused offline allocations can be destroyed here.
        self.offline_pending = None;
        if offline && !same_crossovers(self.kernels.crossovers(), self.requested_crossovers) {
            self.offline_pending = Some(self.worker.design_offline(self.requested_crossovers)?);
        }
        Ok(())
    }

    /// Switches at once to the newest finished kernels, without a crossfade,
    /// while the bank is idle and none of its output is heard.
    ///
    /// Kernels otherwise wait for a pushed partition, and each partition installs only one generation,
    /// so a bank that resumes would play every request that finished in the meantime.
    /// Call it once per block while the bank is idle, because the designer holds back a design while its queue is full.
    /// Runs on the processing thread, without allocating or locking during real-time playback.
    pub fn adopt_finished_kernels(&mut self) {
        self.complete_partition();
        while let Some(kernels) = self.take_replacement() {
            self.replacement = Some(kernels);
            self.complete_partition();
        }
    }

    /// Clears signal history without changing crossover requests, kernels, or allocated storage.
    /// Hosts serialize reset against processing, and no worker accesses these audio-owned buffers.
    pub fn reset(&mut self) {
        self.complete_partition();
        self.delay.fill([0.0; 2]);
        self.partition.fill(BankSample::default());
        self.mid_convolver.reset();
        self.side_convolver.reset();
        self.delay_position = 0;
    }

    /// Completes the previous partition, delays one partition of input, and advances the raw convolution history.
    /// Captures one coherent kernel replacement, so every output computed for this partition crossfades alike.
    /// Mono input reads only the first sample of each frame.
    #[expect(
        clippy::manual_midpoint,
        reason = "The Mid/Side arithmetic order is part of the signal contract"
    )]
    pub fn push_partition(&mut self, input: &[[f32; 2]; PARTITION_SIZE], stereo: bool) {
        self.complete_partition();
        let mut mid = [0.0; PARTITION_SIZE];
        let mut side = [0.0; PARTITION_SIZE];
        for (((&frame, data), mid), side) in input.iter().zip(&mut self.partition).zip(&mut mid).zip(&mut side) {
            // A later partition may recover only Side. Never feed stale Mid to the channel matrix.
            if self.computed.quadrature_mid {
                data.quadrature_mid = [0.0; COUNT];
                data.quadrature_mid_full = 0.0;
            }
            if let Some(delayed) = self.delay.get_mut(self.delay_position) {
                data.dry = *delayed;
                *delayed = frame;
            }
            self.delay_position = (self.delay_position + 1) % self.half_length;
            let [left, right] = frame;
            *mid = if stereo { (left + right) * 0.5 } else { left };
            *side = if stereo { (left - right) * 0.5 } else { 0.0 };
        }
        self.mid_convolver.push_input(&mid);
        // Keep raw Side history warm even when no Side output is required.
        self.side_convolver.push_input(&side);
        self.replacement = self.take_replacement();
        self.computed = BankRequest::default();
        self.stereo = stereo;
    }

    /// Computes the requested outputs of the pushed partition that are not computed yet.
    /// The outputs only read retained history, so a caller may ask for more of them until the partition completes.
    pub fn compute(&mut self, request: BankRequest) {
        let lowpasses = request.lowpasses && !self.computed.lowpasses;
        let quadrature = request.quadrature && self.stereo && !self.computed.quadrature;
        let quadrature_mid = request.quadrature_mid && self.stereo && !self.computed.quadrature_mid;
        let mut output = [0.0; PARTITION_SIZE];
        let mut scratch = [0.0; PARTITION_SIZE];
        let kernels = KernelPair {
            active: &self.kernels,
            replacement: self.replacement.as_deref(),
        };
        for kernel in 0..COUNT {
            if lowpasses {
                kernels.convolve(&mut self.mid_convolver, kernel, &mut output, &mut scratch);
                for (data, &value) in self.partition.iter_mut().zip(&output) {
                    if let Some(destination) = data.mid.get_mut(kernel) {
                        *destination = value;
                    }
                }
            }
            if lowpasses && self.stereo {
                kernels.convolve(&mut self.side_convolver, kernel, &mut output, &mut scratch);
                for (data, &value) in self.partition.iter_mut().zip(&output) {
                    if let Some(destination) = data.side.get_mut(kernel) {
                        *destination = value;
                    }
                }
            }
            if quadrature {
                kernels.convolve(&mut self.side_convolver, COUNT + kernel, &mut output, &mut scratch);
                for (data, &value) in self.partition.iter_mut().zip(&output) {
                    if let Some(destination) = data.quadrature.get_mut(kernel) {
                        *destination = value;
                    }
                }
            }
            if quadrature_mid {
                kernels.convolve(&mut self.mid_convolver, COUNT + kernel, &mut output, &mut scratch);
                for (data, &value) in self.partition.iter_mut().zip(&output) {
                    if let Some(destination) = data.quadrature_mid.get_mut(kernel) {
                        *destination = value;
                    }
                }
            }
        }
        if quadrature {
            kernels.convolve(&mut self.side_convolver, COUNT * 2, &mut output, &mut scratch);
            for (data, &value) in self.partition.iter_mut().zip(&output) {
                data.quadrature_full = value;
            }
        }
        if quadrature_mid {
            kernels.convolve(&mut self.mid_convolver, COUNT * 2, &mut output, &mut scratch);
            for (data, &value) in self.partition.iter_mut().zip(&output) {
                data.quadrature_mid_full = value;
            }
        }
        self.computed.lowpasses |= lowpasses;
        self.computed.quadrature |= quadrature;
        self.computed.quadrature_mid |= quadrature_mid;
    }

    /// Installs the kernels that the pushed partition crossfaded to, once its outputs are no longer needed.
    /// The replaced kernels return to the design thread for destruction, except while rendering offline.
    pub fn complete_partition(&mut self) {
        let Some(replacement) = self.replacement.take() else {
            return;
        };
        let retired = std::mem::replace(&mut self.kernels, replacement);
        if self.offline {
            drop(retired);
        } else {
            self.worker.retire(retired);
        }
    }

    /// Returns the computed outputs and the delayed input of the most recently pushed partition.
    #[must_use]
    pub const fn partition(&self) -> &[BankSample<COUNT>; PARTITION_SIZE] {
        &self.partition
    }

    /// Returns the FIR center delay plus one partition, independent of crossover requests.
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        self.half_length + PARTITION_SIZE
    }

    /// Returns the FIR ringing beyond the latency-compensated endpoint.
    #[must_use]
    pub const fn tail_samples(&self) -> usize {
        self.half_length
    }

    /// Returns the crossovers of the kernels most recently installed at a partition boundary.
    #[must_use]
    pub const fn active_crossovers(&self) -> [f32; COUNT] {
        self.kernels.crossovers()
    }

    /// Reports a background design failure without logging or formatting on the processing thread.
    #[must_use]
    pub fn worker_failed(&self) -> bool {
        self.worker.failed()
    }

    /// Takes the next finished kernels, which the calling thread designed offline and the designer otherwise.
    fn take_replacement(&mut self) -> Option<Box<KernelSpectra<COUNT>>> {
        self.offline_pending
            .take()
            .or_else(|| if self.offline { None } else { self.worker.take_ready() })
    }
}

impl<const COUNT: usize> KernelPair<'_, COUNT> {
    /// Convolves both coherent kernel generations and crossfades over exactly one partition.
    fn convolve(
        &self,
        convolver: &mut PartitionedConvolver,
        kernel: usize,
        output: &mut [f32; PARTITION_SIZE],
        scratch: &mut [f32; PARTITION_SIZE],
    ) {
        convolver.convolve(self.active, kernel, output);
        if let Some(replacement) = self.replacement {
            convolver.convolve(replacement, kernel, scratch);
            for (index, (destination, &replacement)) in output.iter_mut().zip(scratch.iter()).enumerate() {
                let fade = (index + 1) as f32 / PARTITION_SIZE as f32;
                *destination = (replacement - *destination).mul_add(fade, *destination);
            }
        }
    }
}
