//! The `audiobatch-xtask` binary, which runs the repository tasks of the root `xtask.toml`.
//!
//! It is the generic xtask runner with the project builtins registered,
//! and it never hands a run over to the `runner` command of the task file, which is this binary itself.
//! Only an installed generic `xtask` follows that setting to get here.
//! `cargo xtask` runs it through the alias in `.cargo/config.toml`.

mod commands;
mod cpp_artifacts;
mod files;
mod format;
mod normalization_corpus;
mod options;
mod paths;
mod session;
mod test_plugin;
mod tools;

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser as _;
use cli_tools_xtask::{ColorStyle, Runner, TaskActionResult, TaskContext, init_colors};

use crate::commands::{Cli, is_general_help};
use crate::options::Options;
use crate::paths::Project;
use crate::session::Session;

/// The builtins of `xtask.toml` that only run commands, by the name the task file refers to them by.
const TASKS: [(&str, Task); 7] = [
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
];

/// A task that runs its commands through a session.
type Task = fn(&Session<'_>, &Options) -> Result<()>;

/// Runs the tasks the command line selects and returns the run result as the exit status.
fn main() -> ExitCode {
    init_colors();
    let command = match Cli::try_parse() {
        Ok(cli) => cli.command,
        Err(error) if is_general_help(&error) => None,
        Err(error) => error.exit(),
    };
    let Some(command) = command else {
        return runner(Options::default()).run();
    };
    command.run().unwrap_or_else(|error| {
        eprintln!("{} {error:#}", ColorStyle::stderr().red_bold("Error:"));
        ExitCode::FAILURE
    })
}

/// Builds the task runner with every project builtin that `xtask.toml` refers to.
fn runner(options: Options) -> Runner {
    let mut runner = Runner::new()
        .builtin(normalization_corpus::BUILTIN_NAME, normalization_corpus::run)
        .builtin(cpp_artifacts::BUILTIN_NAME, cpp_artifacts::run)
        .builtin(test_plugin::BUILTIN_NAME, test_plugin::run);
    for (name, task) in TASKS {
        runner = runner.builtin(name, move |context: &TaskContext, log: &Path| {
            let project = Project::native(context.repo_root.clone());
            task(&Session::new(&project, context, log), &options)?;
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
