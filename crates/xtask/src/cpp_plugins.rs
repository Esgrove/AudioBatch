//! Builds the C++ plugins and the test plugin.

use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use cli_tools_xtask::{CommandSpec, command_exists};

use crate::bundle::{self as rust_bundle, BuildContext, IMAGE_CONTROL, PluginFormat};
use crate::cargo;
use crate::cmake::Workspace;
use crate::options::{BuildOptions, BuildType, PluginSelection, TestOptions};
use crate::paths::{CppProject, Generator, Platform, slashed};
use crate::session::Session;
use crate::user_guide::{self, Guide};
use crate::version::{self, Declaration};

/// Both plugins, `ImageControl` first.
const PLUGINS: [Plugin; 2] = [
    Plugin {
        selection: PluginSelection::ImageControl,
        target: "ImageControl",
        name: "ImageControl",
        identifier: "com.esgrove.imagecontrol",
        audio_unit: "Egic",
        version: version::IMAGE_CONTROL,
        guide: user_guide::IMAGE_CONTROL,
    },
    Plugin {
        selection: PluginSelection::MsControl,
        target: "MSControl",
        name: "MS Control",
        identifier: "com.esgrove.mscontrol",
        audio_unit: "Egms",
        version: version::MS_CONTROL,
        guide: user_guide::MS_CONTROL,
    },
];

/// Identity of one C++ plugin, independent of the Rust plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plugin {
    /// The plugin on the command line.
    selection: PluginSelection,
    /// `CMake` target, which also names the installer.
    pub target: &'static str,
    /// Name of the bundles.
    pub name: &'static str,
    /// Bundle id, which the package ids of the installer extend.
    pub identifier: &'static str,
    /// Component subtype of the Audio Unit.
    pub audio_unit: &'static str,
    /// Where its version is declared.
    pub version: Declaration,
    /// User guide that the installer adds.
    pub guide: Guide,
}

impl Plugin {
    /// Returns where JUCE writes a format, `VST3` or `AU`, in the outputs of a build directory.
    pub fn bundle(self, outputs: &Path, build_type: &str, format: &str) -> PathBuf {
        let extension = if format == "AU" { "component" } else { "vst3" };
        bundle(
            outputs,
            build_type,
            self.target,
            format,
            &format!("{}.{extension}", self.name),
        )
    }
}

/// Returns the plugins of a selection, `ImageControl` first.
pub fn selected(selection: PluginSelection) -> impl Iterator<Item = Plugin> {
    PLUGINS
        .into_iter()
        .filter(move |plugin| selection == PluginSelection::All || plugin.selection == selection)
}

/// Builds the plugin bundles.
///
/// # Errors
///
/// Returns an error when the build fails or a bundle is missing.
pub fn build(session: &Session<'_>, build_type: BuildType, options: BuildOptions) -> Result<()> {
    let build_type = build_type.cmake_name();
    let workspace = Workspace::new(session.project, CppProject::Plugins, options.generator, build_type)
        .define_initially("IMAGE_CONTROL_BUILD_TESTS", "OFF");
    workspace.configure(session, options.clean)?;
    if options.open {
        return workspace.open(session);
    }
    build_formats(session, &workspace, options.plugins, &[])?;
    if options.auv3 {
        build_auv3(session, build_type, options.clean)?;
    }
    Ok(())
}

/// Builds the plugins with their unit tests and runs those.
///
/// # Errors
///
/// Returns an error when the build or a test fails.
pub fn test(session: &Session<'_>, build_type: BuildType) -> Result<()> {
    let workspace = Workspace::new(
        session.project,
        CppProject::Plugins,
        Generator::Ninja,
        build_type.cmake_name(),
    )
    .define("IMAGE_CONTROL_BUILD_TESTS", "ON");
    workspace.configure(session, false)?;
    let tests = ["ImageControlTests", "ImageControlParity", "MSControlTests"];
    build_formats(session, &workspace, PluginSelection::All, &tests)?;
    session.run(&workspace.test_command(session, &["--timeout", "180"]))
}

/// Validates the built VST3s with pluginval, without installing them.
///
/// # Errors
///
/// Returns an error when a bundle is missing or pluginval rejects it.
pub fn validate(session: &Session<'_>, build_type: BuildType, options: TestOptions) -> Result<()> {
    let build_type = build_type.cmake_name();
    let directory = session
        .project
        .cpp_build(CppProject::Plugins, Generator::Ninja, build_type)
        .join(CppProject::Plugins.directory());
    for plugin in PLUGINS {
        validate_vst3(session, &plugin.bundle(&directory, build_type, "VST3"), options)?;
    }
    Ok(())
}

/// Processes the same signals with the packaged Release VST3s of both implementations of each plugin.
/// The parity host decides from independent expectations and fails when a case is outside of its limits.
///
/// # Errors
///
/// Returns an error when the host does not build, a package is missing, or the implementations differ.
pub fn parity(session: &Session<'_>) -> Result<()> {
    let build_type = BuildType::Release;
    let configuration = build_type.cmake_name();
    let project = session.project;
    let workspace = Workspace::new(project, CppProject::Plugins, Generator::Ninja, configuration)
        .define("IMAGE_CONTROL_BUILD_TESTS", "ON");
    workspace.configure(session, false)?;
    build_formats(session, &workspace, PluginSelection::All, &["ImageControlParity"])?;
    let host = workspace
        .outputs
        .join("ImageControlParity_artefacts")
        .join(configuration)
        .join(format!("ImageControlParity{}", project.platform.executable_suffix()));
    let host = slashed(&host);
    let reports = project.target.join("image-control-parity");
    if session.executes() {
        std::fs::create_dir_all(&reports)?;
    }
    for (plugin, product) in PLUGINS.into_iter().zip(rust_bundle::products(PluginSelection::All)) {
        let cpp = plugin.bundle(&workspace.outputs, configuration, "VST3");
        let rust = BuildContext::new(project, product, build_type)?.bundle(PluginFormat::Vst3);
        require_bundle(session, &rust)?;
        let [cpp, rust] = [slashed(&cpp), slashed(&rust)];
        if product == IMAGE_CONTROL {
            // The integration test of this plugin runs the host and also checks its report.
            session.run(
                &cargo::command(session, "test")
                    .args(["-p", product.package, "--test", "cross_implementation"])
                    .args(["--", "--nocapture"])
                    .env("IMAGE_CONTROL_PARITY_REQUIRED", "1")
                    .env("IMAGE_CONTROL_PARITY_EXECUTABLE", &host)
                    .env("IMAGE_CONTROL_CPP_BUNDLE", cpp)
                    .env("IMAGE_CONTROL_OWN_BUNDLE", rust),
            )?;
        } else {
            let report = slashed(&reports.join(format!("{}-parity.json", product.audio_unit)));
            session.run(
                &CommandSpec::new(&host, &project.root)
                    .args(["--cpp", &cpp, "--rust", &rust])
                    .args(["--report", &report]),
            )?;
        }
    }
    Ok(())
}

/// Validates one VST3 with pluginval from `PATH`, or with the pinned version that `CMake` builds into `.deps/`.
///
/// # Errors
///
/// Returns an error when the bundle is missing or pluginval rejects it.
pub fn validate_vst3(session: &Session<'_>, bundle: &Path, options: TestOptions) -> Result<()> {
    if session.executes() {
        ensure!(bundle.exists(), "Plugin to validate not found: {}", bundle.display());
    }
    let root = &session.project.root;
    let level = options.validation_level.to_string();
    let bundle = bundle.to_string_lossy();
    if session.executes() && command_exists("pluginval") {
        return session.run(
            &CommandSpec::new("pluginval", root)
                .args(["--strictness-level", &level, "--validate"])
                .arg(bundle),
        );
    }
    session.run_native(
        CommandSpec::new("cmake", root)
            .arg(format!("-DSTRICTNESS={level}"))
            .arg(format!("-DPLUGIN={bundle}"))
            .args(["-P", "cpp/cmake/RunPluginval.cmake"]),
    )
}

/// Builds the VST3 that the tests load.
///
/// # Errors
///
/// Returns an error when the build fails or its bundle is missing.
pub fn build_test_plugin(session: &Session<'_>, options: BuildOptions) -> Result<()> {
    let build_type = BuildType::Release;
    let workspace = Workspace::new(
        session.project,
        CppProject::TestPlugin,
        Generator::Ninja,
        build_type.cmake_name(),
    );
    workspace.configure(session, options.clean)?;
    workspace.build(session, &["AudioBatchTestPlugin_VST3"])?;
    require_bundle(session, &session.project.test_plugin())
}

/// Builds the bundles of the selected plugins and further targets, and checks that the bundles exist.
fn build_formats(
    session: &Session<'_>,
    workspace: &Workspace,
    plugins: PluginSelection,
    others: &[&str],
) -> Result<()> {
    let mut targets = Vec::new();
    let mut bundles = Vec::new();
    for plugin in selected(plugins) {
        let target = plugin.target;
        let bundle = |format: &str| plugin.bundle(&workspace.outputs, &workspace.build_type, format);
        bundles.push(bundle("VST3"));
        if session.project.platform == Platform::MacOs {
            targets.extend([format!("{target}_VST3Sign"), format!("{target}_AUSign")]);
            bundles.push(bundle("AU"));
        } else {
            targets.push(format!("{target}_VST3"));
        }
    }
    let targets: Vec<&str> = targets
        .iter()
        .map(String::as_str)
        .chain(others.iter().copied())
        .collect();
    workspace.build(session, &targets)?;
    bundles.iter().try_for_each(|bundle| require_bundle(session, bundle))
}

/// Builds the standalone app that embeds the `AUv3`, which JUCE supports only with Xcode.
fn build_auv3(session: &Session<'_>, build_type: &str, clean: bool) -> Result<()> {
    ensure!(session.project.platform == Platform::MacOs, "The AUv3 requires macOS");
    let workspace = Workspace::new(session.project, CppProject::Plugins, Generator::Xcode, build_type)
        .define("IMAGE_CONTROL_BUILD_TESTS", "OFF")
        .define("IMAGE_CONTROL_AUV3", "ON");
    workspace.configure(session, clean)?;
    workspace.build(session, &["ImageControlAUv3_Standalone"])?;
    let app = bundle(
        &workspace.outputs,
        build_type,
        "ImageControlAUv3",
        "Standalone",
        "ImageControl AUv3.app",
    );
    require_bundle(session, &app.join("Contents/PlugIns/ImageControl AUv3.appex"))?;
    session.run(
        &CommandSpec::new("codesign", &session.project.root)
            .args(["--verify", "--deep", "--strict"])
            .arg(slashed(&app)),
    )
}

/// Returns where JUCE writes a plugin format.
fn bundle(directory: &Path, build_type: &str, target: &str, format: &str, file: &str) -> PathBuf {
    directory.join(format!("{target}_artefacts/{build_type}/{format}/{file}"))
}

/// Requires a bundle after a real build and reports its path.
fn require_bundle(session: &Session<'_>, bundle: &Path) -> Result<()> {
    if session.executes() {
        ensure!(
            bundle.is_dir(),
            "Bundle not found after the build: {}",
            bundle.display()
        );
        session.summarize(&format!("Built {}", slashed(bundle)));
    }
    Ok(())
}

#[cfg(test)]
mod test_plans {
    use std::path::PathBuf;

    use super::{BuildOptions, BuildType, PluginSelection, build, test};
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
    fn macos_builds_signed_bundles_of_both_formats() {
        let options = BuildOptions {
            plugins: PluginSelection::MsControl,
            ..BuildOptions::default()
        };
        let commands = plan(Platform::MacOs, |session| {
            build(session, BuildType::Release, options).expect("the commands are planned");
        });
        assert_eq!(commands.len(), 2);
        assert!(commands[1].ends_with("--target MSControl_VST3Sign MSControl_AUSign"));
    }

    #[test]
    fn tests_build_the_bundles_that_they_load() {
        let commands = plan(Platform::Windows, |session| {
            test(session, BuildType::Debug).expect("the commands are planned");
        });
        assert!(commands[0].contains("-B build/plugins-debug"));
        assert!(commands[0].contains("-DIMAGE_CONTROL_BUILD_TESTS=ON"));
        assert!(commands[1].ends_with(
            "--target ImageControl_VST3 MSControl_VST3 ImageControlTests ImageControlParity MSControlTests"
        ));
        assert!(commands[2].ends_with("--timeout 180 --output-on-failure --no-tests=error"));
    }
}
