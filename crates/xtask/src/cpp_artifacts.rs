//! The `cpp-artifacts` builtin, which finds the C++ Release CLI and test executable for the cross-implementation tasks.
//!
//! The shared cache and parity checks compare the Rust application against these executables.
//! When either is missing, the builtin skips itself, which blocks the tasks that need it with a note on how to build it.

use std::path::{Path, PathBuf};

use anyhow::Result;
use cli_tools_xtask::{TaskActionResult, TaskContext};

/// The name `xtask.toml` refers to this builtin by.
pub const BUILTIN_NAME: &str = "cpp-artifacts";

/// The variable that names the C++ Release CLI.
pub const CLI_VARIABLE: &str = "AUDIOBATCH_CPP_CLI";

/// The variable that names the C++ Release test executable.
pub const TESTS_VARIABLE: &str = "AUDIOBATCH_CPP_TESTS";

/// The C++ executables of one build directory.
#[derive(Debug, PartialEq, Eq)]
pub struct CppArtifacts {
    /// The `audiobatch` command line executable.
    pub cli: PathBuf,
    /// The `AudioBatchTests` executable.
    pub tests: PathBuf,
}

/// Exports the C++ executable paths, or skips the dependent tasks when they have not been built.
///
/// # Errors
///
/// Returns an error when the note cannot be written to the task log.
pub fn run(context: &TaskContext, log_path: &Path) -> Result<TaskActionResult> {
    let artifacts = release_artifacts(&context.repo_root);
    context.set_variable(CLI_VARIABLE, vec![artifacts.cli.display().to_string()]);
    context.set_variable(TESTS_VARIABLE, vec![artifacts.tests.display().to_string()]);
    if context.dry_run {
        return Ok(TaskActionResult::DryRun);
    }
    let missing: Vec<String> = [&artifacts.cli, &artifacts.tests]
        .into_iter()
        .filter(|path| !path.is_file())
        .map(|path| path.display().to_string())
        .collect();
    if !missing.is_empty() {
        let message = format!(
            "Skipped the cross-implementation tasks, because {} is missing. \
             Build it with cargo xtask build --scope cpp and cargo xtask test --scope cpp --release.",
            missing.join(" and ")
        );
        context.add_warning(message.clone());
        return Ok(TaskActionResult::Skipped(message));
    }
    context.log_note(
        log_path,
        &format!(
            "C++ CLI {} and tests {}",
            artifacts.cli.display(),
            artifacts.tests.display()
        ),
    )?;
    Ok(TaskActionResult::Passed)
}

/// Returns where the C++ Release build of this platform puts its executables.
pub fn release_artifacts(root: &Path) -> CppArtifacts {
    artifacts_for(root, std::env::consts::EXE_SUFFIX)
}

/// Returns the executable paths of the Release build directory for the executable suffix of a platform.
fn artifacts_for(root: &Path, executable_suffix: &str) -> CppArtifacts {
    let build = root.join("build/app-release/audiobatch");
    CppArtifacts {
        cli: build
            .join("AudioBatchCli_artefacts/Release")
            .join(format!("audiobatch{executable_suffix}")),
        tests: build
            .join("AudioBatchTests_artefacts/Release")
            .join(format!("AudioBatchTests{executable_suffix}")),
    }
}

#[cfg(test)]
mod test_artifact_paths {
    use std::path::Path;

    use super::{CppArtifacts, artifacts_for};

    #[test]
    fn macos_paths_follow_the_release_build_directory() {
        assert_eq!(
            artifacts_for(Path::new("/repo"), ""),
            CppArtifacts {
                cli: "/repo/build/app-release/audiobatch/AudioBatchCli_artefacts/Release/audiobatch".into(),
                tests: "/repo/build/app-release/audiobatch/AudioBatchTests_artefacts/Release/AudioBatchTests".into(),
            }
        );
    }

    #[test]
    fn windows_paths_have_the_executable_suffix() {
        let artifacts = artifacts_for(Path::new("/repo"), ".exe");
        assert!(
            artifacts
                .cli
                .ends_with("build/app-release/audiobatch/AudioBatchCli_artefacts/Release/audiobatch.exe")
        );
        assert!(
            artifacts
                .tests
                .ends_with("build/app-release/audiobatch/AudioBatchTests_artefacts/Release/AudioBatchTests.exe")
        );
    }
}
