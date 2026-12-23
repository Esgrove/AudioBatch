//! Lists the sources that the formatters and linters work on.

use anyhow::{Result, ensure};
use cli_tools_xtask::{CommandSpec, run_capture};

use crate::paths::Project;

/// Command lines are limited to 32767 characters on Windows, so long file lists are split into chunks of this many.
pub const FILES_PER_COMMAND: usize = 150;

/// Returns the tracked and the new, not ignored files that match the git pathspecs, relative to the repository root.
///
/// # Errors
///
/// Returns an error when git fails or finds nothing, because a pattern without files checks nothing.
pub fn matching(project: &Project, patterns: &[&str]) -> Result<Vec<String>> {
    let command = CommandSpec::new("git", &project.root)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--"])
        .args(patterns.iter().copied());
    let output = run_capture(&command)?;
    ensure!(output.success, "git ls-files failed: {}", output.stderr.trim());
    let mut files: Vec<String> = output
        .stdout
        .split_terminator('\0')
        // A deleted file stays listed until the deletion is staged.
        .filter(|file| project.root.join(file).is_file())
        .map(str::to_owned)
        .collect();
    files.sort_unstable();
    files.dedup();
    ensure!(!files.is_empty(), "No files match {}", patterns.join(" "));
    Ok(files)
}
