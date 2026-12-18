//! The `audiobatch-xtask` binary, which runs the repository tasks of the root `xtask.toml`.
//!
//! It is the generic xtask runner with the project builtins registered,
//! and the `runner` setting of the task file hands an installed generic `xtask` over to it.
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
        .with_delegation()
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

    /// Groups the task file defines, each of which must resolve to at least one task.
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

    #[test]
    fn task_file_parses() {
        TaskFile::load(&task_file_path()).expect("xtask.toml parses");
    }

    #[test]
    fn every_group_resolves_to_tasks() {
        for group in GROUPS {
            let tasks = resolve(&[group]);
            assert!(!tasks.is_empty(), "the {group} group runs no task");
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
