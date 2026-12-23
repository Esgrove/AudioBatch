//! Runs the validators of the packaged Rust plugins: clap-validator, and the native host of the Audio Unit.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::{CommandSpec, find_command, run_capture};

use crate::bundle::BuildContext;
use crate::cargo;
use crate::paths::slashed;
use crate::session::Session;

/// Source of the pinned clap-validator, release 0.4.1.
const CLAP_VALIDATOR: &str = "https://github.com/free-audio/clap-validator";
/// Commit of that release.
const CLAP_VALIDATOR_COMMIT: &str = "152b9823e992d782c5c1fd33bca0295478b919aa";
/// The native Audio Unit host in the `CMake` project of the Audio Units.
const AUDIO_UNIT_HOST: &str = "ImageControlRSAUHost";
/// Manufacturer code of every Audio Unit.
const MANUFACTURER: &str = "Esgr";
/// How many seconds the registry gets for listing a new component.
const REGISTRATION_ATTEMPTS: u32 = 30;

/// Validates a CLAP with the validator on `PATH`, or with the pinned version,
/// which the first use builds into `.deps/`.
///
/// # Errors
///
/// Returns an error when the validator cannot be built or rejects the plugin.
pub fn clap(session: &Session<'_>, bundle: &Path) -> Result<()> {
    let root = &session.project.root;
    let installed = find_command("clap-validator").filter(|_| session.executes());
    let validator = if let Some(validator) = installed {
        slashed(&validator)
    } else {
        let directory = root.join(".deps/clap-validator");
        let suffix = session.project.platform.executable_suffix();
        let program = directory.join(format!("bin/clap-validator{suffix}"));
        let installed = std::fs::read_to_string(directory.join(".crates.toml")).unwrap_or_default();
        if !(program.is_file() && installed.contains(CLAP_VALIDATOR_COMMIT)) {
            session.run(
                &CommandSpec::new("cargo", root)
                    .args(["install", "--locked", "--git", CLAP_VALIDATOR])
                    .args(["--rev", CLAP_VALIDATOR_COMMIT, "--root", &slashed(&directory)])
                    .arg("clap-validator"),
            )?;
        }
        slashed(&program)
    };
    session.run(
        &CommandSpec::new(validator, root)
            .args(["validate", "--only-failed"])
            .arg(bundle.to_string_lossy()),
    )
}

/// Runs the CLAP contracts of `ImageControl RS` against its package.
///
/// # Errors
///
/// Returns an error when a contract fails.
pub fn clap_contracts(session: &Session<'_>, bundle: &Path) -> Result<()> {
    session.run(
        &cargo::command(session, "test")
            .args(["-p", "image-control-plugin-rs", "--all-features"])
            .args(["--test", "clap_contracts"])
            .env("IMAGE_CONTROL_CLAP_BUNDLE", slashed(bundle)),
    )
}

/// Loads the packaged Audio Unit of `ImageControl RS` in a native host, without registering it,
/// and audits the source of the SDK that it was built with.
///
/// # Errors
///
/// Returns an error when the host does not build, a check fails, or the package is missing.
pub fn audio_unit(session: &Session<'_>, context: &BuildContext, bundle: &Path) -> Result<()> {
    let root = &session.project.root;
    let bundle = slashed(bundle);
    let directory = context
        .audio_unit_build()
        .context("The Audio Unit host requires macOS")?;
    if session.executes() {
        ensure!(
            directory.join("CMakeCache.txt").is_file(),
            "Audio Unit build tree not found: {}. Build it with: cargo xtask build --scope plugins-rust",
            directory.display()
        );
    }
    let build = slashed(&directory);
    session.run(
        &CommandSpec::new("cmake", root)
            .args(["-S", "crates/plugin-framework/au", "-B", &build])
            .arg("-DIMAGE_CONTROL_AU_BUILD_TESTS=ON"),
    )?;
    session.run(&CommandSpec::new("cmake", root).args(["--build", &build, "--target", AUDIO_UNIT_HOST]))?;
    session.run(
        &CommandSpec::new(slashed(&directory.join(AUDIO_UNIT_HOST)), root)
            .args(["--bundle", &bundle])
            .env("IMAGE_CONTROL_AU_BUNDLE", &bundle),
    )?;
    session.run(
        &CommandSpec::new("uv", root)
            .args(["run", "--script", "crates/plugin-framework/au/tests/audit_upstream.py"])
            .args(["--source", &format!("{build}/_deps/image_control_audio_unit_sdk-src")]),
    )
}

/// Runs Apple's strict validation of an installed Audio Unit after the restarted registry lists it.
///
/// # Errors
///
/// Returns an error when the component does not register, shares its codes with another one, or fails the validation.
pub fn registered_audio_unit(session: &Session<'_>, subtype: &str, installed: &Path) -> Result<()> {
    let auval = |arguments: &[&str]| {
        // Cargo and IDEs set loader variables that would load the wrong libraries into the validator.
        std::env::vars_os()
            .filter_map(|(name, _)| name.into_string().ok())
            .filter(|name| name.starts_with("DYLD_") || name.starts_with("LD_"))
            .fold(
                CommandSpec::new("auval", &session.project.root).args(arguments.iter().copied()),
                CommandSpec::env_remove,
            )
    };
    if session.executes() {
        let duplicates = duplicate_components(session, subtype, installed)?;
        ensure!(
            duplicates.is_empty(),
            "Other installed components have the codes aufx {subtype} {MANUFACTURER}, so hosts load an arbitrary one. \
             Remove them first: {}",
            duplicates.join(", ")
        );
        let mut attempts = 0;
        while !is_registered(&run_capture(&auval(&["-a"]))?.stdout, subtype) {
            attempts += 1;
            ensure!(
                attempts < REGISTRATION_ATTEMPTS,
                "The Audio Unit did not register: aufx {subtype} {MANUFACTURER}"
            );
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    session.run(&auval(&["-strict", "-v", "aufx", subtype, MANUFACTURER]))
}

/// Returns whether the listing of auval has the component.
fn is_registered(listing: &str, subtype: &str) -> bool {
    listing.lines().any(|line| {
        let mut codes = line.split_whitespace();
        codes.next() == Some("aufx") && codes.next() == Some(subtype) && codes.next() == Some(MANUFACTURER)
    })
}

/// Returns the installed components other than this one that declare the same codes.
fn duplicate_components(session: &Session<'_>, subtype: &str, installed: &Path) -> Result<Vec<String>> {
    let home = std::env::home_dir().context("The home directory is unknown")?;
    let mut folders = vec![
        home.join("Library/Audio/Plug-Ins/Components"),
        PathBuf::from("/Library/Audio/Plug-Ins/Components"),
    ];
    if let Some(folder) = installed
        .parent()
        .filter(|folder| !folders.iter().any(|known| known == folder))
    {
        folders.push(folder.to_path_buf());
    }
    let mut duplicates = Vec::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries {
            let component = entry?.path();
            let plist = component.join("Contents/Info.plist");
            if component == installed || !plist.is_file() {
                continue;
            }
            let output = run_capture(
                &CommandSpec::new("plutil", &session.project.root)
                    .args(["-convert", "json", "-o", "-"])
                    .arg(slashed(&plist)),
            )?;
            if output.success && declares(&output.stdout, subtype) {
                duplicates.push(slashed(&component));
            }
        }
    }
    Ok(duplicates)
}

/// Returns whether a property list in JSON declares the codes.
fn declares(plist: &str, subtype: &str) -> bool {
    let plist: serde_json::Value = serde_json::from_str(plist).unwrap_or_default();
    let components = plist.get("AudioComponents").and_then(serde_json::Value::as_array);
    components.into_iter().flatten().any(|component| {
        [("type", "aufx"), ("subtype", subtype), ("manufacturer", MANUFACTURER)]
            .iter()
            .all(|&(key, code)| component.get(key).and_then(serde_json::Value::as_str) == Some(code))
    })
}

#[cfg(test)]
mod test_audio_units {
    use super::{declares, is_registered};

    #[test]
    fn a_component_is_registered_under_all_its_codes() {
        let listing = "    AU Validation Tool\n\naufx Egir Esgr  -  Esgrove: ImageControl RS\naumu dls  appl\n";
        assert!(is_registered(listing, "Egir"));
        assert!(!is_registered(listing, "Egic"));
    }

    #[test]
    fn a_duplicate_declares_the_same_codes() {
        let plist = r#"{"AudioComponents": [{"type": "aufx", "subtype": "Egir", "manufacturer": "Esgr"}]}"#;
        assert!(declares(plist, "Egir"));
        assert!(!declares(plist, "Emsr"));
        assert!(!declares("{}", "Egir"));
        assert!(!declares("not JSON", "Egir"));
    }
}
