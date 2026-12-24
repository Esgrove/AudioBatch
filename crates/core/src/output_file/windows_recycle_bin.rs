//! Tells whether files in a folder go to the Windows recycle bin when they are trashed.
//!
//! The shell deletes a file on a drive without a recycle bin, such as a network share, permanently,
//! and the `trash` crate cannot tell beforehand.
//! A hidden probe file is trashed first and looked up in the recycle bin,
//! and the answer is remembered for the volume of the folder for the rest of the process.
//! Every volume has one recycle bin, and the copy of an original that is replaced in place is in a new folder each time.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Component, Path};
use std::sync::{Arc, LazyLock, Mutex};

use winapi_util::Handle;

/// Answers already found by this process.
static KNOWN_VOLUMES: LazyLock<KnownVolumes> = LazyLock::new(KnownVolumes::default);

/// Whether the volumes that were asked for have a recycle bin.
#[derive(Default)]
struct KnownVolumes {
    /// The answer of each volume, or `None` until a probe found it.
    /// It is locked during a probe, so workers that ask for the same volume wait for the answer.
    answers: Mutex<HashMap<Volume, Arc<Mutex<Option<bool>>>>>,
}

/// The volume that a folder is on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Volume {
    /// The drive or network share of the resolved path.
    /// A share of a local drive has the serial number of the drive, but no recycle bin.
    root: OsString,
    /// Serial number of the volume, which tells a volume that is mounted in a folder from the one around it.
    serial_number: u64,
}

impl KnownVolumes {
    /// Returns the answer for the volume of the folder, probing the folder while there is none.
    /// A probe without an answer counts as no recycle bin for this folder only,
    /// because the folder can be write-protected, and a folder whose volume is unknown is always probed.
    fn has_recycle_bin(&self, folder: &Path, probe: impl FnOnce(&Path) -> Option<bool>) -> bool {
        let known = Volume::of(folder).and_then(|volume| {
            let mut answers = self.answers.lock().ok()?;
            Some(Arc::clone(answers.entry(volume).or_default()))
        });
        let Some(mut answer) = known.as_ref().and_then(|answer| answer.lock().ok()) else {
            return probe(folder).unwrap_or(false);
        };
        if answer.is_none() {
            *answer = probe(folder);
        }
        answer.unwrap_or(false)
    }
}

impl Volume {
    /// Returns the volume of an existing folder, or `None` when Windows does not tell it.
    fn of(folder: &Path) -> Option<Self> {
        let resolved = fs::canonicalize(folder).ok()?;
        let Component::Prefix(prefix) = resolved.components().next()? else {
            return None;
        };
        let handle = Handle::from_path_any(folder).ok()?;
        Some(Self {
            root: prefix.as_os_str().to_os_string(),
            serial_number: winapi_util::file::information(&handle).ok()?.volume_serial_number(),
        })
    }
}

/// Returns true when a file trashed from the folder lands in the recycle bin.
/// A probe that cannot be created or trashed counts as no recycle bin, so no original is ever deleted permanently.
pub(super) fn folder_has_recycle_bin(folder: &Path) -> bool {
    KNOWN_VOLUMES.has_recycle_bin(folder, probe_recycle_bin)
}

/// Trashes a hidden probe file from the folder and reports whether it reached the recycle bin,
/// removing it from there again when it did.
/// Returns `None` when the file could not be created or trashed, or the recycle bin could not be read.
fn probe_recycle_bin(folder: &Path) -> Option<bool> {
    let probe = tempfile::Builder::new()
        .prefix(".audiobatch-recycle-probe-")
        .tempfile_in(folder)
        .and_then(|file| file.into_temp_path().keep().map_err(|error| error.error))
        .ok()?;
    let probe_name = probe.file_name().map(OsStr::to_os_string)?;
    if trash::delete(&probe).is_err() {
        let _ = fs::remove_file(&probe);
        return None;
    }
    let items = trash::os_limited::list().ok()?;
    // The probe name is unique, while the recycle bin may spell the original folder differently,
    // such as in another case or with a verbatim prefix.
    let probes: Vec<_> = items.into_iter().filter(|item| item.name == probe_name).collect();
    if probes.is_empty() {
        return Some(false);
    }
    let _ = trash::os_limited::purge_all(&probes);
    Some(true)
}

#[cfg(test)]
mod test_known_volumes {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn folders_of_one_volume_share_one_probe() {
        for recycled in [false, true] {
            let known = KnownVolumes::default();
            let probes = Cell::new(0);
            let probe = |_: &Path| {
                probes.set(probes.get() + 1);
                Some(recycled)
            };
            let directory = tempfile::tempdir().expect("directory");
            for name in ["original-1", "original-2"] {
                let folder = directory.path().join(name);
                fs::create_dir(&folder).expect("folder");
                assert_eq!(known.has_recycle_bin(&folder, probe), recycled);
            }
            assert_eq!(probes.get(), 1);
        }
    }

    #[test]
    fn a_folder_of_an_unknown_volume_is_always_probed() {
        let known = KnownVolumes::default();
        let directory = tempfile::tempdir().expect("directory");
        let missing = directory.path().join("missing");
        assert!(known.has_recycle_bin(&missing, |_| Some(true)));
        assert!(!known.has_recycle_bin(&missing, |_| Some(false)));
    }

    #[test]
    fn a_folder_that_cannot_be_probed_does_not_answer_for_its_volume() {
        let known = KnownVolumes::default();
        let directory = tempfile::tempdir().expect("directory");
        assert!(!known.has_recycle_bin(directory.path(), |_| None));
        assert!(known.has_recycle_bin(directory.path(), |_| Some(true)));
        assert!(known.has_recycle_bin(directory.path(), |_| None));
    }
}
