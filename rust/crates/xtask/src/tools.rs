//! Finds the external tools that the tasks run.

use anyhow::Result;
use cli_tools_xtask::{command_exists, require_command};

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
