//! Regression snapshots of our loudness meter, peak measurements, and normalization output.
//!
//! The level tests elsewhere check values within decibel tolerances, which a change in the last bit passes.
//! These tests record every value with its exact bits in a small text file per input in `tests/golden/`,
//! as `f32::to_bits` or `f64::to_bits` hex next to the decimal value for reading,
//! and fail when any value differs, printing the old and the new line.
//! Windows x86-64 uses overrides in `tests/golden/windows-x86_64/` only where platform math differs.
//! macOS AAC measurement snapshots use the native reconstruction independently verified against Core Audio and C++.
//! Core Audio rounds the last bits of that reconstruction in one of two ways,
//! depending on the stack alignment of its caller, which differs between threads and builds,
//! so a native AAC override may hold an alternate exact snapshot after `ALTERNATE_SEPARATOR`.
//! Every snapshot still matches exactly, and `test_alternate_snapshots` bounds how far the alternates may differ.
//! These are measurement regressions, not implementation-specific expected PCM or a relaxed parity oracle.
//! All other outputs use the shared snapshots, and input identities remain shared on every platform.
//! Running the tests with `UPDATE_GOLDEN=1` updates snapshots.
//! On Windows it writes only differing overrides, preserves shared snapshots, and removes redundant overrides.
//! Regenerate only after validating an intentional numerical change with differential, displayed-value,
//! normalization, and parity checks.
//! The inputs are the committed fixtures, the Git LFS fixtures in `fixtures/normalization` when present,
//! and in-memory signals at every rate where the true peak oversampling changes.

use std::fmt::Write as _;
use std::fs;
use std::hash::Hasher as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::cache::serialize_history;
use crate::meter::{BlockMeter, MeterOutput};
use crate::record::AnalysisRecord;
use crate::signals::SignalKind;

/// Environment variable that rewrites the golden files instead of comparing against them.
pub const UPDATE_VARIABLE: &str = "UPDATE_GOLDEN";

/// Directory of the macOS native AAC overrides, the only snapshots that may hold alternates.
const NATIVE_AAC_DIRECTORY: &str = "macos-native-aac";

/// Line that separates the exact alternate snapshots of one native AAC input.
const ALTERNATE_SEPARATOR: &str = "--- alternate Core Audio rounding ---\n";

/// Only targets with independently validated numerical baselines may select overrides.
const PLATFORM_DIRECTORY: Option<&str> = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("windows-x86_64")
} else {
    None
};

/// Parameters of one diagnostic signal, preserving the corpus order and exact duration.
pub struct DiagnosticSignal {
    /// Generated waveform family.
    pub kind: SignalKind,
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Number of generated channels.
    pub channels: usize,
    /// Signal duration in seconds.
    pub seconds: f64,
}

/// Builds the text of one golden file, a line per value.
#[derive(Default)]
pub struct GoldenText {
    text: String,
}

/// Stable 64-bit FNV-1a hash, the same on every platform and Rust version, unlike the standard hasher.
struct Fnv1a(u64);

impl GoldenText {
    /// Returns the text built so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Adds a 64-bit float with its exact bits.
    pub fn float(&mut self, name: &str, value: f64) {
        let _ = writeln!(self.text, "{name} = {value:?} [{:016x}]", value.to_bits());
    }

    /// Adds a 32-bit float with its exact bits.
    pub fn float32(&mut self, name: &str, value: f32) {
        let _ = writeln!(self.text, "{name} = {value:?} [{:08x}]", value.to_bits());
    }

    /// Adds any value through its debug format.
    pub fn value(&mut self, name: &str, value: impl std::fmt::Debug) {
        let _ = writeln!(self.text, "{name} = {value:?}");
    }

    /// Adds the length and a stable hash of a byte blob.
    pub fn blob(&mut self, name: &str, bytes: &[u8]) {
        let _ = writeln!(self.text, "{name} = {} bytes [{:016x}]", bytes.len(), hash(bytes));
    }

    /// Adds every value of a series of 32-bit floats with their exact bits, eight per line.
    pub fn series(&mut self, name: &str, values: &[f32]) {
        let _ = writeln!(self.text, "{name}.len = {}", values.len());
        for (line, chunk) in values.chunks(8).enumerate() {
            let bits: Vec<String> = chunk.iter().map(|value| format!("{:08x}", value.to_bits())).collect();
            let _ = writeln!(self.text, "{name}[{}] = {}", line * 8, bits.join(" "));
        }
    }

    /// Adds every field the measurement fills in an analysis record, including the cache blobs.
    pub fn record(&mut self, record: &AnalysisRecord) {
        self.value("status", record.status);
        self.value("error", record.error);
        self.value("error_message", &record.error_message);
        self.value("format_name", &record.format_name);
        self.value("sample_rate", record.sample_rate);
        self.value("channels", record.channels);
        self.value("bits_per_sample", record.bits_per_sample);
        self.value("length_in_samples", record.length_in_samples);
        self.float("duration_seconds", record.duration_seconds);
        self.float32("peak_left", record.peak_left);
        self.float32("peak_right", record.peak_right);
        self.float32("overall_peak", record.overall_peak);
        self.float("true_peak_left", record.true_peak_left);
        self.float("true_peak_right", record.true_peak_right);
        self.float("overall_true_peak", record.overall_true_peak);
        self.float("integrated_lufs", record.integrated_lufs);
        self.float("max_short_term_lufs", record.max_short_term_lufs);
        if let Some(history) = &record.short_term_loudness {
            self.value("history.samples_per_point", history.samples_per_point);
            self.blob("history.blob", &serialize_history(history, record).unwrap_or_default());
            self.series("history", &history.values);
        }
        if let Some(waveform) = &record.waveform {
            self.blob("waveform.blob", &waveform.to_bytes());
        }
    }

    /// Adds every value the block meter measured.
    pub fn meter(&mut self, output: &MeterOutput) {
        for (channel, value) in output.min_samples.iter().enumerate() {
            self.float32(&format!("min_sample[{channel}]"), *value);
        }
        for (channel, value) in output.max_samples.iter().enumerate() {
            self.float32(&format!("max_sample[{channel}]"), *value);
        }
        for (channel, value) in output.true_peaks.iter().enumerate() {
            self.float(&format!("true_peak[{channel}]"), *value);
        }
        self.float("integrated_lufs", output.integrated_lufs);
        self.float("max_short_term_lufs", output.max_short_term_lufs);
        self.value("samples_per_point", output.samples_per_point);
        self.blob("waveform.blob", &output.waveform.to_bytes());
        self.series("history", &output.history);
    }

    /// Compares the text against the golden file of the name, or rewrites it when `UPDATE_GOLDEN` is set.
    /// Returns a description of the differences, or `None` when the file matches.
    pub fn check(&self, name: &str) -> Option<String> {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        let platform = if cfg!(target_os = "macos")
            && (name == "fixtures/sine_stereo_44100_aac.m4a"
                || name == "normalization/m4a_stereo_44100_aac_256k_tagged_20s.m4a")
        {
            Some(NATIVE_AAC_DIRECTORY)
        } else {
            PLATFORM_DIRECTORY
        };
        let path = golden_path(&directory, name, platform);
        let expected = read_golden(&path);
        let alternates = platform == Some(NATIVE_AAC_DIRECTORY);
        if std::env::var_os(UPDATE_VARIABLE).is_some() {
            if !(alternates
                && expected
                    .as_deref()
                    .is_some_and(|expected| matches_alternate(expected, &self.text)))
            {
                write_golden(&directory, name, platform, &self.text);
            }
            return None;
        }
        let Some(expected) = expected else {
            return Some(format!(
                "{name}: no golden file at {}, run with {UPDATE_VARIABLE}=1 to create it",
                path.display()
            ));
        };
        if alternates && matches_alternate(&expected, &self.text) {
            return None;
        }
        let primary = expected.split(ALTERNATE_SEPARATOR).next().unwrap_or_default();
        difference(name, if alternates { primary } else { &expected }, &self.text)
    }
}

impl Fnv1a {
    /// Starts a hash with the FNV offset basis.
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl std::hash::Hasher for Fnv1a {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Returns the stable hash of a byte blob.
pub fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = Fnv1a::new();
    hasher.write(bytes);
    hasher.finish()
}

/// Measures planar samples with the block meter in chunks of `chunk_frames`, failing the test on a meter error.
pub fn measure_signal(planes: &[Vec<f32>], sample_rate: u32, chunk_frames: usize) -> MeterOutput {
    let frames = planes.first().map_or(0, Vec::len);
    let mut meter =
        BlockMeter::new(planes.len() as u32, sample_rate, Some(frames as u64)).expect("meter accepts the stream");
    let mut offset = 0;
    while offset < frames {
        let end = (offset + chunk_frames.max(1)).min(frames);
        let chunk: Vec<&[f32]> = planes.iter().map(|plane| &plane[offset..end]).collect();
        meter.push(&chunk);
        offset = end;
    }
    meter.finish(frames as u64)
}

/// Fails the test with every collected difference.
pub fn assert_no_differences(differences: &[String]) {
    assert!(
        differences.is_empty(),
        "{} golden files differ, rerun with {UPDATE_VARIABLE}=1 only if the change is intended:\n{}",
        differences.len(),
        differences.join("\n")
    );
}

/// Writes an opt-in numerical report separately from all regression snapshots.
///
/// # Panics
///
/// Panics if compiler information cannot be read or the diagnostic directory cannot be written.
pub fn write_diagnostic_report(name: &str, text: &GoldenText) {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = workspace.join(
        std::env::var_os("AUDIOBATCH_DIAGNOSTICS_DIR")
            .map_or_else(|| PathBuf::from("target/numerical-diagnostics"), PathBuf::from),
    );
    fs::create_dir_all(&directory).expect("creates the numerical diagnostic directory");
    let compiler = Command::new("rustc")
        .args(["--version", "--verbose"])
        .output()
        .expect("reads compiler version");
    assert!(compiler.status.success(), "compiler version command failed");
    let mut report = String::new();
    let _ = writeln!(report, "os = {}", std::env::consts::OS);
    let _ = writeln!(report, "architecture = {}", std::env::consts::ARCH);
    let _ = writeln!(report, "debug_assertions = {}", cfg!(debug_assertions));
    let _ = writeln!(report, "rustflags = {:?}", std::env::var_os("RUSTFLAGS"));
    let _ = writeln!(report, "compiled_avx2 = {}", cfg!(target_feature = "avx2"));
    let _ = writeln!(report, "compiled_fma = {}", cfg!(target_feature = "fma"));
    let _ = writeln!(report, "compiled_neon = {}", cfg!(target_feature = "neon"));
    #[cfg(target_arch = "x86_64")]
    let _ = writeln!(report, "runtime_avx2 = {}", std::arch::is_x86_feature_detected!("avx2"));
    report.push_str(&String::from_utf8(compiler.stdout).expect("compiler version is UTF-8"));
    report.push_str(text.text());
    fs::write(directory.join(format!("{name}.txt")), report).expect("writes numerical diagnostic report");
}

/// The two differing DC tails and the 192 kHz channel-count corpus, without interpolation.
pub fn diagnostic_signals() -> impl Iterator<Item = DiagnosticSignal> {
    [88_200, 192_000]
        .into_iter()
        .map(|sample_rate| DiagnosticSignal {
            kind: SignalKind::Dc,
            sample_rate,
            channels: 2,
            seconds: 3.1,
        })
        .chain([1, 2, 3, 4, 6, 8].into_iter().map(|channels| DiagnosticSignal {
            kind: SignalKind::MusicLike,
            sample_rate: 192_000,
            channels,
            seconds: 0.45,
        }))
}

/// Tells whether the text equals any of the exact snapshots in a native AAC override.
fn matches_alternate(expected: &str, actual: &str) -> bool {
    expected.split(ALTERNATE_SEPARATOR).any(|snapshot| snapshot == actual)
}

/// Selects an existing platform override, otherwise the shared snapshot.
fn golden_path(directory: &Path, name: &str, platform: Option<&str>) -> PathBuf {
    if let Some(platform) = platform {
        let path = directory.join(platform).join(format!("{name}.txt"));
        if path.try_exists().expect("checks for a platform golden file") {
            return path;
        }
    }
    directory.join(format!("{name}.txt"))
}

/// Reads a snapshot, treating only a missing file as an absent baseline.
fn read_golden(path: &Path) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => panic!("cannot read golden file {}: {error}", path.display()),
    }
}

/// Updates only the current platform, omitting or removing overrides identical to the shared snapshot.
fn write_golden(directory: &Path, name: &str, platform: Option<&str>, text: &str) {
    let shared = directory.join(format!("{name}.txt"));
    let path = if let Some(platform) = platform {
        let path = directory.join(platform).join(format!("{name}.txt"));
        if read_golden(&shared).is_some_and(|expected| expected == text) {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => panic!("cannot remove redundant golden file {}: {error}", path.display()),
            }
            return;
        }
        path
    } else {
        shared
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("creates the golden directory");
    }
    fs::write(&path, text).expect("writes the golden file");
}

/// Describes the lines that differ between the expected and the actual text, or returns `None` when they match.
fn difference(name: &str, expected: &str, actual: &str) -> Option<String> {
    if expected == actual {
        return None;
    }
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    let mut report = format!("{name}: output differs from the golden file\n");
    for index in 0..expected_lines.len().max(actual_lines.len()) {
        let old = expected_lines.get(index).copied().unwrap_or("<missing>");
        let new = actual_lines.get(index).copied().unwrap_or("<missing>");
        if old != new {
            let _ = writeln!(report, "  old: {old}\n  new: {new}");
        }
    }
    Some(report)
}

#[cfg(test)]
mod test_platform_goldens {
    use std::fs;

    use super::{difference, golden_path, read_golden, write_golden};

    #[test]
    fn missing_override_uses_shared_snapshot() {
        let directory = tempfile::tempdir().expect("creates the golden directory");
        write_golden(directory.path(), "signal/dc", None, "shared\n");
        let path = golden_path(directory.path(), "signal/dc", Some("windows-x86_64"));
        assert_eq!(path, directory.path().join("signal/dc.txt"));
        assert_eq!(read_golden(&path).as_deref(), Some("shared\n"));
    }

    #[test]
    fn override_is_selected_only_for_its_platform() {
        let directory = tempfile::tempdir().expect("creates the golden directory");
        write_golden(directory.path(), "signal/dc", None, "shared\n");
        write_golden(directory.path(), "signal/dc", Some("windows-x86_64"), "windows\n");
        let windows = golden_path(directory.path(), "signal/dc", Some("windows-x86_64"));
        let shared = golden_path(directory.path(), "signal/dc", None);
        assert_eq!(read_golden(&windows).as_deref(), Some("windows\n"));
        assert_eq!(read_golden(&shared).as_deref(), Some("shared\n"));
    }

    #[test]
    fn identical_outputs_do_not_create_overrides() {
        let directory = tempfile::tempdir().expect("creates the golden directory");
        write_golden(directory.path(), "signal/dc", None, "shared\n");
        write_golden(directory.path(), "signal/dc", Some("windows-x86_64"), "shared\n");
        assert!(!directory.path().join("windows-x86_64").exists());
    }

    #[test]
    fn converged_outputs_remove_only_the_override() {
        let directory = tempfile::tempdir().expect("creates the golden directory");
        write_golden(directory.path(), "signal/dc", None, "shared\n");
        write_golden(directory.path(), "signal/dc", Some("windows-x86_64"), "windows\n");
        write_golden(directory.path(), "signal/dc", Some("windows-x86_64"), "shared\n");
        assert!(!directory.path().join("windows-x86_64/signal/dc.txt").exists());
        assert_eq!(
            fs::read_to_string(directory.path().join("signal/dc.txt")).expect("reads the shared snapshot"),
            "shared\n"
        );
    }

    #[test]
    fn last_bit_differences_still_fail() {
        assert!(
            difference(
                "signal/dc",
                "level = 1.0 [3ff0000000000000]\n",
                "level = 1.0000000000000002 [3ff0000000000001]\n",
            )
            .is_some()
        );
    }
}

#[cfg(test)]
mod test_alternate_snapshots {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{ALTERNATE_SEPARATOR, NATIVE_AAC_DIRECTORY, matches_alternate};

    /// Largest relative difference between alternate roundings, far above Core Audio's last-bit changes
    /// and far below any change of decoded content.
    const ALTERNATE_RELATIVE_BOUND: f64 = 1.0e-6;

    /// Lists every snapshot file below a directory.
    fn snapshot_files(directory: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for entry in fs::read_dir(directory).expect("lists the golden directory") {
            let path = entry.expect("reads a golden directory entry").path();
            if path.is_dir() {
                files.extend(snapshot_files(&path));
            } else {
                files.push(path);
            }
        }
        files
    }

    /// Reads the numbers of one value, as the decimal before its bits or as a series row of `f32` bits.
    /// Values of other lines, such as counts, have no bound and must match exactly.
    fn numbers(name: &str, value: &str) -> Option<Vec<f64>> {
        if let Some((decimal, _)) = value.split_once(" [") {
            return decimal.parse().ok().map(|number| vec![number]);
        }
        if !name.ends_with(']') {
            return None;
        }
        value
            .split_whitespace()
            .map(|bits| {
                u32::from_str_radix(bits, 16)
                    .ok()
                    .map(|bits| f64::from(f32::from_bits(bits)))
            })
            .collect()
    }

    /// Tells whether two lines hold the same value within the alternate bound.
    fn within_bound(expected: &str, actual: &str) -> bool {
        let (Some((expected_name, expected_value)), Some((actual_name, actual_value))) =
            (expected.split_once(" = "), actual.split_once(" = "))
        else {
            return false;
        };
        if expected_name != actual_name {
            return false;
        }
        if let (Some((expected_bytes, _)), Some((actual_bytes, _))) = (
            expected_value.split_once(" bytes ["),
            actual_value.split_once(" bytes ["),
        ) {
            return expected_bytes == actual_bytes;
        }
        let (Some(expected_numbers), Some(actual_numbers)) = (
            numbers(expected_name, expected_value),
            numbers(actual_name, actual_value),
        ) else {
            return false;
        };
        expected_numbers.len() == actual_numbers.len()
            && expected_numbers.iter().zip(&actual_numbers).all(|(expected, actual)| {
                (expected - actual).abs() <= ALTERNATE_RELATIVE_BOUND * expected.abs().max(1.0)
            })
    }

    #[test]
    fn either_alternate_matches_only_exactly() {
        let expected = format!(
            "level = 1.0 [3ff0000000000000]\n{ALTERNATE_SEPARATOR}level = 1.0000000000000002 [3ff0000000000001]\n"
        );
        assert!(matches_alternate(&expected, "level = 1.0 [3ff0000000000000]\n"));
        assert!(matches_alternate(
            &expected,
            "level = 1.0000000000000002 [3ff0000000000001]\n"
        ));
        assert!(!matches_alternate(
            &expected,
            "level = 1.0000000000000004 [3ff0000000000002]\n"
        ));
    }

    #[test]
    fn bound_rejects_changed_content() {
        assert!(within_bound(
            "level = 0.5 [3fe0000000000000]",
            "level = 0.5000001 [3fe0000035af98d7]"
        ));
        assert!(!within_bound(
            "level = 0.5 [3fe0000000000000]",
            "level = 0.501 [3fe0083126e978d5]"
        ));
        assert!(!within_bound(
            "waveform.blob = 8 bytes [00]",
            "waveform.blob = 16 bytes [00]"
        ));
        assert!(!within_bound("channels = 2", "channels = 1"));
        assert!(!within_bound(
            "left = 0.5 [3fe0000000000000]",
            "right = 0.5 [3fe0000000000000]"
        ));
    }

    #[test]
    fn committed_alternates_differ_only_in_the_last_bits() {
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        let mut alternates = 0;
        for path in snapshot_files(&golden) {
            let text = fs::read_to_string(&path).expect("reads a golden file");
            let snapshots: Vec<&str> = text.split(ALTERNATE_SEPARATOR).collect();
            if snapshots.len() == 1 {
                continue;
            }
            assert!(
                path.starts_with(golden.join(NATIVE_AAC_DIRECTORY)),
                "{} holds alternates outside the native AAC overrides",
                path.display()
            );
            let primary: Vec<&str> = snapshots[0].lines().collect();
            for snapshot in &snapshots[1..] {
                let lines: Vec<&str> = snapshot.lines().collect();
                assert_eq!(lines.len(), primary.len(), "{}", path.display());
                for (expected, actual) in primary.iter().zip(&lines) {
                    assert!(
                        expected == actual || within_bound(expected, actual),
                        "{}: {expected} and {actual} differ beyond the alternate bound",
                        path.display()
                    );
                }
                alternates += 1;
            }
        }
        assert!(alternates > 0, "the native AAC overrides hold no alternate snapshot");
    }
}
