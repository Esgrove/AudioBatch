//! Locates the committed audio fixtures shared by the C++ and Rust test suites.
//!
//! The fixtures live in the `fixtures` directory at the repository root, shared with the C++ project.
//! The standard sine fixtures are one second 1 kHz tones with a peak amplitude of 0.5,
//! which reads -6.02 dBFS and -6.02 LUFS integrated, also for mono files measured as dual mono.
//! Separate fixtures exercise intersample peaks, split stereo channels, and Serato waveform colours.
//! This is the only place that knows where the fixtures are,
//! so moving them changes a single path.
//! It also locates the test VST3 that `cpp/test-plugin/` builds, lists the outputs that plugin must produce,
//! and holds the null test that compares a processed output against its expected file.

mod identity;
mod metadata;
mod null_test;

use std::io::Read as _;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

pub use identity::{check_identity_manifest, file_sha256, pcm_sha256};
pub use metadata::{
    MetadataBeatGridMarker, MetadataCue, MetadataFixture, MetadataLoop, MetadataOverview, MetadataOverviewSample,
    metadata_fixtures,
};
pub use null_test::{NullTestResult, null_test};

/// Peak level of the fixture tones, which have a peak amplitude of 0.5, in dBFS.
pub const FIXTURE_PEAK_DECIBELS: f64 = -6.0206;

/// Integrated loudness of a fixture tone, in LUFS.
/// A 1 kHz sine on both channels measures the same as its peak level, as in EBU Tech 3341.
pub const FIXTURE_LOUDNESS: f64 = FIXTURE_PEAK_DECIBELS;

/// File name of the intersample fixture, a quarter sample rate sine whose samples fall between its peaks.
///
/// Its sample peak, true peak, and loudness all differ, so a measurement reported in the wrong field fails.
pub const INTERSAMPLE_FIXTURE: &str = "intersample_stereo_44100_24.wav";

/// An unsigned 8-bit PCM tone, which normalization writes as 16-bit output in both applications.
pub const EIGHT_BIT_FIXTURE: &str = "sine_stereo_44100_8.wav";

/// Sample peak of the intersample fixture, in dBFS.
pub const INTERSAMPLE_PEAK_DECIBELS: f64 = -9.03;

/// True peak of the intersample fixture, in dBTP.
pub const INTERSAMPLE_TRUE_PEAK_DECIBELS: f64 = -5.92;

/// Integrated loudness of the intersample fixture, in LUFS, raised by the K-weighting at 11 kHz.
pub const INTERSAMPLE_LOUDNESS: f64 = -2.67;

/// File names of the Serato fixtures, a swelling tone with a synthetic rainbow Serato Overview tag.
/// Each file holds the same tag in another container Serato writes it to.
///
/// The MP3 and AIFF files hold it as a `GEOB` frame in an `ID3v2` tag,
/// and the FLAC file as a base64 `SERATO_OVERVIEW` Vorbis comment.
/// Its 240 overview slices form six bands of 40: red, yellow, green, cyan, blue, and magenta.
/// Each slice also has background cells and one reserved palette index, which colouring skips.
pub const SERATO_OVERVIEW_FIXTURES: [&str; 3] = [
    "serato_rainbow_stereo_44100_128k.mp3",
    "serato_rainbow_stereo_44100_16.aif",
    "serato_rainbow_stereo_44100_16.flac",
];

/// Number of slices in the Serato Overview of the Serato fixtures.
pub const SERATO_OVERVIEW_SLICES: usize = 240;

/// Colours of the bands in the Serato Overview of the Serato fixtures, as `0xRRGGBB` values.
pub const SERATO_OVERVIEW_BANDS: [u32; 6] = [0xFF_0000, 0xFF_FF00, 0x00_FF00, 0x00_FFFF, 0x00_00FF, 0xFF_00FF];

/// File name of the AAC tone, whose priming and padding only the MP4 edit list records.
pub const AAC_FIXTURE: &str = "sine_stereo_44100_aac.m4a";

/// File name of the MP3 tone without the Xing frame, so no header states its delay or its length.
pub const NO_XING_MP3_FIXTURE: &str = "sine_stereo_44100_192k_no_xing.mp3";

/// Decoded length of the MP3 tone without the Xing frame:
/// its 40 frames of 1152 samples without the 529 samples of decoder delay, as both applications decode it.
pub const NO_XING_MP3_LENGTH: u64 = 40 * 1152 - 529;

/// File name of the stereo fixture with a 1 kHz tone at half scale on the left
/// and a 440 Hz tone at quarter scale on the right, so both its mid and its side signal carry audio.
pub const STEREO_SPLIT_FIXTURE: &str = "stereo_split_44100_16.wav";

/// Name of the variable that points the tests to the `AudioBatch Test MS` VST3 bundle.
pub const TEST_PLUGIN_VARIABLE: &str = "AUDIOBATCH_TEST_VST3";

/// Allowed level difference for lossless fixtures, in dB or LU.
pub const LOSSLESS_TOLERANCE: f64 = 0.05;

/// Allowed level difference for lossy fixtures, in dB or LU.
pub const LOSSY_TOLERANCE: f64 = 0.5;

/// The expected outputs of the `AudioBatch Test MS` plugin.
///
/// The width and the gain are the plain parameter values, each on a 0 to 2 range, and the latency is in samples.
/// The last case delays the output, so it only cancels when the host compensates the latency and renders the tail.
pub const PLUGIN_EXPECTATIONS: [PluginExpectation; 5] = [
    PluginExpectation {
        source: STEREO_SPLIT_FIXTURE,
        gain: 0.5,
        width: 0.5,
        latency: 0,
        expected: "ms_gain_0.5_width_0.5_stereo_split_44100_16.wav",
    },
    PluginExpectation {
        source: STEREO_SPLIT_FIXTURE,
        gain: 1.0,
        width: 0.0,
        latency: 0,
        expected: "ms_gain_1_width_0_stereo_split_44100_16.wav",
    },
    PluginExpectation {
        source: STEREO_SPLIT_FIXTURE,
        gain: 1.0,
        width: 2.0,
        latency: 0,
        expected: "ms_gain_1_width_2_stereo_split_44100_16.wav",
    },
    PluginExpectation {
        source: "sine_mono_44100_16.wav",
        gain: 0.5,
        width: 1.0,
        latency: 0,
        expected: "ms_gain_0.5_width_1_sine_mono_44100_16.wav",
    },
    PluginExpectation {
        source: STEREO_SPLIT_FIXTURE,
        gain: 0.5,
        width: 0.5,
        latency: 256,
        expected: "ms_gain_0.5_width_0.5_latency_256_stereo_split_44100_16.wav",
    },
];

/// The tone fixtures and what analysis should report for them.
///
/// MP3 and AAC files report the fixed default of 16 bits, since the formats store no source bit depth.
pub const TONE_FIXTURES: [ToneFixture; 19] = [
    tone("sine_stereo_44100_16.wav", 2, 44_100, 16, false),
    tone("sine_stereo_48000_24.wav", 2, 48_000, 24, false),
    tone("sine_mono_44100_16.wav", 1, 44_100, 16, false),
    tone("sine_mono_48000_24.wav", 1, 48_000, 24, false),
    tone("sine_stereo_44100_32f.wav", 2, 44_100, 32, false),
    tone("sine_stereo_96000_16.wav", 2, 96_000, 16, false),
    tone("sine_mono_24000_16.wav", 1, 24_000, 16, false),
    tone("sine_stereo_44100_16.aif", 2, 44_100, 16, false),
    tone("sine_mono_48000_24.aif", 1, 48_000, 24, false),
    tone("sine_stereo_44100_16.flac", 2, 44_100, 16, false),
    tone("sine_stereo_48000_24.flac", 2, 48_000, 24, false),
    tone("sine_stereo_44100_320k.mp3", 2, 44_100, 16, true),
    tone("sine_joint_stereo_44100_192k.mp3", 2, 44_100, 16, true),
    tone("sine_mono_44100_128k.mp3", 1, 44_100, 16, true),
    tone(NO_XING_MP3_FIXTURE, 2, 44_100, 16, true).with_length(NO_XING_MP3_LENGTH),
    // Below 32 kHz, a frame holds 576 samples.
    tone("sine_stereo_22050_64k.mp3", 2, 22_050, 16, true).with_length(41 * 576 - 47 - 990),
    tone("sine_stereo_22050_64k_no_xing.mp3", 2, 22_050, 16, true).with_length(41 * 576 - 529),
    tone("sine_mono_11025_32k.mp3", 1, 11_025, 16, true).with_length(22 * 576 - 47 - 1071),
    tone(AAC_FIXTURE, 2, 44_100, 16, true),
];

/// One output the `AudioBatch Test MS` plugin in `cpp/test-plugin/` must produce, computed by `plugin_expected.py`.
///
/// Both applications compare their processed output against these files sample by sample,
/// so they agree with each other through the shared files.
#[derive(Debug, Clone, Copy)]
pub struct PluginExpectation {
    /// File name of the source fixture.
    pub source: &'static str,
    /// Linear gain parameter value.
    pub gain: f32,
    /// Stereo width parameter value.
    pub width: f32,
    /// Latency parameter value in samples, which a host must compensate to produce the expected output.
    pub latency: u32,
    /// File name of the expected output inside `fixtures/plugin_expected`.
    pub expected: &'static str,
}

/// Expected properties of one fixture tone.
#[derive(Debug, Clone, Copy)]
pub struct ToneFixture {
    /// File name inside the fixtures directory.
    pub file_name: &'static str,
    /// Number of channels.
    pub channels: u32,
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Expected source bit depth.
    pub bits_per_sample: u32,
    /// True for lossy formats, which get a wider level tolerance.
    pub lossy: bool,
    /// Decoded length in frames, which is one second at the sample rate for most files.
    ///
    /// The LAME tags of the tones below 32 kHz state more, and an MP3 file without a tag keeps its padding.
    pub length: u64,
}

impl PluginExpectation {
    /// Returns the absolute path of the source fixture.
    #[must_use]
    pub fn source_path(&self) -> PathBuf {
        fixture(self.source)
    }

    /// Returns the absolute path of the expected output.
    #[must_use]
    pub fn expected_path(&self) -> PathBuf {
        fixtures_directory().join("plugin_expected").join(self.expected)
    }
}

impl ToneFixture {
    /// Replaces the decoded length of one second.
    const fn with_length(mut self, length: u64) -> Self {
        self.length = length;
        self
    }

    /// Returns the allowed level difference for this fixture.
    #[must_use]
    pub const fn tolerance(&self) -> f64 {
        if self.lossy {
            LOSSY_TOLERANCE
        } else {
            LOSSLESS_TOLERANCE
        }
    }

    /// Returns the absolute path of this fixture.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        fixture(self.file_name)
    }
}

/// Returns the absolute path of the fixtures directory.
#[must_use]
pub fn fixtures_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// Returns the absolute path of `tests/gui_controls.json`,
/// the main-window controls that both GUIs expose with the same id, role, and label.
#[must_use]
pub fn gui_controls_manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/gui_controls.json")
}

/// Returns the absolute path of the fixture with the given file name.
#[must_use]
pub fn fixture(name: &str) -> PathBuf {
    fixtures_directory().join(name)
}

/// Returns the audio files of a fixture directory, sorted by name, skipping Git LFS pointers.
///
/// A clone without `git lfs pull` holds small text pointers instead of the audio,
/// so those files are left out and the caller can treat the collection as missing.
#[must_use]
pub fn audio_files_in(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file() && is_audio_file(path) && !is_lfs_pointer(path))
        .collect();
    files.sort();
    files
}

/// Returns the committed audio fixtures in the root of the fixtures directory, sorted by name.
#[must_use]
pub fn fixture_files() -> Vec<PathBuf> {
    audio_files_in(&fixtures_directory())
}

/// Returns the audio files of `fixtures/normalization`, or an empty list when Git LFS has not downloaded them.
#[must_use]
pub fn normalization_files() -> Vec<PathBuf> {
    audio_files_in(&fixtures_directory().join("normalization"))
}

/// Returns the directory that `fixtures/benchmark/generate.py` writes the benchmark files into.
#[must_use]
pub fn benchmark_directory() -> PathBuf {
    fixtures_directory().join("benchmark/output")
}

/// Returns the generated benchmark file with the given name, or `None` when it has not been generated.
#[must_use]
pub fn benchmark_file(name: &str) -> Option<PathBuf> {
    let path = benchmark_directory().join(name);
    path.is_file().then_some(path)
}

/// Returns the `AudioBatch Test MS` VST3 bundle that `cargo xtask build-test-plugin` builds,
/// or `None` when it is missing.
///
/// The `AUDIOBATCH_TEST_VST3` variable overrides the default location in `build/test-plugin-release`.
/// The bundle is built with `CMake` from the JUCE submodule, so a plain `cargo test` may not have it.
#[must_use]
pub fn test_plugin_bundle() -> Option<PathBuf> {
    let bundle = std::env::var_os(TEST_PLUGIN_VARIABLE).map_or_else(
        || {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../build/test-plugin-release/test-plugin/AudioBatchTestPlugin_artefacts/Release/VST3/AudioBatch Test MS.vst3")
        },
        PathBuf::from,
    );
    bundle.is_dir().then_some(bundle)
}

/// Copies a fixture into the given temporary directory, optionally under a new name, and returns the copy.
/// Tests that modify files work on copies so the committed fixtures never change.
///
/// # Panics
///
/// Panics when the fixture cannot be copied, which fails the calling test.
#[must_use]
pub fn copy_fixture(directory: &TempDir, name: &str, copy_name: Option<&str>) -> PathBuf {
    let destination = directory.path().join(copy_name.unwrap_or(name));
    std::fs::copy(fixture(name), &destination).expect("Failed to copy fixture");
    destination
}

/// Writes short stereo floating-point PCM, retaining NaN and infinity for source rejection tests.
///
/// # Panics
///
/// Panics if the temporary file cannot be written.
pub fn write_nonfinite_wav(path: &Path, channel: usize, value: f32) {
    let mut payload = Vec::new();
    for frame in 0..4410 {
        for current in 0..2 {
            let sample = if frame == 20 && current == channel {
                value
            } else {
                0.25_f32
            };
            payload.extend_from_slice(&sample.to_le_bytes());
        }
    }
    let size = u32::try_from(payload.len()).expect("short test audio");
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(size + 36).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&3_u16.to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&44_100_u32.to_le_bytes());
    bytes.extend_from_slice(&(44_100_u32 * 8).to_le_bytes());
    bytes.extend_from_slice(&8_u16.to_le_bytes());
    bytes.extend_from_slice(&32_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(&payload);
    std::fs::write(path, bytes).expect("temporary float WAV");
}

/// Returns true for the file extension of a committed audio fixture, including the Ogg track information case.
fn is_audio_file(path: &Path) -> bool {
    const EXTENSIONS: [&str; 10] = ["aif", "aifc", "aiff", "bwf", "flac", "m4a", "mp3", "ogg", "wav", "mp4"];
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Returns true when the file is a Git LFS pointer instead of the audio it stands for.
fn is_lfs_pointer(path: &Path) -> bool {
    const POINTER_PREFIX: &[u8] = b"version https://git-lfs";
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut start = Vec::with_capacity(POINTER_PREFIX.len());
    file.take(POINTER_PREFIX.len() as u64)
        .read_to_end(&mut start)
        .is_ok_and(|_| start == POINTER_PREFIX)
}

/// Builds a tone fixture entry for the constant table.
const fn tone(
    file_name: &'static str,
    channels: u32,
    sample_rate: u32,
    bits_per_sample: u32,
    lossy: bool,
) -> ToneFixture {
    ToneFixture {
        file_name,
        channels,
        sample_rate,
        bits_per_sample,
        lossy,
        length: sample_rate as u64,
    }
}

#[cfg(test)]
mod test_fixture_paths {
    use super::*;

    #[test]
    fn fixtures_directory_exists() {
        assert!(fixtures_directory().is_dir(), "{}", fixtures_directory().display());
    }

    #[test]
    fn every_named_fixture_exists() {
        for tone in TONE_FIXTURES {
            assert!(tone.path().is_file(), "Missing fixture {}", tone.file_name);
        }
        for name in SERATO_OVERVIEW_FIXTURES {
            assert!(fixture(name).is_file(), "Missing fixture {name}");
        }
        assert!(fixture(INTERSAMPLE_FIXTURE).is_file());
        for expectation in PLUGIN_EXPECTATIONS {
            assert!(
                expectation.source_path().is_file(),
                "Missing fixture {}",
                expectation.source
            );
            assert!(
                expectation.expected_path().is_file(),
                "Missing fixture {}",
                expectation.expected
            );
        }
    }

    #[test]
    fn lossy_fixtures_get_the_wider_tolerance() {
        let lossy = TONE_FIXTURES.iter().find(|tone| tone.lossy).expect("lossy fixture");
        let lossless = TONE_FIXTURES.iter().find(|tone| !tone.lossy).expect("lossless fixture");
        assert!(lossy.tolerance() > lossless.tolerance());
    }
}
