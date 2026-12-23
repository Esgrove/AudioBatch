//! Helpers shared by the minimum-phase filter tests.

use proptest::prelude::ProptestConfig;
use realfft::num_complex::Complex64;

/// Number of logarithmically spaced frequencies a response is compared at.
const RESPONSE_POINTS: usize = 48;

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

/// Returns logarithmically spaced frequencies in hertz, including both ends.
pub fn logarithmic_frequencies(lowest: f64, highest: f64) -> impl Iterator<Item = f64> {
    (0..RESPONSE_POINTS).map(move |point| lowest * (highest / lowest).powf(point as f64 / (RESPONSE_POINTS - 1) as f64))
}

/// Returns the discrete-time Fourier transform of an impulse response at an angular frequency in radians per sample.
pub fn transform(impulse_response: impl Iterator<Item = f64>, angular_frequency: f64) -> Complex64 {
    impulse_response
        .enumerate()
        .map(|(sample, value)| Complex64::from_polar(value, -angular_frequency * sample as f64))
        .sum()
}

/// Returns uniform noise within full scale from a seed, with the `SplitMix64` generator.
pub fn noise(seed: u64) -> impl Iterator<Item = f64> {
    let mut state = seed;
    std::iter::repeat_with(move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^= value >> 31;
        (value as f64 / u64::MAX as f64).mul_add(2.0, -1.0)
    })
}
