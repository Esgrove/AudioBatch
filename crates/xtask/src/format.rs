//! Formats the sources of the whole repository, or checks that they are formatted.
//!
//! The files come from git by their extension, so a new or moved directory needs no change here.

use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::{CommandSpec, command_exists};

use crate::files::{self, FILES_PER_COMMAND};
use crate::paths::{CLANG_FORMAT, CMAKE_FORMAT, FUZZ_MANIFEST};
use crate::session::Session;
use crate::tools;

/// The tool that checks and fixes the order of the items in the Rust sources.
const RSORDER: &str = "rsorder";

/// Formats the C and C++ family sources and the shaders with clang-format.
///
/// # Errors
///
/// Returns an error when a file is not formatted or clang-format fails.
pub fn cpp(session: &Session<'_>, write: bool) -> Result<()> {
    let files = files::matching(
        session.project,
        &[
            "*.cpp", "*.h", "*.mm", "*.metal", "*.vert", "*.frag", "*.glsl", "*.hlsl",
        ],
    )?;
    // The projects link to the style file, but Git for Windows can check links out as text files.
    let style = format!("--style=file:{CLANG_FORMAT}");
    let mode: &[&str] = if write { &["-i"] } else { &["--dry-run", "--Werror"] };
    run_on_files(session, &["clang-format"], &[mode, &[&style]].concat(), &files)
}

/// Formats the build files with cmake-format.
///
/// # Errors
///
/// Returns an error when a file is not formatted or cmake-format is not available.
pub fn cmake(session: &Session<'_>, write: bool) -> Result<()> {
    let files = files::matching(session.project, &["CMakeLists.txt", "*/CMakeLists.txt", "*.cmake"])?;
    let mode = if write { "--in-place" } else { "--check" };
    // The option takes a list, so another option has to follow it before the files.
    let options = ["--config-files", CMAKE_FORMAT, mode];
    run_on_files(session, &tools::cmake_format()?, &options, &files)
}

/// Orders the items of the Rust sources with rsorder,
/// and formats the workspace and the separate fuzz workspace with rustfmt, which also formats the moved items.
/// Without rsorder the order is left unchecked with a warning.
///
/// # Errors
///
/// Returns an error when an item is misplaced, a file is not formatted, or a tool fails.
pub fn rust(session: &Session<'_>, write: bool) -> Result<()> {
    if !session.executes() || command_exists(RSORDER) {
        let order: &[&str] = if write { &["--fix", "--quiet"] } else { &["--quiet"] };
        session.run(&CommandSpec::new(RSORDER, &session.project.root).args(order.iter().copied()))?;
    } else {
        session.warn(&format!(
            "{RSORDER} not found, so the order of the Rust items was not checked. \
             Install it with: cargo install --locked --git https://github.com/Esgrove/cli-tools cli-tools-rsorder"
        ));
    }
    let mode: &[&str] = if write { &[] } else { &["--check"] };
    let cargo = || CommandSpec::new("cargo", &session.project.root).arg("fmt");
    session.run(&cargo().arg("--all").args(mode.iter().copied()))?;
    session.run(
        &cargo()
            .args(["--manifest-path", FUZZ_MANIFEST])
            .args(mode.iter().copied()),
    )
}

/// Formats the shell scripts with shfmt.
///
/// # Errors
///
/// Returns an error when a file is not formatted or shfmt fails.
pub fn shell(session: &Session<'_>, write: bool) -> Result<()> {
    let files = files::matching(session.project, &["*.sh"])?;
    let mode: &[&str] = if write { &["--list", "--write"] } else { &["--diff"] };
    run_on_files(session, &["shfmt"], mode, &files)
}

/// Formats and lints the Python scripts with ruff.
///
/// # Errors
///
/// Returns an error when a file is not formatted or a lint remains.
pub fn python(session: &Session<'_>, write: bool) -> Result<()> {
    let ruff = || CommandSpec::new("uv", &session.project.root).args(["run", "--frozen", "ruff"]);
    if write {
        session.run(&ruff().arg("format"))?;
        return session.run(&ruff().args(["check", "--fix"]));
    }
    session.run(&ruff().args(["format", "--check"]))?;
    session.run(&ruff().arg("check"))
}

/// Reflows the prose of comments, docstrings, and Markdown with slb.
///
/// # Errors
///
/// Returns an error when a violation remains.
pub fn prose(session: &Session<'_>, write: bool) -> Result<()> {
    let mode = if write { "--fix" } else { "--quiet" };
    session.run(&CommandSpec::new("slb", &session.project.root).args([mode, "."]))
}

/// Formats the JSON files with jq, using two spaces.
///
/// # Errors
///
/// Returns an error when a file is invalid or, without `write`, not formatted.
pub fn json(session: &Session<'_>, write: bool) -> Result<()> {
    if !session.executes() {
        return session.run(&CommandSpec::new("jq", &session.project.root).args(["--indent", "2", ".", "*.json"]));
    }
    let mut unformatted = Vec::new();
    for file in files::matching(session.project, &["*.json"])? {
        let path = session.project.root.join(&file);
        let mut command = Command::new("jq");
        if cfg!(windows) {
            command.arg("--binary");
        }
        let output = command
            .args(["--indent", "2", "."])
            .arg(&path)
            .stdin(Stdio::null())
            .output()
            .context("Failed to run jq")?;
        ensure!(
            output.status.success(),
            "{file} is not valid JSON: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        if output.stdout == std::fs::read(&path)? {
            continue;
        }
        if write {
            std::fs::write(&path, &output.stdout)?;
            session.note(&format!("Formatted {file}"))?;
        } else {
            unformatted.push(file);
        }
    }
    ensure!(
        unformatted.is_empty(),
        "JSON files are not formatted with jq: {}",
        unformatted.join(", ")
    );
    Ok(())
}

/// Runs a tool on the files in chunks. Every chunk runs, so one run reports all findings.
fn run_on_files(session: &Session<'_>, program: &[&str], options: &[&str], files: &[String]) -> Result<()> {
    let (program, leading) = program.split_first().context("a tool needs a program")?;
    let mut failure = None;
    for chunk in files.chunks(FILES_PER_COMMAND) {
        let command = CommandSpec::new(*program, &session.project.root)
            .args(leading.iter().copied())
            .args(options.iter().copied())
            .args(chunk);
        failure = session.run(&command).err().or(failure);
    }
    // The error of a command repeats its long file list, which the log shows anyway.
    ensure!(
        failure.is_none(),
        "{program} failed for some of the {} files",
        files.len()
    );
    Ok(())
}

#[cfg(test)]
mod test_commands {
    use std::path::Path;

    use anyhow::Result;

    use super::{cpp, prose, python, rust, shell};
    use crate::paths::Project;
    use crate::session::Session;

    /// Returns the commands that a formatter plans, up to their first file.
    fn planned(format: fn(&Session<'_>, bool) -> Result<()>, write: bool) -> Vec<String> {
        let project = Project::native(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let session = Session::recording(&project, 1);
        format(&session, write).expect("the commands can be planned");
        session.recorded()
    }

    #[test]
    fn checks_never_write() {
        assert_eq!(
            planned(rust, false),
            [
                "rsorder --quiet",
                "cargo fmt --all --check",
                "cargo fmt --manifest-path fuzz/Cargo.toml --check"
            ]
        );
        assert_eq!(
            planned(python, false),
            ["uv run --frozen ruff format --check", "uv run --frozen ruff check"]
        );
        assert_eq!(planned(prose, false), ["slb --quiet ."]);
        assert!(
            planned(shell, false)
                .iter()
                .all(|command| command.starts_with("shfmt --diff "))
        );
        let clang_format = planned(cpp, false);
        assert!(clang_format.len() > 1, "the sources need more than one command line");
        for command in clang_format {
            assert!(command.starts_with("clang-format --dry-run --Werror --style=file:cpp/.clang-format "));
        }
    }

    #[test]
    fn formatting_writes_in_place() {
        assert_eq!(
            planned(rust, true),
            [
                "rsorder --fix --quiet",
                "cargo fmt --all",
                "cargo fmt --manifest-path fuzz/Cargo.toml"
            ]
        );
        assert_eq!(
            planned(python, true),
            ["uv run --frozen ruff format", "uv run --frozen ruff check --fix"]
        );
        assert_eq!(planned(prose, true), ["slb --fix ."]);
        assert!(
            planned(shell, true)
                .iter()
                .all(|command| command.starts_with("shfmt --list --write "))
        );
        assert!(
            planned(cpp, true)
                .iter()
                .all(|command| command.starts_with("clang-format -i --style=file:cpp/.clang-format "))
        );
    }
}
