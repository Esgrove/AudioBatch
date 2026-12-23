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
    let options = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--"];
    let mut files = git(project, &[&options, patterns].concat())?;
    // A deleted file stays listed until the deletion is staged.
    files.retain(|file| project.root.join(file).is_file());
    files.sort_unstable();
    files.dedup();
    ensure!(!files.is_empty(), "No files match {}", patterns.join(" "));
    Ok(files)
}

/// Returns the files changed since the last commit with the new ones, or only the ones with staged changes.
///
/// # Errors
///
/// Returns an error when git fails.
pub fn changed(project: &Project, staged: bool) -> Result<Vec<String>> {
    let diff = ["diff", "-z", "--name-only", "--diff-filter=ACMR"];
    if staged {
        return git(project, &[&diff[..], &["--cached"]].concat());
    }
    let mut files = git(project, &[&diff[..], &["HEAD"]].concat())?;
    files.extend(git(project, &["ls-files", "-z", "--others", "--exclude-standard"])?);
    Ok(files)
}

/// Runs a git command that lists files, separated by null characters.
fn git(project: &Project, arguments: &[&str]) -> Result<Vec<String>> {
    let output = run_capture(&CommandSpec::new("git", &project.root).args(arguments.iter().copied()))?;
    ensure!(output.success, "git failed to list the files: {}", output.stderr.trim());
    Ok(output.stdout.split_terminator('\0').map(str::to_owned).collect())
}
