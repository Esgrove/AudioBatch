//! The direct subcommands with typed options, which run task groups of `xtask.toml` with those options.

use std::ffi::OsString;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};

use crate::options::{FileSelection, LintOptions, Options, Scope};
use crate::runner;

/// Leaves everything that is not a direct subcommand to the task runner, including its own help.
#[derive(Debug, Parser)]
#[command(
    name = env!("CARGO_BIN_NAME"),
    version,
    disable_help_subcommand = true,
    subcommand_precedence_over_arg = true
)]
pub struct Cli {
    /// Direct subcommand, when one is given.
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Arguments that the task runner parses itself.
    #[arg(num_args = 0.., allow_hyphen_values = true, trailing_var_arg = true)]
    _runner_arguments: Vec<OsString>,
}

/// Options that every direct subcommand passes on to the task runner.
#[derive(Args, Clone, Debug, Default)]
pub struct RunnerArguments {
    /// Limit the run to a project: cpp, rust, plugins, or audiobatch for both applications
    #[arg(short = 'S', long)]
    scope: Option<String>,
    /// Maximum number of tasks to run at the same time
    #[arg(short, long)]
    jobs: Option<usize>,
    /// Stop starting new tasks after the first failure
    #[arg(short, long)]
    fail_fast: bool,
    /// Print the commands without running them
    #[arg(short, long)]
    dryrun: bool,
    /// Print commands as they run
    #[arg(short, long)]
    verbose: bool,
    /// Output style: rich, ci, or plain
    #[arg(short = 'O', long)]
    output: Option<String>,
    /// When to use ANSI colors: auto, always, or never
    #[arg(short = 'K', long)]
    color: Option<String>,
}

/// Arguments of the format subcommand.
#[derive(Args, Clone, Debug)]
pub struct FormatArguments {
    /// Check the formatting without changing files
    #[arg(short, long)]
    check: bool,
    /// Options of the task runner.
    #[command(flatten)]
    runner: RunnerArguments,
}

/// Arguments of the lint subcommand.
#[derive(Args, Clone, Debug)]
pub struct LintArguments {
    /// Apply the fixes that Clippy and clang-tidy offer, also in a dirty working tree
    #[arg(long)]
    fix: bool,
    /// Lint only the C++ sources changed since the last commit, including new ones and the ones of changed headers
    #[arg(short = 'C', long, conflicts_with = "staged")]
    changed: bool,
    /// Lint only the C++ sources with staged changes, or with a header that has them
    #[arg(short, long)]
    staged: bool,
    /// Options of the task runner.
    #[command(flatten)]
    runner: RunnerArguments,
}

/// The direct subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Format every source file, or check the formatting
    Format(FormatArguments),
    /// Lint the Rust, C++, shell, and Python sources and the workflows, without fixing anything by default
    Lint(LintArguments),
}

impl RunnerArguments {
    /// Returns the default choices for the selected projects.
    fn options(&self) -> Options {
        Options {
            scope: Scope::from_arguments(self.arguments(&[])),
            ..Options::default()
        }
    }

    /// Returns the command line of the task runner for these options and the tasks or groups.
    fn arguments(&self, tasks: &[&str]) -> Vec<OsString> {
        let mut arguments = vec![env!("CARGO_BIN_NAME").to_owned()];
        arguments.extend(tasks.iter().map(|&task| task.to_owned()));
        let jobs = self.jobs.map(|jobs| jobs.to_string());
        for (name, value) in [
            ("--scope", &self.scope),
            ("--jobs", &jobs),
            ("--output", &self.output),
            ("--color", &self.color),
        ] {
            if let Some(value) = value {
                arguments.extend([name.to_owned(), value.clone()]);
            }
        }
        for (name, enabled) in [
            ("--fail-fast", self.fail_fast),
            ("--dryrun", self.dryrun),
            ("--verbose", self.verbose),
        ] {
            if enabled {
                arguments.push(name.to_owned());
            }
        }
        arguments.into_iter().map(OsString::from).collect()
    }
}

impl Command {
    /// Runs the tasks of the subcommand.
    ///
    /// # Errors
    ///
    /// Returns an error when the task runner cannot start.
    pub fn run(self) -> Result<ExitCode> {
        match self {
            Self::Format(arguments) => {
                let options = Options {
                    write_format: !arguments.check,
                    ..arguments.runner.options()
                };
                runner(options).run_with_args(&arguments.runner.arguments(&["format"]))
            }
            Self::Lint(arguments) => {
                let files = match (arguments.changed, arguments.staged) {
                    (true, _) => FileSelection::Changed,
                    (_, true) => FileSelection::Staged,
                    _ => FileSelection::All,
                };
                let options = Options {
                    lint: LintOptions {
                        fix: arguments.fix,
                        files,
                    },
                    ..arguments.runner.options()
                };
                runner(options).run_with_args(&arguments.runner.arguments(&["lint"]))
            }
        }
    }
}

/// Returns whether the error is a request for the general help, which the task runner prints with its tasks.
pub fn is_general_help(error: &clap::Error) -> bool {
    error.kind() == clap::error::ErrorKind::DisplayHelp
        && error
            .to_string()
            .lines()
            .any(|line| line.starts_with(concat!("Usage: ", env!("CARGO_BIN_NAME"), " [")))
}

#[cfg(test)]
mod test_command_line {
    use clap::Parser as _;

    use super::{Cli, Command, is_general_help};

    #[test]
    fn the_task_runner_keeps_its_own_arguments() {
        for arguments in [
            &["check", "-S", "rust"][..],
            &["--dryrun", "all-checks"],
            &["list"],
            &[],
        ] {
            let command_line = std::iter::once(&"audiobatch-xtask").chain(arguments);
            let cli = Cli::try_parse_from(command_line).expect("the arguments pass through");
            assert!(cli.command.is_none(), "{arguments:?}");
        }
        let help = Cli::try_parse_from(["audiobatch-xtask", "--help"]).expect_err("help is an error");
        assert!(is_general_help(&help));
    }

    #[test]
    fn subcommands_have_their_own_help_and_pass_the_runner_options_on() {
        let help = Cli::try_parse_from(["audiobatch-xtask", "format", "--help"]).expect_err("help is an error");
        assert!(!is_general_help(&help));
        let cli = Cli::try_parse_from(["audiobatch-xtask", "format", "-S", "cpp", "-j", "2", "-dv", "--check"])
            .expect("the options parse");
        let Some(Command::Format(arguments)) = cli.command else {
            panic!("format is a direct subcommand");
        };
        assert!(arguments.check);
        assert_eq!(
            arguments.runner.arguments(&["format"]),
            [
                "audiobatch-xtask",
                "format",
                "--scope",
                "cpp",
                "--jobs",
                "2",
                "--dryrun",
                "--verbose"
            ]
        );
    }
}
