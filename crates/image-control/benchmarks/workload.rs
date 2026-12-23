//! Deterministic input and normalized sound cases shared by direct DSP and packaged VST3 benchmarks.

use std::f64::consts::{FRAC_PI_4, TAU};

/// Length of one beat at 120 beats per minute, and of what is counted in beats.
const BEAT_SECONDS: f64 = 0.5;
const SIXTEENTH_SECONDS: f64 = BEAT_SECONDS / 4.0;
const BAR_SECONDS: f64 = BEAT_SECONDS * 4.0;
/// Length of the music before it repeats.
const MUSIC_LOOP_SECONDS: f64 = BAR_SECONDS * MUSIC_BARS.len() as f64;
/// Chords of the music: A minor, F, C, and G.
const MUSIC_BARS: [MusicBar; 4] = [
    MusicBar {
        chord: [220.0, 261.63, 329.63],
        bass: 55.0,
        has_rhythm: true,
    },
    MusicBar {
        chord: [174.61, 220.0, 261.63],
        bass: 43.65,
        has_rhythm: true,
    },
    MusicBar {
        chord: [261.63, 329.63, 392.0],
        bass: 65.41,
        has_rhythm: false,
    },
    MusicBar {
        chord: [196.0, 246.94, 293.66],
        bass: 49.0,
        has_rhythm: true,
    },
];
/// Eighth notes of the lead, in Hz, one bar per row.
const LEAD_NOTES: [f64; 32] = [
    440.0, 523.25, 659.26, 523.25, 880.0, 783.99, 659.26, 523.25, //
    698.46, 659.26, 523.25, 440.0, 523.25, 698.46, 880.0, 1046.5, //
    783.99, 783.99, 659.26, 659.26, 523.25, 587.33, 659.26, 783.99, //
    587.33, 783.99, 987.77, 783.99, 1174.66, 987.77, 783.99, 493.88,
];

/// Harmony and arrangement of one bar of the music.
struct MusicBar {
    /// Frequencies of the chord, in Hz.
    chord: [f64; 3],
    /// Frequency of the bass note, in Hz.
    bass: f64,
    /// Whether the drums and the bass play.
    has_rhythm: bool,
}

/// Independent audio content selection, leaving saved-control scenarios unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignalKind {
    Tones,
    MovingNoise,
    Music,
    DecayingTail,
}

/// Representative saved-control cases, with neutral controls isolated from active imaging paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scenario {
    Neutral,
    Width,
    Pan,
    Gains,
    Recover,
    Delta,
    Bypass,
    Mono,
    Solo,
    MonoInput,
    FullBand,
}

impl SignalKind {
    /// Stable source names keep new broadband measurements separate from historical tone measurements.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tones => "tones",
            Self::MovingNoise => "moving-noise",
            Self::Music => "music",
            Self::DecayingTail => "decaying-tail",
        }
    }

    /// Precomputes immutable audio outside all measured DSP, analysis, and rendering paths.
    pub fn frames(self, sample_rate: f64, channels: usize, count: usize) -> Vec<[f32; 2]> {
        if self == Self::DecayingTail {
            return decaying_tail(Self::MovingNoise.frames(sample_rate, channels, count), sample_rate);
        }
        if self == Self::Tones {
            return (0..count)
                .map(|index| input_frame(index, sample_rate, channels))
                .collect();
        }
        if self == Self::Music {
            return music(sample_rate, channels, count);
        }
        let coefficients =
            [90.0, 300.0, 1200.0, 4000.0, 10_000.0].map(|frequency| 1.0 - (-TAU * frequency / sample_rate).exp());
        let mut low_pass = [0.0; 5];
        let mut random = 0x1c20_2601_u32;
        (0..count)
            .map(|index| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let white = f64::from(random >> 8).mul_add(2.0 / 16_777_216.0, -1.0);
                for (value, coefficient) in low_pass.iter_mut().zip(coefficients) {
                    *value = coefficient.mul_add(white - *value, *value);
                }
                let time = index as f64 / sample_rate;
                let mut stereo = [0.0; 2];
                let mut previous = 0.0;
                for (band, (filtered, gain)) in low_pass
                    .into_iter()
                    .chain([white])
                    .zip([16.0, 8.0, 4.0, 2.0, 1.0, 0.6])
                    .enumerate()
                {
                    let noise = filtered - previous;
                    previous = filtered;
                    let ordinal = band as f64;
                    let beat_phase = ordinal.mul_add(0.17, time * ordinal.mul_add(0.5, 2.0)).fract();
                    let envelope = 0.75_f64.mul_add((-8.0 * beat_phase).exp(), 0.25);
                    let pan = 0.92 * ordinal.mul_add(1.1, TAU * time * ordinal.mul_add(0.037, 0.11)).sin();
                    let angle = (pan + 1.0) * FRAC_PI_4;
                    let sample = noise * gain * envelope * 0.06;
                    stereo[0] = sample.mul_add(angle.cos(), stereo[0]);
                    stereo[1] = sample.mul_add(angle.sin(), stereo[1]);
                }
                if channels == 1 {
                    [stereo[0].midpoint(stereo[1]) as f32; 2]
                } else {
                    stereo.map(|value| value as f32)
                }
            })
            .collect()
    }
}

impl Scenario {
    /// Enumerates the same sound cases for both benchmark tiers.
    pub const ALL: [Self; 11] = [
        Self::Neutral,
        Self::Width,
        Self::Pan,
        Self::Gains,
        Self::Recover,
        Self::Delta,
        Self::Bypass,
        Self::Mono,
        Self::Solo,
        Self::MonoInput,
        Self::FullBand,
    ];

    /// Returns a stable benchmark name, also accepted by the packaged host CLI.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Width => "width",
            Self::Pan => "pan",
            Self::Gains => "gains",
            Self::Recover => "recover",
            Self::Delta => "delta",
            Self::Bypass => "bypass",
            Self::Mono => "mono",
            Self::Solo => "solo",
            Self::MonoInput => "mono-input",
            Self::FullBand => "full-band",
        }
    }

    /// Supplies matching mono-to-mono or stereo-to-stereo bus counts.
    pub const fn channels(self) -> usize {
        if matches!(self, Self::MonoInput) { 1 } else { 2 }
    }

    /// Returns normalized Mid, Side, Width, Recover, Pan, and Solo controls for one band.
    pub fn band(self, band: usize) -> [f64; 6] {
        let mut values = [5.0 / 6.0, 5.0 / 6.0, 0.5, 0.0, 0.5, 0.0];
        let active = matches!(
            self,
            Self::Recover | Self::Delta | Self::Bypass | Self::Mono | Self::Solo | Self::MonoInput
        );
        if matches!(self, Self::Width) || active {
            values[2] = if band.is_multiple_of(2) { 0.2 } else { 0.75 };
        }
        if matches!(self, Self::Pan | Self::FullBand) || active {
            values[4] = if band.is_multiple_of(2) { 0.3 } else { 0.7 };
        }
        if matches!(self, Self::Gains) || active {
            values[0] = 0.8;
            values[1] = 0.78;
        }
        if active {
            // Keep the measured workload at 80% plain Recover on its 0..200% host range.
            values[3] = 0.4;
        }
        if matches!(self, Self::Solo) && band == 1 {
            values[5] = 1.0;
        }
        values
    }

    /// Returns normalized full-band Mid, Side, and Width, active only in the full-band case.
    /// Its bands are panned, so the stage measures the Mid/Side round trip of a panned sum.
    pub const fn full_band(self) -> [f64; 3] {
        if matches!(self, Self::FullBand) {
            [0.8, 0.78, 0.65]
        } else {
            [5.0 / 6.0, 5.0 / 6.0, 0.5]
        }
    }
}

/// Generates bounded, non-silent Mid and Side content without RNG state, files, or output feedback.
/// Binary scaling keeps the independently checked neutral path exact after the input is rounded to f32.
pub fn input_frame(index: usize, sample_rate: f64, channels: usize) -> [f32; 2] {
    let time = index as f64 / sample_rate;
    let mid = (TAU * 997.0 * time)
        .sin()
        .mul_add(0.125, (TAU * 71.0 * time).sin() * 0.0625);
    let side = (TAU * 6037.0 * time)
        .sin()
        .mul_add(0.0625, (TAU * 313.0 * time).cos() * 0.03125);
    if channels == 1 {
        [mid as f32; 2]
    } else {
        [(mid + side) as f32, (mid - side) as f32]
    }
}

/// Generates the eight-second loop of [`MUSIC_BARS`] at 120 beats per minute, repeated for longer requests.
/// Drums, a bass, wide chords, and a moving lead with an echo change every beat,
/// and the third bar drops to the chords and the lead, so level, spectrum, and stereo image all vary as in a mix.
fn music(sample_rate: f64, channels: usize, count: usize) -> Vec<[f32; 2]> {
    let smoothing = 1.0 - (-TAU * 5000.0 / sample_rate).exp();
    let mut random = 0x1c20_2601_u32;
    let mut low_noise = 0.0;
    (0..count)
        .map(|index| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = f64::from(random >> 8).mul_add(2.0 / 16_777_216.0, -1.0);
            low_noise = f64::mul_add(smoothing, white - low_noise, low_noise);
            let time = (index as f64 / sample_rate) % MUSIC_LOOP_SECONDS;
            let bar = MUSIC_BARS
                .get((time / BAR_SECONDS) as usize)
                .expect("time is within the loop");
            let bar_time = time % BAR_SECONDS;
            let mut stereo = [0.0; 2];
            if bar.has_rhythm {
                add_panned(&mut stereo, rhythm(bar, bar_time, white), 0.05);
            }
            let hat_time = bar_time % SIXTEENTH_SECONDS;
            let hat_step = (bar_time / SIXTEENTH_SECONDS) as usize;
            let hat_gain = if hat_step % 4 == 2 { 0.16 } else { 0.07 };
            let hat_pan = if hat_step.is_multiple_of(2) { -0.5 } else { 0.6 };
            add_panned(
                &mut stereo,
                (white - low_noise) * hat_gain * (-55.0 * hat_time).exp(),
                hat_pan,
            );
            for (note, frequency) in bar.chord.into_iter().enumerate() {
                let swell = (TAU * time / BAR_SECONDS).cos().mul_add(-0.3, 0.7);
                let pan = (note as f64).mul_add(0.3, 0.55);
                for (detune, side) in [(0.997, -1.0), (1.003, 1.0)] {
                    let voice = harmonics(frequency * detune, bar_time, 6, 1.4);
                    add_panned(&mut stereo, voice * swell * 0.035, pan.min(1.0) * side);
                }
            }
            let pan = 0.7 * (TAU * time * 3.0 / MUSIC_LOOP_SECONDS).sin();
            add_panned(&mut stereo, lead(time) * 0.14, pan);
            add_panned(&mut stereo, lead(time - 0.375) * 0.05, -pan);
            if channels == 1 {
                [stereo[0].midpoint(stereo[1]) as f32; 2]
            } else {
                stereo.map(|value| value as f32)
            }
        })
        .collect()
}

/// Returns the kick on every beat, the snare on the second and fourth one, and the bass between the kicks.
fn rhythm(bar: &MusicBar, bar_time: f64, noise: f64) -> f64 {
    let beat = (bar_time / BEAT_SECONDS) as usize;
    let beat_time = bar_time % BEAT_SECONDS;
    // The kick falls from about 150 to 48 Hz.
    let kick_phase = 48.0_f64.mul_add(beat_time, 100.0 / 35.0 * (1.0 - (-35.0 * beat_time).exp()));
    let kick = (TAU * kick_phase).sin() * (-8.0 * beat_time).exp() * 0.42;
    let snare = if beat.is_multiple_of(2) {
        0.0
    } else {
        (TAU * 190.0 * beat_time).sin().mul_add(0.16, noise * 0.2) * (-15.0 * beat_time).exp()
    };
    let bass_time = bar_time % (BEAT_SECONDS * 0.5);
    let bass_gain = if beat_time < BEAT_SECONDS * 0.5 { 0.05 } else { 0.16 };
    let bass = harmonics(bar.bass, bass_time, 8, 1.1) * (-5.0 * bass_time).exp() * bass_gain;
    kick + snare + bass
}

/// Returns the lead melody of eighth notes with vibrato, silent before the loop starts.
fn lead(time: f64) -> f64 {
    if time < 0.0 {
        return 0.0;
    }
    let note_seconds = BEAT_SECONDS * 0.5;
    let Some(frequency) = LEAD_NOTES.get((time / note_seconds) as usize % LEAD_NOTES.len()) else {
        return 0.0;
    };
    let note_time = time % note_seconds;
    let vibrato = (TAU * 5.5 * time).sin() * 0.0008;
    let attack = (note_time * 200.0).min(1.0);
    harmonics(*frequency, note_time + vibrato, 9, 1.2) * attack * (-3.5 * note_time).exp()
}

/// Sums a sine and its overtones, whose level falls with `rolloff` as an exponent of their order.
fn harmonics(frequency: f64, time: f64, count: u32, rolloff: f64) -> f64 {
    (1..=count)
        .map(f64::from)
        .map(|order| (TAU * frequency * order * time).sin() / order.powf(rolloff))
        .sum()
}

/// Adds a mono sample at a position from -1 for left to 1 for right, with constant power.
fn add_panned(stereo: &mut [f64; 2], sample: f64, pan: f64) {
    let angle = (pan + 1.0) * FRAC_PI_4;
    stereo[0] = sample.mul_add(angle.cos(), stereo[0]);
    stereo[1] = sample.mul_add(angle.sin(), stereo[1]);
}

/// Repeats an exponential fade of the source from 1e-30 to 1e-44 every two seconds.
/// Most of every fade lies below `f32::MIN_POSITIVE`, so processing it exercises subnormal arithmetic,
/// as a reverb or FIR tail does after its input stops.
fn decaying_tail(frames: Vec<[f32; 2]>, sample_rate: f64) -> Vec<[f32; 2]> {
    let period = (sample_rate * 2.0) as usize;
    frames
        .into_iter()
        .enumerate()
        .map(|(index, frame)| {
            let position = (index % period) as f64 / period as f64;
            let gain = 10.0_f64.powf(position.mul_add(-14.0, -30.0));
            frame.map(|sample| (f64::from(sample) * gain) as f32)
        })
        .collect()
}

#[cfg(test)]
mod signal_tests {
    #[test]
    fn moving_noise_is_repeatable_bounded_and_changes_stereo_balance() {
        let frames = super::SignalKind::MovingNoise.frames(48_000.0, 2, 384_000);
        assert_eq!(frames, super::SignalKind::MovingNoise.frames(48_000.0, 2, 384_000));
        assert!(
            frames
                .iter()
                .flatten()
                .all(|value| value.is_finite() && value.abs() < 1.0)
        );
        let balances: Vec<_> = frames
            .chunks_exact(12_000)
            .map(|chunk| {
                chunk.iter().fold(0.0_f64, |energy, frame| {
                    energy + f64::from(frame[0]).powi(2) - f64::from(frame[1]).powi(2)
                })
            })
            .collect();
        assert!(balances.iter().any(|value| *value > 0.01));
        assert!(balances.iter().any(|value| *value < -0.01));
        assert_ne!(frames.first(), frames.get(48_000));
        let mono = super::SignalKind::MovingNoise.frames(48_000.0, 1, 1000);
        assert!(mono.iter().all(|frame| frame[0].to_bits() == frame[1].to_bits()));
    }
}
