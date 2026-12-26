//! The direct subcommands with typed options, which run task groups of `xtask.toml` with those options.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use clap::{Args, Parser, Subcommand};
use cli_tools_xtask::find_task_file;

use crate::bundle::{self, BuildContext, FormatSelection};
use crate::coverage::{self, CoverageArguments};
use crate::fuzz::{self, FuzzArguments};
use crate::install::InstallArguments;
use crate::installer::{Formats, PackageOptions};
use crate::mutants::{self, MutantsArguments};
use crate::options::{
    BuildOptions, BuildType, FileSelection, LintOptions, Options, PluginSelection, Scope, TestOptions,
};
use crate::parity::{self, ParityArguments};
use crate::paths::{Generator, Project, XTASK_CRATE, slashed};
use crate::session::Session;
use crate::version::{self, BumpArguments};
use crate::{cores, digest, jobs_per_task, runner, user_guide};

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
    /// Limit the run to a project: cpp, rust, audiobatch for both applications, or plugins.
    /// Use plugins-cpp or plugins-rust for one implementation of the plugins
    #[arg(short = 'S', long)]
    scope: Option<String>,
    /// Maximum number of tasks to run at the same time
    #[arg(short, long)]
    jobs: Option<usize>,
    /// Stop starting new tasks after the first failure
    #[arg(short = 'F', long)]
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

/// Arguments of the build subcommand.
#[derive(Args, Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent command line option"
)]
pub struct BuildArguments {
    /// Build without optimizations
    #[arg(short = 'D', long)]
    debug: bool,
    /// Build the CLIs without the GUIs
    #[arg(short = 'l', long)]
    cli_only: bool,
    /// Delete the `CMake` build directories first. The compiler cache and the Cargo artifacts are kept
    #[arg(short, long)]
    clean: bool,
    /// Generator and compiler of the C++ projects
    #[arg(short, long, value_enum, default_value_t)]
    generator: Generator,
    /// Generate the project for the IDE of this platform and open it instead of building
    #[arg(short = 'o', long, conflicts_with = "generator")]
    open: bool,
    /// Build only this plugin
    #[arg(short = 'P', long, value_enum, default_value_t)]
    plugin: PluginSelection,
    /// Also build the `AUv3` of `ImageControl`, on macOS
    #[arg(short, long)]
    auv3: bool,
    /// Options of the task runner.
    #[command(flatten)]
    runner: RunnerArguments,
}

/// Arguments of the test subcommand.
#[derive(Args, Clone, Debug)]
pub struct TestArguments {
    /// Tests to run
    #[arg(short, long, value_enum, default_value_t)]
    tier: Tier,
    /// Test the Release builds. For the Rust application these are only the tests of the core
    #[arg(short, long)]
    release: bool,
    /// Also validate the plugin formats with pluginval and clap-validator, without installing them
    #[arg(short = 'V', long)]
    validate: bool,
    /// Strictness of pluginval, from 5 to 10
    #[arg(short = 'L', long, default_value_t = TestOptions::default().validation_level, value_parser = clap::value_parser!(u8).range(5..=10))]
    validation_level: u8,
    /// Show the window of the driven C++ GUI tests, with a delay in milliseconds after each step
    #[arg(short = 'W', long, value_name = "DELAY", num_args = 0..=1, default_missing_value = "0")]
    visible: Option<u32>,
    /// Options of the task runner.
    #[command(flatten)]
    runner: RunnerArguments,
}

/// Arguments of the bundle subcommand.
#[derive(Args, Clone, Debug)]
pub struct BundleArguments {
    /// Plugin to package
    #[arg(value_enum, default_value_t)]
    plugin: PluginSelection,
    /// Package the Release build instead of Debug
    #[arg(short, long)]
    release: bool,
    /// Package the existing build of the selected profile without compiling
    #[arg(short = 'N', long)]
    no_build: bool,
    /// Formats to package
    #[arg(short, long, value_enum, default_value_t)]
    format: FormatSelection,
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

/// Arguments of the guides subcommand.
#[derive(Args, Clone, Debug)]
pub struct GuideArguments {
    /// Check that the pages match their sources without changing files
    #[arg(short, long)]
    check: bool,
}

/// Arguments of the lint subcommand.
#[derive(Args, Clone, Debug)]
pub struct LintArguments {
    /// Apply the fixes that Clippy and clang-tidy offer, also in a dirty working tree
    #[arg(short, long)]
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

/// Arguments of the package subcommand.
#[derive(Args, Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent command line option"
)]
pub struct PackageArguments {
    /// Directory for the installers instead of dist/windows or dist/macos
    #[arg(short, long, value_name = "DIRECTORY")]
    output_dir: Option<PathBuf>,
    /// Package only this plugin
    #[arg(short = 'P', long, value_enum, default_value_t)]
    plugin: PluginSelection,
    /// Plugin formats to include. Only the Rust plugins have a CLAP, and only macOS has Audio Units
    #[arg(short, long, value_enum, default_value_t)]
    formats: Formats,
    /// Delete the distribution builds first
    #[arg(short, long, conflicts_with = "no_build")]
    clean: bool,
    /// Package the existing distribution builds without building them
    #[arg(short = 'N', long)]
    no_build: bool,
    /// Sign the payloads and the installers, with a Developer ID on macOS or an Authenticode certificate on Windows.
    /// The certificates come from the environment or `.env.local`
    #[arg(short, long)]
    sign: bool,
    /// Sign the installers, submit each to Apple's notary service as soon as it is built,
    /// and staple the tickets at the end, on macOS
    #[arg(short = 'z', long)]
    notarize: bool,
    /// Options of the task runner.
    #[command(flatten)]
    runner: RunnerArguments,
}

/// The kinds of tests that the test subcommand can run.
#[derive(Clone, Copy, Debug, Default, clap::ValueEnum)]
pub enum Tier {
    /// Unit and service tests
    #[default]
    Unit,
    /// Executable-level contracts of the CLIs
    Cli,
    /// Driven GUI workflows. The C++ ones take over the pointer and keyboard focus
    Gui,
    /// Rust documentation tests
    Doc,
}

/// The direct subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Build both applications in Release, or the projects of a scope, without installing anything
    Build(BuildArguments),
    /// Test both applications and the plugins, or the projects of a scope. Runs the Debug unit tests by default
    Test(TestArguments),
    /// Package the formats of the Rust plugins without signing them, which the build subcommand does as well
    Bundle(BundleArguments),
    /// Format every source file, or check the formatting
    Format(FormatArguments),
    /// Build the HTML user guides from docs/user-guide, which the format subcommand does as well
    Guides(GuideArguments),
    /// Lint the Rust, C++, shell, and Python sources and the workflows, without fixing anything by default
    Lint(LintArguments),
    /// Build the fuzz targets of a project, replay their corpora, and fuzz them for a bounded time, on macOS
    Fuzz(FuzzArguments),
    /// Measure the test coverage of a project
    Coverage(CoverageArguments),
    /// Change the Rust logic and expect a test to notice, which shows what the tests miss
    Mutants(MutantsArguments),
    /// Compare the results of the C++ and Rust CLIs for the same files
    Parity(ParityArguments),
    /// Install both applications and all plugins for this user, or the projects of a scope, after building them
    Install(InstallArguments),
    /// Build the installers of both applications and all plugins for distribution, or of the projects of a scope
    Package(PackageArguments),
    /// Bump the version of the applications or of a plugin, by default the patch version of both applications
    Bump(BumpArguments),
    /// Succeed only when this binary was built from the sources of this checkout
    IsCurrent,
}

impl RunnerArguments {
    /// Returns the name of the selected projects.
    pub fn scope(&self) -> Option<&str> {
        self.scope.as_deref()
    }

    /// Returns whether commands are only printed.
    pub const fn is_dry_run(&self) -> bool {
        self.dryrun
    }

    /// Returns the default choices for the selected projects.
    pub fn options(&self) -> Options {
        Options {
            scope: Scope::from_arguments(self.arguments(&[])),
            single_task: matches!(
                self.scope.as_deref(),
                Some("cpp" | "rust" | "plugins-cpp" | "plugins-rust")
            ),
            ..Options::default()
        }
    }

    /// Returns the command line of the task runner for these options and the tasks or groups.
    pub fn arguments(&self, tasks: &[&str]) -> Vec<OsString> {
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

impl BuildArguments {
    /// Builds the selected projects, both applications by default.
    fn run(mut self) -> Result<ExitCode> {
        self.runner.scope.get_or_insert_with(|| "audiobatch".to_owned());
        let ide = if cfg!(windows) {
            Generator::VisualStudio
        } else {
            Generator::Xcode
        };
        let options = Options {
            build: BuildOptions {
                cli_only: self.cli_only,
                clean: self.clean,
                open: self.open,
                generator: if self.open { ide } else { self.generator },
                auv3: self.auv3,
                plugins: self.plugin,
            },
            ..self.runner.options()
        };
        let group = if self.debug { "build-debug" } else { "build-release" };
        runner(options).run_with_args(&self.runner.arguments(&[group]))
    }
}

impl TestArguments {
    /// Tests the selected projects.
    fn run(self) -> Result<ExitCode> {
        let options = Options {
            test: TestOptions {
                visible: self.visible,
                validation_level: self.validation_level,
            },
            ..self.runner.options()
        };
        let build_type = if self.release { "release" } else { "debug" };
        let tier = match self.tier {
            Tier::Unit => format!("test-unit-{build_type}"),
            Tier::Cli => format!("test-cli-{build_type}"),
            Tier::Gui => format!("test-gui-{build_type}"),
            Tier::Doc => "test-doc".to_owned(),
        };
        let validate = format!("validate-{build_type}");
        let mut groups = vec![tier.as_str()];
        if self.validate {
            groups.push(&validate);
        }
        runner(options).run_with_args(&self.runner.arguments(&groups))
    }
}

impl BundleArguments {
    /// Packages the plugins in the terminal and prints the paths of the packages.
    fn run(self) -> Result<ExitCode> {
        let project = repository()?;
        let session = Session::terminal(&project, jobs_per_task());
        let build_type = if self.release {
            BuildType::Release
        } else {
            BuildType::Debug
        };
        for product in bundle::products(self.plugin) {
            let context = BuildContext::new(&project, product, build_type)?;
            for path in bundle::run(&session, &context, self.format, self.no_build)? {
                println!("{}", slashed(&path));
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl PackageArguments {
    /// Builds the installers of the selected projects.
    fn run(self) -> Result<ExitCode> {
        let output = self.output_dir.map(std::path::absolute).transpose()?;
        let options = Options {
            build: BuildOptions {
                plugins: self.plugin,
                ..BuildOptions::default()
            },
            package: PackageOptions {
                // The options are shared by tasks on several threads for the whole run.
                output: output.map(|directory| &*Box::leak(directory.into_boxed_path())),
                clean: self.clean,
                no_build: self.no_build,
                sign: self.sign || self.notarize,
                notarize: self.notarize,
                formats: self.formats,
            },
            ..self.runner.options()
        };
        let mut tasks = vec!["package"];
        if self.notarize {
            tasks.push("notarize");
        }
        runner(options).run_with_args(&self.runner.arguments(&tasks))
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
            Self::Build(arguments) => arguments.run(),
            Self::Test(arguments) => arguments.run(),
            Self::Bundle(arguments) => arguments.run(),
            Self::Fuzz(arguments) => in_terminal(|session| fuzz::run(session, &arguments)),
            Self::Coverage(arguments) => in_terminal(|session| coverage::run(session, &arguments)),
            Self::Mutants(arguments) => {
                let project = repository()?;
                mutants::run(&Session::terminal(&project, cores()), &arguments)
            }
            Self::Parity(arguments) => in_terminal(|session| parity::run(session, &arguments)),
            Self::Install(arguments) => arguments.run(&Session::terminal(&repository()?, cores())),
            Self::Package(arguments) => arguments.run(),
            Self::Bump(arguments) => in_terminal(|session| version::bump(session, &arguments)),
            Self::IsCurrent => {
                let current = digest::sources(&repository()?.root.join(XTASK_CRATE))?;
                Ok(ExitCode::from(u8::from(current != env!("XTASK_SOURCE_DIGEST"))))
            }
            Self::Format(arguments) => {
                let options = Options {
                    write_format: !arguments.check,
                    ..arguments.runner.options()
                };
                runner(options).run_with_args(&arguments.runner.arguments(&["format"]))
            }
            Self::Guides(arguments) => in_terminal(|session| user_guide::build(session, !arguments.check)),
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

/// Runs a subcommand that is not a task, with every core and its output in the terminal.
fn in_terminal(run: impl FnOnce(&Session<'_>) -> Result<()>) -> Result<ExitCode> {
    run(&Session::terminal(&repository()?, cores()))?;
    Ok(ExitCode::SUCCESS)
}

/// Finds the repository of the current directory.
fn repository() -> Result<Project> {
    let location = find_task_file(&std::env::current_dir()?).context("No xtask.toml in this directory or above it")?;
    Ok(Project::native(location.root))
}

#[cfg(test)]
mod test_command_line {
    use clap::{CommandFactory as _, Parser as _};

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
    fn the_lint_options_separate_fixing_from_failing_fast() {
        Cli::command().debug_assert();
        for (option, fix, fail_fast) in [("-f", true, false), ("-F", false, true)] {
            let cli = Cli::try_parse_from(["audiobatch-xtask", "lint", option]).expect("the option parses");
            let Some(Command::Lint(arguments)) = cli.command else {
                panic!("lint is a direct subcommand");
            };
            assert_eq!(
                (arguments.fix, arguments.runner.fail_fast),
                (fix, fail_fast),
                "{option}"
            );
        }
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
