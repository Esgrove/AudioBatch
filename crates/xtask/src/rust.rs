//! Builds and packages the Rust application and the Rust plugins, and tests the packaged plugins.

use anyhow::Result;
use cli_tools_xtask::{CommandSpec, command_exists};

use crate::bundle::{self, BuildContext, FormatSelection, PluginFormat, Product};
use crate::cpp::replace_file;
use crate::cpp_plugins::validate_vst3;
use crate::options::{BuildOptions, BuildType, PluginSelection, TestOptions};
use crate::paths::{Platform, RUST_COMMON, RUST_PLUGINS_COMMON, slashed};
use crate::session::Session;
use crate::{cargo, nextest};

/// Name of the CLI executable.
const CLI: &str = "audiobatch-rs";
/// Name of the application executable.
const GUI: &str = "AudioBatchRs";
/// Bundle id that the local CLI is signed with on macOS.
const CLI_BUNDLE_ID: &str = "com.esgrove.audiobatch-rs.cli";

/// Builds the application and CLI and copies them into the folder for finished executables with their license notices.
///
/// # Errors
///
/// Returns an error when a build step fails or its executable is missing.
pub fn build(session: &Session<'_>, build_type: BuildType, options: BuildOptions) -> Result<()> {
    // Both packages are always selected, so the CLI alone uses the same dependency features as the full build.
    let mut command = cargo::command(session, "build")
        .args(build_type.cargo_arguments().iter().copied())
        .args(["-p", "audiobatch-cli", "-p", "audiobatch-gui", "--bin", CLI]);
    if !options.cli_only {
        command = command.args(["--bin", GUI]);
    }
    session.run(&command)?;

    let project = session.project;
    let directory = project.binaries();
    if session.executes() {
        std::fs::create_dir_all(&directory)?;
    }
    let licenses = slashed(&directory.join("audiobatch-rs-licenses"));
    session.run_shell_function(RUST_COMMON, "copy_third_party_licenses", &[&licenses])?;
    let macos = project.platform == Platform::MacOs;
    let suffix = project.platform.executable_suffix();
    let built = |name: &str| {
        project
            .target
            .join(build_type.cargo_directory())
            .join(format!("{name}{suffix}"))
    };

    let mut executables = Vec::new();
    if !options.cli_only {
        let gui = if macos {
            let app = directory.join(format!("{GUI}.app"));
            let arguments = [slashed(&built(GUI)), slashed(&app)];
            session.run_shell_function(
                RUST_COMMON,
                "create_mac_app_bundle",
                &arguments.each_ref().map(String::as_str),
            )?;
            app.join("Contents/MacOS").join(GUI)
        } else {
            directory.join(format!("{GUI}{suffix}"))
        };
        if session.executes() && !macos {
            replace_file(&built(GUI), &gui)?;
        }
        executables.push(gui);
    }
    let cli = directory.join(format!("{CLI}{suffix}"));
    if session.executes() {
        replace_file(&built(CLI), &cli)?;
    }
    if macos {
        session.run_shell_function(RUST_COMMON, "sign_mac_cli_binary", &[&slashed(&cli), CLI_BUNDLE_ID])?;
    }
    executables.push(cli);
    for executable in &executables {
        let path = slashed(executable);
        session.run(&CommandSpec::new(&path, &project.root).arg("--version"))?;
        session.summarize(&format!("Built {path}"));
    }
    Ok(())
}

/// Builds and packages the formats of the selected Rust plugins, with their notices and ad hoc signatures.
///
/// # Errors
///
/// Returns an error when a build step fails or an artifact is missing.
pub fn build_plugins(session: &Session<'_>, build_type: BuildType, options: BuildOptions) -> Result<()> {
    for product in bundle::products(options.plugins) {
        let context = BuildContext::new(session.project, product, build_type)?;
        let bundles = bundle::run(session, &context, FormatSelection::All, false)?;
        let bundles: Vec<String> = bundles.iter().map(|bundle| slashed(bundle)).collect();
        add_notices(session, product, &context, &bundles)?;
        if session.project.platform == Platform::MacOs {
            sign(session, &bundles)?;
        }
        for bundle in &bundles {
            session.summarize(&format!("Built {bundle}"));
        }
    }
    Ok(())
}

/// Runs the tests of every Rust plugin crate, with the packaged-format contracts of `ImageControl RS`.
///
/// # Errors
///
/// Returns an error when a test fails.
pub fn test_plugins(session: &Session<'_>, build_type: BuildType) -> Result<()> {
    let context = BuildContext::new(session.project, bundle::IMAGE_CONTROL, build_type)?;
    let package = |format| slashed(&context.bundle(format));
    let vst3 = package(PluginFormat::Vst3);
    let mut command = nextest::plugins(session, build_type)
        .env("IMAGE_CONTROL_OWN_BUNDLE", &vst3)
        .env("IMAGE_CONTROL_CLAP_BUNDLE", package(PluginFormat::Clap));
    if session.project.platform == Platform::MacOs {
        command = command.env("IMAGE_CONTROL_AU_BUNDLE", package(PluginFormat::AudioUnit));
    }
    nextest::run(session, &command, "plugins")?;
    // The host is not a test, because the native editor needs the main thread of its process.
    session.run(
        &cargo::command(session, "run")
            .args(["-p", "image-control-plugin-rs"])
            .args(build_type.cargo_arguments().iter().copied())
            .args(["--example", "realtime_host", "--"])
            .args(["--case", "native-editor-lifecycle", "--bundle", &vst3]),
    )?;
    if session.project.platform == Platform::MacOs {
        session.run_shell_function(
            RUST_PLUGINS_COMMON,
            "image_control_validate_audio_unit",
            &[&package(PluginFormat::AudioUnit), build_type.cargo_directory()],
        )?;
    }
    Ok(())
}

/// Compiles and tests the plugin libraries without their default features, which leaves out the editors.
///
/// # Errors
///
/// Returns an error when the build or a test fails.
pub fn test_plugins_without_features(session: &Session<'_>) -> Result<()> {
    session.run(&cargo::command(session, "test").args([
        "-p",
        "image-control-plugin-rs",
        "-p",
        "ms-control-plugin-rs",
        "--no-default-features",
        "--lib",
    ]))
}

/// Validates the packaged VST3s with pluginval and the CLAPs with clap-validator, without installing them.
///
/// # Errors
///
/// Returns an error when a package is missing or a validator rejects it.
pub fn validate_plugins(session: &Session<'_>, build_type: BuildType, options: TestOptions) -> Result<()> {
    for product in bundle::products(PluginSelection::All) {
        let context = BuildContext::new(session.project, product, build_type)?;
        validate_vst3(session, &context.bundle(PluginFormat::Vst3), options)?;
        session.run_shell_function(
            RUST_PLUGINS_COMMON,
            "image_control_run_clap_validator",
            &[&slashed(&context.bundle(PluginFormat::Clap))],
        )?;
    }
    Ok(())
}

/// Copies the third-party notices of a plugin into its bundles, before signing seals them.
/// The Windows CLAP is a single file without a resources directory, so it carries no notices.
fn add_notices(session: &Session<'_>, product: Product, context: &BuildContext, bundles: &[String]) -> Result<()> {
    if session.executes() && !(command_exists("cargo-about") && command_exists("jq")) {
        session.warn(
            "The plugin bundles have no third-party notices. \
             Install jq and: cargo install --locked cargo-about --features cli",
        );
        return Ok(());
    }
    let audio_unit = context.audio_unit_build().map(|directory| slashed(&directory));
    let mut arguments = vec![
        product.audio_unit,
        product.name,
        audio_unit.as_deref().unwrap_or_default(),
    ];
    arguments.extend(bundles.iter().map(String::as_str));
    session.run_shell_function(RUST_PLUGINS_COMMON, "add_rust_plugin_notices", &arguments)
}

/// Signs bundles ad hoc and verifies the signatures.
fn sign(session: &Session<'_>, bundles: &[String]) -> Result<()> {
    let codesign = || CommandSpec::new("codesign", &session.project.root);
    for bundle in bundles {
        session.run(
            &codesign()
                .args(["--force", "--sign", "-", "--timestamp=none"])
                .arg(bundle),
        )?;
        session.run(&codesign().args(["--verify", "--deep", "--strict"]).arg(bundle))?;
    }
    Ok(())
}

#[cfg(test)]
mod test_plans {
    use std::path::PathBuf;

    use super::{BuildOptions, BuildType, build, test_plugins};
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
    fn the_cli_alone_keeps_the_features_of_the_full_build() {
        let options = BuildOptions {
            cli_only: true,
            ..BuildOptions::default()
        };
        let commands = plan(Platform::MacOs, |session| {
            build(session, BuildType::Release, options).unwrap();
        });
        assert_eq!(
            commands[0],
            "CARGO_BUILD_JOBS=4 cargo build --release -p audiobatch-cli -p audiobatch-gui --bin audiobatch-rs"
        );
        assert!(!commands.iter().any(|command| command.contains("create_mac_app_bundle")));
        assert!(commands.iter().any(|command| command.contains("sign_mac_cli_binary")));
        assert_eq!(
            commands.last().map(String::as_str),
            Some("build/bin/audiobatch-rs --version")
        );
    }

    #[test]
    fn windows_builds_both_executables_without_signing() {
        let options = BuildOptions::default();
        let commands = plan(Platform::Windows, |session| {
            build(session, BuildType::Debug, options).unwrap();
        });
        assert!(commands[0].ends_with("--bin audiobatch-rs --bin AudioBatchRs"));
        assert!(commands[1].contains("copy_third_party_licenses"));
        assert_eq!(
            commands[2..],
            [
                "build/bin/AudioBatchRs.exe --version",
                "build/bin/audiobatch-rs.exe --version"
            ]
        );
    }

    #[test]
    fn plugin_tests_run_the_native_editor_host_on_the_package_of_the_build_type() {
        let project = Project::native(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let session = Session::recording(&project, 4);
        test_plugins(&session, BuildType::Debug).unwrap();
        let commands = session.recorded();
        assert!(commands[0].contains("package(=ms-control-plugin-rs)"));
        assert!(commands[1].contains("--example realtime_host -- --case native-editor-lifecycle"));
        assert!(commands[1].contains("bundled-debug/ImageControl RS.vst3"));
    }
}
