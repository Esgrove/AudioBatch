//! Focused CLAP contracts exercise the actual configuration, registry, and processing helpers.

use clack_extensions::configurable_audio_ports::AudioPortRequestDetails;

use super::*;
use crate::test_plugin::TestPlugin;
use crate::values::ParameterOffsets;

/// Requests one channel layout per direction.
fn requests(
    input: AudioPortRequestDetails<'static>,
    output: AudioPortRequestDetails<'static>,
) -> [AudioPortRequest<'static>; 2] {
    [
        AudioPortRequest::new(true, 0, input),
        AudioPortRequest::new(false, 0, output),
    ]
}

/// One transaction must reach a supported arrangement and reject duplicate or unknown ports.
#[test]
fn port_configuration_is_atomic_and_supported() {
    let mono = requests(AudioPortRequestDetails::mono(), AudioPortRequestDetails::mono());
    let stereo = requests(AudioPortRequestDetails::stereo(), AudioPortRequestDetails::stereo());
    let requested = requested_layout::<TestPlugin>;
    assert_eq!(requested(BusLayout::STEREO, &mono), Some(BusLayout::MONO));
    assert_eq!(requested(BusLayout::MONO, &stereo), Some(BusLayout::STEREO));
    assert_eq!(
        requested(BusLayout::STEREO, &mono[..1]),
        Some(BusLayout::MONO_TO_STEREO)
    );
    assert_eq!(requested(BusLayout::STEREO, &mono[1..]), None);
    assert_eq!(requested(BusLayout::STEREO, &[mono[0], mono[0]]), None);
    let second_port = AudioPortRequest::new(true, 1, AudioPortRequestDetails::stereo());
    assert_eq!(requested(BusLayout::STEREO, &[second_port]), None);
    let surround = AudioPortRequest::new(true, 0, AudioPortRequestDetails::untyped(6));
    assert_eq!(requested(BusLayout::STEREO, &[surround]), None);
    assert_eq!(requested(BusLayout::STEREO, &[]), Some(BusLayout::STEREO));
}

/// Discovery metadata comes from the plugin's description.
#[test]
fn descriptor_uses_the_described_identity() {
    let descriptor = ClapPlugin::<TestPlugin>::get_descriptor();
    assert_eq!(descriptor.id(), Some(c"com.example.test-plugin"));
    assert_eq!(descriptor.name(), Some(c"Test Plugin"));
}

/// A mono input reaches both lanes, and the unused second input is never read.
#[test]
fn a_mono_input_fills_a_stereo_output() {
    let instance = Instance::<TestPlugin>::new();
    let input = [0.25_f32, -0.5];
    let mut left = [0.0; 2];
    let mut right = [9.0; 2];
    let mut left_pair = ChannelPair::InputOutput(&input, &mut left);
    let mut right_pair = ChannelPair::OutputOnly(&mut right);
    let mut block = ClapBlock {
        left: &mut left_pair,
        right: Some(&mut right_pair),
        stereo_input: false,
    };
    assert_eq!(
        instance.process_block(&mut block, 2, &ParameterOffsets::default()),
        BlockOutcome::Processed
    );
    assert_eq!(left.map(f32::to_bits), input.map(f32::to_bits));
    assert_eq!(right.map(f32::to_bits), input.map(f32::to_bits));
}

/// Neutral prepared stereo keeps delayed input bits for both out-of-place and in-place buffers.
#[test]
fn prepared_audio_is_bit_exact_in_both_buffer_modes() {
    let frames = 1000;
    let input_left: Vec<_> = (0..frames).map(|index| ((index as f32) * 0.017).sin() * 0.2).collect();
    let input_right: Vec<_> = (0..frames)
        .map(|index| if index % 2 == 0 { -0.0 } else { 0.0 })
        .collect();
    for in_place in [false, true] {
        let instance = Instance::<TestPlugin>::new();
        let prepared = instance
            .prepare(48_000.0, BusLayout::STEREO, true, frames as u32)
            .expect("valid contract setup");
        assert_eq!(prepared.latency_samples, 480);
        assert_eq!(prepared.tail_samples, 960);
        let latency = prepared.latency_samples;
        let mut left = if in_place {
            input_left.clone()
        } else {
            vec![0.0; frames]
        };
        let mut right = if in_place {
            input_right.clone()
        } else {
            vec![0.0; frames]
        };
        let mut left_pair = if in_place {
            ChannelPair::InPlace(&mut left)
        } else {
            ChannelPair::InputOutput(&input_left, &mut left)
        };
        let mut right_pair = if in_place {
            ChannelPair::InPlace(&mut right)
        } else {
            ChannelPair::InputOutput(&input_right, &mut right)
        };
        let mut block = ClapBlock {
            left: &mut left_pair,
            right: Some(&mut right_pair),
            stereo_input: true,
        };
        assert_eq!(
            instance.process_block(&mut block, frames, &ParameterOffsets::default()),
            BlockOutcome::Processed
        );
        assert!(left[..latency as usize].iter().all(|sample| *sample == 0.0));
        for index in latency as usize..frames {
            assert_eq!(left[index].to_bits(), input_left[index - latency as usize].to_bits());
            assert_eq!(right[index].to_bits(), input_right[index - latency as usize].to_bits());
        }
    }
}

/// A CLAP block that overlaps a lifecycle call outputs silence in both buffer modes.
#[test]
fn rejected_blocks_output_silence_in_both_buffer_modes() {
    let input_left = [0.25_f32, -0.5, 0.75];
    let input_right = [1.0_f32, -1.0, 0.5];
    for in_place in [false, true] {
        let instance = Instance::<TestPlugin>::new();
        let mut left = if in_place { input_left } else { [0.5; 3] };
        let mut right = if in_place { input_right } else { [-0.5; 3] };
        let mut left_pair = if in_place {
            ChannelPair::InPlace(&mut left)
        } else {
            ChannelPair::InputOutput(&input_left, &mut left)
        };
        let mut right_pair = if in_place {
            ChannelPair::InPlace(&mut right)
        } else {
            ChannelPair::InputOutput(&input_right, &mut right)
        };
        let mut block = ClapBlock {
            left: &mut left_pair,
            right: Some(&mut right_pair),
            stereo_input: true,
        };
        let outcome = instance
            .audio
            .try_with(|_| instance.process_block(&mut block, 3, &ParameterOffsets::default()))
            .expect("outer admission");
        assert_eq!(outcome, BlockOutcome::Rejected);
        assert!(
            left.into_iter()
                .chain(right)
                .all(|sample| sample.to_bits() == 0.0_f32.to_bits())
        );
    }
}
