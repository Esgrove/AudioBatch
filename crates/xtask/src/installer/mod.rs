//! Builds the distributable installers of the applications and the C++ plugins.
//!
//! The builds target a fixed CPU baseline instead of the CPU of this machine, in directories of their own.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};

use crate::apple::{self, Identities, Signed};
use crate::cmake::Workspace;
use crate::cpp_plugins::{self, Plugin};
use crate::notices::{self, FILE_NAME};
use crate::options::Options;
use crate::paths::{CppProject, Generator, Platform};
use crate::session::Session;
use crate::{cargo, cpp, rust, user_guide, version};

mod macos;
mod windows;

/// Directory of the user guide in a macOS bundle.
const BUNDLE_RESOURCES: &str = "Contents/Resources";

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
    /// Plugin formats to package on macOS.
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

/// The plugin formats that an installer offers on macOS. Windows has only the VST3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Formats {
    /// Every format of the platform.
    #[default]
    All,
    /// VST3.
    Vst3,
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
    /// Returns the names that JUCE gives the selected formats.
    fn names(self, platform: Platform) -> Result<Vec<&'static str>> {
        Ok(match (self, platform) {
            (Self::Au, platform) if platform != Platform::MacOs => bail!("Audio Units require macOS"),
            (Self::All, Platform::MacOs) => vec!["VST3", "AU"],
            (Self::Au, _) => vec!["AU"],
            _ => vec!["VST3"],
        })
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
    let (target, flags) = match project.platform {
        Platform::MacOs => ("aarch64-apple-darwin", "-C\x1ftarget-cpu=apple-m1"),
        Platform::Windows => (
            "x86_64-pc-windows-msvc",
            "-C\x1ftarget-cpu=x86-64-v3\x1f-C\x1ftarget-feature=+crt-static",
        ),
        Platform::Other => bail!("Installers are supported only on macOS and Windows"),
    };
    let profile = ["--profile", "dist", "--target", target];
    if options.clean {
        session.run(&cargo::command(session, "clean").args(profile))?;
    }
    if !options.no_build {
        // The encoded flags replace the native CPU of .cargo/config.toml.
        // With an explicit target they apply to the shipped binaries and not to the build scripts.
        let mut command = cargo::command(session, "build")
            .arg("--locked")
            .args(profile)
            .args(["-p", "audiobatch-cli", "-p", "audiobatch-gui", "--bins"])
            .env("CARGO_ENCODED_RUSTFLAGS", flags);
        if project.platform == Platform::MacOs {
            command = command.env("MACOSX_DEPLOYMENT_TARGET", apple::MINIMUM_VERSION);
        }
        session.run(&command)?;
    }
    let directory = project.target.join(target).join("dist");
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
    let formats = options.formats.names(session.project.platform)?;
    let mut workspace = distribution_workspace(session, CppProject::Plugins).define("IMAGE_CONTROL_BUILD_TESTS", "OFF");
    if macos {
        workspace = workspace.define("IMAGE_CONTROL_FORMATS", &formats.join(";"));
    }
    let signed = if macos { "Sign" } else { "" };
    let targets: Vec<String> = plugins
        .iter()
        .flat_map(|plugin| {
            formats
                .iter()
                .map(move |format| format!("{}_{format}{signed}", plugin.target))
        })
        .collect();
    let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
    build_workspace(session, &workspace, options, &targets)?;
    for plugin in plugins {
        let version = declared_version(session, plugin.version)?;
        let bundles: Vec<(&str, PathBuf)> = formats
            .iter()
            .map(|&format| (format, plugin.bundle(&workspace.outputs, "Release", format)))
            .collect();
        for (_, bundle) in &bundles {
            verify_artifact(session, bundle, &workspace.directory, &version, options.no_build)?;
        }
        let notices = session
            .executes()
            .then(|| notices::cpp_plugin(session.project, plugin.name))
            .transpose()?;
        match &packager {
            Packager::Windows(tools) => {
                for (_, bundle) in &bundles {
                    windows::package_plugin(session, tools, options, plugin, &version, bundle, notices.as_ref())?;
                }
            }
            Packager::MacOs(tools) => {
                macos::package_plugin(session, tools, options, plugin, &version, &bundles, notices.as_ref())?;
            }
        }
    }
    Ok(())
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
    use std::path::{Path, PathBuf};

    use anyhow::Result;

    use super::{Formats, PackageOptions, cpp_application, cpp_plugins, rust_application, verify_artifact};
    use crate::options::{Options, PluginSelection};
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    /// Plans the commands of a package without running them.
    fn plan(
        platform: Platform,
        options: Options,
        package: impl FnOnce(&Session<'_>, Options) -> Result<()>,
    ) -> Vec<String> {
        let project = Project {
            root: PathBuf::from("/repo"),
            platform,
            target: PathBuf::from("/repo/target"),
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
