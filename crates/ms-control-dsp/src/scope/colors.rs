//! The level, frequency, and phase colors of the scope, as red, green, and blue in linear light.

use std::sync::LazyLock;

use plugin_shared_dsp::{CrossoverSlope, LinkwitzRileySplitter, SplitCoefficients};
use serde::{Deserialize, Serialize};

use super::exponential_weight;
use super::moments::ChannelMoments;

/// Number of bands of the frequency colors: low, mid, and high.
pub const SCOPE_BAND_COUNT: usize = 3;
/// Alert color of the dark theme in linear light, `#DD8B65`, for settings without a theme.
pub const DEFAULT_ALERT_COLOR: [f32; 3] = [0.723_055_1, 0.258_182_88, 0.130_136_5];

/// Crossovers between the low, mid, and high bands of the frequency colors in hertz.
const BAND_CROSSOVERS: [f32; SCOPE_BAND_COUNT - 1] = [250.0, 4000.0];
/// Frequencies in hertz whose palette colors the low, mid, and high bands start from.
const BAND_COLOR_FREQUENCIES: [f32; SCOPE_BAND_COUNT] = [50.0, 1000.0, 8000.0];
/// Time constant of the short-term correlation behind the phase colors in seconds.
const CORRELATION_SECONDS: f64 = 0.01;
/// Level from which a sample has the alert color in dBFS.
const ALERT_DECIBELS: f32 = -1.0;
/// Color of in-phase content, a light blue.
const IN_PHASE_COLOR: [f32; 3] = [0.1, 0.45, 1.0];
/// Color of anti-phase content, a warm red.
const ANTI_PHASE_COLOR: [f32; 3] = [1.0, 0.07, 0.1];
/// Channel value of an encoded color up to which the sRGB transfer curve is linear.
const SRGB_LINEAR_LIMIT: f32 = 0.040_45;

/// The frequency palette from the bass to the highs, with its colors encoded as sRGB.
///
/// The bass is red, the low mids yellow, 1 kHz green, the presence range cyan, the highs blue,
/// and the air band violet towards magenta.
const FREQUENCY_STOPS: [PaletteStop; 11] = [
    PaletteStop::new(20.0, [1.0, 0.06, 0.04]),
    PaletteStop::new(50.0, [1.0, 0.1, 0.04]),
    PaletteStop::new(75.0, [1.0, 0.6, 0.05]),
    PaletteStop::new(150.0, [1.0, 0.92, 0.1]),
    PaletteStop::new(400.0, [0.92, 1.0, 0.1]),
    PaletteStop::new(1000.0, [0.2, 1.0, 0.15]),
    PaletteStop::new(2500.0, [0.1, 1.0, 0.7]),
    PaletteStop::new(4000.0, [0.1, 0.9, 1.0]),
    PaletteStop::new(8000.0, [0.2, 0.45, 1.0]),
    PaletteStop::new(13_000.0, [0.6, 0.3, 1.0]),
    PaletteStop::new(20_000.0, [0.95, 0.3, 1.0]),
];

/// The level palette from quiet to loud in dBFS, with its colors encoded as sRGB.
///
/// It runs from dark blue through cyan, green, and yellow to amber, which leaves orange and red to the alert color.
/// Most of its colors lie from -36 to -6 dBFS, where music has most of its samples.
const LEVEL_STOPS: [PaletteStop; 7] = [
    PaletteStop::new(-60.0, [0.08, 0.1, 0.35]),
    PaletteStop::new(-45.0, [0.1, 0.25, 0.8]),
    PaletteStop::new(-33.0, [0.05, 0.6, 1.0]),
    PaletteStop::new(-24.0, [0.05, 0.9, 0.75]),
    PaletteStop::new(-16.0, [0.35, 1.0, 0.25]),
    PaletteStop::new(-9.0, [1.0, 0.9, 0.1]),
    PaletteStop::new(-3.0, [1.0, 0.72, 0.08]),
];

/// The frequency palette with the logarithms of its frequencies and its colors in linear light,
/// because every analyzed bin looks its color up.
static LINEAR_FREQUENCY_STOPS: LazyLock<[PaletteStop; FREQUENCY_STOPS.len()]> = LazyLock::new(|| {
    FREQUENCY_STOPS.map(|stop| PaletteStop {
        place: stop.place.ln(),
        color: linear_from_srgb(stop.color),
    })
});

/// The level palette with its colors in linear light, because every sample looks its color up.
static LINEAR_LEVEL_STOPS: LazyLock<[PaletteStop; LEVEL_STOPS.len()]> = LazyLock::new(|| {
    LEVEL_STOPS.map(|stop| PaletteStop {
        color: linear_from_srgb(stop.color),
        ..stop
    })
});

/// One stereo sample to draw, before the projection and the gain.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColoredSample {
    /// Color in linear light.
    pub color: [f32; 3],
    /// Left and right samples.
    pub sample: [f32; 2],
}

/// Colors the samples of the sample displays with the selected scheme.
///
/// The level and phase colors keep a sample as it is.
/// The frequency colors replace it with its low, mid, and high parts, which add to white where they coincide.
/// The state advances once per sample, so the colors do not depend on how the signal is split into blocks.
pub struct ScopeColoring {
    /// Moments behind the short-term correlation of the phase colors.
    moments: ChannelMoments,
    /// Band splits of the left and right channels.
    splitters: [LinkwitzRileySplitter<{ SCOPE_BAND_COUNT - 1 }>; 2],
    /// Coefficients of both band splits.
    coefficients: SplitCoefficients<{ SCOPE_BAND_COUNT - 1 }>,
    /// Colors of the low, mid, and high bands.
    band_colors: [[f32; 3]; SCOPE_BAND_COUNT],
    /// Linear light of the alert color of the level colors.
    alert_color: [f32; 3],
    /// Storage of the samples that the latest call returned.
    samples: [ColoredSample; SCOPE_BAND_COUNT],
    /// The selected scheme.
    colors: ScopeColors,
    /// Weight of one new sample in the moments.
    moment_weight: f64,
}

/// A color of a palette at a place on its axis.
#[derive(Clone, Copy)]
struct PaletteStop {
    /// Place on the axis, a level in dBFS, or a frequency in hertz or as its natural logarithm.
    place: f32,
    /// Color, either encoded or in linear light.
    color: [f32; 3],
}

/// The signal property that colors the particles.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ScopeColors {
    /// From blue for quiet through green to amber for loud content, with an alert color near full scale.
    #[default]
    Level,
    /// From red for the bass to violet for the highs.
    Frequency,
    /// From blue for in-phase to red for anti-phase content.
    Phase,
}

impl ScopeColoring {
    /// Starts with a scheme and no signal, at a positive sample rate in hertz.
    #[must_use]
    pub fn new(sample_rate: f64, colors: ScopeColors) -> Self {
        Self {
            moments: ChannelMoments::default(),
            splitters: [LinkwitzRileySplitter::new(), LinkwitzRileySplitter::new()],
            coefficients: SplitCoefficients::design(BAND_CROSSOVERS, sample_rate as f32, CrossoverSlope::Decibels24),
            band_colors: band_colors(),
            alert_color: DEFAULT_ALERT_COLOR,
            samples: [ColoredSample::default(); SCOPE_BAND_COUNT],
            colors,
            moment_weight: exponential_weight(sample_rate, CORRELATION_SECONDS),
        }
    }

    /// Sets the color of the loudest samples in linear light, which an editor takes from its theme.
    pub const fn set_alert_color(&mut self, color: [f32; 3]) {
        self.alert_color = color;
    }

    /// Advances the scheme by one stereo sample and returns what to draw for it:
    /// the sample in its level or phase color, or its low, mid, and high parts, in that order, in their band colors.
    ///
    /// A sample that is not finite returns nothing and changes no state.
    /// Without a correlation, as for a single channel, the phase color is the one halfway between its ends.
    pub fn process(&mut self, sample: [f32; 2]) -> &[ColoredSample] {
        if !sample.iter().all(|value| value.is_finite()) {
            return &[];
        }
        let color = match self.colors {
            // The louder channel sets the level.
            ScopeColors::Level => {
                let [left, right] = sample.map(f32::abs);
                level_color(left.max(right), self.alert_color)
            }
            ScopeColors::Phase => {
                self.moments.accumulate(sample, self.moment_weight);
                phase_color(self.moments.correlation().unwrap_or(0.0))
            }
            ScopeColors::Frequency => {
                self.split(sample);
                return &self.samples;
            }
        };
        let [first, ..] = &mut self.samples;
        *first = ColoredSample { color, sample };
        std::slice::from_ref(first)
    }

    /// Splits a sample into its colored bands.
    fn split(&mut self, sample: [f32; 2]) {
        let [left_splitter, right_splitter] = &mut self.splitters;
        let [left, right] = sample.map(f64::from);
        let left = left_splitter.process(left, &self.coefficients);
        let right = right_splitter.process(right, &self.coefficients);
        let ([left_low, left_mid], [right_low, right_mid]) = (left.lower, right.lower);
        let bands = [
            [left_low, right_low],
            [left_mid, right_mid],
            [left.highest, right.highest],
        ];
        for ((slot, band), color) in self.samples.iter_mut().zip(bands).zip(self.band_colors) {
            *slot = ColoredSample {
                color,
                sample: band.map(|value| value as f32),
            };
        }
    }
}

impl PaletteStop {
    /// Places a color on an axis.
    const fn new(place: f32, color: [f32; 3]) -> Self {
        Self { place, color }
    }
}

impl ScopeColors {
    /// Every scheme in the order in which an editor offers them.
    pub const ALL: [Self; 3] = [Self::Level, Self::Frequency, Self::Phase];

    /// Returns how many particles a sample draws at least, one for each band that the scheme splits it into.
    #[must_use]
    pub const fn band_count(self) -> usize {
        match self {
            Self::Level | Self::Phase => 1,
            Self::Frequency => SCOPE_BAND_COUNT,
        }
    }
}

/// Returns the palette color of a frequency in hertz, interpolated in linear light on the logarithmic axis.
/// A frequency outside the palette takes the color of the nearer end.
#[must_use]
pub fn frequency_color(frequency: f32) -> [f32; 3] {
    palette_color(&LINEAR_FREQUENCY_STOPS, frequency.ln())
}

/// Returns the level color of a linear amplitude:
/// from blue through green to amber as the level rises in decibels, and the alert color near full scale.
#[must_use]
pub fn level_color(amplitude: f32, alert_color: [f32; 3]) -> [f32; 3] {
    let decibels = 20.0 * amplitude.log10();
    if decibels >= ALERT_DECIBELS {
        alert_color
    } else {
        palette_color(&LINEAR_LEVEL_STOPS, decibels)
    }
}

/// Returns the phase color of a coherence between the channels.
///
/// It runs from blue for in-phase content at 1, through a mix, to red for anti-phase content at -1.
/// A coherence outside that range takes the color of the nearer end.
#[must_use]
pub fn phase_color(coherence: f32) -> [f32; 3] {
    mix(
        IN_PHASE_COLOR,
        ANTI_PHASE_COLOR,
        ((1.0 - coherence) * 0.5).clamp(0.0, 1.0),
    )
}

/// Decodes a color with sRGB channels from 0 to 1, such as that of a theme, into linear light.
#[must_use]
pub fn linear_from_srgb(color: [f32; 3]) -> [f32; 3] {
    color.map(|value| {
        if value <= SRGB_LINEAR_LIMIT {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// Returns the colors of the bands: their palette colors with each channel divided by its sum over the bands,
/// so equal amounts of the bands add to white.
fn band_colors() -> [[f32; 3]; SCOPE_BAND_COUNT] {
    let mut colors = BAND_COLOR_FREQUENCIES.map(frequency_color);
    let mut sum = [0.0; 3];
    for color in &colors {
        for (sum, channel) in sum.iter_mut().zip(color) {
            *sum += channel;
        }
    }
    for color in &mut colors {
        for (channel, sum) in color.iter_mut().zip(sum) {
            *channel /= sum;
        }
    }
    colors
}

/// Returns the color of a palette in linear light at a place on its axis.
/// A place outside the palette takes the color of the nearer end, and one that is not a number the first color.
fn palette_color<const COUNT: usize>(stops: &[PaletteStop; COUNT], place: f32) -> [f32; 3] {
    let mut lower = stops[0];
    if place.is_nan() || place <= lower.place {
        return lower.color;
    }
    for &upper in stops {
        if place <= upper.place {
            return mix(
                lower.color,
                upper.color,
                (place - lower.place) / (upper.place - lower.place),
            );
        }
        lower = upper;
    }
    lower.color
}

/// Interpolates between two colors by a share from 0 to 1.
fn mix(from: [f32; 3], towards: [f32; 3], share: f32) -> [f32; 3] {
    let [red, green, blue] = from;
    let [towards_red, towards_green, towards_blue] = towards;
    [
        (towards_red - red).mul_add(share, red),
        (towards_green - green).mul_add(share, green),
        (towards_blue - blue).mul_add(share, blue),
    ]
}
