//! Finds the external tools that the tasks run.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use cli_tools_xtask::{CommandSpec, command_exists, find_command, require_command, run_capture};

/// Returns the shell for the remaining shell helpers.
///
/// On Windows this is the Git Bash beside the installed Git,
/// because `bash` on `PATH` can be the launcher of the Windows Subsystem for Linux.
pub fn bash() -> String {
    if cfg!(windows)
        && let Some(git) = find_command("git")
        && let Ok(output) = run_capture(&CommandSpec::new(git.to_string_lossy(), ".").arg("--exec-path"))
        && let Some(root) = Path::new(output.stdout.trim()).ancestors().nth(3)
    {
        let bash = root.join("bin/bash.exe");
        if bash.is_file() {
            return bash.to_string_lossy().into_owned();
        }
    }
    "bash".to_owned()
}

/// Returns the program and leading arguments of cmake-format, fetched through uvx when it is not installed.
///
/// # Errors
///
/// Returns an error when neither cmake-format nor uvx is available.
pub fn cmake_format() -> Result<Vec<&'static str>> {
    if command_exists("cmake-format") {
        return Ok(vec!["cmake-format"]);
    }
    require_command(
        "uvx",
        Some("cmake-format and uvx not found. Install uv from https://docs.astral.sh/uv/"),
    )?;
    // cmakelang's token scanner is incompatible with Python 3.15, and PyYAML reads .cmake-format.yaml.
    Ok(vec![
        "uvx",
        "--python",
        "3.14",
        "--from",
        "cmakelang",
        "--with",
        "pyyaml",
        "cmake-format",
    ])
}

/// Returns clang-tidy from `PATH`, or from the Homebrew LLVM that macOS does not link.
///
/// # Errors
///
/// Returns an error when clang-tidy is not installed.
pub fn clang_tidy() -> Result<PathBuf> {
    if let Some(found) = find_command("clang-tidy") {
        return Ok(found);
    }
    if cfg!(target_os = "macos")
        && let Ok(output) = run_capture(&CommandSpec::new("brew", ".").args(["--prefix", "llvm"]))
    {
        let candidate = Path::new(output.stdout.trim()).join("bin/clang-tidy");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    bail!("clang-tidy not found. Install LLVM, with brew install llvm on macOS, or add its bin directory to PATH")
}
