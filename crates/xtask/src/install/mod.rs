//! Installs the local builds of the applications and plugins for this user.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail, ensure};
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
}

/// The per-user and system folders of the plugin formats.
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
        };
        if selection.cpp {
            installer.cpp_application()?;
        }
        if selection.rust {
            installer.rust_application()?;
        }
        if selection.cpp_plugins {
            installer.cpp_plugins()?;
        }
        if selection.rust_plugins {
            installer.rust_plugins()?;
        }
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
        let folders = PluginFolders::new(self.project().platform, true)?;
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
        let mut folders = PluginFolders::new(self.project().platform, false)?;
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
                self.publish_elevated(items)?;
            }
            Err(failure) => return Err(failure.into()),
        }
        for item in items {
            self.session
                .note(&format!("Installed {}", slashed(&item.destination)))?;
        }
        Ok(())
    }

    /// Installs single files into a system folder in one elevated PowerShell.
    fn publish_elevated(&self, items: &[Item]) -> Result<()> {
        let folder = items
            .first()
            .and_then(|item| item.destination.parent())
            .context("There is something to install")?;
        self.session
            .note(&format!("{} needs administrator rights", folder.display()))?;
        let log = tempfile::NamedTempFile::new()?;
        let plugins: Vec<String> = items
            .iter()
            .map(|item| {
                let name = item.destination.file_name().unwrap_or_default().to_string_lossy();
                let source = literal(&native(&item.source));
                format!("@{{ Source = {source}; Name = {} }}", literal(&name))
            })
            .collect();
        let script = format!(
            "$directory = {}\n$log = {}\n$plugins = @({})\n{ELEVATED}",
            literal(&native(folder)),
            literal(&native(log.path())),
            plugins.join(", ")
        );
        let command = self.powershell(ELEVATE).env("ELEVATED_SCRIPT", script);
        self.run(&command).map_err(|error| {
            let reasons = std::fs::read_to_string(log.path()).unwrap_or_default();
            error.context(format!(
                "The installation into {} failed or was cancelled. Close every host that uses the plugins. {}",
                folder.display(),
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
    /// Returns the folders that hosts search. On Windows, the C++ plugins use the one for every user.
    fn new(platform: Platform, system: bool) -> Result<Self> {
        let (root, [vst3, clap, audio_unit]) = if platform == Platform::MacOs {
            (home()?.join("Library/Audio/Plug-Ins"), ["VST3", "CLAP", "Components"])
        } else if system {
            (variable_directory("CommonProgramFiles")?, ["VST3", "CLAP", ""])
        } else {
            (
                variable_directory("LOCALAPPDATA")?.join("Programs/Common"),
                ["VST3", "CLAP", ""],
            )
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

/// Returns a path with the separators of Windows.
fn native(path: &Path) -> String {
    slashed(path).replace('/', "\\")
}

/// Returns a string literal of PowerShell, which represents an apostrophe by doubling it.
fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Returns whether the file system refused access.
fn is_permission_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|cause| cause.kind() == std::io::ErrorKind::PermissionDenied)
    })
}

#[cfg(test)]
mod test_installation {
    use anyhow::Context as _;

    use super::{Selection, is_permission_error, literal};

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
