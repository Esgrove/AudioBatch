//! Assembles the macOS installer packages, which let the user choose the parts to install.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use cli_tools_xtask::{CommandSpec, require_command};

use crate::apple::{self, Identities, Signed};
use crate::bundle::PluginFormat;
use crate::paths::slashed;
use crate::session::{Output, Session};
use crate::user_guide;

use super::{Application, BUNDLE_RESOURCES, PackageOptions, PluginPackage, submit_installer};

/// Size of the logo in the installer window, in points.
const LOGO_SIZE: u32 = 120;
/// Margins of the logo from the left and the bottom of the window,
/// which line it up below the list of steps and with the bottom of the content.
const LOGO_MARGINS: (u32, u32) = (36, 52);
/// Restarts the registry of the Audio Units after an installation, so that hosts find the new one.
const REFRESH_AUDIO_UNITS: &str = "#!/bin/bash\nkillall -q AudioComponentRegistrar 2> /dev/null || true\nexit 0\n";

/// The certificates of the payloads and the installers.
pub struct Tools {
    identities: Identities,
}

/// One part of an installer that the user can deselect, with a component package of its own.
struct Choice {
    /// Name in the installer file.
    id: &'static str,
    /// Name that the installer shows for the choice.
    title: String,
    /// Explanation that the installer shows for the choice.
    description: String,
    /// Package id, which the system remembers for upgrades.
    package: String,
    /// File name of the component package.
    file: String,
}

/// The directories that an installer is assembled in.
struct Stage {
    /// Deletes the files at the end.
    directory: tempfile::TempDir,
}

impl Tools {
    /// Requires the packaging tools and finds the certificates.
    /// A configured installer certificate signs the installers without asking for it.
    ///
    /// # Errors
    ///
    /// Returns an error when a tool or a requested certificate is missing.
    pub fn new(session: &Session<'_>, options: PackageOptions) -> Result<Self> {
        let root = &session.project.root;
        let sign = options.sign
            || options.notarize
            || crate::local_environment::variable(root, "INSTALLER_SIGN_IDENTITY").is_some();
        if session.executes() {
            for tool in ["pkgbuild", "productbuild", "plutil", "codesign", "sips", "tiffutil"] {
                require_command(tool, None)?;
            }
        }
        let identities = if sign && session.executes() {
            Identities::developer(session, true)?
        } else {
            Identities::local(root)
        };
        Ok(Self { identities })
    }
}

impl Stage {
    /// Creates the directories.
    fn new(session: &Session<'_>) -> Result<Self> {
        let stage = Self {
            directory: tempfile::tempdir()?,
        };
        create_directory(session, Some(&stage.packages()))?;
        create_directory(session, Some(&stage.resources()))?;
        Ok(stage)
    }

    /// Returns the directory that stands for the root of the disk in a component package.
    fn root(&self, name: &str) -> PathBuf {
        self.directory.path().join(format!("{name}-root"))
    }

    /// Returns the directory of the component packages.
    fn packages(&self) -> PathBuf {
        self.directory.path().join("packages")
    }

    /// Returns the component package of a choice.
    fn package(&self, choice: &Choice) -> String {
        slashed(&self.packages().join(&choice.file))
    }

    /// Returns the directory of the files that the installer shows.
    fn resources(&self) -> PathBuf {
        self.directory.path().join("resources")
    }
}

/// Packages an application and its CLI, which `cli_identifier` identifies in its signature.
///
/// # Errors
///
/// Returns an error when staging, signing, packaging, or the submission for the notarization fails.
pub fn package_application(
    session: &Session<'_>,
    tools: &Tools,
    options: PackageOptions,
    application: &Application<'_>,
    cli_identifier: &str,
) -> Result<()> {
    let Application {
        name,
        cli_name,
        identifier,
        version,
        ..
    } = application;
    let stage = Stage::new(session)?;
    let app_root = stage.root("app");
    let app = app_root.join(format!("Applications/{name}.app"));
    create_directory(session, app.parent())?;
    (application.stage_bundle)(&tools.identities, &app)?;

    let cli_root = stage.root("cli");
    let cli = cli_root.join("usr/local/bin").join(cli_name);
    create_directory(session, cli.parent())?;
    if session.executes() {
        std::fs::copy(&application.cli, &cli)?;
        (application.write_licenses)(&cli_root.join("usr/local/share/licenses").join(cli_name))?;
        user_guide::AUDIOBATCH.copy_into(
            &session.project.root,
            &cli_root.join("usr/local/share/doc").join(cli_name),
        )?;
    }
    apple::sign(session, &tools.identities, Signed::Executable(cli_identifier), &cli)?;
    session.run_to_file(
        &CommandSpec::new(slashed(&cli), &session.project.root).args(["completion", "zsh"]),
        &cli_root.join(format!("usr/local/share/zsh/site-functions/_{cli_name}")),
        Output::Standard,
    )?;

    let choices = [
        Choice {
            id: "app",
            title: format!("{name} Application"),
            description: format!("Install {name}.app into /Applications."),
            package: format!("{identifier}.pkg.app"),
            file: format!("{name}-app.pkg"),
        },
        Choice {
            id: "cli",
            title: format!("{cli_name} Command-Line Tool"),
            description: format!(
                "Install the {cli_name} CLI into /usr/local/bin, which is on the default PATH, \
                 zsh completions into /usr/local/share/zsh/site-functions, the user guide, and third-party notices."
            ),
            package: format!("{identifier}.pkg.cli"),
            file: format!("{name}-cli.pkg"),
        },
    ];
    build_bundle_package(session, &stage, &app_root, &choices[0], version, None)?;
    session.run(&package_command(session, &cli_root, &choices[1], version).arg(stage.package(&choices[1])))?;
    write_logo(session, &stage)?;
    let distribution = distribution_xml(&format!("{name} {version}"), version, &choices, true, false);
    let installer = options.installer(session, &format!("{name}-{version}.pkg"))?;
    assemble(session, tools, options, &stage, &distribution, &installer)
}

/// Packages the formats of a plugin, each as a choice of its own.
///
/// # Errors
///
/// Returns an error when staging, signing, packaging, or the submission for the notarization fails.
pub fn package_plugin(
    session: &Session<'_>,
    tools: &Tools,
    options: PackageOptions,
    plugin: &PluginPackage,
) -> Result<()> {
    let PluginPackage {
        name,
        installer,
        identifier,
        version,
        ..
    } = plugin;
    let stage = Stage::new(session)?;
    let mut choices = Vec::new();
    for (format, bundle) in &plugin.bundles {
        let (id, title, directory) = match format {
            PluginFormat::Vst3 => ("vst3", "VST3", "VST3"),
            PluginFormat::Clap => ("clap", "CLAP", "CLAP"),
            PluginFormat::AudioUnit => ("au", "Audio Unit", "Components"),
        };
        let file = format!("{name}.{}", format.extension());
        let directory = format!("Library/Audio/Plug-Ins/{directory}");
        let choice = Choice {
            id,
            title: format!("{name} {title}"),
            description: format!("Install {file} into /{directory}."),
            package: format!("{identifier}.pkg.{id}"),
            file: format!("{installer}-{id}.pkg"),
        };
        let root = stage.root(id);
        let staged = root.join(directory).join(file);
        create_directory(session, staged.parent())?;
        copy_bundle(session, bundle, &staged)?;
        if let Some(notices) = &plugin.notices {
            notices.write_into_bundle(&staged)?;
            plugin
                .guide
                .copy_into(&session.project.root, &staged.join(BUNDLE_RESOURCES))?;
        }
        apple::sign(session, &tools.identities, Signed::Plugin, &staged)?;
        let scripts = (*format == PluginFormat::AudioUnit).then_some(REFRESH_AUDIO_UNITS);
        build_bundle_package(session, &stage, &root, &choice, version, scripts)?;
        choices.push(choice);
    }
    let suffix = match choices.as_slice() {
        [only] if plugin.partial => format!("-{}", only.id),
        _ => String::new(),
    };
    let scripts = choices.iter().any(|choice| choice.id == "au");
    let distribution = distribution_xml(&format!("{name} {version}"), version, &choices, false, scripts);
    let installer = options.installer(session, &format!("{installer}-{version}{suffix}.pkg"))?;
    assemble(session, tools, options, &stage, &distribution, &installer)
}

/// Copies a bundle with its symbolic links and permissions.
///
/// # Errors
///
/// Returns an error when the copy fails.
pub fn copy_bundle(session: &Session<'_>, source: &Path, destination: &Path) -> Result<()> {
    session.run(&CommandSpec::new("cp", &session.project.root).args(["-R", &slashed(source), &slashed(destination)]))
}

/// Builds the component package of a bundle that always installs into its own directory.
/// By default the system would instead replace a copy that it finds elsewhere, such as in a build directory.
fn build_bundle_package(
    session: &Session<'_>,
    stage: &Stage,
    root: &Path,
    choice: &Choice,
    version: &str,
    postinstall: Option<&str>,
) -> Result<()> {
    let tool = |program: &str| CommandSpec::new(program, &session.project.root);
    let components = slashed(&stage.directory.path().join(format!("{}-components.plist", choice.id)));
    session.run(&tool("pkgbuild").args(["--analyze", "--root", &slashed(root), &components]))?;
    for key in ["0.BundleIsRelocatable", "0.BundleIsVersionChecked"] {
        session.run(&tool("plutil").args(["-replace", key, "-bool", "false", &components]))?;
    }
    apple::lint_plist(session, Path::new(&components))?;
    let mut command = package_command(session, root, choice, version).args(["--component-plist", &components]);
    if let Some(script) = postinstall {
        let scripts = stage.directory.path().join(format!("{}-scripts", choice.id));
        create_directory(session, Some(&scripts))?;
        let file = scripts.join("postinstall");
        if session.executes() {
            std::fs::write(&file, script)?;
        }
        session.run(&tool("chmod").args(["755", &slashed(&file)]))?;
        command = command.args(["--scripts", &slashed(&scripts)]);
    }
    session.run(&command.arg(stage.package(choice)))
}

/// Returns the command that builds a component package, still without the path of the package.
fn package_command(session: &Session<'_>, root: &Path, choice: &Choice, version: &str) -> CommandSpec {
    CommandSpec::new("pkgbuild", &session.project.root)
        .args(["--root", &slashed(root), "--identifier", &choice.package])
        .args(["--version", version, "--install-location", "/"])
}

/// Assembles the installer from the component packages, signs it with an installer certificate,
/// and submits it for its notarization.
fn assemble(
    session: &Session<'_>,
    tools: &Tools,
    options: PackageOptions,
    stage: &Stage,
    distribution: &str,
    installer: &Path,
) -> Result<()> {
    let root = &session.project.root;
    let definition = stage.directory.path().join("Distribution.xml");
    if session.executes() {
        std::fs::write(&definition, distribution)?;
        std::fs::copy(root.join("LICENSE"), stage.resources().join("LICENSE.txt"))?;
        if installer.exists() {
            std::fs::remove_file(installer)?;
        }
    }
    let path = slashed(installer);
    let mut command = CommandSpec::new("productbuild", root)
        .args(["--distribution", &slashed(&definition)])
        .args(["--resources", &slashed(&stage.resources())])
        .args(["--package-path", &slashed(&stage.packages())]);
    if let Some(identity) = &tools.identities.installer {
        command = command.args(["--sign", identity, "--timestamp"]);
    }
    session.run_private(&command.arg(&path), &format!("Assembling {path}"))?;
    if tools.identities.installer.is_some() {
        session.run_private(
            &CommandSpec::new("pkgutil", root).args(["--check-signature", &path]),
            &format!("Checking the signature of {path}"),
        )?;
    }
    if options.notarize {
        submit_installer(session, installer)?;
    }
    if session.executes() {
        ensure!(installer.is_file(), "Installer not found: {path}");
        session.summarize(&format!("Created {path}"));
    }
    Ok(())
}

/// Writes the logo with a sharp representation for Retina displays.
/// The installer draws it unscaled in the bottom left corner of the window, so transparent padding positions it.
/// The padding is on every side, but only the left and the bottom of it show.
fn write_logo(session: &Session<'_>, stage: &Stage) -> Result<()> {
    let tool = |program: &str| CommandSpec::new(program, &session.project.root);
    let source = slashed(&session.project.root.join("assets/icon_mac.png"));
    let (left, bottom) = LOGO_MARGINS;
    let file = |name: &str, scale: u32| slashed(&stage.directory.path().join(format!("{name}@{scale}x.png")));
    for scale in [1, 2] {
        let size = LOGO_SIZE * scale;
        let icon = file("icon", scale);
        session.run(
            &tool("sips")
                .args(["--resampleHeightWidthMax", &size.to_string()])
                .args([&source, "--out", &icon]),
        )?;
        let height = (size + 2 * bottom * scale).to_string();
        let width = (size + 2 * left * scale).to_string();
        let resolution = (72 * scale).to_string();
        session.run(
            &tool("sips")
                .args(["--padToHeightWidth", &height, &width])
                .args(["--setProperty", "dpiWidth", &resolution])
                .args(["--setProperty", "dpiHeight", &resolution])
                .args([&icon, "--out", &file("logo", scale)]),
        )?;
    }
    let logo = slashed(&stage.resources().join("installer_logo.tiff"));
    session.run(&tool("tiffutil").args(["-cathidpicheck", &file("logo", 1), &file("logo", 2), "-out", &logo]))
}

/// Creates a directory, except while only planning commands.
fn create_directory(session: &Session<'_>, directory: Option<&Path>) -> Result<()> {
    if let Some(directory) = directory.filter(|_| session.executes()) {
        std::fs::create_dir_all(directory)?;
    }
    Ok(())
}

/// Returns the definition of an installer with its choices and the check of the macOS version.
fn distribution_xml(title: &str, version: &str, choices: &[Choice], logo: bool, scripts: bool) -> String {
    let minimum = apple::MINIMUM_VERSION;
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
    <title>{title}</title>
    <organization>com.esgrove</organization>
    <options customize="always" require-scripts="{scripts}" hostArchitectures="arm64" rootVolumeOnly="true"/>
    <installation-check script="installation_check()"/>
    <script>
        function installation_check() {{
            if (system.compareVersions(system.version.ProductVersion, "{minimum}") == -1) {{
                my.result.type = "Fatal";
                my.result.message = "macOS {minimum} or newer is required.";
                return false;
            }}
            return true;
        }}
    </script>
"#
    );
    if logo {
        for element in ["background", "background-darkAqua"] {
            let _ = writeln!(
                xml,
                r#"    <{element} file="installer_logo.tiff" mime-type="image/tiff" alignment="bottomleft" scaling="none"/>"#
            );
        }
    }
    xml.push_str("    <license file=\"LICENSE.txt\" mime-type=\"text/plain\"/>\n    <choices-outline>\n");
    for choice in choices {
        let _ = writeln!(xml, r#"        <line choice="choice_{}"/>"#, choice.id);
    }
    xml.push_str("    </choices-outline>\n");
    for Choice {
        id,
        title,
        description,
        package,
        file,
    } in choices
    {
        let _ = writeln!(
            xml,
            r#"    <choice
        id="choice_{id}"
        visible="true"
        start_selected="true"
        title="{title}"
        description="{description}"
    >
        <pkg-ref id="{package}"/>
    </choice>
    <pkg-ref id="{package}" version="{version}" onConclusion="none">{file}</pkg-ref>"#
        );
    }
    xml.push_str("</installer-gui-script>\n");
    xml
}

#[cfg(test)]
mod test_installers {
    use std::path::PathBuf;

    use super::{Choice, distribution_xml};
    use crate::installer::{cpp_application, cpp_plugins};
    use crate::options::Options;
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    #[test]
    fn a_plugin_format_is_a_choice_with_its_own_package() {
        let choice = |id: &'static str| Choice {
            id,
            title: format!("Plugin {id}"),
            description: "Install it.".to_owned(),
            package: format!("com.example.pkg.{id}"),
            file: format!("Plugin-{id}.pkg"),
        };
        let xml = distribution_xml("Plugin 1.2.3", "1.2.3", &[choice("vst3"), choice("au")], false, true);
        assert!(xml.contains("require-scripts=\"true\""));
        assert!(!xml.contains("<background"));
        assert_eq!(xml.matches("<line choice=").count(), 2);
        assert!(xml.contains(
            "<pkg-ref id=\"com.example.pkg.au\" version=\"1.2.3\" onConclusion=\"none\">Plugin-au.pkg</pkg-ref>"
        ));
        assert!(distribution_xml("App", "1", &[], true, false).contains("<background-darkAqua"));
    }

    #[test]
    fn installers_never_relocate_a_bundle_and_seal_it_before_packaging() {
        let project = Project {
            root: PathBuf::from("/repo"),
            platform: Platform::MacOs,
            target: PathBuf::from("/repo/target"),
        };
        for package in [cpp_application, cpp_plugins] {
            let session = Session::recording(&project, 4);
            package(&session, Options::default()).expect("the commands are planned");
            let commands = session.recorded();
            let position = |text: &str| {
                let found = commands.iter().position(|command| command.contains(text));
                found.unwrap_or_else(|| panic!("{text} runs"))
            };
            let relocation = position("0.BundleIsRelocatable -bool false");
            assert!(position("codesign --force") < position("codesign --verify"));
            assert!(position("codesign --verify") < relocation);
            assert!(relocation < position("productbuild"));
        }
    }
}
