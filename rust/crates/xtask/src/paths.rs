//! The repository layout, in the only module of the task runner that spells out repository paths.

use std::path::PathBuf;

/// The repository checkout that the tasks work on.
#[derive(Clone, Debug)]
pub struct Project {
    /// Absolute path of the repository root.
    pub root: PathBuf,
}

impl Project {
    /// Creates the project at `root`.
    pub const fn native(root: PathBuf) -> Self {
        Self { root }
    }
}

/// Returns a path as text with forward slashes, which every tool accepts on both platforms.
#[cfg(test)]
pub fn slashed(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
