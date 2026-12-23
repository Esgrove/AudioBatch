//! The `normalization-corpus` builtin, which decides whether the Rust tests must cover the whole normalization corpus.
//!
//! The corpus in `fixtures/normalization/` is stored with Git LFS.
//! Without the downloaded audio the golden corpus tests skip,
//! so a full run must say that coverage was skipped instead of passing silently.

use std::fs;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use cli_tools_xtask::{TaskActionResult, TaskContext};

/// The name `xtask.toml` refers to this builtin by.
pub const BUILTIN_NAME: &str = "normalization-corpus";

/// The variable this builtin sets, which the Rust test tasks pass on to the tests.
pub const REQUIRE_VARIABLE: &str = "AUDIOBATCH_REQUIRE_NORMALIZATION_FIXTURES";

/// The corpus directory, relative to the repository root.
const CORPUS_DIRECTORY: &str = "fixtures/normalization";

/// The first bytes of a Git LFS pointer file that stands in for audio that was not downloaded.
const LFS_POINTER_PREFIX: &[u8] = b"version https://git-lfs.github.com/spec/";

/// File extensions of the corpus audio.
const AUDIO_EXTENSIONS: [&str; 8] = ["aif", "aiff", "flac", "m4a", "mp3", "mp4", "ogg", "wav"];

/// What the corpus directory holds.
#[derive(Debug, PartialEq, Eq)]
pub enum CorpusState {
    /// Every audio file is downloaded.
    Materialized,
    /// This many audio files are still Git LFS pointers.
    Pointers(usize),
    /// The directory has no audio files.
    Missing,
}

/// Exports whether the tests must require the complete corpus, and warns when they cannot.
///
/// # Errors
///
/// Returns an error when the corpus cannot be read or the note cannot be written to the task log.
pub fn run(context: &TaskContext, log_path: &Path) -> Result<TaskActionResult> {
    let state = corpus_state(&context.repo_root.join(CORPUS_DIRECTORY))?;
    let required = state == CorpusState::Materialized;
    context.set_variable(REQUIRE_VARIABLE, vec![if required { "1" } else { "0" }.to_owned()]);
    if context.dry_run {
        return Ok(TaskActionResult::DryRun);
    }
    let message = match state {
        CorpusState::Materialized => {
            "The normalization corpus is downloaded, so the tests require all of it.".to_owned()
        }
        CorpusState::Pointers(count) => format!(
            "{count} normalization corpus files are Git LFS pointers, so full-corpus coverage was skipped. \
             Run git lfs pull to download them."
        ),
        CorpusState::Missing => "The normalization corpus is missing, so full-corpus coverage was skipped.".to_owned(),
    };
    context.log_note(log_path, &message)?;
    if !required {
        context.add_warning(message);
    }
    Ok(TaskActionResult::Passed)
}

/// Tells whether the audio files under the directory are downloaded, still pointers, or absent.
///
/// # Errors
///
/// Returns an error when an existing directory or file cannot be read.
pub fn corpus_state(directory: &Path) -> Result<CorpusState> {
    if !directory.is_dir() {
        return Ok(CorpusState::Missing);
    }
    let mut audio_files = 0_usize;
    let mut pointers = 0_usize;
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        let entries = fs::read_dir(&current).with_context(|| format!("Failed to read {}", current.display()))?;
        for entry in entries {
            let path = entry
                .with_context(|| format!("Failed to read {}", current.display()))?
                .path();
            if path.is_dir() {
                pending.push(path);
            } else if is_audio(&path) {
                audio_files += 1;
                if is_lfs_pointer(&path)? {
                    pointers += 1;
                }
            }
        }
    }
    Ok(match (audio_files, pointers) {
        (0, _) => CorpusState::Missing,
        (_, 0) => CorpusState::Materialized,
        (_, count) => CorpusState::Pointers(count),
    })
}

/// Tells whether the path has one of the corpus audio extensions.
fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| AUDIO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Tells whether the file starts like a Git LFS pointer instead of audio.
fn is_lfs_pointer(path: &Path) -> Result<bool> {
    let mut start = [0_u8; LFS_POINTER_PREFIX.len()];
    let mut file = fs::File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let mut read = 0;
    while read < start.len() {
        let Some(remaining) = start.get_mut(read..) else {
            break;
        };
        let count = file
            .read(remaining)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        if count == 0 {
            break;
        }
        read += count;
    }
    Ok(read == start.len() && start == LFS_POINTER_PREFIX)
}

#[cfg(test)]
mod test_corpus_state {
    use std::fs;

    use super::{CorpusState, corpus_state};

    #[test]
    fn an_absent_or_empty_directory_is_missing() {
        let directory = tempfile::tempdir().expect("temporary directory");
        assert_eq!(
            corpus_state(&directory.path().join("absent")).expect("state"),
            CorpusState::Missing
        );
        fs::write(directory.path().join("README.md"), "notes").expect("write");
        assert_eq!(corpus_state(directory.path()).expect("state"), CorpusState::Missing);
    }

    #[test]
    fn downloaded_audio_is_materialized() {
        let directory = tempfile::tempdir().expect("temporary directory");
        fs::create_dir(directory.path().join("nested")).expect("directory");
        fs::write(directory.path().join("nested/tone.WAV"), b"RIFF\0\0\0\0WAVE").expect("write");
        fs::write(directory.path().join("tone.flac"), b"fLaC").expect("write");
        assert_eq!(
            corpus_state(directory.path()).expect("state"),
            CorpusState::Materialized
        );
    }

    #[test]
    fn pointer_files_are_counted() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 1\n";
        fs::write(directory.path().join("first.mp3"), pointer).expect("write");
        fs::write(directory.path().join("second.aif"), pointer).expect("write");
        fs::write(directory.path().join("third.wav"), b"RIFF").expect("write");
        assert_eq!(corpus_state(directory.path()).expect("state"), CorpusState::Pointers(2));
    }
}
