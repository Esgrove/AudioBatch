//! Compiles the Windows installers with Inno Setup 7 from the product scripts in `installer/windows/`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use cli_tools_xtask::{CommandSpec, find_command, run_capture};

use crate::bundle::PluginFormat;
use crate::local_environment::variable;
use crate::msvc;
use crate::notices::FILE_NAME;
use crate::session::{Output, Session};
use crate::user_guide;

use super::{Application, PackageOptions, PluginPackage};

/// The oldest compiler that supports the settings of the installer scripts.
const INNO_SETUP_VERSION: u32 = 7;
/// The Visual C++ runtime libraries that a distributed binary must not import,
/// because the installers do not install the redistributable package.
const RUNTIME_LIBRARIES: [&str; 4] = ["vcruntime", "msvcp", "concrt", "api-ms-win-crt-"];
/// The RFC 3161 timestamp server unless `WINDOWS_TIMESTAMP_URL` names another one.
const TIMESTAMP_SERVER: &str = "http://timestamp.digicert.com";

/// The compiler and the optional signing command.
pub struct Tools {
    /// Path of `ISCC.exe`.
    compiler: PathBuf,
    /// Definition of the sign tool that the installer scripts use. It can hold a password.
    sign_tool: Option<String>,
}

/// What the compiler needs to know about a product.
struct Product<'a> {
    /// Name of the installer script, which also starts the name of the installer.
    name: &'a str,
    /// Version of the product and its installer.
    version: &'a str,
    /// Text after the version in the name of the installer.
    suffix: &'a str,
    /// Further definitions for the script.
    definitions: &'a [String],
}

impl Tools {
    /// Finds the compiler and, for a signed installer, signtool and the certificate.
    ///
    /// # Errors
    ///
    /// Returns an error when a tool or the certificate is missing.
    pub fn new(session: &Session<'_>, options: PackageOptions) -> Result<Self> {
        if !session.executes() {
            return Ok(Self {
                compiler: PathBuf::from("ISCC.exe"),
                sign_tool: None,
            });
        }
        Ok(Self {
            compiler: find_compiler(session)?,
            sign_tool: options.sign.then(|| sign_tool(session)).transpose()?,
        })
    }
}

/// Stages an application with its CLI, licenses, user guide, and completions, and compiles its installer.
///
/// # Errors
///
/// Returns an error when a binary needs the Visual C++ runtime, or staging or the compiler fails.
pub fn package_application(
    session: &Session<'_>,
    tools: &Tools,
    options: PackageOptions,
    application: &Application<'_>,
) -> Result<()> {
    verify_static_runtime(session, &[&application.gui, &application.cli])?;
    let stage = tempfile::tempdir()?;
    let stage = stage.path();
    let cli = application.cli_name;
    if session.executes() {
        std::fs::copy(&application.gui, stage.join(format!("{}.exe", application.name)))?;
        // Windows ignores the case of file names, so AudioBatch.exe and audiobatch.exe need different directories.
        std::fs::create_dir(stage.join("cli"))?;
        std::fs::copy(&application.cli, stage.join(format!("cli/{cli}.exe")))?;
        (application.write_licenses)(&stage.join("licenses"))?;
        user_guide::AUDIOBATCH.copy_into(&session.project.root, &stage.join("guide"))?;
    }
    for (shell, extension) in [("powershell", "ps1"), ("bash", "bash")] {
        session.run_to_file(
            &CommandSpec::new(application.cli.to_string_lossy(), stage).args(["completion", shell]),
            &stage.join(format!("completions/{cli}.{extension}")),
            Output::Standard,
        )?;
    }
    let product = Product {
        name: application.name,
        version: &application.version,
        suffix: "",
        definitions: &[],
    };
    compile(session, tools, options, &product, stage)
}

/// Stages each format of a plugin as the single file that Windows hosts load, and compiles its installer.
///
/// # Errors
///
/// Returns an error when the plugin needs the Visual C++ runtime, or staging or the compiler fails.
pub fn package_plugin(
    session: &Session<'_>,
    tools: &Tools,
    options: PackageOptions,
    plugin: &PluginPackage,
) -> Result<()> {
    let stage = tempfile::tempdir()?;
    let mut definitions = Vec::new();
    let mut suffix = String::new();
    for (format, bundle) in &plugin.bundles {
        let extension = format.extension();
        let file = format!("{}.{extension}", plugin.name);
        let (binary, definition) = match format {
            PluginFormat::Vst3 => (bundle.join("Contents/x86_64-win").join(&file), "-dIncludeVst3"),
            PluginFormat::Clap => (bundle.clone(), "-dIncludeClap"),
            PluginFormat::AudioUnit => bail!("Audio Units require macOS"),
        };
        verify_static_runtime(session, &[&binary])?;
        if session.executes() {
            std::fs::copy(&binary, stage.path().join(&file))
                .with_context(|| format!("Built plugin not found: {}", binary.display()))?;
        }
        definitions.push(definition.to_owned());
        if plugin.partial {
            suffix = format!("-{extension}");
        }
    }
    if !suffix.is_empty() {
        definitions.push(format!("-dPackageSuffix={suffix}"));
    }
    if session.executes() {
        plugin
            .guide
            .copy_into(&session.project.root, &stage.path().join("guide"))?;
    }
    if let Some(notices) = &plugin.notices {
        notices.write(&stage.path().join("licenses").join(FILE_NAME))?;
    }
    let product = Product {
        name: plugin.installer,
        version: &plugin.version,
        suffix: &suffix,
        definitions: &definitions,
    };
    compile(session, tools, options, &product, stage.path())
}

/// Compiles the installer script of a product.
fn compile(
    session: &Session<'_>,
    tools: &Tools,
    options: PackageOptions,
    product: &Product<'_>,
    stage: &Path,
) -> Result<()> {
    let Product {
        name,
        version,
        suffix,
        definitions,
    } = product;
    let installer = options.installer(session, &format!("{name}-{version}{suffix}-x64-setup.exe"))?;
    let output = installer.parent().context("An installer has a directory")?;
    let root = &session.project.root;
    let mut command = CommandSpec::new(tools.compiler.to_string_lossy(), root).args([
        "-q".to_owned(),
        format!("-dAppVersion={version}"),
        format!("-dStageDir={}", stage.display()),
        format!("-dOutputDir={}", output.display()),
        format!("-dRepoRoot={}", root.display()),
    ]);
    command = command.args(definitions.iter().cloned());
    if let Some(sign_tool) = &tools.sign_tool {
        command = command.arg("-dSign").arg(format!("-s{sign_tool}"));
    }
    let script = root.join(format!("installer/windows/{name}.iss"));
    session.run_private(
        &command.arg(script.to_string_lossy()),
        &format!("Compiling the installer of {name} {version}"),
    )?;
    if session.executes() {
        ensure!(installer.is_file(), "Installer not found: {}", installer.display());
        session.summarize(&format!("Created {}", installer.display()));
    }
    Ok(())
}

/// Requires that no binary imports the Visual C++ runtime libraries.
fn verify_static_runtime(session: &Session<'_>, binaries: &[&Path]) -> Result<()> {
    if !session.executes() {
        return Ok(());
    }
    for binary in binaries {
        let command = CommandSpec::new("dumpbin", &session.project.root)
            .args(["/nologo", "/dependents"])
            .arg(binary.to_string_lossy());
        let imports = session.query(&msvc::with_environment(command)?)?;
        // A binary without any import is not a real answer, since every one needs at least the system libraries.
        ensure!(
            imports.to_ascii_lowercase().contains(".dll"),
            "dumpbin lists no imports of {}",
            binary.display()
        );
        let runtime = runtime_imports(&imports);
        ensure!(
            runtime.is_empty(),
            "{} links the Visual C++ runtime dynamically: {}",
            binary.display(),
            runtime.join(", ")
        );
    }
    Ok(())
}

/// Returns the runtime libraries in the output of dumpbin.
fn runtime_imports(output: &str) -> Vec<&str> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| {
            let name = line.to_ascii_lowercase();
            // Inno Setup compares file names without case, and so does Windows.
            Path::new(&name).extension().is_some_and(|extension| extension == "dll")
                && RUNTIME_LIBRARIES.iter().any(|library| name.starts_with(library))
        })
        .collect()
}

/// Finds a compiler that is new enough, because an older one can come first on `PATH`.
fn find_compiler(session: &Session<'_>) -> Result<PathBuf> {
    let root = &session.project.root;
    let installed = |variable: &str, directory: &str| {
        let directory = PathBuf::from(std::env::var_os(variable)?).join(directory);
        Some(directory.join(format!("Inno Setup {INNO_SETUP_VERSION}/ISCC.exe")))
    };
    let candidates = [
        variable(root, "INNO_SETUP_COMPILER").map(PathBuf::from),
        installed("LOCALAPPDATA", "Programs"),
        installed("ProgramFiles", ""),
        installed("ProgramFiles(x86)", ""),
        find_command("ISCC"),
    ];
    for candidate in candidates.into_iter().flatten().filter(|path| path.is_file()) {
        let output = run_capture(&CommandSpec::new(candidate.to_string_lossy(), root).arg("-?"))?;
        match compiler_version(&format!("{}{}", output.stdout, output.stderr)) {
            Some(version) if version >= INNO_SETUP_VERSION => return Ok(candidate),
            Some(version) => session.note(&format!("Skipping Inno Setup {version}: {}", candidate.display()))?,
            None => {}
        }
    }
    bail!(
        "Inno Setup {INNO_SETUP_VERSION} not found. Install it with: winget install JRSoftware.InnoSetup.7, \
         or set INNO_SETUP_COMPILER"
    )
}

/// Reads the version from the first line of the compiler's help.
fn compiler_version(banner: &str) -> Option<u32> {
    let (version, _) = banner
        .split_once("Inno Setup ")?
        .1
        .split_once(" Command-Line Compiler")?;
    version.parse().ok()
}

/// Returns the definition of the Authenticode sign tool that the compiler runs for the installed binaries,
/// the installer, and the uninstaller.
fn sign_tool(session: &Session<'_>) -> Result<String> {
    let root = &session.project.root;
    let certificate = if let Some(thumbprint) = variable(root, "WINDOWS_SIGN_CERT_SHA1") {
        format!("/sha1 {thumbprint}")
    } else if let Some(file) = variable(root, "WINDOWS_SIGN_PFX") {
        ensure!(Path::new(&file).is_file(), "WINDOWS_SIGN_PFX is not a file");
        certificate_file(&file, variable(root, "WINDOWS_SIGN_PFX_PASSWORD").as_deref())
    } else {
        bail!("Signing needs WINDOWS_SIGN_CERT_SHA1 or WINDOWS_SIGN_PFX in the environment or in .env.local");
    };
    let server = variable(root, "WINDOWS_TIMESTAMP_URL").unwrap_or_else(|| TIMESTAMP_SERVER.to_owned());
    let signtool = find_signtool().context("signtool.exe not found. Install the Windows SDK with Visual Studio")?;
    Ok(format!(
        "audiobatch=$q{}$q sign /fd SHA256 /td SHA256 /tr {server} {certificate} $f",
        signtool.display()
    ))
}

/// Returns the options for a certificate file.
/// The compiler replaces `$q` with a quote and `$$` with a dollar sign.
fn certificate_file(file: &str, password: Option<&str>) -> String {
    let password = password.map_or_else(String::new, |password| {
        format!(" /p $q{}$q", password.replace('$', "$$"))
    });
    format!("/f $q{}$q{password}", file.replace('$', "$$"))
}

/// Finds signtool on `PATH` or in the newest Windows SDK.
fn find_signtool() -> Option<PathBuf> {
    if let Some(found) = find_command("signtool") {
        return Some(found);
    }
    let kits = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    std::fs::read_dir(kits)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("x64/signtool.exe").is_file())
        .max_by_key(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.split('.')
                .map(|part| part.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>()
        })
        .map(|path| path.join("x64/signtool.exe"))
}

#[cfg(test)]
mod test_tools {
    use super::{certificate_file, compiler_version, runtime_imports};

    #[test]
    fn every_dynamic_runtime_library_is_found() {
        let output = "  Image has the following dependencies:\r\n\r\n    KERNEL32.dll\r\n    VCRUNTIME140.dll\r\n    \
                      api-ms-win-crt-heap-l1-1-0.dll\r\n    api-ms-win-core-synch-l1-2-0.dll\r\n";
        assert_eq!(
            runtime_imports(output),
            ["VCRUNTIME140.dll", "api-ms-win-crt-heap-l1-1-0.dll"]
        );
    }

    #[test]
    fn the_compiler_tells_its_major_version() {
        let banner = |version: u32| format!("Inno Setup {version} Command-Line Compiler\r\nCopyright (C)");
        assert_eq!(compiler_version(&banner(7)), Some(7));
        assert_eq!(compiler_version(&banner(6)), Some(6));
        assert_eq!(compiler_version("something else"), None);
    }

    #[test]
    fn dollar_signs_in_a_certificate_password_are_escaped() {
        assert_eq!(certificate_file("C:\\a b.pfx", None), "/f $qC:\\a b.pfx$q");
        assert_eq!(certificate_file("c.pfx", Some("p$q")), "/f $qc.pfx$q /p $qp$$q$q");
    }
}
