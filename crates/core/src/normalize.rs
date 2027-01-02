//! Normalization of analyzed files to a sample peak or loudness target, written as AIFF.
//!
//! The gain comes from the analyzed levels and is refused rather than capped when it would exceed 40 dB.
//! Every file is written as a sibling `<name>.aif` at the source sample rate,
//! with the source bit depth when AIFF supports it, so 32-bit float sources are written as 24-bit.
//! The audio is rendered into a hidden temporary file, the tags are copied over, the result is validated,
//! and only then is it committed, so a failure or a cancellation leaves the original untouched.
//! A converted source is disposed of after the output is in place,
//! and an `.aif` source rewritten in place has a copy of it disposed of first,
//! both through the disposer in the options, which moves files to the system trash by default.
//! No dither is applied, so `scripts/compare_outputs.py` can expect the same samples as the C++ application writes.

use std::collections::HashSet;
#[cfg(all(test, windows))]
use std::ffi::OsString;
use std::fmt;
use std::fs::File;
use std::io::BufWriter;
#[cfg(all(test, windows))]
use std::os::windows::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::aiff::{AiffError, AiffWriter, SUPPORTED_BIT_DEPTHS};
use crate::analysis::{analyze_file, record_from_meter};
use crate::cache::path_spelling::composed;
use crate::decode::{AudioFileDecoder, DEFAULT_LOSSY_BITS_PER_SAMPLE, DecodeError, StreamInfo, is_mp3_path};
use crate::format::{format_error_chain, gain_to_decibels};
use crate::metadata::copy_metadata;
use crate::meter::{BlockMeter, MeterError, MeterOutput};
use crate::operation::{OperationOutcome, OperationResult, progress_range};
use crate::output_file::{
    FileDisposer, OutputError, OutputValidationError, SourceIdentity, check_output_path,
    commit_temporary_output_expected, create_rendering_output, prepare_in_place_rewrite, trash_disposer,
    validate_written_audio,
};
use crate::record::{AnalysisError, AnalysisRecord, AnalysisStatus, MeasurementProducer, NEGATIVE_INFINITY_LOUDNESS};

#[cfg(test)]
#[path = "normalize_measurement_tests.rs"]
mod test_normalized_measurements;

/// Name of an output whose source name has no valid characters, the same as in the C++ application.
const UNNAMED_OUTPUT_STEM: &str = "untitled";

/// Lowest sample peak target, in dBFS.
pub const MINIMUM_TARGET_PEAK_DBFS: f64 = -12.0;

/// Highest sample peak target, in dBFS.
pub const MAXIMUM_TARGET_PEAK_DBFS: f64 = 0.0;

/// Default sample peak target, in dBFS.
pub const DEFAULT_TARGET_PEAK_DBFS: f64 = 0.0;

/// Lowest integrated loudness target, in LUFS.
pub const MINIMUM_TARGET_LUFS: f64 = -24.0;

/// Highest integrated loudness target, in LUFS.
pub const MAXIMUM_TARGET_LUFS: f64 = -6.0;

/// Default integrated loudness target, in LUFS.
pub const DEFAULT_TARGET_LUFS: f64 = -14.0;

/// True peak ceiling that limits the gain of loudness normalization, in dBTP.
pub(crate) const DEFAULT_TRUE_PEAK_CEILING_DBTP: f64 = -0.3;

/// Largest gain normalization applies, in dB.
pub const MAXIMUM_GAIN_DB: f64 = 40.0;

/// Error message of a cancelled normalization.
pub const CANCELLED_MESSAGE: &str = "Normalization was cancelled";

/// Error message for a source that was replaced before a file already at its target was accepted as it is.
/// Nothing has been rendered at that point, so the message differs from the one for a replaced rendered source.
const SOURCE_CHANGED_DURING_CHECK_MESSAGE: &str = "The source file changed while normalization was being checked.";

/// Extension of the normalized output file.
const OUTPUT_EXTENSION: &str = "aif";

/// Floor for decibel conversions, low enough not to hide how quiet a nearly silent file is.
const DECIBEL_FLOOR: f64 = -1000.0;

/// Share of a file's progress taken by analyzing a source that changed since its last analysis.
const SOURCE_ANALYSIS_PROGRESS_SHARE: f32 = 0.3;

/// Progress reserved for rendering before metadata, validation, and committing complete.
const RENDER_PROGRESS_END: f32 = 0.8;

/// Steps of the output bit depth that a full-scale sample may move by while a file still counts as at its target.
/// A 16-bit file whose peak is the largest positive sample, 32767 of 32768,
/// needs a gain one step above unity to reach 0 dBFS, and rewriting it would produce the same samples again.
/// The C++ application uses the same tolerance.
const AT_TARGET_TOLERANCE_STEPS: f64 = 1.5;

/// Settings for normalizing files.
#[derive(Clone)]
pub struct NormalizationOptions {
    /// Which level to normalize.
    pub mode: NormalizationMode,
    /// Sample peak target in dBFS, for peak mode.
    pub target_peak_dbfs: f64,
    /// Integrated loudness target in LUFS, for loudness mode.
    pub target_lufs: f64,
    /// True peak ceiling in dBTP, for loudness mode.
    pub true_peak_ceiling_dbtp: f64,
    /// Replace an existing output file that is not the source.
    pub overwrite_existing: bool,
    /// Disposes of the files that normalization replaces.
    pub dispose: FileDisposer,
}

/// Properties and measurements of the exact quantized samples written during rendering.
struct RenderedAudio {
    info: StreamInfo,
    frames: u64,
    measurements: MeterOutput,
    notice: Option<String>,
}

/// A file whose measured levels cannot safely reach the normalization target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NormalizationGainError {
    /// There is no finite, nonzero signal.
    #[error("File contains no signal that can be normalized")]
    NoSignal,
    /// The file has no measurable integrated loudness.
    #[error("File has no measurable loudness to normalize")]
    NoLoudness,
    /// Reaching the target would require an unsafe or nonfinite gain.
    #[error("Reaching the target would need more than {MAXIMUM_GAIN_DB:.0} dB of gain")]
    ExcessiveGain,
}

/// The level normalization brings a file to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NormalizationMode {
    /// Bring the sample peak to the target in dBFS.
    #[default]
    Peak,
    /// Bring the integrated loudness to the target in LUFS, limited by the true peak ceiling.
    Loudness,
}

/// A failure while streaming the normalized audio into a temporary file.
#[derive(Debug, thiserror::Error)]
enum NormalizationRenderError {
    /// The source could not be opened.
    #[error("Unsupported or unreadable audio file")]
    Open(#[source] DecodeError),
    /// The source could not be decoded.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// The AIFF writer could not be initialized.
    #[error(transparent)]
    Initialize(#[from] AiffError),
    /// Writing or finishing the normalized audio failed.
    #[error("Failed while writing normalized audio data")]
    Write(#[source] AiffError),
    /// The output meter could not be configured before rendering.
    #[error(transparent)]
    Meter(#[from] MeterError),
    /// The operation was cancelled before it committed any output.
    #[error("{CANCELLED_MESSAGE}")]
    Cancelled,
}

impl Default for NormalizationOptions {
    fn default() -> Self {
        Self {
            mode: NormalizationMode::Peak,
            target_peak_dbfs: DEFAULT_TARGET_PEAK_DBFS,
            target_lufs: DEFAULT_TARGET_LUFS,
            true_peak_ceiling_dbtp: DEFAULT_TRUE_PEAK_CEILING_DBTP,
            overwrite_existing: false,
            dispose: trash_disposer(),
        }
    }
}

impl fmt::Debug for NormalizationOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NormalizationOptions")
            .field("mode", &self.mode)
            .field("target_peak_dbfs", &self.target_peak_dbfs)
            .field("target_lufs", &self.target_lufs)
            .field("true_peak_ceiling_dbtp", &self.true_peak_ceiling_dbtp)
            .field("overwrite_existing", &self.overwrite_existing)
            .finish_non_exhaustive()
    }
}

impl RenderedAudio {
    /// Checks that the written file reads back as what was rendered.
    fn validate(&self, path: &Path) -> Result<(), OutputValidationError> {
        validate_written_audio(path, self.info.channels, self.info.sample_rate, self.frames)
    }
}

/// Returns the output path for the source, a sibling `<name>.aif`.
///
/// A source that already is that file, compared without case where the file system ignores it,
/// is returned unchanged, so it is rewritten in place.
/// Parts of the source name that are not valid Unicode are left out, so the written name is valid UTF-8.
/// Such a source is then converted to the new name, even when it is an `.aif` file already.
#[must_use]
pub fn normalization_output_path(source: &Path) -> PathBuf {
    let output = match source.file_stem() {
        Some(stem) if stem.to_str().is_none() => {
            let valid: String = stem
                .as_encoded_bytes()
                .utf8_chunks()
                .map(|chunk| chunk.valid())
                .collect();
            let name = if valid.is_empty() { UNNAMED_OUTPUT_STEM } else { &valid };
            source.with_file_name(format!("{name}.{OUTPUT_EXTENSION}"))
        }
        _ => source.with_extension(OUTPUT_EXTENSION),
    };
    if same_path(&output, source) {
        source.to_path_buf()
    } else {
        output
    }
}

/// Returns the sources that cannot be normalized in this batch,
/// because another source in the batch writes the same output file.
///
/// A source that already is its output, such as `<name>.aif` normalized in place, always wins.
/// Otherwise the source whose full path sorts first as text wins, so the result does not depend on input order.
/// The paths compare as whole strings and not folder by folder,
/// which is the order the C++ application uses, so both keep the same file.
/// A source listed more than once does not conflict with itself.
#[must_use]
pub fn find_batch_output_conflicts(records: &[AnalysisRecord]) -> HashSet<PathBuf> {
    let mut ordered: Vec<_> = records
        .iter()
        .map(|record| {
            let source = record.path.as_path();
            let output = normalization_output_path(source);
            (source, output == source, output)
        })
        .collect();
    ordered.sort_by(|(first, first_in_place, _), (second, second_in_place, _)| {
        second_in_place
            .cmp(first_in_place)
            .then_with(|| first.as_os_str().cmp(second.as_os_str()))
    });
    ordered.dedup_by(|(first, _, _), (second, _, _)| first == second);
    let mut claimed: HashSet<String> = HashSet::new();
    let mut conflicts = HashSet::new();
    for (source, _, output) in ordered {
        if !claimed.insert(resolved_output_key(&output)) {
            conflicts.insert(source.to_path_buf());
        }
    }
    conflicts
}

/// Returns the user-facing error for a source that lost a batch output conflict.
#[must_use]
pub fn batch_output_conflict_message(source: &Path) -> String {
    let output = normalization_output_path(source);
    let name = output
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    format!("Another selected file is also written to {name}")
}

/// Returns the linear gain that brings the analyzed file to the target in the options,
/// or the user-facing reason when the file has no measurable level for that mode.
///
/// A gain above `MAXIMUM_GAIN_DB`, or one that is not finite, is refused instead of capped,
/// since a capped gain would leave the file short of the target without telling the caller.
///
/// # Errors
///
/// Returns the user-facing reason when the file cannot be normalized.
pub fn normalization_gain(
    record: &AnalysisRecord,
    options: &NormalizationOptions,
) -> Result<f32, NormalizationGainError> {
    let peak = f64::from(record.overall_peak.abs());
    if !peak.is_finite() || peak <= 0.0 {
        return Err(NormalizationGainError::NoSignal);
    }
    let gain_decibels = match options.mode {
        NormalizationMode::Peak => options.target_peak_dbfs - gain_to_decibels(peak, DECIBEL_FLOOR),
        NormalizationMode::Loudness => {
            if record.integrated_lufs <= NEGATIVE_INFINITY_LOUDNESS {
                return Err(NormalizationGainError::NoLoudness);
            }
            let gain = options.target_lufs - record.integrated_lufs;
            // The true peak scales with the gain, so the ceiling caps how far the file can be raised.
            let true_peak = record.overall_true_peak.max(peak);
            if true_peak > 0.0 {
                gain.min(options.true_peak_ceiling_dbtp - gain_to_decibels(true_peak, DECIBEL_FLOOR))
            } else {
                gain
            }
        }
    };
    if !gain_decibels.is_finite() || gain_decibels > MAXIMUM_GAIN_DB {
        return Err(NormalizationGainError::ExcessiveGain);
    }
    let gain = if gain_decibels > DECIBEL_FLOOR {
        10_f64.powf(gain_decibels * 0.05)
    } else {
        0.0
    };
    Ok(gain as f32)
}

/// Applies a scalar single precision gain, replacing the output while reusing its allocation.
///
/// Each sample uses exactly one `f32` multiplication, without clipping or sanitizing nonfinite values.
/// Public only so benchmarks measure the gain operation separately from quantization.
#[doc(hidden)]
pub fn apply_gain(samples: &[f32], gain: f32, output: &mut Vec<f32>) {
    output.clear();
    output.extend(samples.iter().map(|sample| sample * gain));
}

/// Returns the AIFF bit depth for output written from the analyzed source.
///
/// Keeps the source depth when AIFF supports it, raises lower depths to 16 bits, uses 16 bits for MP3 sources,
/// and otherwise falls back to the highest supported depth so no precision is lost.
#[must_use]
pub(crate) fn output_bit_depth(record: &AnalysisRecord) -> u32 {
    let preferred = if record.bits_per_sample > 0 {
        record.bits_per_sample
    } else if is_mp3_path(&record.path) {
        DEFAULT_LOSSY_BITS_PER_SAMPLE
    } else {
        0
    };
    let preferred = if preferred > 0 { preferred.max(16) } else { preferred };
    if SUPPORTED_BIT_DEPTHS.contains(&preferred) {
        preferred
    } else {
        SUPPORTED_BIT_DEPTHS.iter().copied().max().unwrap_or(24)
    }
}

/// Rewrites a file to the target level in the options, measuring the quantized result while rendering.
///
/// Fails without writing anything when the output path already exists and is not the source,
/// unless `overwrite_existing` is set, in which case the existing output is disposed of.
/// Changed sources and foreign measurements are analyzed natively before any gain-dependent decision.
/// A call cancelled before its output is committed fails and leaves the original untouched.
/// Source packets that fail to decode in isolation are written as silence and reported in the notice.
/// Progress of the whole file, through any source analysis, the render, and the commit,
/// is reported to `on_progress`.
/// Public only for the benchmarks, the applications normalize through `NormalizeCoordinator`.
#[doc(hidden)]
pub fn normalize_file(
    source_record: &AnalysisRecord,
    options: &NormalizationOptions,
    is_cancelled: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(f32),
) -> OperationResult {
    let source = source_record.path.as_path();
    let _span = tracing::info_span!("normalize", file = %source.display()).entered();
    let output = normalization_output_path(source);
    if !source.is_file() {
        return fail(source, "File does not exist");
    }
    if let Err(error) = check_output_path(source, &output, options.overwrite_existing) {
        return fail(source, error);
    }
    if !source_record.is_ready() {
        return fail(source, "File analysis must finish before normalization");
    }

    let Ok(expected_source) = SourceIdentity::capture(source) else {
        return fail(source, OutputError::SourceChanged);
    };
    let source_changed = !source_record.matches_file_on_disk();
    let needs_measurement = source_changed || source_record.measurement_producer != MeasurementProducer::Rust;
    let render_start = if needs_measurement {
        SOURCE_ANALYSIS_PROGRESS_SHARE
    } else {
        0.0
    };
    let record = if needs_measurement {
        let mut measured = analyze_file(source, is_cancelled, &mut |fraction| {
            on_progress(fraction * render_start);
        });
        if !source_changed {
            measured.custom_gain_db = source_record.custom_gain_db;
        }
        measured
    } else {
        source_record.clone()
    };
    if record.has_error() {
        return fail(source, record.error_message);
    }

    let gain = match normalization_gain(&record, options) {
        Ok(gain) => gain,
        Err(error) => return fail(source, error),
    };

    if output == source && is_at_target(gain, output_bit_depth(&record)) {
        if is_cancelled() {
            return fail(source, CANCELLED_MESSAGE);
        }
        if expected_source.validate(source).is_err() {
            return fail(source, SOURCE_CHANGED_DURING_CHECK_MESSAGE);
        }
        on_progress(1.0);
        return succeed(source, record, None);
    }

    let temporary = match create_rendering_output(source, &output) {
        Ok(temporary) => temporary,
        Err(error) => return fail(source, error.to_string()),
    };
    let rendered = match render_normalized_audio(
        &record,
        temporary.as_file(),
        gain,
        is_cancelled,
        &mut progress_range(on_progress, render_start, RENDER_PROGRESS_END),
    ) {
        Ok(rendered) => rendered,
        Err(error) => return fail(source, error),
    };

    if let Err(error) = expected_source.validate(source) {
        return fail(source, error);
    }
    if let Err(error) = copy_metadata(source, temporary.path()) {
        tracing::error!("{}", format_error_chain(&error));
        return fail(source, "Could not preserve metadata while writing normalized audio");
    }
    if let Err(error) = rendered.validate(temporary.path()) {
        let message = format!("Normalized output failed validation: {error}. The original file was left unchanged.");
        return fail(source, message);
    }

    let rendered_identity = match SourceIdentity::capture(temporary.path()) {
        Ok(identity) => identity,
        Err(error) => return fail(source, error),
    };

    // Checked again before touching the original, since cancellation may arrive during the last block.
    if is_cancelled() {
        return fail(source, CANCELLED_MESSAGE);
    }
    if let Err(error) = expected_source.validate(source) {
        return fail(source, error);
    }
    if let Err(error) = commit_normalized_output(temporary, source, &output, &expected_source, options) {
        return fail(source, error);
    }

    complete_committed_output(source, &output, rendered, &rendered_identity, on_progress)
}

/// Moves the finished output into place, disposing of the files it replaces through the disposer of the options.
///
/// Normalizing again cannot restore the original exactly, because the output is quantized again,
/// so an original rewritten in place keeps a copy in the trash like a converted original does.
fn commit_normalized_output(
    temporary: NamedTempFile,
    source: &Path,
    output: &Path,
    expected_source: &SourceIdentity,
    options: &NormalizationOptions,
) -> Result<(), OutputError> {
    if output == source {
        prepare_in_place_rewrite(source, &options.dispose)?;
    }
    commit_temporary_output_expected(
        temporary,
        source,
        output,
        options.overwrite_existing,
        &options.dispose,
        expected_source,
    )
}

/// Attaches render-time measurements only while the committed output is still the rendered file.
/// A replaced output remains a committed operation without granting the replacement old PCM artifacts.
fn complete_committed_output(
    source: &Path,
    output: &Path,
    rendered: RenderedAudio,
    rendered_identity: &SourceIdentity,
    on_progress: &mut dyn FnMut(f32),
) -> OperationResult {
    let Ok(source_identity) = rendered_identity.after_commit(output) else {
        return changed_committed_output(source, output);
    };
    let analysis = record_from_meter(
        output,
        &rendered.info,
        rendered.frames,
        rendered.measurements,
        source_identity,
    );
    on_progress(1.0);
    if !analysis.matches_file_on_disk() {
        return changed_committed_output(source, output);
    }
    succeed(source, analysis, rendered.notice)
}

/// Reports a committed output whose replacement cannot inherit the rendered file's measurements.
fn changed_committed_output(source: &Path, output: &Path) -> OperationResult {
    let mut analysis = AnalysisRecord::from_path(output);
    analysis.status = AnalysisStatus::Failed;
    analysis.error = Some(AnalysisError::Unreadable);
    let error = "Output changed before its rendered measurements could be attached".to_string();
    analysis.error_message.clone_from(&error);
    OperationResult {
        source: source.to_path_buf(),
        outcome: OperationOutcome::CommittedButUnanalyzed {
            output: analysis,
            error,
        },
    }
}

/// Streams the source through the AIFF writer packet by packet, applying the gain.
///
/// Returns the user-facing error on failure, including when cancellation is requested between packets.
fn render_normalized_audio(
    record: &AnalysisRecord,
    file: &File,
    gain: f32,
    is_cancelled: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(f32),
) -> Result<RenderedAudio, NormalizationRenderError> {
    let mut decoder = AudioFileDecoder::open(&record.path).map_err(NormalizationRenderError::Open)?;
    let channels = decoder.info().channels;
    let sample_rate = decoder.info().sample_rate;
    let bits_per_sample = output_bit_depth(record);
    let mut meter = BlockMeter::new(channels, sample_rate, Some(record.length_in_samples))?;
    let mut writer = AiffWriter::new(BufWriter::new(file), channels, sample_rate, bits_per_sample)?;
    let total_frames = record.length_in_samples.max(1);
    let mut quantized: Vec<Vec<f32>> = vec![Vec::new(); channels as usize];
    loop {
        if is_cancelled() {
            return Err(NormalizationRenderError::Cancelled);
        }
        let Some(chunk) = decoder.next_chunk()? else {
            break;
        };
        crate::decode::validate_finite_pcm(chunk)?;
        let frames = chunk.first().map_or(0, Vec::len);
        for samples in &mut quantized {
            samples.clear();
            samples.reserve(frames);
        }
        let mut planes = [&[][..]; 64];
        for (plane, samples) in planes.iter_mut().zip(chunk) {
            *plane = samples;
        }
        writer
            .write_planar_with_gain(
                planes.get(..channels as usize).expect("validated channel count"),
                gain,
                |channel, sample| {
                    quantized
                        .get_mut(channel)
                        .expect("writer channels match the quantized planes")
                        .push(sample);
                },
            )
            .map_err(NormalizationRenderError::Write)?;
        meter.push(&quantized);
        on_progress((writer.frames_written() as f64 / total_frames as f64).min(1.0) as f32);
    }
    let frames = writer.frames_written();
    writer.finish().map_err(NormalizationRenderError::Write)?;
    Ok(RenderedAudio {
        info: StreamInfo {
            channels,
            sample_rate,
            bits_per_sample,
            format_name: "AIFF file".to_string(),
            expected_frames: Some(frames),
        },
        frames,
        measurements: meter.finish(frames),
        notice: decoder.failures().notice(),
    })
}

/// Builds a failed result, which the caller reports.
fn fail(source: &Path, error: impl fmt::Display) -> OperationResult {
    OperationResult::failure(source, error.to_string())
}

/// Builds a successful result.
fn succeed(source: &Path, output: AnalysisRecord, notice: Option<String>) -> OperationResult {
    OperationResult::success(source, output, notice)
}

/// Returns true when the gain is so close to unity
/// that rewriting a file of the given output bit depth would change no sample by more than about one step,
/// so an in-place file is left as it is.
fn is_at_target(gain: f32, output_bit_depth: u32) -> bool {
    let full_scale_steps = f64::from(2_u32.pow(output_bit_depth.clamp(1, 32) - 1));
    (f64::from(gain) - 1.0).abs() <= AT_TARGET_TOLERANCE_STEPS / full_scale_steps
}

/// Returns true when two paths name the same file, ignoring case where the file system usually does.
fn same_path(first: &Path, second: &Path) -> bool {
    path_key(first) == path_key(second)
}

/// Resolves an existing parent directory without requiring the output file to exist.
fn resolved_output_key(path: &Path) -> String {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let resolved = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    path_key(&resolved.join(path.file_name().unwrap_or_default()))
}

/// Returns the path as a comparison key, lowercased on platforms whose file systems usually ignore case.
///
/// The macOS file systems also ignore how an accented letter is composed.
fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(target_os = "macos") {
        composed(&text).to_lowercase()
    } else if cfg!(target_os = "windows") {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

#[cfg(test)]
mod test_apply_gain {
    use super::apply_gain;

    #[test]
    fn every_gain_preserves_the_scalar_single_precision_product() {
        let samples = [-1.25, -0.75, -0.0, 0.0, 0.1, 0.5, 1.0, f32::MAX];
        let mut output = Vec::new();
        for gain in [0.0, -0.0, 0.25, 0.707, 1.0, 2.0, -2.0, f32::MAX] {
            apply_gain(&samples, gain, &mut output);
            let expected: Vec<_> = samples.iter().map(|sample| (sample * gain).to_bits()).collect();
            let actual: Vec<_> = output.iter().map(|sample| sample.to_bits()).collect();
            assert_eq!(actual, expected, "gain {gain}");
        }
    }

    #[test]
    fn underflow_and_nonfinite_samples_keep_scalar_semantics() {
        let samples = [
            f32::from_bits(1),
            -f32::from_bits(1),
            f32::MIN_POSITIVE,
            -f32::MIN_POSITIVE,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::from_bits(0x7FC0_1234),
        ];
        let mut output = Vec::new();
        for gain in [0.0, 0.5, 1.0, -2.0, f32::INFINITY, f32::NAN] {
            apply_gain(&samples, gain, &mut output);
            for (&sample, &actual) in samples.iter().zip(&output) {
                let expected = sample * gain;
                if expected.is_nan() {
                    assert!(actual.is_nan(), "sample {sample}, gain {gain}");
                } else {
                    assert_eq!(actual.to_bits(), expected.to_bits(), "sample {sample}, gain {gain}");
                }
            }
        }
    }

    #[test]
    fn shorter_and_empty_chunks_reuse_capacity_without_stale_samples() {
        let mut output = Vec::with_capacity(16);
        let allocation = output.as_ptr();
        let capacity = output.capacity();
        apply_gain(&[1.0; 12], 0.5, &mut output);
        apply_gain(&[0.25, -0.25], 2.0, &mut output);
        assert_eq!(
            output.iter().map(|sample| sample.to_bits()).collect::<Vec<_>>(),
            [0.5_f32.to_bits(), (-0.5_f32).to_bits()],
        );
        assert_eq!(output.as_ptr(), allocation);
        assert_eq!(output.capacity(), capacity);
        apply_gain(&[], 1.0, &mut output);
        assert_eq!(output, [] as [f32; 0]);
        assert_eq!(output.as_ptr(), allocation);
        assert_eq!(output.capacity(), capacity);
    }

    #[test]
    fn longer_chunks_grow_once_and_replace_the_previous_output() {
        let mut output = vec![99.0];
        let samples = [0.125; 33];
        apply_gain(&samples, 2.0, &mut output);
        let allocation = output.as_ptr();
        assert_eq!(output.len(), samples.len());
        assert!(output.iter().all(|sample| sample.to_bits() == 0.25_f32.to_bits()));
        apply_gain(&samples, -2.0, &mut output);
        assert_eq!(output.as_ptr(), allocation);
        assert!(output.iter().all(|sample| sample.to_bits() == (-0.25_f32).to_bits()));
    }
}

#[cfg(test)]
mod test_normalization_gain {
    use proptest::prelude::*;

    use super::*;
    use crate::AnalysisStatus;
    use crate::aiff::quantize_sample;
    use crate::test_helpers::proptest_config;

    #[test]
    fn typed_gain_errors_keep_the_existing_messages() {
        assert_eq!(
            NormalizationGainError::NoSignal.to_string(),
            "File contains no signal that can be normalized"
        );
        assert_eq!(
            NormalizationGainError::NoLoudness.to_string(),
            "File has no measurable loudness to normalize"
        );
        assert_eq!(
            NormalizationGainError::ExcessiveGain.to_string(),
            "Reaching the target would need more than 40 dB of gain"
        );
    }

    /// Builds an analyzed record with the given peak, true peak, and loudness in decibels.
    fn record(peak_decibels: f64, true_peak_decibels: f64, loudness: f64) -> AnalysisRecord {
        AnalysisRecord {
            overall_peak: 10_f64.powf(peak_decibels / 20.0) as f32,
            overall_true_peak: 10_f64.powf(true_peak_decibels / 20.0),
            integrated_lufs: loudness,
            status: AnalysisStatus::Analyzed,
            ..AnalysisRecord::default()
        }
    }

    /// Converts a linear gain to decibels.
    fn decibels(gain: f32) -> f64 {
        20.0 * f64::from(gain).log10()
    }

    #[test]
    fn peak_mode_brings_the_peak_to_the_target() {
        let gain = normalization_gain(&record(-6.0, -6.0, -10.0), &NormalizationOptions::default()).expect("gain");
        assert!((decibels(gain) - 6.0).abs() < 1e-4, "{}", decibels(gain));

        let options = NormalizationOptions {
            target_peak_dbfs: -1.0,
            ..NormalizationOptions::default()
        };
        let gain = normalization_gain(&record(-6.0, -6.0, -10.0), &options).expect("gain");
        assert!((decibels(gain) - 5.0).abs() < 1e-4, "{}", decibels(gain));
    }

    #[test]
    fn loudness_mode_brings_the_loudness_to_the_target() {
        let options = NormalizationOptions {
            mode: NormalizationMode::Loudness,
            ..NormalizationOptions::default()
        };
        let gain = normalization_gain(&record(-6.0, -6.0, -10.0), &options).expect("gain");
        assert!((decibels(gain) + 4.0).abs() < 1e-4, "{}", decibels(gain));
    }

    #[test]
    fn true_peak_ceiling_limits_the_loudness_gain() {
        let options = NormalizationOptions {
            mode: NormalizationMode::Loudness,
            ..NormalizationOptions::default()
        };
        let gain = normalization_gain(&record(-2.0, -1.0, -20.0), &options).expect("gain");
        assert!((decibels(gain) - 0.7).abs() < 1e-4, "{}", decibels(gain));
    }

    #[test]
    fn silent_file_is_refused() {
        let silent = AnalysisRecord {
            status: AnalysisStatus::Analyzed,
            integrated_lufs: NEGATIVE_INFINITY_LOUDNESS,
            ..AnalysisRecord::default()
        };
        assert_eq!(
            normalization_gain(&silent, &NormalizationOptions::default()),
            Err(NormalizationGainError::NoSignal)
        );
        let options = NormalizationOptions {
            mode: NormalizationMode::Loudness,
            ..NormalizationOptions::default()
        };
        assert_eq!(
            normalization_gain(&record(-60.0, -60.0, NEGATIVE_INFINITY_LOUDNESS), &options),
            Err(NormalizationGainError::NoLoudness)
        );
    }

    #[test]
    fn gain_above_the_maximum_is_refused() {
        assert_eq!(
            normalization_gain(&record(-41.0, -41.0, -50.0), &NormalizationOptions::default()),
            Err(NormalizationGainError::ExcessiveGain)
        );
    }

    proptest! {
        #![proptest_config(proptest_config())]

        /// The gain and its product are rounded to single precision, at most `f32::EPSILON` of full scale together,
        /// which is about one step at 24 bits.
        /// Quantization rounds at 32 bits and then drops the low bits with an arithmetic shift, like JUCE's writer,
        /// so a negative peak can also land up to one more step beyond the exact target.
        /// Peaks start above -40 dBFS, so the gain stays within its limit at every target.
        #[test]
        #[cfg_attr(miri, ignore = "property cases multiply the run time under Miri")]
        fn peak_gain_keeps_the_quantized_peak_within_its_rounding_of_the_target(
            peak in 0.011_f32..=1.0,
            negative in any::<bool>(),
            target in MINIMUM_TARGET_PEAK_DBFS..=MAXIMUM_TARGET_PEAK_DBFS,
            bits in prop_oneof![Just(16_u32), Just(24)],
        ) {
            let sample = if negative { -peak } else { peak };
            let record = AnalysisRecord {
                overall_peak: sample,
                status: AnalysisStatus::Analyzed,
                ..AnalysisRecord::default()
            };
            let options = NormalizationOptions {
                mode: NormalizationMode::Peak,
                target_peak_dbfs: target,
                ..NormalizationOptions::default()
            };
            let gain = normalization_gain(&record, &options).expect("a peak within the gain limit");
            let full_scale = f64::from(1_u32 << (bits - 1));
            let written = f64::from(quantize_sample(sample * gain, bits)).abs();
            let limit = 10_f64.powf(target / 20.0) * full_scale;
            let single_precision = f64::from(f32::EPSILON) * full_scale;
            let allowance = if negative { single_precision + 1.0 } else { single_precision };
            prop_assert!(written <= limit + allowance, "{written} steps above the {limit} step target");
        }
    }
}

#[cfg(test)]
mod test_output_files {
    use super::*;

    /// Builds a record for the path.
    fn record(path: &str) -> AnalysisRecord {
        record_with_depth(path, 0)
    }

    /// Builds a record with the path and bit depth.
    fn record_with_depth(path: &str, bits_per_sample: u32) -> AnalysisRecord {
        AnalysisRecord {
            path: PathBuf::from(path),
            bits_per_sample,
            ..AnalysisRecord::default()
        }
    }

    #[test]
    fn output_is_a_sibling_aif() {
        assert_eq!(
            normalization_output_path(Path::new("/music/song.wav")),
            PathBuf::from("/music/song.aif")
        );
        assert_eq!(
            normalization_output_path(Path::new("/music/song.aif")),
            PathBuf::from("/music/song.aif")
        );
        assert_eq!(
            normalization_output_path(Path::new("/music/song.aiff")),
            PathBuf::from("/music/song.aif")
        );
    }

    #[test]
    fn a_source_with_the_output_extension_in_another_case_keeps_its_spelling() {
        for name in ["/music/Upper.AIF", "/music/Mixed.Aif"] {
            assert_eq!(normalization_output_path(Path::new(name)), PathBuf::from(name));
        }
    }

    #[test]
    fn in_place_source_wins_a_conflict() {
        let records = [
            record("/music/song.wav"),
            record("/music/song.aif"),
            record("/music/song.flac"),
        ];
        let conflicts = find_batch_output_conflicts(&records);
        assert_eq!(
            conflicts,
            HashSet::from([PathBuf::from("/music/song.wav"), PathBuf::from("/music/song.flac")])
        );
    }

    #[test]
    fn first_path_wins_without_an_in_place_source() {
        let records = [record("/music/song.wav"), record("/music/song.flac")];
        assert_eq!(
            find_batch_output_conflicts(&records),
            HashSet::from([PathBuf::from("/music/song.wav")])
        );
    }

    /// The macOS file systems take an accented letter and a letter with an accent of its own for the same.
    #[test]
    fn names_that_differ_only_in_composition_conflict_on_macos() {
        let records = [record("/music/Caf\u{e9}.wav"), record("/music/Cafe\u{301}.flac")];
        assert_eq!(
            find_batch_output_conflicts(&records).len(),
            usize::from(cfg!(target_os = "macos"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn aliased_parents_reserve_one_absent_output_with_order_independent_in_place_priority() {
        let directory = tempfile::tempdir().expect("directory");
        let real = directory.path().join("real");
        let alias = directory.path().join("alias");
        std::fs::create_dir(&real).expect("real");
        std::os::unix::fs::symlink(&real, &alias).expect("alias");
        let make = |path: PathBuf| AnalysisRecord {
            path,
            ..AnalysisRecord::default()
        };
        let mut records = vec![make(real.join("song.wav")), make(alias.join("song.flac"))];
        let expected = HashSet::from([real.join("song.wav")]);
        assert_eq!(find_batch_output_conflicts(&records), expected);
        records.reverse();
        assert_eq!(find_batch_output_conflicts(&records), expected);
        records.push(make(real.join("song.aif")));
        let expected = HashSet::from([real.join("song.wav"), alias.join("song.flac")]);
        assert_eq!(find_batch_output_conflicts(&records), expected);
        records.reverse();
        assert_eq!(find_batch_output_conflicts(&records), expected);
        assert!(!real.join("song.aif").exists());
    }

    #[test]
    fn repeated_source_does_not_conflict_with_itself() {
        let records = [record("/music/song.wav"), record("/music/song.wav")];
        assert!(find_batch_output_conflicts(&records).is_empty());
    }

    #[test]
    fn conflict_message_names_the_output() {
        assert_eq!(
            batch_output_conflict_message(Path::new("/music/song.wav")),
            "Another selected file is also written to song.aif"
        );
    }

    #[test]
    fn keeps_supported_depths_and_falls_back_to_24() {
        for bits in 1..16 {
            assert_eq!(output_bit_depth(&record_with_depth("a.wav", bits)), 16);
        }
        assert_eq!(output_bit_depth(&record_with_depth("a.wav", 16)), 16);
        assert_eq!(output_bit_depth(&record_with_depth("a.wav", 24)), 24);
        assert_eq!(output_bit_depth(&record_with_depth("a.wav", 32)), 24);
        assert_eq!(output_bit_depth(&record_with_depth("a.mp3", 0)), 16);
        assert_eq!(output_bit_depth(&record_with_depth("a.m4a", 0)), 24);
        let eight_bit = crate::test_helpers::analyze(&test_fixtures::fixture(test_fixtures::EIGHT_BIT_FIXTURE));
        assert_eq!(eight_bit.bits_per_sample, 8);
        assert_eq!(output_bit_depth(&eight_bit), 16);
    }
}

#[cfg(test)]
mod test_normalize_file {
    use std::fs;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::tags::read_tags;
    use crate::test_helpers::ready_fixture_copy;

    /// Files disposed of during a test, by file name.
    type Disposed = Arc<Mutex<Vec<String>>>;

    /// Normalization options and the shared record of files their disposer deletes.
    struct DisposingOptions {
        options: NormalizationOptions,
        disposed: Disposed,
    }

    /// Options with a disposer that deletes files and records their names.
    fn options(mode: NormalizationMode) -> DisposingOptions {
        let disposed: Disposed = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&disposed);
        let options = NormalizationOptions {
            mode,
            dispose: Arc::new(move |path: &Path| {
                recorded
                    .lock()
                    .expect("lock")
                    .push(path.file_name().expect("name").to_string_lossy().into_owned());
                fs::remove_file(path).is_ok()
            }),
            ..NormalizationOptions::default()
        };
        DisposingOptions { options, disposed }
    }

    /// Normalizes without cancellation or progress.
    fn normalize(record: &AnalysisRecord, options: &NormalizationOptions) -> OperationResult {
        normalize_file(record, options, &|| false, &mut |_| {})
    }

    /// Returns the names of the files in the directory, sorted.
    fn file_names(directory: &tempfile::TempDir) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory.path())
            .expect("lists")
            .filter_map(|entry| entry.ok().map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn peak_normalizes_a_wav_file_to_aiff() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.wav", "song.wav");
        let DisposingOptions { options, disposed } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);

        assert!(result.error().is_none(), "{:?}", result.error());
        let output = result.output().expect("has output");
        assert_eq!(output.path, directory.path().join("song.aif"));
        assert_eq!(output.format_name, "AIFF file");
        assert_eq!(output.channels, 2);
        assert_eq!(output.sample_rate, 44_100);
        assert_eq!(output.bits_per_sample, 16);
        assert_eq!(output.length_in_samples, record.length_in_samples);
        assert!(
            output
                .overloads
                .as_ref()
                .expect("rendered output overloads")
                .matches_stream(output.sample_rate, output.length_in_samples, output.channels,)
        );
        let peak = gain_to_decibels(f64::from(output.overall_peak.abs()), DECIBEL_FLOOR);
        assert!(peak.abs() < 0.01, "{peak}");
        assert_eq!(*disposed.lock().expect("lock"), vec!["song.wav".to_string()]);
        assert_eq!(file_names(&directory), vec!["song.aif".to_string()]);
    }

    #[cfg(windows)]
    #[test]
    fn output_names_leave_out_what_is_not_valid_unicode() {
        for (fixture, suffix, output_name) in [
            ("sine_stereo_44100_16.wav", "take.wav", "take.aif"),
            ("sine_stereo_44100_16.aif", "take.aif", "take.aif"),
            ("sine_stereo_44100_16.wav", ".wav", "untitled.aif"),
        ] {
            let directory = tempfile::tempdir().expect("temp dir");
            let mut name = OsString::from_wide(&[0xdc80]);
            name.push(suffix);
            let source = directory.path().join(name);
            fs::copy(test_fixtures::fixture(fixture), &source).expect("copies fixture");
            let record = analyze_file(&source, &|| false, &mut |_| {});
            let result = normalize(&record, &options(NormalizationMode::Peak).options);
            assert!(result.error().is_none(), "{:?}", result.outcome);
            let names: Vec<OsString> = fs::read_dir(directory.path())
                .expect("lists")
                .map(|entry| entry.expect("entry").file_name())
                .collect();
            assert_eq!(names, [output_name], "{suffix}");
        }
    }

    #[test]
    fn loudness_normalizes_to_the_target() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_48000_24.flac", "song.flac");
        let DisposingOptions { options, .. } = options(NormalizationMode::Loudness);

        let result = normalize(&record, &options);

        let output = result.output().expect("has output");
        assert_eq!(output.bits_per_sample, 24);
        assert!(
            (output.integrated_lufs - DEFAULT_TARGET_LUFS).abs() < 0.05,
            "{}",
            output.integrated_lufs
        );
    }

    #[test]
    fn nonfinite_source_fails_in_streaming_normalization_without_publication() {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for channel in 0..2 {
                let directory = tempfile::tempdir().expect("temp dir");
                let source = directory.path().join("source.wav");
                test_fixtures::write_nonfinite_wav(&source, channel, value);
                let original = fs::read(&source).expect("original");
                let mut record = AnalysisRecord::from_path(&source);
                record.status = AnalysisStatus::Analyzed;
                record.channels = 2;
                record.sample_rate = 44_100;
                record.length_in_samples = 4410;
                record.bits_per_sample = 32;
                record.overall_peak = 0.5;
                let DisposingOptions { options, .. } = options(NormalizationMode::Peak);
                let result = normalize(&record, &options);
                assert_eq!(result.error(), Some("Non-finite decoded sample"));
                assert_eq!(fs::read(&source).expect("retained"), original);
                assert_eq!(file_names(&directory), ["source.wav"]);
            }
        }
    }

    #[test]
    fn float_source_is_written_as_24_bit() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_32f.wav", "song.wav");
        let DisposingOptions { options, .. } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);

        assert_eq!(result.output().expect("has output").bits_per_sample, 24);
    }

    #[test]
    fn mp3_source_keeps_its_length_and_is_written_as_16_bit() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_320k.mp3", "song.mp3");
        let DisposingOptions { options, .. } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);

        let output = result.output().expect("has output");
        assert_eq!(output.bits_per_sample, 16);
        assert_eq!(output.length_in_samples, record.length_in_samples);
    }

    #[test]
    fn tags_are_copied_to_the_output() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "tagged_stereo_44100_16.flac", "song.flac");
        let DisposingOptions { options, .. } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);

        let tags = read_tags(&result.output().expect("has output").path).expect("reads tags");
        assert_eq!(tags.title.as_deref(), Some("Test Tone"));
        assert_eq!(tags.artist.as_deref(), Some("AudioBatch"));
    }

    #[test]
    fn aiff_source_is_rewritten_in_place_with_a_copy_disposed_of() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.aif", "song.aif");
        let DisposingOptions { options, disposed } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);

        let output = result.output().expect("has output");
        assert_eq!(output.path, record.path);
        assert!(output.overall_peak.abs() > 0.99);
        assert_eq!(*disposed.lock().expect("lock"), vec!["song.aif".to_string()]);
        assert_eq!(file_names(&directory), vec!["song.aif".to_string()]);
    }

    #[test]
    fn uppercase_aiff_source_is_rewritten_under_its_own_name() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.aif", "Upper.AIF");
        let DisposingOptions { options, .. } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);

        let output = result.output().expect("has output");
        assert_eq!(output.path.as_os_str(), record.path.as_os_str());
        assert_eq!(output.file_name, "Upper.AIF");
        assert_eq!(file_names(&directory), vec!["Upper.AIF".to_string()]);
    }

    #[test]
    fn file_already_at_target_is_left_unchanged() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.aif", "song.aif");
        let DisposingOptions { options, disposed } = options(NormalizationMode::Peak);
        let normalized = normalize(&record, &options).output().expect("has output").clone();
        let contents = fs::read(&normalized.path).expect("reads");
        disposed.lock().expect("lock").clear();

        let result = normalize(&normalized, &options);

        assert!(result.error().is_none(), "{:?}", result.error());
        assert_eq!(fs::read(&normalized.path).expect("reads"), contents);
        assert!(disposed.lock().expect("lock").is_empty());
    }

    #[test]
    fn replacing_a_source_at_target_during_the_check_reports_the_check() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.aif", "song.aif");
        let DisposingOptions { options, disposed } = options(NormalizationMode::Peak);
        let normalized = normalize(&record, &options).output().expect("has output").clone();
        disposed.lock().expect("lock").clear();
        let replaced = std::cell::Cell::new(false);

        // The cancellation check runs right before the source identity is validated.
        let result = normalize_file(
            &normalized,
            &options,
            &|| {
                if !replaced.get() {
                    let replacement = directory.path().join("replacement");
                    fs::write(&replacement, b"external").expect("replacement");
                    fs::rename(replacement, &normalized.path).expect("replace");
                    replaced.set(true);
                }
                false
            },
            &mut |_| {},
        );

        assert_eq!(
            result.error(),
            Some("The source file changed while normalization was being checked.")
        );
        assert_eq!(fs::read(&normalized.path).expect("source"), b"external");
        assert!(disposed.lock().expect("lock").is_empty());
    }

    #[test]
    fn a_peak_one_step_below_full_scale_counts_as_at_target() {
        let directory = tempfile::tempdir().expect("creates directory");
        let mut record = ready_fixture_copy(&directory, "sine_stereo_44100_16.aif", "song.aif");
        record.overall_peak = 32_767.0 / 32_768.0;
        let contents = fs::read(&record.path).expect("reads");
        let DisposingOptions { options, disposed } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);

        assert!(result.error().is_none(), "{:?}", result.error());
        assert_eq!(fs::read(&record.path).expect("reads"), contents);
        assert!(disposed.lock().expect("lock").is_empty());
    }

    /// Remeasures foreign levels before using them to refuse normalization or skip an apparently at-target source.
    #[test]
    fn foreign_levels_are_remeasured_before_refusal_and_no_op_decisions() {
        for bogus_peak in [0.0, 1.0] {
            let directory = tempfile::tempdir().expect("creates directory");
            let mut record = ready_fixture_copy(&directory, "sine_stereo_44100_16.aif", "song.aif");
            record.measurement_producer = MeasurementProducer::Cpp;
            record.overall_peak = bogus_peak;
            let DisposingOptions { options, .. } = options(NormalizationMode::Peak);
            let result = normalize(&record, &options);
            let output = result
                .output()
                .expect("native remeasurement avoids foreign refusal/no-op");
            assert_eq!(output.measurement_producer, MeasurementProducer::Rust);
            assert!(output.overall_peak.abs() > 0.99);
        }
    }

    /// Reports native measurements and retains explicit gain when remeasurement confirms a foreign source is at target.
    #[test]
    fn foreign_at_target_no_op_retains_gain_and_reports_native_measurements() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.aif", "song.aif");
        let DisposingOptions { options, disposed } = options(NormalizationMode::Peak);
        let mut foreign = normalize(&record, &options).output().expect("normalizes").clone();
        foreign.measurement_producer = MeasurementProducer::Cpp;
        foreign.custom_gain_db = Some(2.0);
        disposed.lock().expect("lock").clear();
        let contents = fs::read(&foreign.path).expect("reads source");
        let result = normalize(&foreign, &options);
        let output = result.output().expect("successful no-op");
        assert_eq!(output.measurement_producer, MeasurementProducer::Rust);
        assert!(
            output
                .custom_gain_db
                .is_some_and(|gain| (gain - 2.0).abs() < f32::EPSILON)
        );
        assert_eq!(fs::read(&foreign.path).expect("unchanged source"), contents);
        assert!(disposed.lock().expect("lock").is_empty());
    }

    #[test]
    fn existing_output_needs_overwrite() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.wav", "song.wav");
        fs::write(directory.path().join("song.aif"), b"existing").expect("writes");
        let DisposingOptions { mut options, disposed } = options(NormalizationMode::Peak);

        let result = normalize(&record, &options);
        assert_eq!(
            result.error(),
            Some("Output file song.aif already exists. Use force overwrite to replace it.")
        );
        assert!(record.path.is_file());

        options.overwrite_existing = true;
        let result = normalize(&record, &options);
        assert!(result.error().is_none(), "{:?}", result.error());
        assert_eq!(
            *disposed.lock().expect("lock"),
            vec!["song.wav".to_string(), ".song.aif.backup".to_string()]
        );
    }

    #[test]
    fn unfinished_analysis_is_refused() {
        let directory = tempfile::tempdir().expect("creates directory");
        let mut record = ready_fixture_copy(&directory, "sine_stereo_44100_16.wav", "song.wav");
        record.status = AnalysisStatus::Pending;
        let DisposingOptions { options, .. } = options(NormalizationMode::Peak);

        assert_eq!(
            normalize(&record, &options).error(),
            Some("File analysis must finish before normalization")
        );
    }

    #[test]
    fn cancelled_normalization_leaves_the_original() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.wav", "song.wav");
        let DisposingOptions { options, disposed } = options(NormalizationMode::Peak);

        let result = normalize_file(&record, &options, &|| true, &mut |_| {});

        assert_eq!(result.error(), Some(CANCELLED_MESSAGE));
        assert!(disposed.lock().expect("lock").is_empty());
        assert_eq!(file_names(&directory), vec!["song.wav".to_string()]);
    }

    #[test]
    fn replacing_source_during_render_preserves_the_replacement_and_existing_output() {
        for fixture in ["sine_stereo_44100_16.wav", "sine_stereo_44100_16.aif"] {
            let directory = tempfile::tempdir().expect("directory");
            let record = ready_fixture_copy(&directory, fixture, fixture);
            let output = normalization_output_path(&record.path);
            if output != record.path {
                fs::write(&output, b"existing").expect("output");
            }
            let DisposingOptions { mut options, disposed } = options(NormalizationMode::Peak);
            options.overwrite_existing = true;
            let mut replaced = false;
            let result = normalize_file(&record, &options, &|| false, &mut |fraction| {
                if fraction >= RENDER_PROGRESS_END && !replaced {
                    let replacement = directory.path().join("replacement");
                    fs::write(&replacement, b"external").expect("replacement");
                    fs::rename(replacement, &record.path).expect("replace");
                    replaced = true;
                }
            });
            assert!(
                result
                    .error()
                    .is_some_and(|error| error.contains("source file changed")),
                "{result:?}"
            );
            assert!(replaced);
            assert_eq!(fs::read(&record.path).expect("source"), b"external");
            if output != record.path {
                assert_eq!(fs::read(output).expect("output"), b"existing");
            }
            assert!(disposed.lock().expect("disposed").is_empty());
        }
    }

    #[test]
    fn progress_reaches_the_end() {
        let directory = tempfile::tempdir().expect("creates directory");
        let record = ready_fixture_copy(&directory, "sine_stereo_44100_16.wav", "song.wav");
        let DisposingOptions { options, .. } = options(NormalizationMode::Peak);
        let mut reported = Vec::new();

        let result = normalize_file(&record, &options, &|| false, &mut |fraction| reported.push(fraction));

        assert!(result.error().is_none(), "{:?}", result.error());
        assert!(
            reported.windows(2).all(|pair| pair.first() <= pair.get(1)),
            "{reported:?}"
        );
        assert!(
            reported.last().is_some_and(|&last| (last - 1.0).abs() < 1e-6),
            "{reported:?}"
        );
    }
}
