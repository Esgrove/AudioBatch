//! The `audiobatch-xtask` binary, which runs the repository tasks of the root `xtask.toml`.
//!
//! It is the generic xtask runner with the project builtins registered,
//! and it never hands a run over to the `runner` command of the task file, which is this binary itself.
//! Only an installed generic `xtask` follows that setting to get here.
//! `cargo xtask` runs it through the alias in `.cargo/config.toml`.

mod cpp_artifacts;
mod normalization_corpus;
mod test_plugin;

use std::process::ExitCode;

use cli_tools_xtask::Runner;

/// Runs the tasks the command line selects and returns the run result as the exit status.
fn main() -> ExitCode {
    runner().run()
}

/// Builds the task runner with every project builtin that `xtask.toml` refers to.
fn runner() -> Runner {
    Runner::new()
        .builtin(normalization_corpus::BUILTIN_NAME, normalization_corpus::run)
        .builtin(cpp_artifacts::BUILTIN_NAME, cpp_artifacts::run)
        .builtin(test_plugin::BUILTIN_NAME, test_plugin::run)
}

#[cfg(test)]
mod test_task_file {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use cli_tools_xtask::TaskFile;

    use super::runner;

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
        runner()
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
