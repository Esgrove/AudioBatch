//! Production FIR and convolution contracts with independent direct-convolution expectations.

use plugin_shared_dsp::{
    KernelSpectra, PARTITION_SIZE, PartitionedConvolver, design_kernels, half_length, order_crossovers,
};

/// Crossover frequencies in hertz of a four-band split.
const CROSSOVERS: [f32; 3] = [100.0, 500.0, 5000.0];

#[test]
fn partitioned_overlap_save_matches_independent_direct_convolution() {
    let taps: Vec<_> = (0..1027)
        .map(|sample| (sample as f32 * 0.071).cos() * (-0.006 * sample as f32).exp() * 0.01)
        .collect();
    let input: Vec<_> = (0..768).map(|sample| (sample as f32 * 0.037).sin()).collect();
    let kernels = KernelSpectra::new(std::slice::from_ref(&taps), CROSSOVERS).expect("kernels");
    let mut convolver = PartitionedConvolver::new(kernels.partitions());
    let mut output = [0.0; PARTITION_SIZE];
    for block in 0..8 {
        let partition =
            std::array::from_fn(|sample| input.get(block * PARTITION_SIZE + sample).copied().unwrap_or_default());
        convolver.push_input(&partition);
        convolver.convolve(&kernels, 0, &mut output);
        for (sample, actual) in output.iter().enumerate() {
            let position = block * PARTITION_SIZE + sample;
            let expected: f64 = taps
                .iter()
                .enumerate()
                .filter_map(|(tap, &coefficient)| {
                    position
                        .checked_sub(tap)
                        .and_then(|source| input.get(source))
                        .map(|&value| f64::from(value) * f64::from(coefficient))
                })
                .sum();
            assert!(
                (f64::from(*actual) - expected).abs() < 2.0e-7,
                "sample {position}: {actual} vs {expected}"
            );
        }
    }
}

#[test]
fn frequency_sampled_lowpasses_are_symmetric_unity_dc_and_complementary() {
    let half_length = half_length(48_000.0).expect("rate");
    let kernels = design_kernels(CROSSOVERS, 48_000.0, half_length).expect("design");
    for kernel in kernels.iter().take(3) {
        let sum: f64 = kernel.iter().map(|&value| f64::from(value)).sum();
        assert!((sum - 1.0).abs() < 1.0e-7);
        for (&positive, &negative) in kernel.iter().zip(kernel.iter().rev()) {
            assert!((positive - negative).abs() < 2.0e-8);
        }
    }
    for kernel in kernels.iter().skip(3) {
        for (&positive, &negative) in kernel.iter().zip(kernel.iter().rev()) {
            assert!((positive + negative).abs() < f32::EPSILON);
        }
    }
    for tap in 0..=half_length * 2 {
        let low = kernels
            .first()
            .and_then(|kernel| kernel.get(tap))
            .copied()
            .expect("tap");
        let low_mid = kernels.get(1).and_then(|kernel| kernel.get(tap)).copied().expect("tap");
        let high_mid = kernels.get(2).and_then(|kernel| kernel.get(tap)).copied().expect("tap");
        let delayed = f32::from(tap == half_length);
        let sum = low + (low_mid - low) + (high_mid - low_mid) + (delayed - high_mid);
        assert!((sum - delayed).abs() < 2.0e-8);
    }
}

#[test]
fn crossover_ordering_retains_minimum_third_octave_spacing() {
    let ordered = order_crossovers([20_000.0, -100.0, 1.0]).expect("finite");
    assert!(ordered.into_iter().all(|value| (20.0..=20_000.0).contains(&value)));
    for pair in ordered.windows(2) {
        let [lower, upper] = pair else { continue };
        assert!(*upper >= *lower * 1.259_921_1);
    }
}
