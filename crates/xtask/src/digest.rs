//! The digest of the crate's own sources. The build script and the binary share this file.
//!
//! `Cargo.lock` is left out, because it often changes for reasons that do not concern this crate.
//! The revision of the task runner library is in the manifest, so a new one does count.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::Path;

/// The files and directories that the digest covers, relative to the crate.
pub const SOURCES: [&str; 3] = ["Cargo.toml", "build.rs", "src"];

/// Returns the digest of the sources of the crate at `root`.
///
/// # Errors
///
/// Returns an error when a source cannot be read.
pub fn sources(root: &Path) -> std::io::Result<String> {
    let mut hasher = DefaultHasher::new();
    for path in SOURCES {
        add(root, path, &mut hasher)?;
    }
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
