//! Signals, processors, and property configuration shared by the processing tests.

use ms_control_dsp::{
    BandOffsets, CROSSOVER_COUNT, MAX_BANDS, StripLayout, StripOffsets, StripParameters, StripProcessor,
};
use proptest::prelude::ProptestConfig;

/// Sample rate of the tests in hertz, unless a test names another one.
pub const SAMPLE_RATE: f64 = 48_000.0;
/// Samples of one glide at the test sample rate.
pub const GLIDE_SAMPLES: usize = 960;
/// Every supported layout.
pub const LAYOUTS: [StripLayout; 3] = [StripLayout::Mono, StripLayout::Stereo, StripLayout::MonoToStereo];

/// Levels of Mid and Side and how alike they are.
pub struct Measurement {
    /// Root mean square of Mid.
    pub mid: f64,
    /// Root mean square of Side.
    pub side: f64,
    /// Normalized correlation between Mid and Side.
    pub correlation: f64,
}

/// Returns the property test configuration for a default number of cases, which `PROPTEST_CASES` overrides.
/// Failures are kept as named unit tests, never as persisted seed files.
pub fn property_config(default_cases: u32) -> ProptestConfig {
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(default_cases);
    ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

/// Returns uniform stereo noise within half of full scale from a seed, with the `SplitMix64` generator.
pub fn noise(seed: u64, frames: usize) -> Vec<[f32; 2]> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^= value >> 31;
        (value as f64 / u64::MAX as f64 - 0.5) as f32
    };
    (0..frames).map(|_| [next(), next()]).collect()
}

/// Returns a processor prepared at the test sample rate and settled at the parameters.
pub fn settled(parameters: &StripParameters, layout: StripLayout) -> StripProcessor {
    let mut processor = StripProcessor::new();
    processor.shared().set_parameters(parameters);
    let _ = processor
        .prepare(SAMPLE_RATE, layout)
        .expect("the design thread starts");
    processor
}

/// Returns offsets that start every changed parameter at the same frame.
pub const fn shared_offsets(start: u32) -> StripOffsets {
    StripOffsets {
        mid: start,
        side: start,
        width: start,
        recover: start,
        pan: start,
        output: start,
        crossovers: [start; CROSSOVER_COUNT],
        bands: [BandOffsets {
            mid: start,
            side: start,
            width: start,
            solo: start,
            swap: start,
            invert_left: start,
            invert_right: start,
        }; MAX_BANDS],
        band_count: start,
        phase_mode: start,
        slope: start,
        pan_law: start,
        listen: start,
        swap: start,
        invert_left: start,
        invert_right: start,
        delta: start,
        mono: start,
        bypass: start,
    }
}

/// Returns a stereo signal of sines, one for each channel, within half of full scale.
pub fn sines(left_hertz: f64, right_hertz: f64, frames: usize) -> Vec<[f32; 2]> {
    let sine = |frequency: f64, frame: usize| {
        (0.5 * (std::f64::consts::TAU * frequency * frame as f64 / SAMPLE_RATE).sin()) as f32
    };
    (0..frames)
        .map(|frame| [sine(left_hertz, frame), sine(right_hertz, frame)])
        .collect()
}

/// Measures the levels of Mid and Side of a signal and the correlation between them.
pub fn measure(signal: &[[f32; 2]]) -> Measurement {
    let [mut mid_energy, mut side_energy, mut product] = [0.0_f64; 3];
    for &[left, right] in signal {
        let mid = f64::from(left).midpoint(f64::from(right));
        let side = (f64::from(left) - f64::from(right)) * 0.5;
        mid_energy = mid.mul_add(mid, mid_energy);
        side_energy = side.mul_add(side, side_energy);
        product = mid.mul_add(side, product);
    }
    let frames = signal.len() as f64;
    Measurement {
        mid: (mid_energy / frames).sqrt(),
        side: (side_energy / frames).sqrt(),
        correlation: product / (mid_energy * side_energy).sqrt().max(f64::MIN_POSITIVE),
    }
}

/// Returns the largest magnitude of a signal.
pub fn peak(signal: &[[f32; 2]]) -> f32 {
    signal.iter().flatten().fold(0.0, |peak, sample| peak.max(sample.abs()))
}

/// Returns the largest difference between neighboring frames of a signal.
pub fn largest_step(signal: &[[f32; 2]]) -> f32 {
    signal
        .iter()
        .zip(signal.iter().skip(1))
        .flat_map(|(first, second)| first.iter().zip(second).map(|(first, second)| (second - first).abs()))
        .fold(0.0, f32::max)
}

/// Processes one host block whose changed parameters start at their offsets.
pub fn process_block(processor: &mut StripProcessor, offsets: &StripOffsets, input: &[[f32; 2]]) -> Vec<[f32; 2]> {
    processor.begin_block(offsets);
    input.iter().map(|&frame| processor.process_frame(frame)).collect()
}

/// Processes a signal in host blocks of one size.
pub fn render(processor: &mut StripProcessor, input: &[[f32; 2]], block_frames: usize) -> Vec<[f32; 2]> {
    input
        .chunks(block_frames)
        .flat_map(|block| process_block(processor, &StripOffsets::default(), block))
        .collect()
}

/// Asserts that two signals are equal bit for bit, and names the first frame that differs.
#[track_caller]
pub fn assert_identical(actual: &[[f32; 2]], expected: &[[f32; 2]]) {
    assert_eq!(actual.len(), expected.len());
    for (frame, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            actual.map(f32::to_bits) == expected.map(f32::to_bits),
            "frame {frame} is {actual:?} instead of {expected:?}"
        );
    }
}

/// Asserts that every sample of two signals differs by at most a tolerance, and names the first frame that does not.
#[track_caller]
pub fn assert_close(actual: &[[f32; 2]], expected: &[[f32; 2]], tolerance: f32) {
    assert_eq!(actual.len(), expected.len());
    for (frame, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(actual, expected)| (actual - expected).abs() <= tolerance),
            "frame {frame} is {actual:?} instead of {expected:?}"
        );
    }
}
