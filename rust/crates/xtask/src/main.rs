//! The `audiobatch-xtask` binary, which runs the repository tasks of the root `xtask.toml`.
//!
//! It is the generic xtask runner with the project builtins registered,
//! and it never hands a run over to the `runner` command of the task file, which is this binary itself.
//! Only an installed generic `xtask` follows that setting to get here.
//! `cargo xtask` runs it through the alias in `.cargo/config.toml`.

mod cargo;
mod clang_tidy;
mod cmake;
mod commands;
mod cpp_artifacts;
mod files;
mod format;
mod lint;
mod msvc;
mod normalization_corpus;
mod options;
mod paths;
mod pool;
mod session;
mod test_plugin;
mod tools;

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser as _;
use cli_tools_xtask::{ColorStyle, Runner, TaskActionResult, TaskContext, init_colors};

use crate::clang_tidy::Databases;
use crate::commands::{Cli, is_general_help};
use crate::options::{Options, Scope};
use crate::paths::Project;
use crate::session::Session;

/// The builtins of `xtask.toml` that only run commands, by the name the task file refers to them by.
const TASKS: [(&str, Task); 12] = [
    ("format-cpp", |session, options| {
        format::cpp(session, options.write_format)
    }),
    ("format-cmake", |session, options| {
        format::cmake(session, options.write_format)
    }),
    ("format-rust", |session, options| {
        format::rust(session, options.write_format)
    }),
    ("format-shell", |session, options| {
        format::shell(session, options.write_format)
    }),
    ("format-python", |session, options| {
        format::python(session, options.write_format)
    }),
    ("format-json", |session, options| {
        format::json(session, options.write_format)
    }),
    ("format-prose", |session, options| {
        format::prose(session, options.write_format)
    }),
    ("lint-rust", lint::rust),
    ("lint-shell", lint::shell),
    ("lint-cpp", |session, options| {
        clang_tidy::run(session, options, Databases::Debug)
    }),
    ("lint-cpp-realtime", |session, options| {
        clang_tidy::run(session, options, Databases::Realtime)
    }),
    ("lint-cpp-fuzz", |session, options| {
        clang_tidy::run(session, options, Databases::Fuzz)
    }),
];

/// A task that runs its commands through a session.
type Task = fn(&Session<'_>, Options) -> Result<()>;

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

/// Builds the task runner with every project builtin that `xtask.toml` refers to.
fn runner(options: Options) -> Runner {
    // Several tasks compile at the same time, but rarely more than two at once with full use of their jobs.
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let jobs = cores.div_ceil(2);
    let mut runner = Runner::new()
        .builtin(normalization_corpus::BUILTIN_NAME, normalization_corpus::run)
        .builtin(cpp_artifacts::BUILTIN_NAME, cpp_artifacts::run)
        .builtin(test_plugin::BUILTIN_NAME, test_plugin::run);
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

    use cli_tools_xtask::TaskFile;

    use super::runner;
    use crate::options::Options;

    /// Groups the task file defines, each of which must list at least one task.
    const GROUPS: [&str; 12] = [
        "check",
        "test",
        "audits",
        "cross",
        "coverage",
        "fuzz",
        "mutants",
        "deny",
        "all-checks",
        "prerequisites",
        "bump",
        "update",
    ];

    /// Returns the repository's task file.
    fn task_file_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../xtask.toml")
    }

    /// Returns the tasks that the runner would run for the arguments, with the repository's task file.
    fn resolve(arguments: &[&str]) -> Vec<String> {
        let mut argv: Vec<OsString> = vec!["xtask".into(), "--config".into(), task_file_path().into()];
        argv.extend(arguments.iter().map(OsString::from));
        runner(Options::default())
            .resolve_task_ids(&argv)
            .unwrap_or_else(|error| panic!("{arguments:?} resolves: {error:#}"))
    }

    /// Returns whether a task limited to these `platforms` runs on the current operating system.
    /// An empty list means every platform, and `unix` covers every platform except Windows,
    /// matching how the runner filters tasks.
    fn runs_on_this_platform(platforms: &[String]) -> bool {
        platforms.is_empty()
            || platforms.iter().any(|platform| {
                platform == std::env::consts::OS || (platform == "unix" && std::env::consts::OS != "windows")
            })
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
                    .any(|task| &task.id == id && runs_on_this_platform(&task.platforms))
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

    #[test]
    fn the_default_run_is_the_check_group() {
        assert_eq!(resolve(&[]), resolve(&["check"]));
    }

    #[test]
    fn a_scope_keeps_only_its_projects() {
        let rust = resolve(&["--scope", "rust", "test"]);
        assert!(rust.iter().any(|task| task.starts_with("rust-")));
        assert!(
            rust.iter()
                .all(|task| !task.starts_with("cpp-") && !task.starts_with("image-control-"))
        );
        let audiobatch = resolve(&["--scope", "audiobatch", "test"]);
        assert!(audiobatch.iter().any(|task| task.starts_with("cpp-")));
        assert!(audiobatch.iter().any(|task| task.starts_with("rust-")));
        assert!(audiobatch.iter().all(|task| !task.starts_with("image-control-")));
    }
}
