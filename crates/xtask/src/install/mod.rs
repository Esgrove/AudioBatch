//! Installs the local builds of the applications and plugins for this user.
//!
//! The products are installed in groups, one after the other: each CLI, each GUI with its licenses,
//! and the plugins of each implementation.
//! Only the group that fails is restored, so the error of a failed installation lists what the earlier groups replaced.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use clap::Args;
use cli_tools_xtask::{CommandSpec, find_command};

use crate::apple::{self, Identities, Signed};
use crate::bundle::{self, BuildContext, PluginFormat};
use crate::commands::RunnerArguments;
use crate::options::{BuildOptions, BuildType, Options, PluginSelection, TestOptions};
use crate::paths::{CppProject, Generator, Platform, Project, slashed};
use crate::publish::{self, Failure, Item};
use crate::session::Session;
use crate::{cpp_plugins, runner, rust, tools, validators};

/// The PowerShell scripts for what Windows offers no command for.
const SHORTCUT: &str = include_str!("shortcut.ps1");
const ELEVATE: &str = include_str!("elevate.ps1");
const ELEVATED: &str = include_str!("elevated.ps1");
/// Component type and manufacturer code of the `AUv3` of `ImageControl`.
const AUV3_SUBTYPE: &str = "Egi3";

/// Arguments of the install subcommand.
#[derive(Args, Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent command line option"
)]
pub struct InstallArguments {
    /// Install only the CLIs of the applications
    #[arg(short = 'l', long, conflicts_with = "app_only")]
    cli_only: bool,
    /// Install only the GUIs of the applications
    #[arg(short, long)]
    app_only: bool,
    /// Delete the `CMake` build directories first. The compiler cache and the Cargo artifacts are kept
    #[arg(short, long, conflicts_with_all = ["no_build", "reuse"])]
    clean: bool,
    /// Accepted for compatibility. Builds always reuse the existing build directories
    #[arg(short, long, hide = true)]
    reuse: bool,
    /// Install the existing builds. Cargo still updates the Rust CLI
    #[arg(short = 'N', long)]
    no_build: bool,
    /// Install the Debug builds of the plugins
    #[arg(short = 'D', long)]
    debug: bool,
    /// Generator and compiler of the C++ projects
    #[arg(short, long, value_enum, default_value_t)]
    generator: Generator,
    /// Sign the GUIs and the C++ plugins with a Developer ID and notarize them, on macOS.
    /// CLIs are notarized only in the installers of the package subcommand
    #[arg(short = 'z', long, conflicts_with_all = ["cli_only", "auv3"])]
    notarize: bool,
    /// Install only this plugin
    #[arg(short = 'P', long, value_enum, default_value_t)]
    plugin: PluginSelection,
    /// Also build and install the `AUv3` of `ImageControl` in its container application, on macOS
    #[arg(short = 'u', long)]
    auv3: bool,
    /// Validate the installed plugins with pluginval, clap-validator, and auval
    #[arg(short = 'V', long)]
    validate: bool,
    /// Strictness of pluginval, from 5 to 10. Also enables the validation
    #[arg(short = 'L', long, value_parser = clap::value_parser!(u8).range(5..=10))]
    validation_level: Option<u8>,
    /// Folder for the VST3s of the Rust plugins
    #[arg(short = 'T', long, value_name = "DIRECTORY")]
    vst3_dir: Option<PathBuf>,
    /// Folder for the CLAPs of the Rust plugins
    #[arg(short = 'C', long, value_name = "DIRECTORY")]
    clap_dir: Option<PathBuf>,
    /// Folder for the Audio Units of the Rust plugins, on macOS
    #[arg(short = 'U', long, value_name = "DIRECTORY")]
    au_dir: Option<PathBuf>,
    /// Options of the task runner.
    #[command(flatten)]
    runner: RunnerArguments,
}

/// The projects to install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each project is selected independently")]
struct Selection {
    cpp: bool,
    rust: bool,
    cpp_plugins: bool,
    rust_plugins: bool,
}

/// An installation of the selected projects.
struct Installer<'a> {
    /// Runs the commands of the installation.
    session: &'a Session<'a>,
    /// Options of the command line.
    arguments: &'a InstallArguments,
    /// Developer ID of a notarized installation.
    identities: Option<Identities>,
    /// Configuration of the plugins.
    build_type: BuildType,
    /// Installed paths that have the new version, in the order of their installation.
    replaced: RefCell<Vec<PathBuf>>,
}

/// The folders of the plugin formats.
struct PluginFolders {
    vst3: PathBuf,
    clap: PathBuf,
    audio_unit: PathBuf,
}

impl InstallArguments {
    /// Builds the selected projects with the task runner and installs them one after the other.
    ///
    /// # Errors
    ///
    /// Returns an error when the options do not fit together, or an installation or validation fails.
    /// The error lists the installed paths that already have the new version.
    pub fn run(self, session: &Session<'_>) -> Result<ExitCode> {
        let platform = session.project.platform;
        let selection = Selection::new(self.runner.scope())?;
        let macos = platform == Platform::MacOs;
        ensure!(
            macos || platform == Platform::Windows,
            "Installation supports macOS and Windows"
        );
        ensure!(
            macos || !(self.auv3 || self.au_dir.is_some()),
            "Audio Units require macOS"
        );
        ensure!(
            !self.debug || !(selection.cpp || selection.rust),
            "--debug installs only plugins. Add --scope plugins"
        );
        let identities = self
            .notarize
            .then(|| Identities::developer(session, false))
            .transpose()?;
        if !self.no_build {
            let options = Options {
                build: BuildOptions {
                    cli_only: self.cli_only,
                    clean: self.clean,
                    generator: self.generator,
                    auv3: self.auv3,
                    plugins: self.plugin,
                    ..BuildOptions::default()
                },
                ..self.runner.options()
            };
            let group = if self.debug { "build-debug" } else { "build-release" };
            let result = runner(options).run_with_args(&self.runner.arguments(&[group]))?;
            if result != ExitCode::SUCCESS {
                return Ok(result);
            }
        }
        let installer = Installer {
            session,
            arguments: &self,
            identities,
            build_type: if self.debug {
                BuildType::Debug
            } else {
                BuildType::Release
            },
            replaced: RefCell::default(),
        };
        installer
            .install(selection)
            .map_err(|error| with_replaced(&error, &installer.replaced.borrow()))?;
        Ok(ExitCode::SUCCESS)
    }

    /// Returns the pluginval strictness when the plugins are validated.
    fn validation(&self) -> Option<TestOptions> {
        let default = TestOptions::default();
        (self.validate || self.validation_level.is_some()).then(|| TestOptions {
            validation_level: self.validation_level.unwrap_or(default.validation_level),
            ..default
        })
    }
}

impl Selection {
    /// Returns the projects of a scope, everything by default.
    fn new(scope: Option<&str>) -> Result<Self> {
        let [cpp, rust, cpp_plugins, rust_plugins] = match scope {
            None | Some("all") => [true; 4],
            Some("audiobatch") => [true, true, false, false],
            Some("cpp") => [true, false, false, false],
            Some("rust") => [false, true, false, false],
            Some("plugins" | "imagecontrol" | "image-control") => [false, false, true, true],
            Some("plugins-cpp") => [false, false, true, false],
            Some("plugins-rust") => [false, false, false, true],
            Some(scope) => bail!("Nothing to install in the scope {scope}"),
        };
        Ok(Self {
            cpp,
            rust,
            cpp_plugins,
            rust_plugins,
        })
    }
}

impl Installer<'_> {
    /// Returns the checkout.
    const fn project(&self) -> &Project {
        self.session.project
    }

    /// Returns whether the platform is macOS and not Windows.
    fn is_macos(&self) -> bool {
        self.project().platform == Platform::MacOs
    }

    /// Installs the selected projects one after the other. A failure leaves the earlier ones installed.
    fn install(&self, selection: Selection) -> Result<()> {
        if selection.cpp {
            self.cpp_application()?;
        }
        if selection.rust {
            self.rust_application()?;
        }
        if selection.cpp_plugins {
            self.cpp_plugins()?;
        }
        if selection.rust_plugins {
            self.rust_plugins()?;
        }
        Ok(())
    }

    /// Installs the C++ CLI with its completions and the GUI.
    fn cpp_application(&self) -> Result<()> {
        let binaries = self.project().binaries();
        let suffix = self.project().platform.executable_suffix();
        if !self.arguments.app_only {
            let name = format!("audiobatch{suffix}");
            let cli = home()?.join(".local/bin").join(&name);
            self.publish(&[Item {
                source: binaries.join(name),
                destination: cli.clone(),
            }])?;
            self.completions(&cli)?;
        }
        if !self.arguments.cli_only {
            // The build renames the GUI, because Windows ignores the case that separates it from the CLI.
            self.gui("AudioBatch", "AudioBatchApp.exe", None)?;
        }
        Ok(())
    }

    /// Installs the Rust CLI with Cargo, its completions, and the GUI.
    fn rust_application(&self) -> Result<()> {
        let licenses = self.project().binaries().join("audiobatch-rs-licenses");
        if !self.arguments.app_only {
            // Cargo owns this installation and lists it in its registry of installed binaries.
            self.run(&CommandSpec::new("cargo", &self.project().root).args([
                "install",
                "--force",
                "--locked",
                "--path",
                "crates/cli",
            ]))?;
            let directory = cargo_binaries()?;
            let cli = directory.join(format!("{}{}", rust::CLI, self.project().platform.executable_suffix()));
            if !self.arguments.runner.is_dry_run() {
                self.replaced.borrow_mut().push(cli.clone());
            }
            if let Some(found) = find_command(rust::CLI)
                && found.parent().map(slashed) != Some(slashed(&directory))
            {
                self.session.warn(&format!(
                    "PATH selects {}, which hides the CLI that Cargo installed",
                    found.display()
                ));
            }
            self.publish(&[Item {
                source: licenses.clone(),
                destination: directory.join("audiobatch-rs-licenses"),
            }])?;
            self.completions(&cli)?;
        }
        if !self.arguments.cli_only {
            self.gui(rust::GUI, &format!("{}.exe", rust::GUI), Some(licenses))?;
        }
        Ok(())
    }

    /// Installs a GUI, as a bundle in the applications folder on macOS,
    /// and with its licenses into a folder of its own and a Start Menu shortcut on Windows.
    fn gui(&self, name: &str, executable: &str, licenses: Option<PathBuf>) -> Result<()> {
        let binaries = self.project().binaries();
        if self.is_macos() {
            let bundle = format!("{name}.app");
            let source = binaries.join(&bundle);
            self.notarize(Signed::App, &source)?;
            return self.publish(&[Item {
                source,
                destination: Path::new("/Applications").join(bundle),
            }]);
        }
        let directory = variable_directory("LOCALAPPDATA")?.join("Programs").join(name);
        let destination = directory.join(executable);
        let mut items = vec![Item {
            source: binaries.join(executable),
            destination: destination.clone(),
        }];
        items.extend(licenses.map(|source| Item {
            source,
            destination: directory.join("licenses"),
        }));
        self.publish(&items)?;
        let shortcut = variable_directory("APPDATA")?
            .join("Microsoft/Windows/Start Menu/Programs")
            .join(name)
            .join(format!("{name}.lnk"));
        self.run(
            &self
                .powershell(SHORTCUT)
                .env("SHORTCUT_TARGET", native(&destination))
                .env("SHORTCUT_PATH", native(&shortcut)),
        )
    }

    /// Installs the C++ plugins and, on request, the `AUv3`, and validates them.
    fn cpp_plugins(&self) -> Result<()> {
        let configuration = self.build_type.cmake_name();
        let outputs = self
            .project()
            .cpp_build(CppProject::Plugins, self.arguments.generator, configuration)
            .join(CppProject::Plugins.directory());
        let folders = PluginFolders::new(self.project().platform)?;
        let mut items = Vec::new();
        let mut installed = Vec::new();
        let mut audio_units = Vec::new();
        for plugin in cpp_plugins::selected(self.arguments.plugin) {
            let vst3 = plugin.bundle(&outputs, configuration, "VST3");
            let file = format!("{}.vst3", plugin.name);
            let destination = folders.vst3.join(&file);
            installed.push(destination.clone());
            if self.is_macos() {
                let audio_unit = plugin.bundle(&outputs, configuration, "AU");
                self.notarize(Signed::Plugin, &vst3)?;
                self.notarize(Signed::Plugin, &audio_unit)?;
                let component = folders.audio_unit.join(format!("{}.component", plugin.name));
                audio_units.push((plugin.audio_unit, component.clone()));
                items.push(Item {
                    source: audio_unit,
                    destination: component,
                });
                items.push(Item {
                    source: vst3,
                    destination,
                });
            } else {
                // Windows hosts expect a plain file, so the library in the bundle is installed.
                items.push(Item {
                    source: vst3.join("Contents/x86_64-win").join(file),
                    destination,
                });
            }
        }
        self.publish(&items)?;
        if self.arguments.auv3 {
            let app = self.auv3(configuration)?;
            audio_units.push((AUV3_SUBTYPE, app));
        }
        self.refresh_audio_units()?;
        let Some(options) = self.arguments.validation() else {
            return Ok(());
        };
        for (subtype, component) in &audio_units {
            validators::registered_audio_unit(self.session, subtype, component)?;
        }
        installed
            .iter()
            .try_for_each(|vst3| cpp_plugins::validate_vst3(self.session, vst3, options))
    }

    /// Installs the container application of the `AUv3` and registers its extension.
    /// Hosts find it through Launch Services and `PlugInKit` and not in the folder of the Audio Units.
    fn auv3(&self, configuration: &str) -> Result<PathBuf> {
        let source = self
            .project()
            .cpp_build(CppProject::Plugins, Generator::Xcode, configuration)
            .join(CppProject::Plugins.directory())
            .join(format!(
                "ImageControlAUv3_artefacts/{configuration}/Standalone/ImageControl AUv3.app"
            ));
        let app = home()?.join("Applications/ImageControl AUv3.app");
        self.publish(&[Item {
            source,
            destination: app.clone(),
        }])?;
        let root = &self.project().root;
        self.run(
            &CommandSpec::new(
                "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister",
                root,
            )
            .args(["-f", "-R", &slashed(&app)]),
        )?;
        let extension = slashed(&app.join("Contents/PlugIns/ImageControl AUv3.appex"));
        self.run(&CommandSpec::new("pluginkit", root).args(["-a", &extension]))?;
        Ok(app)
    }

    /// Installs every format of the Rust plugins together and validates them.
    fn rust_plugins(&self) -> Result<()> {
        let mut folders = PluginFolders::new(self.project().platform)?;
        for (folder, chosen) in [
            (&mut folders.vst3, &self.arguments.vst3_dir),
            (&mut folders.clap, &self.arguments.clap_dir),
            (&mut folders.audio_unit, &self.arguments.au_dir),
        ] {
            if let Some(chosen) = chosen {
                *folder = std::path::absolute(chosen)?;
            }
        }
        let mut items = Vec::new();
        let contexts = bundle::products(self.arguments.plugin)
            .map(|product| BuildContext::new(self.project(), product, self.build_type))
            .collect::<Result<Vec<_>>>()?;
        for context in &contexts {
            let mut formats = vec![(PluginFormat::Vst3, &folders.vst3), (PluginFormat::Clap, &folders.clap)];
            if self.is_macos() {
                formats.push((PluginFormat::AudioUnit, &folders.audio_unit));
            }
            for (format, folder) in formats {
                let source = context.bundle(format);
                let name = source.file_name().context("A bundle has a name")?;
                items.push(Item {
                    destination: folder.join(name),
                    source,
                });
            }
        }
        self.publish(&items)?;
        self.refresh_audio_units()?;
        let Some(options) = self.arguments.validation() else {
            return Ok(());
        };
        for context in &contexts {
            let product = context.product;
            let vst3 = folders.vst3.join(format!("{}.vst3", product.name));
            cpp_plugins::validate_vst3(self.session, &vst3, options)?;
            // The hosts load the built CLAP, which has the same content as the installed one.
            let clap = context.bundle(PluginFormat::Clap);
            if product == bundle::IMAGE_CONTROL {
                validators::clap_contracts(self.session, &clap)?;
            }
            validators::clap(self.session, &clap)?;
            if self.is_macos() {
                let component = folders.audio_unit.join(format!("{}.component", product.name));
                validators::registered_audio_unit(self.session, product.audio_unit_subtype, &component)?;
            }
        }
        Ok(())
    }

    /// Replaces the installed files together, with administrator rights when Windows requires them.
    fn publish(&self, items: &[Item]) -> Result<()> {
        if self.arguments.runner.is_dry_run() {
            for item in items {
                self.session.note(&format!(
                    "Would install {} to {}",
                    slashed(&item.source),
                    slashed(&item.destination)
                ))?;
            }
            return Ok(());
        }
        match publish::install(items, &|path| self.verify_signature(path)) {
            Ok(leftovers) => {
                for leftover in leftovers {
                    self.session.warn(&format!(
                        "The previous version is still in use. Delete {} after closing the application",
                        leftover.display()
                    ));
                }
            }
            Err(Failure::Unchanged(error)) if !self.is_macos() && is_permission_error(&error) => {
                if let Err(error) = self.publish_elevated(items) {
                    // The elevated script replaces each item on its own, so some can have the new version.
                    let current = items.iter().filter(|item| publish::is_current(item));
                    self.replaced
                        .borrow_mut()
                        .extend(current.map(|item| item.destination.clone()));
                    return Err(error);
                }
            }
            Err(failure) => return Err(failure.into()),
        }
        for item in items {
            self.replaced.borrow_mut().push(item.destination.clone());
            self.session
                .note(&format!("Installed {}", slashed(&item.destination)))?;
        }
        Ok(())
    }

    /// Installs files and bundles into their system folders in one elevated PowerShell.
    fn publish_elevated(&self, items: &[Item]) -> Result<()> {
        let folders: BTreeSet<String> = items
            .iter()
            .filter_map(|item| item.destination.parent())
            .map(|folder| folder.display().to_string())
            .collect();
        let folders = folders.into_iter().collect::<Vec<_>>().join(" and ");
        self.session
            .note(&format!("Installing into {folders} needs administrator rights"))?;
        let log = tempfile::NamedTempFile::new()?;
        let command = self
            .powershell(ELEVATE)
            .env("ELEVATED_SCRIPT", elevated_script(items, log.path()));
        self.run(&command).map_err(|error| {
            let reasons = std::fs::read_to_string(log.path()).unwrap_or_default();
            error.context(format!(
                "The installation into {folders} failed or was cancelled. Close every host that uses the plugins. {}",
                reasons.trim_start_matches('\u{feff}').trim()
            ))
        })
    }

    /// Signs a built bundle with the Developer ID and notarizes it, when that was asked for.
    fn notarize(&self, kind: Signed<'_>, bundle: &Path) -> Result<()> {
        let Some(identities) = &self.identities else {
            return Ok(());
        };
        if self.arguments.runner.is_dry_run() {
            return self.session.note(&format!("Would notarize {}", slashed(bundle)));
        }
        apple::sign(self.session, identities, kind, bundle)?;
        apple::notarize(self.session, bundle)
    }

    /// Requires an intact signature of a bundle on macOS.
    fn verify_signature(&self, path: &Path) -> Result<()> {
        if !self.is_macos() || !path.join("Contents").is_dir() {
            return Ok(());
        }
        let codesign = CommandSpec::new("codesign", &self.project().root);
        self.run(&codesign.args(["--verify", "--deep", "--strict"]).arg(slashed(path)))
    }

    /// Installs the completions of an installed CLI for the shells of the platform.
    fn completions(&self, cli: &Path) -> Result<()> {
        self.run(&CommandSpec::new(tools::bash(), &self.project().root).args([
            "scripts/completions.sh",
            "--silent",
            &slashed(cli),
        ]))
    }

    /// Restarts the registry that caches the Audio Units, so that it finds the new ones.
    fn refresh_audio_units(&self) -> Result<()> {
        if self.is_macos() && !self.arguments.runner.is_dry_run() {
            // The command fails when the registry is not running, which is fine.
            self.session
                .status(&CommandSpec::new("killall", &self.project().root).args(["-q", "AudioComponentRegistrar"]))?;
        }
        Ok(())
    }

    /// Returns the command that runs a PowerShell script.
    fn powershell(&self, script: &str) -> CommandSpec {
        CommandSpec::new("powershell.exe", &self.project().root)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
            ])
            .arg(script)
    }

    /// Runs a command, or only names it in a dry run.
    fn run(&self, command: &CommandSpec) -> Result<()> {
        if self.arguments.runner.is_dry_run() {
            let arguments: Vec<&str> = command
                .args
                .iter()
                .filter_map(|argument| argument.lines().next())
                .collect();
            return self
                .session
                .note(&format!("Would run {} {}", command.program, arguments.join(" ")));
        }
        self.session.run(command)
    }
}

impl PluginFolders {
    /// Returns the folders that hosts search.
    /// On Windows, these are the folders for every user, because many hosts do not search the per-user ones.
    fn new(platform: Platform) -> Result<Self> {
        let (root, [vst3, clap, audio_unit]) = if platform == Platform::MacOs {
            (home()?.join("Library/Audio/Plug-Ins"), ["VST3", "CLAP", "Components"])
        } else {
            (variable_directory("CommonProgramFiles")?, ["VST3", "CLAP", ""])
        };
        Ok(Self {
            vst3: root.join(vst3),
            clap: root.join(clap),
            audio_unit: root.join(audio_unit),
        })
    }
}

/// Returns the home directory.
fn home() -> Result<PathBuf> {
    std::env::home_dir().context("The home directory is unknown")
}

/// Returns the directory that an environment variable names.
fn variable_directory(name: &str) -> Result<PathBuf> {
    let directory = std::env::var_os(name).with_context(|| format!("{name} is not set"))?;
    Ok(PathBuf::from(directory))
}

/// Returns the directory that Cargo installs executables into.
fn cargo_binaries() -> Result<PathBuf> {
    let root = variable_directory("CARGO_INSTALL_ROOT")
        .or_else(|_| variable_directory("CARGO_HOME"))
        .or_else(|_| home().map(|home| home.join(".cargo")))?;
    Ok(root.join("bin"))
}

/// Returns the script that the elevated PowerShell runs. It writes its errors to the log.
fn elevated_script(items: &[Item], log: &Path) -> String {
    let plugins: Vec<String> = items
        .iter()
        .map(|item| {
            let [source, destination] = [&item.source, &item.destination].map(|path| literal(&native(path)));
            format!("@{{ Source = {source}; Destination = {destination} }}")
        })
        .collect();
    format!(
        "$log = {}\n$plugins = @({})\n{ELEVATED}",
        literal(&native(log)),
        plugins.join(", ")
    )
}

/// Returns a path with the separators of Windows.
fn native(path: &Path) -> String {
    slashed(path).replace('/', "\\")
}

/// Returns a string literal of PowerShell, which represents an apostrophe by doubling it.
fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Adds the installed paths that already have the new version to the error of a failed installation.
/// Only the group that failed is restored, so these stay as they are.
fn with_replaced(error: &anyhow::Error, replaced: &[PathBuf]) -> anyhow::Error {
    if replaced.is_empty() {
        return anyhow!("{error:#}\nNothing else was replaced before the failure");
    }
    let paths: Vec<String> = replaced.iter().map(|path| format!("  {}", slashed(path))).collect();
    anyhow!(
        "{error:#}\nThese were replaced before the failure and keep the new version:\n{}",
        paths.join("\n")
    )
}

/// Returns whether the file system refused access.
fn is_permission_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|cause| cause.kind() == std::io::ErrorKind::PermissionDenied)
    })
}

/// Runs the elevated script as this user, because only its launcher adds the rights, and only in temporary folders.
#[cfg(all(test, windows))]
mod test_elevated_copy {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{Item, elevated_script};

    /// The outcome of one run of the elevated script.
    struct ScriptRun {
        /// True when the script exited without an error.
        succeeded: bool,
        /// Text of the log file, empty when the script wrote none.
        log: String,
    }

    /// Writes a file and the directories above it.
    fn write(path: &Path, content: &str) {
        std::fs::create_dir_all(path.parent().expect("a file has a directory")).expect("the directory is created");
        std::fs::write(path, content).expect("the file is written");
    }

    /// Returns every file below a directory with its content.
    fn files(directory: &Path) -> Vec<(PathBuf, String)> {
        let mut found = Vec::new();
        let mut pending = vec![directory.to_path_buf()];
        while let Some(next) = pending.pop() {
            for entry in std::fs::read_dir(next).expect("the directory is readable") {
                let path = entry.expect("the entry is readable").path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let content = std::fs::read_to_string(&path).expect("the file is readable");
                    let name = path.strip_prefix(directory).expect("a path below the directory");
                    found.push((name.to_path_buf(), content));
                }
            }
        }
        found.sort_unstable();
        found
    }

    /// Builds a VST3 bundle and a CLAP of the new version, and installs the previous version of the bundle.
    fn items(root: &Path) -> [Item; 2] {
        let source = root.join("it's built");
        let installed = root.join("Common Files");
        write(&source.join("a.vst3/Contents/x86_64-win/a.vst3"), "new");
        write(&source.join("a.vst3/Contents/Resources/moduleinfo.json"), "{}");
        write(&source.join("a.clap"), "clap");
        write(&installed.join("VST3/a.vst3/Contents/x86_64-win/a.vst3"), "old");
        write(&installed.join("VST3/a.vst3/Contents/only-old"), "");
        write(&installed.join("VST3/other.vst3"), "other");
        [("a.vst3", "VST3"), ("a.clap", "CLAP")].map(|(name, folder)| Item {
            source: source.join(name),
            destination: installed.join(folder).join(name),
        })
    }

    /// Runs the script and collects what it logged.
    fn run(root: &Path, items: &[Item]) -> ScriptRun {
        let log = root.join("log.txt");
        let status = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
            ])
            .arg(elevated_script(items, &log))
            .status()
            .expect("PowerShell starts");
        ScriptRun {
            succeeded: status.success(),
            log: std::fs::read_to_string(log).unwrap_or_default(),
        }
    }

    #[test]
    fn bundles_and_files_go_to_their_own_folders() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let items = items(root.path());
        let ScriptRun { succeeded, log } = run(root.path(), &items);
        assert!(succeeded, "{log}");
        assert_eq!(log, "");
        let expected = [
            ("CLAP/a.clap", "clap"),
            ("VST3/a.vst3/Contents/Resources/moduleinfo.json", "{}"),
            ("VST3/a.vst3/Contents/x86_64-win/a.vst3", "new"),
            ("VST3/other.vst3", "other"),
        ];
        assert_eq!(
            files(&root.path().join("Common Files")),
            expected.map(|(name, content)| (PathBuf::from(name), content.to_owned()))
        );
    }

    #[test]
    fn a_failed_item_keeps_its_previous_version_and_is_reported() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let items = items(root.path());
        std::fs::remove_dir_all(&items[0].source).expect("the bundle is deleted");
        let ScriptRun { succeeded, log } = run(root.path(), &items);
        assert!(!succeeded);
        assert!(log.contains("a.vst3: "), "{log}");
        assert!(!log.contains("a.clap: "), "{log}");
        let expected = [
            ("CLAP/a.clap", "clap"),
            ("VST3/a.vst3/Contents/only-old", ""),
            ("VST3/a.vst3/Contents/x86_64-win/a.vst3", "old"),
            ("VST3/other.vst3", "other"),
        ];
        assert_eq!(
            files(&root.path().join("Common Files")),
            expected.map(|(name, content)| (PathBuf::from(name), content.to_owned()))
        );
    }
}

#[cfg(test)]
mod test_installation {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use anyhow::{Context as _, anyhow};
    use clap::Parser;

    use super::{InstallArguments, Installer, Item, Selection, is_permission_error, literal, with_replaced};
    use crate::options::BuildType;
    use crate::paths::{Project, slashed};
    use crate::session::Session;

    /// Parses the options of the install subcommand without the other subcommands.
    #[derive(Parser)]
    struct Parsed {
        /// The options of the install subcommand.
        #[command(flatten)]
        arguments: InstallArguments,
    }

    #[test]
    fn a_failure_lists_what_the_earlier_groups_replaced() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let project = Project::native(root.path().to_path_buf());
        let session = Session::recording(&project, 1);
        let arguments = Parsed::parse_from(["install"]).arguments;
        let installer = Installer {
            session: &session,
            arguments: &arguments,
            identities: None,
            build_type: BuildType::Release,
            replaced: RefCell::default(),
        };
        let item = |name: &str| Item {
            source: root.path().join("built").join(name),
            destination: root.path().join("installed").join(name),
        };
        std::fs::create_dir_all(root.path().join("built")).expect("the directory is created");
        for name in ["cli", "gui", "licenses"] {
            std::fs::write(root.path().join("built").join(name), "new").expect("the file is written");
        }
        installer.publish(&[item("cli")]).expect("the first group is installed");
        installer
            .publish(&[item("gui"), item("licenses")])
            .expect("the second group is installed");
        let error = installer
            .publish(&[item("plugin")])
            .expect_err("the third group has nothing to install");
        let message = with_replaced(&error, &installer.replaced.borrow()).to_string();
        let folder = slashed(&root.path().join("installed"));
        assert!(message.starts_with("Nothing to install at "), "{message}");
        assert!(
            message.ends_with(&format!(
                "These were replaced before the failure and keep the new version:\n  {folder}/cli\n  \
                 {folder}/gui\n  {folder}/licenses"
            )),
            "{message}"
        );
    }

    #[test]
    fn a_failure_of_the_first_group_says_that_nothing_was_replaced() {
        let message = with_replaced(&anyhow!("failed").context("first"), &[]).to_string();
        assert_eq!(message, "first: failed\nNothing else was replaced before the failure");
        let message = with_replaced(&anyhow!("failed"), &[PathBuf::from("installed/cli")]).to_string();
        assert!(message.ends_with("keep the new version:\n  installed/cli"), "{message}");
    }

    #[test]
    fn a_scope_selects_its_projects_and_nothing_else() {
        let projects = |scope| {
            let Selection {
                cpp,
                rust,
                cpp_plugins,
                rust_plugins,
            } = Selection::new(scope).expect("the scope is valid");
            [cpp, rust, cpp_plugins, rust_plugins]
        };
        assert_eq!(projects(None), [true; 4]);
        assert_eq!(projects(Some("rust")), [false, true, false, false]);
        assert_eq!(projects(Some("plugins")), [false, false, true, true]);
        assert_eq!(projects(Some("plugins-cpp")), [false, false, true, false]);
        assert!(Selection::new(Some("shared")).is_err());
    }

    #[test]
    fn only_a_denied_access_asks_for_more_rights() {
        let error = |kind| {
            let result: Result<(), _> = Err(std::io::Error::from(kind));
            result.context("Failed to write").unwrap_err()
        };
        assert!(is_permission_error(&error(std::io::ErrorKind::PermissionDenied)));
        assert!(!is_permission_error(&error(std::io::ErrorKind::NotFound)));
    }

    #[test]
    fn apostrophes_in_a_path_stay_in_the_literal() {
        assert_eq!(literal(r"C:\it's here"), r"'C:\it''s here'");
    }
}
