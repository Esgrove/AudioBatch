//! Creates, signs, and notarizes macOS app bundles, plugin bundles, and executables.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use cli_tools_xtask::{CommandSpec, run_capture};
use serde_json::Value;

use crate::local_environment::variable;
use crate::notices::{self, Notices};
use crate::paths::{Platform, slashed};
use crate::session::Session;
use crate::user_guide;

/// The oldest macOS version that the applications and plugins support.
pub const MINIMUM_VERSION: &str = "15.0";
/// The identity of a local ad hoc signature.
const AD_HOC: &str = "-";
/// Entitlements of the applications and CLIs, which load third-party plugins into their own process.
const ENTITLEMENTS: &str = "assets/macos.entitlements";
/// The keychain profile that notarytool uses unless `APPLE_NOTARY_PROFILE` names another one.
const NOTARY_PROFILE: &str = "audiobatch-notary";
/// The status of a submission that the notary service approved.
const ACCEPTED: &str = "Accepted";
/// How to set up signing and notarization.
const SETUP: &str = "Configure the Apple Developer credentials in the environment or in .env.local:
  APPLE_TEAM_ID=\"YOURTEAMID\"
  CODESIGN_IDENTITY=\"Developer ID Application: Name (YOURTEAMID)\"
  INSTALLER_SIGN_IDENTITY=\"Developer ID Installer: Name (YOURTEAMID)\"
For notarization, store an app-specific password once in the login keychain:
  xcrun notarytool store-credentials audiobatch-notary --apple-id <id> --team-id <team> --password <password>
APPLE_NOTARY_PROFILE selects another profile, and APPLE_ID, APPLE_TEAM_ID, and APPLE_APP_SPECIFIC_PASSWORD replace it.
Inspect the installed identities with: security find-identity -v";

/// The certificates that sign the payloads and the installers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identities {
    /// Signs the applications, CLIs, and plugins.
    pub application: String,
    /// Signs an installer package.
    pub installer: Option<String>,
}

/// The macOS application bundle of the Rust application.
#[derive(Clone, Copy, Debug)]
pub struct AppBundle<'a> {
    /// Name of the bundle and its executable.
    pub name: &'a str,
    /// Bundle id.
    pub identifier: &'a str,
    /// Version of the application.
    pub version: &'a str,
}

/// An artifact that Apple's notary service has received and processes on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submission {
    /// Id that the service gave the submission.
    pub id: String,
    /// The submitted artifact, which gets the ticket.
    pub artifact: PathBuf,
}

/// What to sign, since each kind needs different options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signed<'a> {
    /// A complete `.app` bundle.
    App,
    /// A plugin bundle, which inherits the entitlements of its host and must not carry its own.
    Plugin,
    /// An executable outside of a bundle, with its identifier.
    Executable(&'a str),
}

impl Identities {
    /// Returns the identity of a local build, which is ad hoc unless `CODESIGN_IDENTITY` names a certificate.
    pub fn local(root: &Path) -> Self {
        Self {
            application: variable(root, "CODESIGN_IDENTITY").unwrap_or_else(|| AD_HOC.to_owned()),
            installer: None,
        }
    }

    /// Returns the Developer ID certificates and requires them in the keychain.
    ///
    /// # Errors
    ///
    /// Returns an error with instructions when a certificate is not configured or not installed.
    pub fn developer(session: &Session<'_>, installer: bool) -> Result<Self> {
        let root = &session.project.root;
        ensure!(
            session.project.platform == Platform::MacOs,
            "Signing with a Developer ID and notarization require macOS"
        );
        let organization = variable(root, "APPLE_DEVELOPER_ORG").unwrap_or_else(|| "Esgrove".to_owned());
        let identity = |name: &str, kind: &str| {
            variable(root, name)
                .filter(|identity| identity != AD_HOC)
                .or_else(|| {
                    let team = variable(root, "APPLE_TEAM_ID")?;
                    Some(format!("Developer ID {kind}: {organization} ({team})"))
                })
                .with_context(|| format!("{name} and APPLE_TEAM_ID are not set. {SETUP}"))
        };
        let identities = Self {
            application: identity("CODESIGN_IDENTITY", "Application")?,
            installer: installer
                .then(|| identity("INSTALLER_SIGN_IDENTITY", "Installer"))
                .transpose()?,
        };
        if session.executes() {
            let keychain = session.query(&CommandSpec::new("security", root).args(["find-identity", "-v"]))?;
            for identity in std::iter::once(&identities.application).chain(&identities.installer) {
                ensure!(
                    keychain.contains(identity.as_str()),
                    "A signing certificate is configured but not in the keychain. {SETUP}"
                );
            }
        }
        Ok(identities)
    }

    /// Returns the timestamp option, because an ad hoc signature has no use for Apple's timestamp server.
    fn timestamp(&self) -> &'static str {
        if self.application == AD_HOC {
            "--timestamp=none"
        } else {
            "--timestamp"
        }
    }
}

/// Signs with the hardened runtime and verifies the signature.
/// A bundle has to be complete, since the signature seals its resources.
///
/// # Errors
///
/// Returns an error when signing or the verification fails.
pub fn sign(session: &Session<'_>, identities: &Identities, kind: Signed<'_>, path: &Path) -> Result<()> {
    let root = &session.project.root;
    let entitlements = slashed(&root.join(ENTITLEMENTS));
    let path = slashed(path);
    let bundle = !matches!(kind, Signed::Executable(_));
    if bundle {
        lint_plist(session, &Path::new(&path).join("Contents/Info.plist"))?;
    }
    let mut command = CommandSpec::new("codesign", root).args(["--force", "--sign", identities.application.as_str()]);
    if let Signed::Executable(identifier) = kind {
        command = command.args(["--identifier", identifier]);
    }
    command = command.args(["--options", "runtime", identities.timestamp()]);
    if kind != Signed::Plugin {
        command = command.args(["--entitlements", &entitlements]);
    }
    session.run_private(&command.arg(&path), &format!("Signing {path}"))?;
    let mut verify = CommandSpec::new("codesign", root).arg("--verify");
    if bundle {
        verify = verify.arg("--deep");
    }
    session.run(&verify.args(["--strict", "--verbose=2"]).arg(&path))
}

/// Creates the app bundle of a built executable with the shared icons and the license notices, and signs it.
/// macOS 26 shows the layered icon, and older versions the `icns` file.
///
/// # Errors
///
/// Returns an error when a file cannot be written or signing fails.
pub fn create_app_bundle(
    session: &Session<'_>,
    identities: &Identities,
    app: AppBundle<'_>,
    executable: &Path,
    notices: Option<&Notices>,
    bundle: &Path,
) -> Result<()> {
    let contents = bundle.join("Contents");
    let resources = contents.join("Resources");
    let assets = session.project.root.join("assets");
    if session.executes() {
        if bundle.exists() {
            std::fs::remove_dir_all(bundle).with_context(|| format!("Failed to replace {}", bundle.display()))?;
        }
        std::fs::create_dir_all(contents.join("MacOS"))?;
        std::fs::create_dir_all(&resources)?;
        std::fs::copy(executable, contents.join("MacOS").join(app.name))
            .with_context(|| format!("Expected build artifact not found: {}", executable.display()))?;
    }
    let layered_icon = compile_icon(session, &assets.join("icon_mac.icon"), &resources)?;
    if session.executes() {
        // Copied after actool, which writes an icns file of its own.
        std::fs::copy(assets.join("icon_mac.icns"), resources.join("icon_mac.icns"))?;
        notices::write_rust_licenses(session.project, notices, &resources.join("licenses"))?;
        user_guide::AUDIOBATCH.copy_into(&session.project.root, &resources)?;
        std::fs::write(contents.join("Info.plist"), info_plist(app, layered_icon))?;
        std::fs::write(contents.join("PkgInfo"), "APPL????")?;
    }
    sign(session, identities, Signed::App, bundle)
}

/// Submits a signed app, plugin, or installer package to Apple's notary service, waits for the result,
/// staples the ticket, and lets Gatekeeper assess the applications and packages.
///
/// # Errors
///
/// Returns an error when the artifact is not signed, the credentials are missing, or Apple rejects it.
pub fn notarize(session: &Session<'_>, artifact: &Path) -> Result<()> {
    finish_notarization(session, &submit(session, artifact)?)
}

/// Uploads a signed app, plugin, or installer package to Apple's notary service without waiting for the result,
/// which takes the service minutes. [`finish_notarization`] waits for it.
///
/// # Errors
///
/// Returns an error when the artifact is not signed, the credentials are missing, or the upload fails.
pub fn submit(session: &Session<'_>, artifact: &Path) -> Result<Submission> {
    let root = &session.project.root;
    let path = slashed(artifact);
    let extension = artifact.extension().unwrap_or_default().to_string_lossy();
    let package = extension == "pkg";
    if session.executes() {
        ensure!(artifact.exists(), "Artifact to notarize not found: {path}");
        let check = if package {
            CommandSpec::new("pkgutil", root).args(["--check-signature", &path])
        } else {
            CommandSpec::new("codesign", root).args(["-dv", "--verbose=2", &path])
        };
        let output = run_capture(&check)?;
        ensure!(
            output.success && (package || output.stderr.contains("Authority=Developer ID")),
            "Notarization needs a Developer ID signature: {path}. {SETUP}"
        );
    }
    let directory = tempfile::tempdir()?;
    let submission = if package {
        path.clone()
    } else {
        let name = artifact.file_name().unwrap_or_default().to_string_lossy();
        let archive = slashed(&directory.path().join(format!("{name}.zip")));
        session.run(&CommandSpec::new("/usr/bin/ditto", root).args(["-c", "-k", "--keepParent", &path, &archive]))?;
        archive
    };
    let output = session.query_private(
        &notarytool(root, "submit", &submission)?,
        &format!("Submitting {path} to the Apple notary service"),
    )?;
    let id = if session.executes() {
        let id = report_field(&output, "id")
            .with_context(|| format!("The notary service returned no submission id for {path}"))?;
        session.note(&format!("Submitted {path} as {id}"))?;
        id
    } else {
        "submission-id".to_owned()
    };
    Ok(Submission {
        id,
        artifact: artifact.to_path_buf(),
    })
}

/// Waits until Apple's notary service has processed a submission, staples the ticket,
/// and lets Gatekeeper assess the applications and packages.
///
/// # Errors
///
/// Returns an error when the result cannot be read, or with Apple's log when the service rejected the artifact.
pub fn finish_notarization(session: &Session<'_>, submission: &Submission) -> Result<()> {
    let root = &session.project.root;
    let Submission { id, artifact } = submission;
    let path = slashed(artifact);
    let output = session
        .query_private(
            &notarytool(root, "wait", id)?,
            &format!("Waiting for the notarization of {path}"),
        )
        .with_context(|| format!("The notarization {id} of {path} has no result yet"))?;
    if session.executes() {
        let status = report_field(&output, "status").unwrap_or_else(|| "unknown".to_owned());
        if status != ACCEPTED {
            let log = session
                .query_private(
                    &CommandSpec::new("xcrun", root)
                        .args(["notarytool", "log", id])
                        .args(notary_credentials(root)?),
                    &format!("Reading the notarization log of {path}"),
                )
                .unwrap_or_else(|error| format!("{error:#}"));
            bail!("The notarization {id} of {path} ended with the status {status}:\n{log}");
        }
    }
    for action in ["staple", "validate"] {
        session.run(&CommandSpec::new("xcrun", root).args(["stapler", action, &path]))?;
    }
    let assessment = match artifact.extension().and_then(|extension| extension.to_str()) {
        Some("pkg") => "install",
        Some("app") => "execute",
        _ => return Ok(()),
    };
    session.run(&CommandSpec::new("spctl", root).args(["--assess", "-vv", "--type", assessment, &path]))
}

/// Checks the syntax of a property list.
///
/// # Errors
///
/// Returns an error when it is malformed.
pub fn lint_plist(session: &Session<'_>, path: &Path) -> Result<()> {
    session.run(&CommandSpec::new("plutil", &session.project.root).args(["-lint", "-s", &slashed(path)]))
}

/// Returns the notarytool command that reports the result of an action as JSON.
fn notarytool(root: &Path, action: &str, subject: &str) -> Result<CommandSpec> {
    Ok(CommandSpec::new("xcrun", root)
        .args(["notarytool", action, subject])
        .args(["--output-format", "json"])
        .args(notary_credentials(root)?))
}

/// Reads a text field of a notarytool report.
fn report_field(report: &str, name: &str) -> Option<String> {
    let report: Value = serde_json::from_str(report).ok()?;
    report.get(name)?.as_str().map(str::to_owned)
}

/// Returns the notarytool options for the app-specific password or the keychain profile.
fn notary_credentials(root: &Path) -> Result<Vec<String>> {
    let options = |options: [(&str, String); 3]| {
        options
            .into_iter()
            .flat_map(|(name, value)| [name.to_owned(), value])
            .collect()
    };
    let profile = variable(root, "APPLE_NOTARY_PROFILE");
    let team = variable(root, "APPLE_TEAM_ID");
    if let Some(password) = variable(root, "APPLE_APP_SPECIFIC_PASSWORD") {
        let (Some(id), Some(team)) = (variable(root, "APPLE_ID"), team) else {
            bail!("APPLE_APP_SPECIFIC_PASSWORD also needs APPLE_ID and APPLE_TEAM_ID. {SETUP}");
        };
        return Ok(options([
            ("--apple-id", id),
            ("--team-id", team),
            ("--password", password),
        ]));
    }
    ensure!(
        profile.is_some() || team.is_some(),
        "The notarization credentials are not configured. {SETUP}"
    );
    let profile = profile.unwrap_or_else(|| NOTARY_PROFILE.to_owned());
    Ok(vec!["--keychain-profile".to_owned(), profile])
}

/// Compiles the layered icon into the resources and returns whether the installed Xcode can do that.
fn compile_icon(session: &Session<'_>, icon: &Path, resources: &Path) -> Result<bool> {
    let root = &session.project.root;
    let actool = || CommandSpec::new("xcrun", root).arg("actool");
    if session.executes() {
        let version = run_capture(&actool().arg("--version")).map(|output| output.stdout);
        if version.ok().and_then(|text| actool_major_version(&text)).unwrap_or(0) < 26 {
            session.warn("actool from Xcode 26 or later not found, so the app has only the icns icon");
            return Ok(false);
        }
    }
    session.run(
        &actool()
            .args(["--compile", &slashed(resources), "--platform", "macosx"])
            .args(["--minimum-deployment-target", MINIMUM_VERSION])
            .args(["--output-partial-info-plist", "/dev/null", "--app-icon", "icon_mac"])
            .arg(slashed(icon)),
    )?;
    Ok(true)
}

/// Reads the major version from the property list that `actool --version` prints.
fn actool_major_version(output: &str) -> Option<u32> {
    let (_, rest) = output.split_once("<key>short-bundle-version</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    rest.split(['.', '<']).next()?.trim().parse().ok()
}

/// Returns the property list of the application.
fn info_plist(app: AppBundle<'_>, layered_icon: bool) -> String {
    let AppBundle {
        name,
        identifier,
        version,
    } = app;
    let mut entries = vec![
        ("CFBundleDevelopmentRegion", "en"),
        ("CFBundleDisplayName", name),
        ("CFBundleExecutable", name),
        ("CFBundleIconFile", "icon_mac.icns"),
    ];
    if layered_icon {
        entries.push(("CFBundleIconName", "icon_mac"));
    }
    entries.extend([
        ("CFBundleIdentifier", identifier),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", name),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
        ("LSApplicationCategoryType", "public.app-category.developer-tools"),
    ]);
    let entries: String = entries
        .iter()
        .flat_map(|(key, value)| ["    <key>", key, "</key>\n    <string>", value, "</string>\n"])
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n{entries}    <key>NSHighResolutionCapable</key>\n    <true/>\n</dict>\n</plist>\n"
    )
}

#[cfg(test)]
mod test_signing {
    use std::path::{Path, PathBuf};

    use super::{AppBundle, Identities, Signed, actool_major_version, info_plist, report_field, sign};
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    /// Plans the signature of one artifact.
    fn plan(identity: &str, kind: Signed<'_>) -> Vec<String> {
        let project = Project {
            root: PathBuf::from("/repo"),
            platform: Platform::MacOs,
            target: PathBuf::from("/repo/target"),
        };
        let session = Session::recording(&project, 4);
        let identities = Identities {
            application: identity.to_owned(),
            installer: None,
        };
        sign(&session, &identities, kind, Path::new("/repo/out")).expect("the commands are planned");
        session.recorded()
    }

    #[test]
    fn only_processes_get_entitlements_and_only_bundles_are_verified_deeply() {
        assert_eq!(
            plan("-", Signed::Plugin),
            [
                "plutil -lint -s out/Contents/Info.plist",
                "codesign --force --sign - --options runtime --timestamp=none out",
                "codesign --verify --deep --strict --verbose=2 out",
            ]
        );
        assert_eq!(
            plan("Certificate", Signed::Executable("com.example.cli")),
            [
                "codesign --force --sign Certificate --identifier com.example.cli --options runtime --timestamp \
                 --entitlements assets/macos.entitlements out",
                "codesign --verify --strict --verbose=2 out",
            ]
        );
        assert!(plan("-", Signed::App)[1].contains("--entitlements"));
    }

    #[test]
    fn the_layered_icon_is_named_only_when_it_exists() {
        let app = AppBundle {
            name: "App",
            identifier: "com.example",
            version: "1.2.3",
        };
        assert!(info_plist(app, true).contains("<key>CFBundleIconName</key>\n    <string>icon_mac</string>"));
        assert!(!info_plist(app, false).contains("CFBundleIconName"));
        assert!(info_plist(app, false).contains("<key>CFBundleVersion</key>\n    <string>1.2.3</string>"));
    }

    #[test]
    fn the_fields_of_a_notarytool_report_are_read() {
        let report = r#"{"id": "2efe2717", "status": "Accepted", "message": "Processing complete"}"#;
        assert_eq!(report_field(report, "id").as_deref(), Some("2efe2717"));
        assert_eq!(report_field(report, "status").as_deref(), Some("Accepted"));
        assert_eq!(report_field(report, "path"), None);
        assert_eq!(report_field("Error: HTTP status code: 401", "id"), None);
    }

    #[test]
    fn the_major_version_of_actool_is_found() {
        let output = "<dict>\n<key>bundle-version</key>\n<string>24127</string>\n\
                      <key>short-bundle-version</key>\n\t<string>26.0.1</string>\n</dict>";
        assert_eq!(actool_major_version(output), Some(26));
        assert_eq!(actool_major_version(""), None);
    }
}
