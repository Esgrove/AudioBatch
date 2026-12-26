//! Builds the distributable installers of the applications and the plugins.
//!
//! The builds target a fixed CPU baseline instead of the CPU of this machine, in directories of their own.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};

use crate::apple::{self, Identities, Signed, Submission};
use crate::bundle::{self, BuildContext, FormatSelection, PluginFormat};
use crate::cargo::{Distribution, PLUGIN_PACKAGES};
use crate::cmake::Workspace;
use crate::cpp_plugins::{self, Plugin};
use crate::notices::{self, FILE_NAME, Notices};
use crate::options::Options;
use crate::paths::{CppProject, Generator, Platform};
use crate::session::Session;
use crate::user_guide::Guide;
use crate::{cargo, cpp, rust, user_guide, version};

mod macos;
mod windows;

/// Directory of the user guide in a macOS bundle.
const BUNDLE_RESOURCES: &str = "Contents/Resources";

/// Shared values that name the submitted installers, each a submission id and a path with a space between them.
const SUBMISSIONS: &str = "AUDIOBATCH_NOTARIZATIONS";

/// Choices of the package subcommand.
#[derive(Clone, Copy, Debug, Default)]
pub struct PackageOptions {
    /// Directory for the installers instead of `dist/windows` or `dist/macos`.
    pub output: Option<&'static Path>,
    /// Deletes the distribution builds first.
    pub clean: bool,
    /// Packages the existing distribution builds.
    pub no_build: bool,
    /// Signs the payloads and the installers with a certificate.
    pub sign: bool,
    /// Submits the signed installers to Apple's notary service.
    pub notarize: bool,
    /// Plugin formats to package.
    pub formats: Formats,
}

/// A built application with its CLI.
struct Application<'a> {
    /// Name of the application, its installer, and its macOS bundle.
    name: &'static str,
    /// Name of the CLI.
    cli_name: &'static str,
    /// Start of the bundle and package ids.
    identifier: &'static str,
    /// Version of the application and its installer.
    version: String,
    /// The built application, an executable or a bundle.
    gui: PathBuf,
    /// The built CLI.
    cli: PathBuf,
    /// Writes the license files into a directory.
    write_licenses: &'a dyn Fn(&Path) -> Result<()>,
    /// Creates the signed bundle with the licenses in the staged directory on macOS.
    stage_bundle: &'a dyn Fn(&Identities, &Path) -> Result<()>,
}

/// A built plugin with the formats that its installer offers.
struct PluginPackage {
    /// Name of the bundles.
    name: &'static str,
    /// Start of the installer's file name, and the name of its Windows script.
    installer: &'static str,
    /// Start of the package ids on macOS.
    identifier: &'static str,
    /// Version of the plugin and its installer.
    version: String,
    /// User guide that the installer adds.
    guide: Guide,
    /// Third-party notices, which are missing only while planning commands.
    notices: Option<Notices>,
    /// The built formats with their bundles.
    bundles: Vec<(PluginFormat, PathBuf)>,
    /// Whether the installer offers only some of the formats that the plugin has on the platform.
    partial: bool,
}

/// The plugin formats that an installer offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Formats {
    /// Every format of the platform.
    #[default]
    All,
    /// VST3.
    Vst3,
    /// CLAP, which only the Rust plugins have.
    Clap,
    /// Audio Unit, on macOS.
    Au,
}

/// The tools and certificates that a platform needs, found before the build starts.
enum Packager {
    Windows(windows::Tools),
    MacOs(macos::Tools),
}

impl PackageOptions {
    /// Returns the path of an installer, creating its directory.
    fn installer(self, session: &Session<'_>, file: &str) -> Result<PathBuf> {
        let project = session.project;
        let directory = self.output.map_or_else(
            || {
                project.root.join(match project.platform {
                    Platform::Windows => "dist/windows",
                    Platform::MacOs | Platform::Other => "dist/macos",
                })
            },
            Path::to_path_buf,
        );
        if session.executes() {
            std::fs::create_dir_all(&directory).with_context(|| format!("Failed to create {}", directory.display()))?;
        }
        Ok(directory.join(file))
    }
}

impl Formats {
    /// Returns the selected formats of the C++ plugins, which are none for the CLAP.
    fn cpp(self, platform: Platform) -> Result<Vec<PluginFormat>> {
        Ok(match (self, platform) {
            (Self::Au, platform) if platform != Platform::MacOs => bail!("Audio Units require macOS"),
            (Self::All, Platform::MacOs) => vec![PluginFormat::Vst3, PluginFormat::AudioUnit],
            (Self::Au, _) => vec![PluginFormat::AudioUnit],
            (Self::Clap, _) => Vec::new(),
            _ => vec![PluginFormat::Vst3],
        })
    }

    /// Returns the selection of the Rust plugins.
    const fn rust(self) -> FormatSelection {
        match self {
            Self::All => FormatSelection::All,
            Self::Vst3 => FormatSelection::Vst3,
            Self::Clap => FormatSelection::Clap,
            Self::Au => FormatSelection::Au,
        }
    }
}

impl Packager {
    /// Finds the packaging tools of the platform and the certificates.
    fn new(session: &Session<'_>, options: PackageOptions) -> Result<Self> {
        match session.project.platform {
            Platform::Windows => {
                ensure!(!options.notarize, "Notarization requires macOS");
                windows::Tools::new(session, options).map(Self::Windows)
            }
            Platform::MacOs => macos::Tools::new(session, options).map(Self::MacOs),
            Platform::Other => bail!("Installers are supported only on macOS and Windows"),
        }
    }

    /// Packages an application with its CLI, which `cli_identifier` identifies on macOS.
    fn application(
        &self,
        session: &Session<'_>,
        options: PackageOptions,
        application: &Application<'_>,
        cli_identifier: &str,
    ) -> Result<()> {
        match self {
            Self::Windows(tools) => windows::package_application(session, tools, options, application),
            Self::MacOs(tools) => macos::package_application(session, tools, options, application, cli_identifier),
        }
    }

    /// Packages the formats of a plugin.
    fn plugin(&self, session: &Session<'_>, options: PackageOptions, plugin: &PluginPackage) -> Result<()> {
        match self {
            Self::Windows(tools) => windows::package_plugin(session, tools, options, plugin),
            Self::MacOs(tools) => macos::package_plugin(session, tools, options, plugin),
        }
    }
}

/// Packages the C++ application and CLI.
///
/// # Errors
///
/// Returns an error when a tool is missing, or a build, signing, or packaging step fails.
pub fn cpp_application(session: &Session<'_>, options: Options) -> Result<()> {
    let options = options.package;
    let packager = Packager::new(session, options)?;
    let workspace = distribution_workspace(session, CppProject::App).define("BUILD_TESTING", "OFF");
    let gui_target = if session.project.platform == Platform::MacOs {
        "AudioBatchSign"
    } else {
        "AudioBatch"
    };
    build_workspace(session, &workspace, options, &[gui_target, "AudioBatchCli"])?;
    let suffix = session.project.platform.executable_suffix();
    let artefact = |target: &str, file: &str| workspace.outputs.join(format!("{target}_artefacts/Release/{file}"));
    let bundle = if suffix.is_empty() { ".app" } else { suffix };
    let gui = artefact("AudioBatch", &format!("AudioBatch{bundle}"));
    let cli = artefact("AudioBatchCli", &format!("audiobatch{suffix}"));
    let version = declared_version(session, version::APPLICATIONS)?;
    for artifact in [&gui, &cli] {
        verify_artifact(session, artifact, &workspace.directory, &version, options.no_build)?;
    }
    let notices = session
        .executes()
        .then(|| notices::cpp_application(session.project, &workspace.directory))
        .transpose()?;
    let application = Application {
        name: "AudioBatch",
        cli_name: "audiobatch",
        identifier: "com.esgrove.audiobatch",
        version,
        write_licenses: &|directory| {
            notices
                .as_ref()
                .map_or(Ok(()), |notices| notices.write(&directory.join(FILE_NAME)))
        },
        stage_bundle: &|identities, destination| {
            macos::copy_bundle(session, &gui, destination)?;
            if let Some(notices) = &notices {
                notices.write_into_bundle(destination)?;
                user_guide::AUDIOBATCH.copy_into(&session.project.root, &destination.join(BUNDLE_RESOURCES))?;
            }
            apple::sign(session, identities, Signed::App, destination)
        },
        gui: gui.clone(),
        cli,
    };
    packager.application(session, options, &application, cpp::CLI_BUNDLE_ID)
}

/// Packages the Rust application and CLI.
///
/// # Errors
///
/// Returns an error when a tool is missing, or a build, signing, or packaging step fails.
pub fn rust_application(session: &Session<'_>, options: Options) -> Result<()> {
    let options = options.package;
    let packager = Packager::new(session, options)?;
    if session.executes() {
        notices::require_tools()?;
    }
    let project = session.project;
    let distribution = Distribution::new(project.platform)?;
    if options.clean {
        session.run(&cargo::command(session, "clean").args(distribution.selection()))?;
    }
    if !options.no_build {
        let mut command = distribution.configure(cargo::command(session, "build")).args([
            "-p",
            "audiobatch-cli",
            "-p",
            "audiobatch-gui",
            "--bins",
        ]);
        if project.platform == Platform::MacOs {
            command = command.env("MACOSX_DEPLOYMENT_TARGET", apple::MINIMUM_VERSION);
        }
        session.run(&command)?;
    }
    let directory = distribution.directory(&project.target);
    let built = |name: &str| directory.join(format!("{name}{}", project.platform.executable_suffix()));
    let gui = built(rust::GUI);
    let cli = built(rust::CLI);
    let version = declared_version(session, version::APPLICATIONS)?;
    for artifact in [&gui, &cli] {
        verify_artifact(session, artifact, &directory, &version, options.no_build)?;
    }
    let notices = notices::rust_application(session)?;
    let application = Application {
        name: rust::GUI,
        cli_name: rust::CLI,
        identifier: "com.esgrove.audiobatch-rs",
        version,
        write_licenses: &|directory| {
            if session.executes() {
                notices::write_rust_licenses(project, notices.as_ref(), directory)?;
            }
            Ok(())
        },
        stage_bundle: &|identities, destination| {
            rust::create_app_bundle(session, identities, &gui, notices.as_ref(), destination)
        },
        gui: gui.clone(),
        cli,
    };
    packager.application(session, options, &application, rust::CLI_BUNDLE_ID)
}

/// Packages each selected C++ plugin into an installer of its own.
///
/// # Errors
///
/// Returns an error when a tool is missing, or a build, signing, or packaging step fails.
pub fn cpp_plugins(session: &Session<'_>, options: Options) -> Result<()> {
    let plugins: Vec<Plugin> = cpp_plugins::selected(options.build.plugins).collect();
    let options = options.package;
    let packager = Packager::new(session, options)?;
    let macos = session.project.platform == Platform::MacOs;
    let formats = options.formats.cpp(session.project.platform)?;
    if formats.is_empty() {
        return session.note("The C++ plugins have no CLAP");
    }
    let names: Vec<&str> = formats.iter().map(|&format| juce_name(format)).collect();
    let mut workspace = distribution_workspace(session, CppProject::Plugins).define("IMAGE_CONTROL_BUILD_TESTS", "OFF");
    if macos {
        workspace = workspace.define("IMAGE_CONTROL_FORMATS", &names.join(";"));
    }
    let signed = if macos { "Sign" } else { "" };
    let targets: Vec<String> = plugins
        .iter()
        .flat_map(|plugin| {
            names
                .iter()
                .map(move |name| format!("{}_{name}{signed}", plugin.target))
        })
        .collect();
    let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
    build_workspace(session, &workspace, options, &targets)?;
    for plugin in plugins {
        let version = declared_version(session, plugin.version)?;
        let bundles: Vec<(PluginFormat, PathBuf)> = formats
            .iter()
            .map(|&format| {
                let bundle = plugin.bundle(&workspace.outputs, "Release", juce_name(format));
                (format, bundle)
            })
            .collect();
        for (_, bundle) in &bundles {
            verify_artifact(session, bundle, &workspace.directory, &version, options.no_build)?;
        }
        let notices = session
            .executes()
            .then(|| notices::cpp_plugin(session.project, plugin.name))
            .transpose()?;
        let package = PluginPackage {
            name: plugin.name,
            installer: plugin.target,
            identifier: plugin.identifier,
            version,
            guide: plugin.guide,
            notices,
            bundles,
            // The VST3 is the only format of the C++ plugins on Windows.
            partial: macos && options.formats != Formats::All,
        };
        packager.plugin(session, options, &package)?;
    }
    Ok(())
}

/// Packages each selected Rust plugin into an installer of its own.
/// The installer of the first plugin is finished, and submitted for its notarization, before the second one builds.
///
/// # Errors
///
/// Returns an error when a tool is missing, or a build, signing, or packaging step fails.
pub fn rust_plugins(session: &Session<'_>, options: Options) -> Result<()> {
    let products = bundle::products(options.build.plugins);
    let options = options.package;
    let packager = Packager::new(session, options)?;
    if session.executes() {
        notices::require_tools()?;
    }
    let contexts = products
        .map(|product| BuildContext::distribution(session.project, product))
        .collect::<Result<Vec<_>>>()?;
    if options.clean {
        clean_rust_plugins(session, &contexts)?;
    }
    for context in contexts {
        let formats = options.formats.rust().formats(session.project.platform)?;
        let paths = bundle::run(session, &context, options.formats.rust(), options.no_build)?;
        for path in &paths {
            verify_artifact(session, path, &context.bundles(), &context.version, options.no_build)?;
        }
        let audio_unit = context
            .audio_unit_build()
            .filter(|_| formats.contains(&PluginFormat::AudioUnit));
        let product = context.product;
        let package = PluginPackage {
            name: product.name,
            installer: product.installer,
            identifier: product.installer_id,
            notices: notices::rust_plugin(session, product, audio_unit.as_deref())?,
            version: context.version,
            guide: product.guide,
            bundles: formats.into_iter().zip(paths).collect(),
            partial: options.formats != Formats::All,
        };
        packager.plugin(session, options, &package)?;
    }
    Ok(())
}

/// Waits for the notarization of every installer that the packaging tasks of this run submitted,
/// and staples the tickets.
/// Apple processes the submissions while the remaining installers still build.
/// A rejected installer does not keep the others from getting their tickets.
///
/// # Errors
///
/// Returns every failure when Apple rejects an installer or a ticket cannot be stapled.
pub fn finish_notarizations(session: &Session<'_>, _options: Options) -> Result<()> {
    let submissions = session.shared(SUBMISSIONS);
    if submissions.is_empty() {
        return session.note("No installer was submitted for notarization");
    }
    // The task alone has no submissions to wait for.
    session.recommend_on_failure("cargo xtask package --no-build --notarize");
    let mut failures = Vec::new();
    for value in submissions {
        let (id, path) = value.split_once(' ').context("A submission has an id and a path")?;
        let submission = Submission {
            id: id.to_owned(),
            artifact: PathBuf::from(path),
        };
        match apple::finish_notarization(session, &submission) {
            Ok(()) => session.summarize(&format!("Notarized {path}")),
            Err(error) => failures.push(format!("{error:#}")),
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

/// Submits an installer for its notarization, which [`finish_notarizations`] completes at the end of the run.
fn submit_installer(session: &Session<'_>, installer: &Path) -> Result<()> {
    let submission = apple::submit(session, installer)?;
    session.share(
        SUBMISSIONS,
        format!("{} {}", submission.id, submission.artifact.display()),
    );
    Ok(())
}

/// Deletes the distribution builds of the Rust plugins.
/// The dependencies stay, because the build of the Rust application shares them.
fn clean_rust_plugins(session: &Session<'_>, contexts: &[BuildContext]) -> Result<()> {
    let packages = PLUGIN_PACKAGES.iter().flat_map(|package| ["-p", package]);
    let distribution = Distribution::new(session.project.platform)?;
    session.run(
        &cargo::command(session, "clean")
            .args(distribution.selection())
            .args(packages),
    )?;
    if session.executes() {
        for directory in contexts.iter().filter_map(BuildContext::audio_unit_build) {
            if directory.exists() {
                std::fs::remove_dir_all(&directory)
                    .with_context(|| format!("Failed to delete {}", directory.display()))?;
            }
        }
    }
    Ok(())
}

/// Returns the name that JUCE gives a format.
const fn juce_name(format: PluginFormat) -> &'static str {
    match format {
        PluginFormat::Vst3 => "VST3",
        PluginFormat::Clap => "CLAP",
        PluginFormat::AudioUnit => "AU",
    }
}

/// Selects the distribution build of a C++ project, whose binaries run on every supported machine
/// and need no Visual C++ runtime.
fn distribution_workspace(session: &Session<'_>, project: CppProject) -> Workspace {
    let workspace = Workspace::new(session.project, project, Generator::Ninja, "Release")
        .in_directory(session.project.instrumented_build(project, "dist"))
        .define("AUDIOBATCH_NATIVE_CPU", "OFF");
    if session.project.platform == Platform::MacOs {
        workspace
            .define("AUDIOBATCH_TARGET_CPU", "apple-m1")
            .define("CMAKE_OSX_ARCHITECTURES", "arm64")
            .define("CMAKE_OSX_DEPLOYMENT_TARGET", apple::MINIMUM_VERSION)
    } else {
        // The policy default applies the static runtime to the fetched dependencies too.
        workspace
            .define("CMAKE_MSVC_RUNTIME_LIBRARY", "MultiThreaded")
            .define("CMAKE_POLICY_DEFAULT_CMP0091", "NEW")
    }
}

/// Builds the targets, or requires a build with the same settings when packaging without one.
fn build_workspace(
    session: &Session<'_>,
    workspace: &Workspace,
    options: PackageOptions,
    targets: &[&str],
) -> Result<()> {
    if options.no_build {
        return workspace.require_current(session);
    }
    workspace.configure(session, options.clean)?;
    workspace.build(session, targets)
}

/// Returns a version from the checkout, or a placeholder while only planning commands.
fn declared_version(session: &Session<'_>, declaration: version::Declaration) -> Result<String> {
    if session.executes() {
        declaration.read(&session.project.root)
    } else {
        Ok("0.0.0".to_owned())
    }
}

/// Records what the distribution build produced, or requires those unchanged bytes when packaging without a build,
/// so an ordinary build in the same place is never distributed.
fn verify_artifact(session: &Session<'_>, artifact: &Path, build: &Path, version: &str, no_build: bool) -> Result<()> {
    if !session.executes() {
        return Ok(());
    }
    ensure!(artifact.exists(), "Built artifact not found: {}", artifact.display());
    let name = artifact.file_name().unwrap_or_default().to_string_lossy();
    let stamp = build.join(format!("{name}.distribution"));
    let mut hasher = DefaultHasher::new();
    hash_artifact(artifact, &mut hasher)?;
    let identity = format!("{version} {:016x}", hasher.finish());
    if no_build {
        ensure!(
            std::fs::read_to_string(&stamp).is_ok_and(|stored| stored == identity),
            "{} is not from a distribution build of {version}, or it changed. Package it without --no-build",
            artifact.display()
        );
        return Ok(());
    }
    std::fs::write(&stamp, identity).with_context(|| format!("Failed to write {}", stamp.display()))
}

/// Adds the names and contents of a file, or of every file in a bundle, to a hash.
fn hash_artifact(path: &Path, hasher: &mut DefaultHasher) -> Result<()> {
    path.file_name().hash(hasher);
    if path.is_symlink() {
        std::fs::read_link(path)?.hash(hasher);
    } else if path.is_dir() {
        let mut entries = std::fs::read_dir(path)?
            .map(|entry| Ok(entry?.path()))
            .collect::<Result<Vec<_>>>()?;
        entries.sort_unstable();
        for entry in entries {
            hash_artifact(&entry, hasher)?;
        }
    } else {
        std::fs::read(path)?.hash(hasher);
    }
    Ok(())
}

#[cfg(test)]
mod test_packages {
    use std::path::Path;

    use anyhow::Result;

    use super::{
        Formats, PackageOptions, cpp_application, cpp_plugins, rust_application, rust_plugins, verify_artifact,
    };
    use crate::options::{Options, PluginSelection};
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    /// Plans the commands of a package without running them.
    fn plan(
        platform: Platform,
        options: Options,
        package: impl FnOnce(&Session<'_>, Options) -> Result<()>,
    ) -> Vec<String> {
        // The versions of the Rust plugins come from their manifests, also while only planning commands.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let project = Project {
            target: root.join("target"),
            root,
            platform,
        };
        let session = Session::recording(&project, 4);
        package(&session, options).expect("the commands are planned");
        session.recorded()
    }

    /// Returns the options that only choose a plugin and its formats.
    fn plugins(plugins: PluginSelection, formats: Formats) -> Options {
        let mut options = Options::default();
        options.build.plugins = plugins;
        options.package = PackageOptions {
            formats,
            ..PackageOptions::default()
        };
        options
    }

    #[test]
    fn distribution_builds_have_a_fixed_baseline_in_their_own_directory() {
        let windows = plan(Platform::Windows, Options::default(), cpp_application);
        assert!(windows[0].contains("-B build/app-dist"));
        assert!(windows[0].contains("-DAUDIOBATCH_NATIVE_CPU=OFF -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded"));
        assert!(windows[1].ends_with("--target AudioBatch AudioBatchCli"));
        let macos = plan(Platform::MacOs, Options::default(), cpp_application);
        assert!(macos[0].contains("-DAUDIOBATCH_TARGET_CPU=apple-m1 -DCMAKE_OSX_ARCHITECTURES=arm64"));
        assert!(macos[1].ends_with("--target AudioBatchSign AudioBatchCli"));
        let rust = plan(Platform::Windows, Options::default(), rust_application);
        assert!(rust[0].contains("target-cpu=x86-64-v3"));
        assert!(rust[0].contains("target-feature=+crt-static"));
        assert!(rust[0].contains("--profile dist --target x86_64-pc-windows-msvc"));
    }

    #[test]
    fn only_the_selected_plugin_formats_are_built() {
        let options = plugins(PluginSelection::MsControl, Formats::Au);
        let commands = plan(Platform::MacOs, options, cpp_plugins);
        assert!(commands[0].contains("-DIMAGE_CONTROL_FORMATS=AU"));
        assert!(commands[1].ends_with("--target MSControl_AUSign"));
        let commands = plan(
            Platform::Windows,
            plugins(PluginSelection::All, Formats::All),
            cpp_plugins,
        );
        assert!(commands[1].ends_with("--target ImageControl_VST3 MSControl_VST3"));
        assert_eq!(commands.iter().filter(|command| command.contains(".iss")).count(), 2);
    }

    #[test]
    fn the_cpp_plugins_have_no_clap() {
        let options = plugins(PluginSelection::All, Formats::Clap);
        assert_eq!(plan(Platform::MacOs, options, cpp_plugins), Vec::<String>::new());
    }

    #[test]
    fn a_rust_plugin_is_packaged_before_the_next_one_builds() {
        let commands = plan(
            Platform::MacOs,
            plugins(PluginSelection::All, Formats::All),
            rust_plugins,
        );
        let position = |text: &str| {
            let found = commands.iter().position(|command| command.contains(text));
            found.unwrap_or_else(|| panic!("{text} runs"))
        };
        assert!(position("cargo build -p image-control-plugin-rs") < position("/ImageControlRS-"));
        assert!(position("/ImageControlRS-") < position("cargo build -p ms-control-plugin-rs"));
        assert!(position("cargo build -p ms-control-plugin-rs") < position("/MSControlRS-"));
        for package in ["vst3", "clap", "au"] {
            position(&format!("--identifier com.esgrove.mscontrol-rs.pkg.{package} "));
        }
    }

    #[test]
    fn the_windows_installer_of_a_rust_plugin_gets_the_selected_formats() {
        let compiled = |formats: Formats| {
            let options = plugins(PluginSelection::MsControl, formats);
            let mut commands = plan(Platform::Windows, options, rust_plugins);
            commands.retain(|command| command.contains("MSControlRS.iss"));
            assert_eq!(commands.len(), 1);
            commands.remove(0)
        };
        let all = compiled(Formats::All);
        assert!(all.contains("-dIncludeVst3 -dIncludeClap") && !all.contains("-dPackageSuffix"));
        let clap = compiled(Formats::Clap);
        assert!(clap.contains("-dIncludeClap -dPackageSuffix=-clap") && !clap.contains("-dIncludeVst3"));
    }

    #[test]
    fn packaging_without_a_build_requires_the_unchanged_distribution_artifact() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let project = Project::native(directory.path().to_path_buf());
        let session = Session::terminal(&project, 1);
        let bundle = directory.path().join("A.vst3");
        std::fs::create_dir_all(bundle.join("Contents")).expect("the directory is created");
        std::fs::write(bundle.join("Contents/binary"), "one").expect("the file is written");
        let verify = |version: &str, no_build: bool| {
            verify_artifact(&session, Path::new(&bundle), directory.path(), version, no_build).is_ok()
        };
        assert!(!verify("1.0.0", true), "there is no build yet");
        assert!(verify("1.0.0", false));
        assert!(verify("1.0.0", true));
        assert!(!verify("1.0.1", true));
        std::fs::write(bundle.join("Contents/binary"), "two").expect("the file is written");
        assert!(!verify("1.0.0", true));
    }
}
