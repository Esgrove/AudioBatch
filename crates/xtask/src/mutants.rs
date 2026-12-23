//! Tests the tests: cargo-mutants changes the logic that `.cargo/mutants.toml` selects and expects a test to fail.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail, ensure};
use clap::Args;
use cli_tools_xtask::CommandSpec;

use crate::paths::slashed;
use crate::session::{Output, Session};

/// Arguments of the mutants subcommand.
#[derive(Args, Clone, Debug)]
pub struct MutantsArguments {
    /// Only mutate this package, such as audiobatch-core. Can be given several times
    #[arg(short, long)]
    package: Vec<String>,
    /// Only mutate this file or glob, relative to the repository root. Can be given several times
    #[arg(short, long)]
    file: Vec<String>,
    /// Only mutate code that a diff changes: a diff file, or the changes from a git ref to the working tree
    #[arg(short, long, value_name = "REF|FILE")]
    in_diff: Option<String>,
    /// Run only shard K of N, counting from 0
    #[arg(short, long, value_name = "K/N")]
    shard: Option<String>,
    /// Mutants to test at once, each in a copy of the repository
    #[arg(short, long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..))]
    pub jobs: u16,
    /// Cases of each property test. A small number keeps the run of a mutant short
    #[arg(short = 'P', long, default_value_t = 16, value_parser = clap::value_parser!(u32).range(1..))]
    proptest_cases: u32,
    /// Mutate the checkout itself, for a disposable CI checkout
    #[arg(short = 'I', long)]
    in_place: bool,
    /// List the mutants without building or testing them
    #[arg(short, long)]
    list: bool,
    /// Arguments for cargo-mutants
    #[arg(last = true)]
    passthrough: Vec<String>,
}

impl Default for MutantsArguments {
    fn default() -> Self {
        Self {
            package: Vec::new(),
            file: Vec::new(),
            in_diff: None,
            shard: None,
            jobs: 1,
            proptest_cases: 16,
            in_place: false,
            list: false,
            passthrough: Vec::new(),
        }
    }
}

/// Runs cargo-mutants, and prints the mutants that no test noticed.
/// Its exit status passes through: 2 for missed mutants, 3 for timeouts, and 4 for tests that already fail.
///
/// # Errors
///
/// Returns an error when the diff cannot be created or cargo-mutants cannot start.
pub fn run(session: &Session<'_>, arguments: &MutantsArguments) -> Result<ExitCode> {
    ensure!(
        !arguments.in_place || arguments.jobs == 1,
        "--in-place mutates the one checkout, so it cannot be combined with more than one job"
    );
    let output = session.project.root.join("target/mutants");
    let mut command = CommandSpec::new("cargo", &session.project.root).arg("mutants");
    if arguments.list {
        command = command.arg("--list");
    } else {
        command = command
            .args(["--cargo-arg=--locked", "--jobs", &arguments.jobs.to_string()])
            .args(["--output", &slashed(&output)])
            .env("PROPTEST_CASES", arguments.proptest_cases.to_string());
    }
    let options = [("--package", &arguments.package), ("--file", &arguments.file)];
    for (option, values) in options {
        command = command.args(values.iter().flat_map(|value| [option, value]));
    }
    if let Some(shard) = &arguments.shard {
        command = command.args(["--shard", shard]);
    }
    if let Some(diff) = &arguments.in_diff {
        command = command.args(["--in-diff", &slashed(&diff_file(session, diff, &output)?)]);
    }
    if arguments.in_place {
        command = command.arg("--in-place");
    }
    command = command.args(arguments.passthrough.iter().cloned());
    let status = session.status(&command)?;
    if arguments.list || !session.executes() {
        return Ok(exit_code(status));
    }
    let results = output.join("mutants.out");
    match status {
        0 => session.note("The tests caught every mutant")?,
        2 | 3 => {
            for outcome in ["caught", "missed", "timeout", "unviable"] {
                let mutants = std::fs::read_to_string(results.join(format!("{outcome}.txt"))).unwrap_or_default();
                session.note(&format!("{outcome}: {}", mutants.lines().count()))?;
                if matches!(outcome, "missed" | "timeout") && !mutants.is_empty() {
                    session.note(mutants.trim_end())?;
                }
            }
            session.note(&format!("The results are in {}", results.display()))?;
        }
        4 => session.note("The tests fail without mutations, so no mutant could be judged")?,
        _ => session.note(&format!("cargo-mutants failed with status {status}"))?,
    }
    Ok(exit_code(status))
}

/// Runs the mutation tests as a task, which fails for every mutant that survives.
///
/// # Errors
///
/// Returns an error when a mutant survives or the tests cannot run.
pub fn task(session: &Session<'_>) -> Result<()> {
    let arguments = MutantsArguments {
        jobs: 4,
        ..MutantsArguments::default()
    };
    if run(session, &arguments)? != ExitCode::SUCCESS {
        bail!("The tests missed mutants or could not judge them, as the log shows");
    }
    Ok(())
}

/// Returns the diff file, or writes the changes since a git ref to one.
fn diff_file(session: &Session<'_>, diff: &str, output: &Path) -> Result<PathBuf> {
    let path = Path::new(diff);
    if path.is_file() {
        return Ok(std::path::absolute(path)?);
    }
    let file = output.join("in-diff.patch");
    let command = CommandSpec::new("git", &session.project.root).args(["diff", diff, "--", "."]);
    session
        .run_to_file(&command, &file, Output::Standard)
        .with_context(|| format!("Failed to compare the working tree with {diff}"))?;
    Ok(file)
}

/// Returns the exit code of a process status.
fn exit_code(status: i32) -> ExitCode {
    u8::try_from(status).map_or(ExitCode::FAILURE, ExitCode::from)
}
