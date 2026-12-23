//! Planar test blocks for every channel layout, whose output buffers end in a guard sample.

use plugin_shared_framework::{BlockAudio, BusLayout, ChannelLayout};

/// Value of the samples after the end of a block, which nothing may overwrite.
const GUARD: f32 = 7.25;

/// Input and output channels of one block.
#[derive(Clone, Debug)]
pub struct PlanarBlock {
    /// Input channels.
    pub inputs: Vec<Vec<f32>>,
    /// Output channels, each one sample longer than the block.
    pub outputs: Vec<Vec<f32>>,
    /// Number of frames.
    pub frames: usize,
}

impl PlanarBlock {
    /// Creates a block of a layout whose inputs hold two unrelated tones with a signed zero and a tiny value.
    pub fn new(layout: BusLayout, frames: usize) -> Self {
        let tone = |step: f32, level: f32| {
            let mut samples: Vec<f32> = (0..frames).map(|index| level * (step * index as f32).sin()).collect();
            for (sample, special) in samples.iter_mut().skip(1).zip([-0.0, f32::MIN_POSITIVE]) {
                *sample = special;
            }
            samples
        };
        let mut inputs = vec![tone(0.05, 0.5), tone(0.031, 0.4)];
        inputs.truncate(channels(layout.input));
        Self {
            inputs,
            outputs: vec![vec![GUARD; frames + 1]; channels(layout.output)],
            frames,
        }
    }

    /// Asserts that every output channel holds its input channel, or the only one, delayed and otherwise bit for bit.
    pub fn assert_neutral(&self, delay: usize) {
        for (channel, output) in self.outputs().into_iter().enumerate() {
            let input = self
                .inputs
                .get(channel)
                .or_else(|| self.inputs.first())
                .expect("input channel");
            for (index, sample) in output.iter().enumerate() {
                let expected = index
                    .checked_sub(delay)
                    .and_then(|source| input.get(source))
                    .copied()
                    .unwrap_or_default();
                assert_eq!(
                    sample.to_bits(),
                    expected.to_bits(),
                    "channel {channel}, sample {index}"
                );
            }
        }
    }

    /// Asserts that every output sample was written with a finite value.
    pub fn assert_finite(&self) {
        for output in self.outputs() {
            assert!(output.iter().all(|sample| sample.is_finite() && *sample != GUARD));
        }
    }

    /// Returns the output channels without their guards, which must be intact.
    pub fn outputs(&self) -> Vec<&[f32]> {
        self.outputs
            .iter()
            .map(|channel| {
                let (samples, guard) = channel.split_at(self.frames);
                assert_eq!(guard, [GUARD], "nothing writes past the block");
                samples
            })
            .collect()
    }
}

impl BlockAudio for PlanarBlock {
    /// Duplicates a mono input.
    fn read_frame(&self, index: usize) -> [f32; 2] {
        let sample = |channel: usize| self.inputs.get(channel).and_then(|samples| samples.get(index)).copied();
        let left = sample(0).expect("input sample");
        [left, sample(1).unwrap_or(left)]
    }

    /// Writes the channels that the layout has.
    fn write_frame(&mut self, index: usize, frame: [f32; 2]) {
        for (channel, value) in self.outputs.iter_mut().zip(frame) {
            *channel.get_mut(index).expect("output sample") = value;
        }
    }
}

/// Returns the number of channels of one side of a layout.
pub const fn channels(layout: ChannelLayout) -> usize {
    layout.channels() as usize
}
