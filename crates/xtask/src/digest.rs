//! The digest of the crate's own sources. The build script and the binary share this file.
//!
//! `Cargo.lock` often changes for reasons that do not concern this crate,
//! so only the locked commit of the task runner library counts, because the manifest just names its branch.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io::{Error, ErrorKind};
use std::path::Path;

/// The files and directories that the digest covers, relative to the crate.
pub const SOURCES: [&str; 3] = ["Cargo.toml", "build.rs", "src"];

/// The lockfile of the workspace, relative to the crate.
pub const LOCKFILE: &str = "../../Cargo.lock";

/// The start of the lockfile source of the task runner library.
const LIBRARY_SOURCE: &str = "source = \"git+https://github.com/Esgrove/cli-tools?";

/// Returns the digest of the sources of the crate at `root` and the locked commit of the task runner library.
///
/// # Errors
///
/// Returns an error when a source cannot be read or the lockfile does not name the library.
pub fn sources(root: &Path) -> std::io::Result<String> {
    let mut hasher = DefaultHasher::new();
    for path in SOURCES {
        add(root, path, &mut hasher)?;
    }
    let lockfile = std::fs::read_to_string(root.join(LOCKFILE))?;
    lockfile
        .lines()
        .find(|line| line.starts_with(LIBRARY_SOURCE))
        .ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidData,
                "Cargo.lock does not name the cli-tools repository",
            )
        })?
        .hash(&mut hasher);
    Ok(format!("{:016x}", hasher.finish()))
}

/// Adds a file, or every file of a directory in a fixed order, with its path relative to the crate.
fn add(root: &Path, path: &str, hasher: &mut DefaultHasher) -> std::io::Result<()> {
    let absolute = root.join(path);
    if !absolute.is_dir() {
        path.hash(hasher);
        std::fs::read(absolute)?.hash(hasher);
        return Ok(());
    }
    let mut names = std::fs::read_dir(absolute)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<Vec<_>>>()?;
    names.sort_unstable();
    names
        .iter()
        .try_for_each(|name| add(root, &format!("{path}/{name}"), hasher))
}
