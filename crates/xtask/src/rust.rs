//! Builds and packages the Rust application and the Rust plugins, and tests the packaged plugins.

use std::path::{Path, PathBuf};

use anyhow::Result;
use cli_tools_xtask::CommandSpec;

use crate::apple::{self, AppBundle, Identities, Signed};
use crate::bundle::{self, BuildContext, FormatSelection, PluginFormat, Product};
use crate::cpp::replace_file;
use crate::cpp_plugins::validate_vst3;
use crate::notices::Notices;
use crate::options::{BuildOptions, BuildType, PluginSelection, TestOptions};
use crate::paths::{Platform, slashed};
use crate::session::Session;
use crate::{cargo, nextest, notices, validators, version};

/// Name of the CLI executable.
pub const CLI: &str = "audiobatch-rs";
/// Name of the application executable.
pub const GUI: &str = "AudioBatchRs";
/// Bundle id of the application, which keeps it apart from the C++ one.
const GUI_BUNDLE_ID: &str = "com.esgrove.audiobatch-rs";
/// Bundle id that the CLI is signed with on macOS.
pub const CLI_BUNDLE_ID: &str = "com.esgrove.audiobatch-rs.cli";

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
    let notices = if notices::has_tools(session, GUI) {
        notices::rust_application(session)?
    } else {
        None
    };
    if session.executes() {
        std::fs::create_dir_all(&directory)?;
        let licenses = directory.join("audiobatch-rs-licenses");
        notices::write_rust_licenses(project, notices.as_ref(), &licenses)?;
    }
    let identities = Identities::local(&project.root);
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
            create_app_bundle(session, &identities, &built(GUI), notices.as_ref(), &app)?;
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
        apple::sign(session, &identities, Signed::Executable(CLI_BUNDLE_ID), &cli)?;
    }
    executables.push(cli);
    for executable in &executables {
        let path = slashed(executable);
        session.run(&CommandSpec::new(&path, &project.root).arg("--version"))?;
        session.summarize(&format!("Built {path}"));
    }
    Ok(())
}

/// Creates and signs the macOS bundle of the application from its built executable.
///
/// # Errors
///
/// Returns an error when the bundle cannot be created or signed.
pub fn create_app_bundle(
    session: &Session<'_>,
    identities: &Identities,
    executable: &Path,
    notices: Option<&Notices>,
    bundle: &Path,
) -> Result<()> {
    let version = version::APPLICATIONS.read(&session.project.root);
    let app = AppBundle {
        name: GUI,
        identifier: GUI_BUNDLE_ID,
        // A planned build has no checkout to read the version from.
        version: &if session.executes() { version? } else { String::new() },
    };
    apple::create_app_bundle(session, identities, app, executable, notices, bundle)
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
        add_notices(session, product, &context, &bundles)?;
        let bundles: Vec<String> = bundles.iter().map(|bundle| slashed(bundle)).collect();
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
    let clap = package(PluginFormat::Clap);
    let mut command = nextest::plugins(session, build_type)
        .env("IMAGE_CONTROL_OWN_BUNDLE", &vst3)
        .env("IMAGE_CONTROL_CLAP_BUNDLE", &clap);
    if session.project.platform == Platform::MacOs {
        command = command.env("IMAGE_CONTROL_AU_BUNDLE", package(PluginFormat::AudioUnit));
    }
    nextest::run(session, &command, "plugins")?;
    // The hosts are not tests, because each case has its own process,
    // and the native editor needs the main thread of it.
    for (host, case, package) in [
        ("clap_host", "clap-state-interaction", &clap),
        ("realtime_host", "native-editor-lifecycle", &vst3),
    ] {
        session.run(
            &cargo::command(session, "run")
                .args(["-p", "image-control-plugin-rs"])
                .args(build_type.cargo_arguments().iter().copied())
                .args(["--example", host, "--"])
                .args(["--case", case, "--bundle", package]),
        )?;
    }
    if session.project.platform == Platform::MacOs {
        validators::audio_unit(session, &context, &context.bundle(PluginFormat::AudioUnit))?;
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
        validators::clap(session, &context.bundle(PluginFormat::Clap))?;
    }
    Ok(())
}

/// Writes the third-party notices of a plugin into its bundles, before signing seals them.
/// The Windows CLAP is a single file without a resources directory, so it carries no notices.
fn add_notices(session: &Session<'_>, product: Product, context: &BuildContext, bundles: &[PathBuf]) -> Result<()> {
    if !notices::has_tools(session, product.name) {
        return Ok(());
    }
    let Some(notices) = notices::rust_plugin(session, product, context.audio_unit_build().as_deref())? else {
        return Ok(());
    };
    bundles
        .iter()
        .filter(|bundle| bundle.join("Contents").is_dir())
        .try_for_each(|bundle| notices.write_into_bundle(bundle))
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
            build(session, BuildType::Release, options).expect("the commands are planned");
        });
        assert_eq!(
            commands[0],
            "CARGO_BUILD_JOBS=4 cargo build --release -p audiobatch-cli -p audiobatch-gui --bin audiobatch-rs"
        );
        assert!(!commands.iter().any(|command| command.contains("AudioBatchRs.app")));
        assert!(
            commands
                .iter()
                .any(|command| command.contains("codesign --force --sign - --identifier"))
        );
        assert_eq!(
            commands.last().map(String::as_str),
            Some("build/bin/audiobatch-rs --version")
        );
    }

    #[test]
    fn windows_builds_both_executables_without_signing() {
        let options = BuildOptions::default();
        let commands = plan(Platform::Windows, |session| {
            build(session, BuildType::Debug, options).expect("the commands are planned");
        });
        assert!(commands[0].ends_with("--bin audiobatch-rs --bin AudioBatchRs"));
        assert!(commands[1].contains("cargo about"));
        assert_eq!(
            commands[3..],
            [
                "build/bin/AudioBatchRs.exe --version",
                "build/bin/audiobatch-rs.exe --version"
            ]
        );
    }

    #[test]
    fn plugin_tests_run_the_hosts_on_the_packages_of_the_build_type() {
        let project = Project::native(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let session = Session::recording(&project, 4);
        test_plugins(&session, BuildType::Debug).expect("the commands are planned");
        let commands = session.recorded();
        assert!(commands[0].contains("package(=ms-control-plugin-rs)"));
        assert!(commands[1].contains("--example clap_host -- --case clap-state-interaction"));
        assert!(commands[1].contains("bundled-debug/ImageControl RS.clap"));
        assert!(commands[2].contains("--example realtime_host -- --case native-editor-lifecycle"));
        assert!(commands[2].contains("bundled-debug/ImageControl RS.vst3"));
    }
}
