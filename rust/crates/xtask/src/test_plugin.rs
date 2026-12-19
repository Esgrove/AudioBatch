//! The `test-plugin` builtin, which builds the JUCE test VST3 when it is missing.
//!
//! The Rust tests that load the real plugin skip locally when its bundle is absent,
//! so the task runner builds it first and those tests cannot skip silently.

use std::path::{Path, PathBuf};

use anyhow::Result;
use cli_tools_xtask::{CommandSpec, TaskActionResult, TaskContext};

/// The name `xtask.toml` refers to this builtin by.
pub const BUILTIN_NAME: &str = "test-plugin";

/// Builds the test plugin with `test-plugin/build.sh` unless its bundle already exists.
///
/// # Errors
///
/// Returns an error when the build fails, produces no bundle, or the note cannot be written to the task log.
pub fn run(context: &TaskContext, log_path: &Path) -> Result<TaskActionResult> {
    let bundle = bundle_path(&context.repo_root);
    if bundle.exists() {
        if !context.dry_run {
            context.log_note(log_path, &format!("The test plugin is built at {}", bundle.display()))?;
        }
        return Ok(if context.dry_run {
            TaskActionResult::DryRun
        } else {
            TaskActionResult::Passed
        });
    }
    if context.dry_run {
        return Ok(TaskActionResult::DryRun);
    }
    let spec = CommandSpec::new("bash", context.repo_root.join("test-plugin")).args(["build.sh"]);
    context.run_logged(&spec, log_path)?;
    anyhow::ensure!(
        bundle.exists(),
        "test-plugin/build.sh finished without producing {}",
        bundle.display()
    );
    Ok(TaskActionResult::Passed)
}

/// Returns the bundle that `test-plugin/build.sh` writes and the Rust tests load.
fn bundle_path(root: &Path) -> PathBuf {
    root.join("test-plugin/cmake-build-release/AudioBatchTestPlugin_artefacts/Release/VST3/AudioBatch Test MS.vst3")
}

#[cfg(test)]
mod test_bundle_path {
    use std::path::Path;

    use super::bundle_path;

    #[test]
    fn the_bundle_is_in_the_release_build_of_the_test_plugin() {
        assert_eq!(
            bundle_path(Path::new("/repo")),
            Path::new(
                "/repo/test-plugin/cmake-build-release/AudioBatchTestPlugin_artefacts/Release/VST3/AudioBatch Test MS.vst3"
            )
        );
    }
}
