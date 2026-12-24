//! Measures the code coverage of the tests of each project.
//!
//! A failed test does not prevent the reports, which then say that they are incomplete.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use clap::Args;
use cli_tools_xtask::CommandSpec;

use crate::cargo::{self, PLUGIN_PACKAGES};
use crate::cmake;
use crate::files;
use crate::nextest::ARTIFACTS;
use crate::options::AuditScope;
use crate::paths::{CppProject, Platform, slashed};
use crate::session::{Output, Session};

/// Files that the report of the C++ application leaves out: JUCE, the tests, fetched dependencies, and SDK headers.
const CPP_IGNORED: &str = "/(JUCE|tests|build|_deps)/|/Applications/Xcode|/Library/Developer";
/// Sources that the report of the C++ plugins covers. An exclusion could let code of the application in.
const PLUGIN_SOURCES: &[&str] = &[
    "cpp/image-control/src/*.cpp",
    "cpp/image-control/src/*.h",
    "cpp/ms-control/src/*.cpp",
    "cpp/ms-control/src/*.h",
    "cpp/plugin-shared/*.cpp",
    "cpp/plugin-shared/*.h",
    ":(exclude)cpp/plugin-shared/tests/*",
];
/// Name of the Rust CLI.
const RUST_CLI: &str = "audiobatch-rs";

/// Arguments of the coverage subcommand.
#[derive(Args, Clone, Debug)]
pub struct CoverageArguments {
    /// Project to measure: rust, or cpp and plugins-cpp on macOS
    #[arg(short = 'S', long, value_enum)]
    pub scope: AuditScope,
    /// Also write an LCOV report for editors and coverage services
    #[arg(short, long)]
    pub lcov: bool,
    /// Also write the HTML report and open it in the browser
    #[arg(short, long)]
    pub open: bool,
    /// Delete the previous coverage data first
    #[arg(short, long)]
    pub clean: bool,
    /// Only write the LCOV and HTML reports of the last Rust run, with its summary for a GitHub workflow
    #[arg(short, long, conflicts_with = "clean")]
    pub report_only: bool,
}

/// The instrumented executables of a C++ project with the files that its reports cover.
struct Report {
    /// Test executables and the executables that they start.
    executables: Vec<PathBuf>,
    /// Pattern of the files to leave out.
    ignored: Option<&'static str>,
    /// Files to cover, or none for every file that is not left out.
    sources: Vec<String>,
}

impl CoverageArguments {
    /// Returns the choices of the coverage tasks, which only write the LCOV report.
    pub const fn new(scope: AuditScope) -> Self {
        Self {
            scope,
            lcov: true,
            open: false,
            clean: false,
            report_only: false,
        }
    }
}

impl Report {
    /// Merges the profiles and writes the summary with the requested reports.
    fn write(&self, session: &Session<'_>, coverage: &Path, arguments: &CoverageArguments) -> Result<()> {
        let xcrun = |tool: &str| CommandSpec::new("xcrun", &session.project.root).arg(tool);
        let profile = coverage.join("coverage.profdata");
        let mut merge = xcrun("llvm-profdata").args(["merge", "-sparse"]);
        if session.executes() {
            for entry in std::fs::read_dir(coverage.join("raw"))? {
                let path = entry?.path();
                if path.extension() == Some(OsStr::new("profraw")) {
                    merge = merge.arg(slashed(&path));
                }
            }
        }
        session.run(&merge.args(["-o", &slashed(&profile)]))?;

        let command = |action: &str, options: &[&str]| {
            let mut command = xcrun("llvm-cov").arg(action);
            for (index, executable) in self.executables.iter().enumerate() {
                if index > 0 {
                    command = command.arg("-object");
                }
                command = command.arg(slashed(executable));
            }
            command = command.arg(format!("-instr-profile={}", slashed(&profile)));
            if let Some(ignored) = self.ignored {
                command = command.arg(format!("-ignore-filename-regex={ignored}"));
            }
            command
                .args(options.iter().copied())
                .args(self.sources.iter().map(String::as_str))
        };
        session.run(&command("report", &[]))?;
        if arguments.lcov {
            let path = coverage.join("lcov.info");
            session.run_to_file(&command("export", &["-format=lcov"]), &path, Output::Standard)?;
            session.summarize(&format!("LCOV report: {}", path.display()));
        }
        if arguments.open {
            let html = coverage.join("html");
            session.run(&command(
                "show",
                &["-format=html", &format!("-output-dir={}", slashed(&html))],
            ))?;
            session.run(&CommandSpec::new("open", &session.project.root).arg(slashed(&html.join("index.html"))))?;
        }
        Ok(())
    }
}

/// Measures the coverage of the selected project.
///
/// # Errors
///
/// Returns an error when the build, a test, or a report fails.
pub fn run(session: &Session<'_>, arguments: &CoverageArguments) -> Result<()> {
    ensure!(
        !arguments.report_only || arguments.scope == AuditScope::Rust,
        "--report-only needs --scope rust"
    );
    match arguments.scope {
        AuditScope::Cpp => cpp(session, arguments, CppProject::App),
        AuditScope::PluginsCpp => cpp(session, arguments, CppProject::Plugins),
        AuditScope::Rust if arguments.report_only => rust_reports(session, true, arguments.open, true),
        AuditScope::Rust => rust(session, arguments),
        AuditScope::PluginsRust => bail!("There is no coverage of the Rust plugins"),
    }
}

/// Builds a C++ project with the source based coverage of Clang and runs all of its tests.
fn cpp(session: &Session<'_>, arguments: &CoverageArguments, project: CppProject) -> Result<()> {
    ensure!(
        session.project.platform == Platform::MacOs,
        "The coverage builds of the C++ projects need macOS"
    );
    let application = project == CppProject::App;
    let build = session.project.instrumented_build(project, "coverage");
    let coverage = build.join("coverage");
    let profiles = coverage.join("raw");
    if session.executes() {
        // The profiles of an earlier run would be merged into this one.
        let stale = if arguments.clean { &coverage } else { &profiles };
        if stale.exists() {
            std::fs::remove_dir_all(stale).with_context(|| format!("Failed to delete {}", stale.display()))?;
        }
        std::fs::create_dir_all(&profiles)?;
    }
    let preset = format!("{}-macos-coverage", project.name());
    let mut configure = cmake::preset(session, "cmake", &preset);
    let targets = if application {
        configure = configure.arg("-DBUILD_TESTING=ON");
        &["AudioBatchTests", "AudioBatchIntegrationTests", "AudioBatchCli"][..]
    } else {
        &["ImageControlTests", "MSControlTests"]
    };
    session.run(&configure)?;
    session.run(
        &cmake::preset_build(session, &preset)
            .arg("--target")
            .args(targets.iter().copied()),
    )?;
    // Every executable and child process writes a file of its own, including the CLI that the contracts start.
    let pattern = slashed(&profiles.join("%m-%p.profraw"));
    let tests = session.run(&cmake::tests(session, &build, "Debug", &[]).env("LLVM_PROFILE_FILE", pattern));

    let outputs = build.join(project.directory());
    let artefact = |target: &str, name: &str| outputs.join(format!("{target}_artefacts/Debug/{name}"));
    let report = if application {
        Report {
            executables: vec![
                artefact("AudioBatchTests", "AudioBatchTests"),
                artefact("AudioBatchIntegrationTests", "AudioBatchIntegrationTests"),
                artefact("AudioBatchCli", "audiobatch"),
            ],
            ignored: Some(CPP_IGNORED),
            sources: Vec::new(),
        }
    } else {
        let root = &session.project.root;
        let sources = files::matching(session.project, PLUGIN_SOURCES)?;
        Report {
            executables: vec![outputs.join("ImageControlTests"), outputs.join("MSControlTests")],
            ignored: None,
            sources: sources.iter().map(|source| slashed(&root.join(source))).collect(),
        }
    };
    report.write(session, &coverage, arguments)?;
    tests.context("The coverage is incomplete, because tests failed")
}

/// Runs the Rust tests of the applications with coverage, and the contracts of the CLI against an instrumented build.
fn rust(session: &Session<'_>, arguments: &CoverageArguments) -> Result<()> {
    if arguments.clean {
        session.run(&llvm_cov(session, &["clean", "--workspace"]))?;
    }
    let mut command = llvm_cov(session, &["nextest"])
        .args(application_packages())
        .args(["--no-fail-fast", "--no-report"])
        .env("CARGO_BUILD_JOBS", session.jobs.to_string());
    if std::env::var_os("CI").is_some_and(|value| !value.is_empty()) && std::env::var_os("NEXTEST_PROFILE").is_none() {
        command = command.env("NEXTEST_PROFILE", "ci");
    }
    let tests = session.run(&command);
    let contracts = rust_cli(session);
    rust_reports(session, arguments.lcov, arguments.open, false)?;
    tests
        .and(contracts)
        .context("The coverage is incomplete, because tests failed")
}

/// Runs the contracts of the CLI, whose processes each write a profile next to the ones of the tests.
fn rust_cli(session: &Session<'_>) -> Result<()> {
    let target = rust_target(session);
    let show = CommandSpec::new("cargo", &session.project.root)
        .args(["llvm-cov", "show-env"])
        .env("CARGO_TARGET_DIR", slashed(&target));
    let environment = if session.executes() {
        parse_environment(&session.query(&show)?)
    } else {
        BTreeMap::new()
    };
    let instrumented = |mut command: CommandSpec| {
        command.env_set.extend(environment.clone());
        command.env(
            "LLVM_PROFILE_FILE",
            slashed(&target.join("rust-cli-integration-%m-%p.profraw")),
        )
    };
    session.run(&instrumented(cargo::command(session, "build").args([
        "--target-dir",
        &slashed(&target),
        "--bin",
        RUST_CLI,
    ])))?;
    let suffix = session.project.platform.executable_suffix();
    let cli = target.join(format!("debug/{RUST_CLI}{suffix}"));
    let artifacts = session.project.root.join("target").join(ARTIFACTS).join("cli-coverage");
    session.run(&instrumented(
        CommandSpec::new("uv", &session.project.root)
            .args(["run", "--script", "tests/cli_integration.py", "--cli", &slashed(&cli)])
            .args(["--artifacts", &slashed(&artifacts)]),
    ))
}

/// Writes the summary of the last Rust run, and its LCOV and HTML reports when requested.
/// They cover the packages that the run built, because `cargo llvm-cov report` cannot select packages.
fn rust_reports(session: &Session<'_>, lcov: bool, open: bool, for_workflow: bool) -> Result<()> {
    let directory = session.project.root.join("target/llvm-cov");
    let report = |options: &[&str]| llvm_cov(session, &["report"]).args(options.iter().copied());
    if session.executes() {
        std::fs::create_dir_all(&directory)?;
    }
    if lcov {
        let path = slashed(&directory.join("lcov.info"));
        session.run(&report(&["--lcov", "--output-path", &path]))?;
        session.summarize(&format!("LCOV report: {path}"));
    }
    if open || for_workflow {
        let mut command = report(&["--html", "--output-dir", &slashed(&directory)]);
        if open {
            command = command.arg("--open");
        }
        session.run(&command)?;
    }
    let summary = report(&["--summary-only"]);
    let step_summary = std::env::var_os("GITHUB_STEP_SUMMARY").filter(|_| for_workflow && session.executes());
    let Some(step_summary) = step_summary else {
        return session.run(&summary);
    };
    let text = session.query(&summary)?;
    println!("{text}");
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(step_summary)
        .and_then(|mut file| writeln!(file, "## Rust code coverage\n```text\n{text}\n```"))
        .context("Failed to write the step summary")
}

/// Returns a cargo-llvm-cov command that keeps the profiles, the builds, and the reports in one directory.
fn llvm_cov(session: &Session<'_>, arguments: &[&str]) -> CommandSpec {
    CommandSpec::new("cargo", &session.project.root)
        .arg("llvm-cov")
        .args(arguments.iter().copied())
        .env("CARGO_LLVM_COV_TARGET_DIR", slashed(&rust_target(session)))
}

/// Returns the artifact directory of the instrumented Rust builds.
fn rust_target(session: &Session<'_>) -> PathBuf {
    session.project.root.join("target/llvm-cov-target")
}

/// Returns the arguments that select every package except the ones of the plugins and this task runner.
fn application_packages() -> Vec<&'static str> {
    let mut arguments = vec!["--workspace"];
    arguments.extend(PLUGIN_PACKAGES.iter().flat_map(|package| ["--exclude", package]));
    arguments.extend(["--exclude", env!("CARGO_PKG_NAME")]);
    arguments
}

/// Parses the variables of `cargo llvm-cov show-env`, whose values can be in single quotes.
fn parse_environment(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| {
            let value = value
                .strip_prefix('\'')
                .and_then(|value| value.strip_suffix('\''))
                .unwrap_or(value);
            (name.to_owned(), value.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod test_parse_environment {
    use super::parse_environment;

    #[test]
    fn quotes_are_removed_and_flags_keep_their_equal_signs() {
        let environment =
            parse_environment("CARGO_LLVM_COV=1\nFLAGS='-Cinstrument-coverage\u{1f}--cfg=coverage'\nDIR='C:\\a b'\n");
        assert_eq!(environment["CARGO_LLVM_COV"], "1");
        assert_eq!(environment["FLAGS"], "-Cinstrument-coverage\u{1f}--cfg=coverage");
        assert_eq!(environment["DIR"], "C:\\a b");
    }
}

#[cfg(test)]
mod test_plans {
    use std::path::Path;

    use super::{AuditScope, CoverageArguments, run};
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    /// Plans the commands of a run on macOS in this repository.
    fn plan(arguments: &CoverageArguments) -> Vec<String> {
        let mut project = Project::native(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        project.platform = Platform::MacOs;
        let session = Session::recording(&project, 4);
        run(&session, arguments).expect("the run is planned");
        session.recorded()
    }

    #[test]
    fn the_application_merges_the_profiles_of_every_executable() {
        let commands = plan(&CoverageArguments::new(AuditScope::Cpp));
        assert_eq!(commands.len(), 6);
        assert_eq!(commands[0], "cmake --preset app-macos-coverage -DBUILD_TESTING=ON");
        assert!(commands[2].starts_with("LLVM_PROFILE_FILE='build/app-coverage/coverage/raw/%m-%p.profraw' ctest"));
        assert!(commands[4].contains("AudioBatchTests -object build/app-coverage/audiobatch/AudioBatchIntegration"));
        assert!(commands[5].contains("llvm-cov export") && commands[5].contains("-format=lcov"));
    }

    #[test]
    fn the_plugins_cover_only_their_own_sources() {
        let commands = plan(&CoverageArguments::new(AuditScope::PluginsCpp));
        let report = &commands[4];
        assert!(report.contains("cpp/ms-control/src/") && report.contains("cpp/plugin-shared/ui/"));
        assert!(!report.contains("audiobatch/src") && !report.contains("tests/"));
    }

    #[test]
    fn the_rust_reports_follow_the_packages_of_the_run() {
        let mut arguments = CoverageArguments::new(AuditScope::Rust);
        let commands = plan(&arguments);
        assert!(commands[0].contains("nextest") && commands[0].contains("--exclude ms-control-plugin-rs"));

        arguments.report_only = true;
        let commands = plan(&arguments);
        assert_eq!(commands.len(), 3);
        assert!(commands.iter().all(|command| !command.contains("--exclude")));
        assert!(commands[1].contains("--html") && !commands[1].contains("--open"));
    }
}
