//! Deterministic noise input.

/// Returns stereo noise within half of full scale from a seed, with the `SplitMix64` generator.
pub fn noise(seed: u64) -> impl Iterator<Item = [f32; 2]> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^= value >> 31;
        (value as f64 / u64::MAX as f64 - 0.5) as f32
    };
    std::iter::repeat_with(move || [next(), next()])
}
