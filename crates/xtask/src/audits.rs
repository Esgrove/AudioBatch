//! Audits the dependencies of the Rust projects, and interprets the Rust plugins with Miri.

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::CommandSpec;
use serde_json::Value;

use crate::cargo::PLUGIN_PACKAGES;
use crate::options::Options;
use crate::session::Session;

/// Audits the application dependencies, after checking that the audit and the notices accept the same licenses.
/// The Rust plugins have license rules of their own.
///
/// # Errors
///
/// Returns an error when the license lists differ or the audit finds a problem.
pub fn applications(session: &Session<'_>, _options: Options) -> Result<()> {
    let list = |file: &str, path: &[&str]| -> Result<Value> {
        let text = std::fs::read_to_string(session.project.root.join(file))
            .with_context(|| format!("Failed to read {file}"))?;
        let mut value: Value = toml::from_str(&text).with_context(|| format!("Failed to parse {file}"))?;
        for key in path {
            value = value.get_mut(key).map_or(Value::Null, Value::take);
        }
        ensure!(value.is_array(), "{file} has no list {}", path.join("."));
        Ok(value)
    };
    let allowed = list("deny.toml", &["licenses", "allow"])?;
    let accepted = list("about.toml", &["accepted"])?;
    ensure!(
        allowed == accepted,
        "deny.toml allows {allowed}, but about.toml accepts {accepted}"
    );
    session.run(
        &CommandSpec::new("cargo", &session.project.root)
            .args(["deny", "--workspace"])
            .args(PLUGIN_PACKAGES.iter().flat_map(|package| ["--exclude", package]))
            .args(["check", "advisories", "bans", "licenses", "sources"]),
    )
}

/// Checks the licenses of the dependencies of both Rust plugins against their own rules.
///
/// # Errors
///
/// Returns an error when a dependency has another license.
pub fn plugins(session: &Session<'_>, _options: Options) -> Result<()> {
    for plugin in ["image-control", "ms-control"] {
        session.run(
            &CommandSpec::new("cargo", &session.project.root)
                .args(["deny", "--manifest-path"])
                .arg(format!("plugins/{plugin}-rs/crates/plugin/Cargo.toml"))
                .args(["--config", "plugins/image-control-rs/deny.toml", "check", "licenses"]),
        )?;
    }
    Ok(())
}

/// Runs the plugin tests that Miri can interpret, with the nightly toolchain.
///
/// # Errors
///
/// Returns an error when a test fails or has undefined behavior.
pub fn plugins_miri(session: &Session<'_>, _options: Options) -> Result<()> {
    let framework = [
        "-p",
        "plugin-shared-framework",
        "--no-default-features",
        "--features",
        "au,clap,test-support",
        "--lib",
        "--",
    ];
    let miri = |flags: &str, arguments: &[&str]| {
        let mut command = CommandSpec::new("cargo", &session.project.root)
            .args(["+nightly", "miri", "test"])
            .args(arguments.iter().copied());
        if !flags.is_empty() {
            let inherited = std::env::var("MIRIFLAGS").unwrap_or_default();
            command = command.env("MIRIFLAGS", format!("{inherited} {flags}").trim());
        }
        session.run(&command)
    };
    let contracts = ["--test", "parameters", "--test", "controller_contracts"];
    miri(
        "",
        &[
            &["-p", "image-control-plugin-rs", "--no-default-features"],
            &contracts[..],
        ]
        .concat(),
    )?;
    for package in ["image-control-plugin-rs", "ms-control-plugin-rs"] {
        miri(
            "",
            &["-p", package, "--no-default-features", "--lib", "--", "params::tests"],
        )?;
    }
    // The callback admission, parameters, state, and VST3 and AU adapters of both plugins, with a small test plugin.
    // The property tests look up the working directory, which Miri isolates by default.
    // The preset library works on real files, which its native tests cover.
    miri(
        "-Zmiri-disable-isolation",
        &[&framework[..], &["--skip", "presets", "--skip", "clap_adapter"]].concat(),
    )?;
    // The CLAP wrapper reaches its host data through pointers that only Tree Borrows accepts.
    miri("-Zmiri-tree-borrows", &[&framework[..], &["clap_adapter"]].concat())?;
    // Full partitioned FIR preparation is covered natively, not interpreted for minutes under Miri.
    miri(
        "",
        &[
            "-p",
            "image-control-dsp",
            "--lib",
            "--",
            "test_processing::malformed_controls_and_rate_are_rejected",
        ],
    )
}
