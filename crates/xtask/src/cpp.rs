//! Builds and packages the C++ application.

use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::CommandSpec;

use crate::apple::{self, Identities, Signed};
use crate::cmake::Workspace;
use crate::options::{BuildOptions, BuildType, TestOptions};
use crate::paths::{CppProject, Generator, Platform, slashed};
use crate::session::Session;

/// Bundle id that the local CLI is signed with on macOS.
pub const CLI_BUNDLE_ID: &str = "com.esgrove.audiobatch.cli";
/// Name of the `CTest` test that runs the executable-level contracts, which share a label with the driven GUI tests.
const CLI_CONTRACTS: &str = "^AudioBatchCliIntegration$";

/// Builds the application and CLI and copies them into the folder for finished executables.
///
/// # Errors
///
/// Returns an error when a build step fails or its executable is missing.
pub fn build(session: &Session<'_>, build_type: BuildType, options: BuildOptions) -> Result<()> {
    let workspace = Workspace::new(
        session.project,
        CppProject::App,
        options.generator,
        build_type.cmake_name(),
    )
    .define_initially("BUILD_TESTING", "OFF");
    workspace.configure(session, options.clean)?;
    if options.open {
        return workspace.open(session);
    }
    let platform = session.project.platform;
    let mut targets = vec!["AudioBatchCli"];
    if !options.cli_only {
        targets.push(if platform == Platform::MacOs {
            "AudioBatchSign"
        } else {
            "AudioBatch"
        });
    }
    workspace.build(session, &targets)?;

    let destination = session.project.binaries();
    let suffix = platform.executable_suffix();
    let cli = destination.join(format!("audiobatch{suffix}"));
    if session.executes() {
        std::fs::create_dir_all(&destination)?;
        let artefacts = |target: &str| {
            workspace
                .outputs
                .join(format!("{target}_artefacts/{}", build_type.cmake_name()))
        };
        replace_file(&artefacts("AudioBatchCli").join(format!("audiobatch{suffix}")), &cli)?;
        if !options.cli_only {
            if platform == Platform::MacOs {
                let bundle = destination.join("AudioBatch.app");
                replace_bundle(&artefacts("AudioBatch").join("AudioBatch.app"), &bundle)?;
                session.summarize(&format!("Built {}", slashed(&bundle)));
            } else {
                let executable = destination.join("AudioBatchApp.exe");
                replace_file(&artefacts("AudioBatch").join("AudioBatch.exe"), &executable)?;
                session.summarize(&format!("Built {}", slashed(&executable)));
            }
        }
    }
    if platform == Platform::MacOs {
        let identities = Identities::local(&session.project.root);
        apple::sign(session, &identities, Signed::Executable(CLI_BUNDLE_ID), &cli)?;
    }
    session.run(&CommandSpec::new(slashed(&cli), &session.project.root).arg("--version"))?;
    session.summarize(&format!("Built {}", slashed(&cli)));
    Ok(())
}

/// Builds and runs the unit suites.
///
/// # Errors
///
/// Returns an error when the build or a test fails.
pub fn unit(session: &Session<'_>, build_type: BuildType) -> Result<()> {
    // The positive label also excludes the placeholders that CTest has for the integration targets before their build.
    let workspace = test_workspace(session, build_type, &["AudioBatchTests"])?;
    session.run(&workspace.test_command(session, &["-L", "unit"]))
}

/// Builds the CLI and runs its executable-level contracts.
///
/// # Errors
///
/// Returns an error when the build or a contract fails.
pub fn cli(session: &Session<'_>, build_type: BuildType) -> Result<()> {
    let workspace = test_workspace(session, build_type, &["AudioBatchCli", "AudioBatchTestPlugin_VST3"])?;
    session.run(&workspace.test_command(session, &["-L", "integration", "-R", CLI_CONTRACTS]))
}

/// Builds and runs the driven GUI workflows, which take over the pointer and keyboard focus.
///
/// # Errors
///
/// Returns an error when the build or a test fails.
pub fn gui(session: &Session<'_>, build_type: BuildType, options: TestOptions) -> Result<()> {
    let workspace = test_workspace(session, build_type, &["AudioBatchIntegrationTests"])?;
    let mut command = workspace.test_command(session, &["-L", "integration", "-E", CLI_CONTRACTS]);
    if let Some(delay) = options.visible {
        command = command.env("AUDIOBATCH_GUI_TESTS_VISIBLE", "1");
        if delay > 0 {
            command = command.env("AUDIOBATCH_GUI_TESTS_STEP_DELAY_MS", delay.to_string());
        }
    }
    session.run(&command)
}

/// Copies a built file over an earlier one.
///
/// # Errors
///
/// Returns an error when the source is missing or the destination cannot be replaced.
pub fn replace_file(source: &Path, destination: &Path) -> Result<()> {
    ensure!(
        source.is_file(),
        "Expected build artifact not found: {}",
        source.display()
    );
    // A copy over the old file would keep its inode, and with it a stale code signature on macOS.
    if destination.exists() {
        std::fs::remove_file(destination).with_context(|| format!("Failed to replace {}", destination.display()))?;
    }
    std::fs::copy(source, destination).with_context(|| format!("Failed to replace {}", destination.display()))?;
    Ok(())
}

/// Builds targets in the shared build directory with the tests enabled.
fn test_workspace(session: &Session<'_>, build_type: BuildType, targets: &[&str]) -> Result<Workspace> {
    let workspace = Workspace::new(
        session.project,
        CppProject::App,
        Generator::Ninja,
        build_type.cmake_name(),
    )
    .define("BUILD_TESTING", "ON");
    workspace.configure(session, false)?;
    workspace.build(session, targets)?;
    Ok(workspace)
}

/// Moves a built bundle over an earlier one.
fn replace_bundle(source: &Path, destination: &Path) -> Result<()> {
    ensure!(
        source.is_dir(),
        "Expected build artifact not found: {}",
        source.display()
    );
    if destination.exists() {
        std::fs::remove_dir_all(destination)?;
    }
    std::fs::rename(source, destination).with_context(|| format!("Failed to replace {}", destination.display()))
}

#[cfg(test)]
mod test_plans {
    use std::path::PathBuf;

    use super::{BuildOptions, BuildType, TestOptions, build, cli, gui, unit};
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
    fn builds_sign_only_on_macos() {
        let options = BuildOptions::default();
        let windows = plan(Platform::Windows, |session| {
            build(session, BuildType::Release, options).expect("the commands are planned");
        });
        assert!(windows[0].contains("-B build/app-release -G Ninja -DCMAKE_BUILD_TYPE=Release -DCPP_PROJECT=app"));
        assert!(windows[0].contains("-DCMAKE_CXX_COMPILER=cl -DBUILD_TESTING=OFF"));
        assert_eq!(
            windows[1..],
            [
                "cmake --build build/app-release --config Release --parallel 4 --target AudioBatchCli AudioBatch",
                "build/bin/audiobatch.exe --version"
            ]
        );
        let macos = plan(Platform::MacOs, |session| {
            build(session, BuildType::Debug, options).expect("the commands are planned");
        });
        assert!(
            macos[1].ends_with("build/app-debug --config Debug --parallel 4 --target AudioBatchCli AudioBatchSign")
        );
        assert!(macos[2].starts_with("codesign --force --sign - --identifier com.esgrove.audiobatch.cli"));
        assert_eq!(macos[4], "build/bin/audiobatch --version");
    }

    #[test]
    fn the_cli_alone_leaves_the_application_out() {
        let options = BuildOptions {
            cli_only: true,
            ..BuildOptions::default()
        };
        let commands = plan(Platform::MacOs, |session| {
            build(session, BuildType::Release, options).expect("the commands are planned");
        });
        assert!(commands[1].ends_with("--target AudioBatchCli"));
    }

    #[test]
    fn each_tier_builds_and_runs_only_its_tests() {
        let commands = plan(Platform::Windows, |session| {
            unit(session, BuildType::Debug).expect("the commands are planned");
        });
        assert!(commands[0].contains("-DBUILD_TESTING=ON"));
        assert!(commands[1].ends_with("--target AudioBatchTests"));
        assert!(commands[2].starts_with("ctest --test-dir build/app-debug --build-config Debug"));
        assert!(commands[2].ends_with("-L unit --output-on-failure --no-tests=error"));
        let commands = plan(Platform::Windows, |session| {
            cli(session, BuildType::Debug).expect("the commands are planned");
        });
        assert!(commands[2].contains("-L integration -R"));
        let visible = TestOptions {
            visible: Some(20),
            ..TestOptions::default()
        };
        let commands = plan(Platform::Windows, |session| {
            gui(session, BuildType::Debug, visible).expect("the commands are planned");
        });
        assert!(commands[1].ends_with("--target AudioBatchIntegrationTests"));
        assert!(commands[2].contains("-L integration -E"));
    }
}
