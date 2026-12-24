//! Builds the Rust tests once and runs parts of them from the built executables.
//!
//! Cargo locks its artifact directory during a build, so only the build task takes the `cargo-target` lock.
//! The tasks that run the tests read the list of executables that the build wrote, and never start Cargo's build again.

use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::{CommandSpec, run_capture};

use crate::cargo::{self, PLUGIN_PACKAGES};
use crate::normalization_corpus::REQUIRE_VARIABLE;
use crate::options::{BuildType, Options};
use crate::paths::{Platform, Project, slashed};
use crate::session::Session;

/// Directory in Cargo's artifact directory for the diagnostics that CI uploads after a failure.
pub const ARTIFACTS: &str = "integration-artifacts";
/// Name of the application CLI, which the test build produces for the tests that start it.
const CLI: &str = "audiobatch-rs";
/// Selects the tests that drive the real GUI.
const GUI_TESTS: &str = "test(integration_tests::)";

/// Builds every test, example, and tested executable of the scope and writes the list of test executables.
///
/// # Errors
///
/// Returns an error when the build fails or the list cannot be written.
pub fn build(session: &Session<'_>, options: Options) -> Result<()> {
    let command = |action: &[&str]| {
        cargo::command(session, "nextest")
            .args(action.iter().copied())
            .args(cargo::selection(options.scope))
    };
    session.run(&command(&["run", "--no-run"]))?;
    let list = command(&[
        "list",
        "--list-type",
        "binaries-only",
        "--message-format",
        "json",
        "--cargo-quiet",
    ]);
    if !session.executes() {
        return session.run(&list);
    }
    let output = run_capture(&list)?;
    ensure!(
        output.success,
        "Listing the test executables failed:\n{}",
        output.stderr
    );
    let path = binaries_file(session.project);
    std::fs::write(&path, output.stdout).with_context(|| format!("Failed to write {}", path.display()))
}

/// Runs the unit and service tests of the applications and the shared crates.
///
/// # Errors
///
/// Returns an error when a test fails.
pub fn unit(session: &Session<'_>, _options: Options) -> Result<()> {
    let filter = format!("not {GUI_TESTS} and not ({})", plugin_filter());
    let command = run_built(session)
        .args(["--no-fail-fast", "--success-output", "final", "-E", &filter])
        .env(REQUIRE_VARIABLE, corpus_requirement(session));
    run(session, &command, "unit")
}

/// Runs the tests that drive the real GUI.
///
/// # Errors
///
/// Returns an error when a test fails.
pub fn gui(session: &Session<'_>, _options: Options) -> Result<()> {
    let filter = format!("package(=audiobatch-gui) and {GUI_TESTS}");
    let command = run_built(session)
        .args(["--no-fail-fast", "--failure-output", "immediate-final", "-E", &filter])
        .env(REQUIRE_VARIABLE, corpus_requirement(session));
    run(session, &command, "gui-integration")
}

/// Runs the executable-level contracts against the CLI that the test build produced.
///
/// # Errors
///
/// Returns an error when the CLI is missing or a contract fails.
pub fn cli(session: &Session<'_>, _options: Options) -> Result<()> {
    let project = session.project;
    let suffix = project.platform.executable_suffix();
    let cli = project.target.join(format!("debug/{CLI}{suffix}"));
    session.run(
        &CommandSpec::new("uv", &project.root)
            .args(["run", "--script", "tests/cli_integration.py", "--cli", &slashed(&cli)])
            .args(["--artifacts", &slashed(&project.target.join(ARTIFACTS).join("cli"))]),
    )
}

/// Runs the tests of the core in Release, whose numeric results must match the ones without optimizations.
/// The normalization of the CLI depends on the Windows codecs, so it is included there.
///
/// # Errors
///
/// Returns an error when the build or a test fails.
pub fn optimized(session: &Session<'_>, _options: Options) -> Result<()> {
    let mut command = cargo::command(session, "nextest").args(["run", "--release", "-p", "audiobatch-core"]);
    if session.project.platform == Platform::Windows {
        command = command.args([
            "-p",
            "audiobatch-cli",
            "-E",
            "package(audiobatch-core) | (package(audiobatch-cli) & test(run::test_run_analysis::normalize_))",
        ]);
    }
    let command = command
        .args(["--test-threads", &session.jobs.to_string(), "--no-fail-fast"])
        .env(REQUIRE_VARIABLE, corpus_requirement(session));
    run(session, &command, "optimized")
}

/// Runs the documentation tests, which nextest does not support.
///
/// # Errors
///
/// Returns an error when the build or a test fails.
pub fn doc(session: &Session<'_>, options: Options) -> Result<()> {
    session.run(
        &cargo::command(session, "test")
            .arg("--doc")
            .args(cargo::selection(options.scope)),
    )
}

/// Returns the command that runs the tests of the Rust plugins in a build type, without the packages they load.
pub fn plugins(session: &Session<'_>, build_type: BuildType) -> CommandSpec {
    let command = match build_type {
        BuildType::Debug => run_built(session).args(["-E", &plugin_filter()]),
        BuildType::Release => cargo::command(session, "nextest")
            .args(["run", "--release", "--all-features"])
            .args(PLUGIN_PACKAGES.iter().flat_map(|package| ["--package", package]))
            .args(["--test-threads", &session.jobs.to_string()]),
    };
    command.arg("--no-fail-fast")
}

/// Runs a nextest command, and keeps the `JUnit` report that the CI profile writes as a diagnostic of the tier.
///
/// # Errors
///
/// Returns an error when a test fails.
pub fn run(session: &Session<'_>, command: &CommandSpec, tier: &str) -> Result<()> {
    let automated = std::env::var_os("CI").is_some_and(|value| !value.is_empty());
    let profile = std::env::var("NEXTEST_PROFILE").ok();
    if !automated || profile.as_deref().is_some_and(|profile| profile != "ci") {
        return session.run(command);
    }
    let result = session.run(&command.clone().env("NEXTEST_PROFILE", "ci"));
    let report = session.project.root.join("target/nextest/ci/junit.xml");
    if session.executes() && report.is_file() {
        let directory = session.project.target.join(ARTIFACTS);
        std::fs::create_dir_all(&directory)?;
        std::fs::copy(&report, directory.join(format!("junit-{tier}.xml")))?;
    }
    result
}

/// Returns the file that lists the built test executables.
fn binaries_file(project: &Project) -> PathBuf {
    project.target.join("nextest-binaries.json")
}

/// Starts a run of the tests that the build task built.
fn run_built(session: &Session<'_>) -> CommandSpec {
    CommandSpec::new("cargo", &session.project.root)
        .args(["nextest", "run", "--binaries-metadata"])
        .arg(slashed(&binaries_file(session.project)))
        .args(["--test-threads", &session.jobs.to_string()])
}

/// Selects the packages of the Rust plugins.
fn plugin_filter() -> String {
    PLUGIN_PACKAGES
        .map(|package| format!("package(={package})"))
        .join(" or ")
}

/// Returns whether the tests must cover the whole corpus, which CI states itself.
fn corpus_requirement(session: &Session<'_>) -> String {
    std::env::var(REQUIRE_VARIABLE)
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| session.variable(REQUIRE_VARIABLE))
        .unwrap_or_else(|| "0".to_owned())
}

#[cfg(test)]
mod test_plans {
    use std::path::PathBuf;

    use super::{build, optimized, unit};
    use crate::options::{Options, Scope};
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    /// Plans commands for a platform without running them.
    fn plan(platform: Platform, task: impl FnOnce(&Session<'_>)) -> Vec<String> {
        let project = Project {
            root: PathBuf::from("/repo"),
            platform,
            target: PathBuf::from("/repo/target"),
        };
        let session = Session::recording(&project, 4);
        task(&session);
        session.recorded()
    }

    #[test]
    fn the_build_uses_the_selection_of_the_lints() {
        let options = Options {
            scope: Scope::Applications,
            ..Options::default()
        };
        let commands = plan(Platform::Windows, |session| {
            build(session, options).expect("the commands are planned");
        });
        assert!(commands[0].contains("cargo nextest run --no-run --workspace --exclude image-control-dsp"));
        assert!(commands[0].ends_with("--all-features"));
        assert!(commands[1].contains("cargo nextest list --list-type binaries-only"));
    }

    #[test]
    fn the_unit_run_starts_no_build() {
        let commands = plan(Platform::Windows, |session| {
            unit(session, Options::default()).expect("the commands are planned");
        });
        assert_eq!(commands.len(), 1);
        assert!(commands[0].contains("cargo nextest run --binaries-metadata target/nextest-binaries.json"));
        assert!(!commands[0].contains("--workspace"));
    }

    #[test]
    fn only_windows_tests_the_cli_in_release() {
        let plan = |platform| {
            plan(platform, |session| {
                optimized(session, Options::default()).expect("the commands are planned");
            })
        };
        assert!(!plan(Platform::MacOs)[0].contains("audiobatch-cli"));
        assert!(plan(Platform::Windows)[0].contains("-p audiobatch-cli"));
    }
}
