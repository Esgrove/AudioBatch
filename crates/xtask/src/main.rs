//! The `audiobatch-xtask` binary, which runs the repository tasks of the root `xtask.toml`.
//!
//! It is the generic xtask runner with the project builtins registered,
//! and it never hands a run over to the `runner` command of the task file, which is this binary itself.
//! Only an installed generic `xtask` follows that setting to get here.
//! `cargo xtask` runs it through the alias in `.cargo/config.toml`.

mod apple;
mod audits;
mod bundle;
mod cargo;
mod clang_tidy;
mod cmake;
mod commands;
mod coverage;
mod cpp;
mod cpp_artifacts;
mod cpp_plugins;
mod digest;
mod failures;
mod files;
mod format;
mod fuzz;
mod install;
mod installer;
mod lint;
mod local_environment;
mod miri;
mod msvc;
mod mutants;
mod nextest;
mod normalization_corpus;
mod notices;
mod options;
mod parity;
mod paths;
mod pool;
mod publish;
mod rtsan;
mod rust;
mod sanitize;
mod session;
mod tasks;
mod tools;
mod user_guide;
mod validators;
mod version;

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser as _;
use cli_tools_xtask::{ColorStyle, Runner, TaskActionResult, TaskContext, init_colors};

use crate::commands::{Cli, is_general_help};
use crate::options::{Options, Scope};
use crate::paths::Project;
use crate::session::Session;
use crate::tasks::TASKS;

/// Runs the tasks the command line selects and returns the run result as the exit status.
fn main() -> ExitCode {
    init_colors();
    // Starts a compiler or CMake in the Visual Studio environment that the parent process loaded.
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().is_some_and(|argument| argument == msvc::SUBCOMMAND) {
        return report(msvc::run(&arguments.skip(1).collect::<Vec<_>>()));
    }
    let command = match Cli::try_parse() {
        Ok(cli) => cli.command,
        Err(error) if is_general_help(&error) => None,
        Err(error) => error.exit(),
    };
    let Some(command) = command else {
        let options = Options {
            scope: Scope::from_arguments(std::env::args_os().skip(1)),
            ..Options::default()
        };
        return runner(options).run();
    };
    report(command.run())
}

/// Returns the exit code of a result, printing its error.
fn report(result: Result<ExitCode>) -> ExitCode {
    result.unwrap_or_else(|error| {
        eprintln!("{} {error:#}", ColorStyle::stderr().red_bold("Error:"));
        ExitCode::FAILURE
    })
}

/// Returns how many parallel jobs the tools of one task may start.
/// Several tasks compile at the same time, but rarely more than two at once with full use of their jobs.
fn jobs_per_task() -> usize {
    cores().div_ceil(2)
}

/// Returns the number of logical cores.
fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

/// Builds the task runner with every project builtin that `xtask.toml` refers to.
fn runner(options: Options) -> Runner {
    let jobs = if options.single_task { cores() } else { jobs_per_task() };
    let mut runner = Runner::new()
        .builtin(normalization_corpus::BUILTIN_NAME, normalization_corpus::run)
        .builtin(cpp_artifacts::BUILTIN_NAME, cpp_artifacts::run);
    for (name, task) in TASKS {
        runner = runner.builtin(name, move |context: &TaskContext, log: &Path| {
            let project = Project::native(context.repo_root.clone());
            task(&Session::new(&project, jobs, context, log), options)?;
            Ok(if context.dry_run {
                TaskActionResult::DryRun
            } else {
                TaskActionResult::Passed
            })
        });
    }
    runner
}

#[cfg(test)]
mod test_task_file {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use cli_tools_xtask::{Platform, TaskFile};

    use super::runner;
    use crate::options::Options;

    /// Groups the task file defines, each of which must list at least one task.
    const GROUPS: [&str; 24] = [
        "check",
        "build-debug",
        "build-release",
        "format",
        "lint",
        "test-unit-debug",
        "test-unit-release",
        "test-cli-debug",
        "test-cli-release",
        "test-gui-debug",
        "test-gui-release",
        "test-doc",
        "test-all",
        "audits",
        "cross",
        "coverage",
        "fuzz",
        "mutants",
        "deny",
        "all-checks",
        "prerequisites",
        "package",
        "notarize",
        "update",
    ];

    /// Returns the repository's task file.
    fn task_file_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../xtask.toml")
    }

    /// Returns the tasks that the runner would run for the arguments, with the repository's task file.
    fn resolve(arguments: &[&str]) -> Vec<String> {
        let mut argv: Vec<OsString> = vec!["xtask".into(), "--config".into(), task_file_path().into()];
        argv.extend(arguments.iter().map(OsString::from));
        runner(Options::default())
            .resolve_task_ids(&argv)
            .unwrap_or_else(|error| panic!("{arguments:?} resolves: {error:#}"))
    }

    #[test]
    fn task_file_parses() {
        TaskFile::load(&task_file_path()).expect("xtask.toml parses");
    }

    #[test]
    fn every_group_lists_tasks() {
        let task_file = TaskFile::load(&task_file_path()).expect("xtask.toml parses");
        for group in GROUPS {
            let listed = task_file
                .groups
                .get(group)
                .unwrap_or_else(|| panic!("xtask.toml defines the {group} group"));
            assert!(!listed.tasks.is_empty(), "the {group} group lists no task");
        }
    }

    /// A group whose tasks are all limited to other platforms, such as the macOS-only fuzz group on Windows,
    /// resolves to no task, and every other group resolves to at least one.
    #[test]
    fn every_group_resolves_to_the_tasks_of_this_platform() {
        let task_file = TaskFile::load(&task_file_path()).expect("xtask.toml parses");
        for group in GROUPS {
            let has_task_here = task_file.groups[group].tasks.iter().any(|id| {
                task_file
                    .tasks
                    .iter()
                    .any(|task| &task.id == id && task.platform_mismatch(Platform::current()).is_none())
            });
            let tasks = resolve(&[group]);
            if has_task_here {
                assert!(!tasks.is_empty(), "the {group} group runs no task");
            } else {
                assert!(
                    tasks.is_empty(),
                    "the {group} group runs tasks of other platforms: {tasks:?}"
                );
            }
        }
    }

    /// The installers of each selected project are submitted before the only task that waits for Apple.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_notarized_package_ends_with_the_notarization() {
        let packages = ["package-cpp", "package-rust", "package-plugins", "package-plugins-rust"];
        let mut tasks = resolve(&["package", "notarize"]);
        tasks.sort_unstable();
        let mut expected = [&packages[..], &["notarize-installers"]].concat();
        expected.sort_unstable();
        assert_eq!(tasks, expected);
        assert!(!resolve(&["package"]).contains(&"notarize-installers".to_owned()));
        let task_file = TaskFile::load(&task_file_path()).expect("xtask.toml parses");
        let notarization = task_file.tasks.iter().find(|task| task.id == "notarize-installers");
        assert_eq!(notarization.expect("the task exists").after, packages);
    }

    #[test]
    fn the_default_run_is_the_check_group() {
        assert_eq!(resolve(&[]), resolve(&["check"]));
    }

    #[test]
    fn a_scope_keeps_only_its_projects() {
        for (scope, expected) in [
            ("rust", &["test-rust"][..]),
            ("cpp", &["test-cpp-debug"]),
            ("audiobatch", &["test-cpp-debug", "test-rust"]),
            ("plugins", &["test-plugins-debug", "test-plugins-rust-debug"]),
        ] {
            let mut tasks = resolve(&["--scope", scope, "test-unit-debug"]);
            tasks.retain(|task| task.starts_with("test-"));
            tasks.sort_unstable();
            assert_eq!(tasks, expected, "{scope}");
        }
    }

    /// The C++ GUI tests take over the pointer and keyboard focus, so nothing that runs by default includes them.
    #[test]
    fn everyday_groups_leave_the_desktop_alone() {
        for group in [
            "check",
            "update",
            "test-unit-debug",
            "test-unit-release",
            "test-cli-debug",
            "test-cli-release",
        ] {
            let tasks = resolve(&[group]);
            assert!(!tasks.iter().any(|task| task.starts_with("test-cpp-gui")), "{group}");
        }
    }
}
