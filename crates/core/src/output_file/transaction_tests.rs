//! Deterministic external replacement and output ownership regressions.

use std::fs;
use std::io::Write as _;
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::Path;
use std::sync::Arc;

#[cfg(windows)]
use super::delete_disposer;
use super::{
    FileDisposer, MAXIMUM_BACKUP_INDEX, OutputError, SourceIdentity, commit_with_hook, create_temporary_output,
    keep_new_audio_after_lost_original,
};

/// Lets other programs read an open file, but not write or delete it.
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1;

/// Attribute of files that Windows keeps in memory while it can.
#[cfg(windows)]
const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;

/// Writes completed audio to a transaction temporary.
fn rendered(output: &Path) -> tempfile::NamedTempFile {
    let mut temporary = create_temporary_output(output).expect("temporary");
    temporary.write_all(b"rendered").expect("write");
    temporary
}

/// Returns the sorted names of the entries of a folder.
fn file_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("folder")
        .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn source_replacement_with_identical_size_and_mtime_is_refused() {
    let directory = tempfile::tempdir().expect("directory");
    let source = directory.path().join("song.wav");
    let output = directory.path().join("song.aif");
    fs::write(&source, b"original").expect("source");
    fs::write(&output, b"approved").expect("output");
    let identity = SourceIdentity::capture(&source).expect("identity");
    let modified = fs::metadata(&source).expect("metadata").modified().expect("modified");
    let replacement = directory.path().join("replacement");
    fs::write(&replacement, b"external").expect("replacement");
    fs::File::options()
        .write(true)
        .open(&replacement)
        .expect("file")
        .set_modified(modified)
        .expect("mtime");
    fs::rename(&replacement, &source).expect("replace");
    let dispose: FileDisposer = Arc::new(|_| panic!("newer source must not be disposed"));
    let error =
        commit_with_hook(rendered(&output), &source, &output, true, &dispose, &identity, &|_| {}).expect_err("changed");
    assert!(matches!(error, OutputError::SourceChanged));
    assert_eq!(fs::read(source).expect("source"), b"external");
    assert_eq!(fs::read(output).expect("output"), b"approved");
}

#[test]
fn source_replacements_at_commit_boundaries_are_never_adopted_or_disposed() {
    for (in_place, stage) in [
        (true, "before_publish"),
        (false, "before_publish"),
        (false, "before_dispose"),
    ] {
        let directory = tempfile::tempdir().expect("directory");
        let source = directory.path().join("song.wav");
        let output = if in_place {
            source.clone()
        } else {
            directory.path().join("song.aif")
        };
        fs::write(&source, b"original").expect("source");
        if !in_place {
            fs::write(&output, b"approved").expect("output");
        }
        let identity = SourceIdentity::capture(&source).expect("identity");
        let dispose: FileDisposer = Arc::new(|_| panic!("replacement must not be disposed"));
        let error = commit_with_hook(
            rendered(&output),
            &source,
            &output,
            true,
            &dispose,
            &identity,
            &|current| {
                if current == stage {
                    let replacement = directory.path().join("replacement");
                    fs::write(&replacement, b"external").expect("replacement");
                    fs::rename(replacement, &source).expect("replace");
                }
            },
        )
        .expect_err("source changed");
        assert!(matches!(error, OutputError::SourceChanged), "{error}");
        assert_eq!(fs::read(&source).expect("source"), b"external");
        if !in_place {
            assert_eq!(fs::read(&output).expect("output"), b"approved");
        }
    }
}

#[test]
fn publication_does_not_clobber_a_concurrent_occupant_with_either_overwrite_policy() {
    for overwrite in [false, true] {
        let directory = tempfile::tempdir().expect("directory");
        let source = directory.path().join("song.wav");
        let output = directory.path().join("song.aif");
        fs::write(&source, b"source").expect("source");
        if overwrite {
            fs::write(&output, b"approved").expect("output");
        }
        let identity = SourceIdentity::capture(&source).expect("identity");
        let dispose: FileDisposer = Arc::new(|_| panic!("no disposal after failed publication"));
        let error = commit_with_hook(
            rendered(&output),
            &source,
            &output,
            overwrite,
            &dispose,
            &identity,
            &|stage| {
                if stage == "before_publish" {
                    fs::write(&output, b"external").expect("occupant");
                }
            },
        )
        .expect_err("occupied");
        let OutputError::Recovered { path, .. } = error else {
            panic!("render retained: {error}");
        };
        assert_eq!(fs::read(path).expect("rendered"), b"rendered");
        assert_eq!(fs::read(&output).expect("output"), b"external");
        assert_eq!(fs::read(&source).expect("source"), b"source");
        if overwrite {
            assert_eq!(
                fs::read(directory.path().join(".song.aif.backup")).expect("backup"),
                b"approved"
            );
        }
    }
}

#[test]
fn rollback_never_deletes_or_replaces_a_new_output_occupant() {
    let directory = tempfile::tempdir().expect("directory");
    let source = directory.path().join("song.wav");
    let output = directory.path().join("song.aif");
    fs::write(&source, b"source").expect("source");
    fs::write(&output, b"approved").expect("output");
    let identity = SourceIdentity::capture(&source).expect("identity");
    let dispose: FileDisposer = Arc::new(|_| false);
    let error = commit_with_hook(
        rendered(&output),
        &source,
        &output,
        true,
        &dispose,
        &identity,
        &|stage| {
            if stage == "before_rollback" {
                fs::remove_file(&output).expect("remove published");
                fs::write(&output, b"external").expect("occupant");
            }
        },
    )
    .expect_err("rollback failed");
    let OutputError::Recovered { path, .. } = error else {
        panic!("render retained: {error}");
    };
    assert_eq!(fs::read(path).expect("render"), b"rendered");
    assert_eq!(fs::read(output).expect("output"), b"external");
    assert_eq!(fs::read(source).expect("source"), b"source");
    assert_eq!(
        fs::read(directory.path().join(".song.aif.backup")).expect("backup"),
        b"approved"
    );
}

#[test]
fn a_backup_name_claimed_at_the_seam_is_never_replaced() {
    let directory = tempfile::tempdir().expect("directory");
    let source = directory.path().join("song.wav");
    let output = directory.path().join("song.aif");
    let backup = directory.path().join(".song.aif.backup");
    fs::write(&source, b"source").expect("source");
    fs::write(&output, b"approved").expect("output");
    let identity = SourceIdentity::capture(&source).expect("identity");
    let dispose: FileDisposer = Arc::new(|path| fs::remove_file(path).is_ok());
    commit_with_hook(
        rendered(&output),
        &source,
        &output,
        true,
        &dispose,
        &identity,
        &|stage| {
            if stage == "before_backup_claim" && !backup.exists() {
                fs::write(&backup, b"external backup").expect("backup");
            }
        },
    )
    .expect("commit");
    assert_eq!(fs::read(backup).expect("backup"), b"external backup");
}

#[test]
fn exhausted_recovery_names_keep_the_original_temporary_path() {
    let directory = tempfile::tempdir().expect("directory");
    let output = directory.path().join("song.aif");
    for index in 1..=MAXIMUM_BACKUP_INDEX {
        let suffix = if index == 1 { String::new() } else { index.to_string() };
        fs::write(
            directory.path().join(format!("song (recovered){suffix}.aif")),
            b"occupied",
        )
        .expect("occupant");
    }
    let temporary = rendered(&output);
    let original = temporary.path().to_path_buf();
    let error = keep_new_audio_after_lost_original(temporary, &output, std::io::Error::other("injected"));
    let OutputError::Recovered { path, .. } = error else {
        panic!("retained");
    };
    assert_eq!(path, original);
    assert_eq!(fs::read(path).expect("render retained"), b"rendered");
}

#[test]
fn recovery_filesystem_failure_keeps_the_original_temporary_path() {
    let directory = tempfile::tempdir().expect("directory");
    let output = directory.path().join("song.aif");
    let temporary = rendered(&output);
    let original = temporary.path().to_path_buf();
    let impossible_output = directory.path().join("missing").join("song.aif");
    let error = keep_new_audio_after_lost_original(temporary, &impossible_output, std::io::Error::other("injected"));
    let OutputError::Recovered { path, .. } = error else {
        panic!("retained");
    };
    assert_eq!(path, original);
    assert_eq!(fs::read(path).expect("render retained"), b"rendered");
}

#[test]
fn an_output_replaced_before_the_backup_claim_is_kept_without_a_backup() {
    let directory = tempfile::tempdir().expect("directory");
    let source = directory.path().join("song.wav");
    let output = directory.path().join("song.aif");
    fs::write(&source, b"source").expect("source");
    fs::write(&output, b"approved").expect("output");
    let identity = SourceIdentity::capture(&source).expect("identity");
    let dispose: FileDisposer = Arc::new(|_| panic!("nothing was published"));
    let error = commit_with_hook(
        rendered(&output),
        &source,
        &output,
        true,
        &dispose,
        &identity,
        &|stage| {
            if stage == "before_backup_claim" {
                let replacement = directory.path().join("replacement");
                fs::write(&replacement, b"external audio").expect("replacement");
                fs::rename(replacement, &output).expect("replace");
            }
        },
    )
    .expect_err("output changed");
    assert!(matches!(error, OutputError::SourceChanged), "{error}");
    assert_eq!(fs::read(&output).expect("output"), b"external audio");
    assert_eq!(file_names(directory.path()), ["song.aif", "song.wav"]);
}

/// Windows refuses to delete a locked or read-only file through any of its links, so a backup link would stay.
#[cfg(windows)]
#[test]
fn an_output_that_cannot_be_removed_is_kept_without_a_backup() {
    for locked in [false, true] {
        let directory = tempfile::tempdir().expect("directory");
        let source = directory.path().join("song.wav");
        let output = directory.path().join("song.aif");
        fs::write(&source, b"source").expect("source");
        fs::write(&output, b"approved").expect("output");
        let lock = locked.then(|| {
            fs::File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&output)
                .expect("locks the output")
        });
        let writable = fs::metadata(&output).expect("metadata").permissions();
        if !locked {
            let mut permissions = writable.clone();
            permissions.set_readonly(true);
            fs::set_permissions(&output, permissions).expect("read-only output");
        }
        let identity = SourceIdentity::capture(&source).expect("identity");
        let dispose: FileDisposer = Arc::new(|_| panic!("nothing was published"));
        let error = commit_with_hook(rendered(&output), &source, &output, true, &dispose, &identity, &|_| {})
            .expect_err("kept");
        assert!(matches!(error, OutputError::Backup(_)), "{error}");
        assert_eq!(fs::read(&output).expect("output"), b"approved");
        assert_eq!(file_names(directory.path()), ["song.aif", "song.wav"]);
        drop(lock);
        fs::set_permissions(&output, writable).expect("writable output");
    }
}

/// Backup tools skip files with the temporary attribute, and Windows may never write them to the disk.
#[cfg(windows)]
#[test]
fn published_files_are_not_marked_as_temporary() {
    for in_place in [false, true] {
        let directory = tempfile::tempdir().expect("directory");
        let output = directory.path().join("song.aif");
        let source = if in_place {
            output.clone()
        } else {
            directory.path().join("song.wav")
        };
        fs::write(&source, b"source").expect("source");
        let identity = SourceIdentity::capture(&source).expect("identity");
        commit_with_hook(
            rendered(&output),
            &source,
            &output,
            false,
            &delete_disposer(),
            &identity,
            &|_| {},
        )
        .expect("published");
        let attributes = fs::metadata(&output).expect("metadata").file_attributes();
        assert_eq!(attributes & FILE_ATTRIBUTE_TEMPORARY, 0, "in place: {in_place}");
        assert_eq!(fs::read(&output).expect("output"), b"rendered");
        assert_eq!(file_names(directory.path()), ["song.aif"]);
    }
}
