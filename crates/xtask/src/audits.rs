//! Audits the dependencies of the Rust projects.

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
                .arg(format!("crates/{plugin}/Cargo.toml"))
                .args(["--config", "crates/image-control/deny.toml", "check", "licenses"]),
        )?;
    }
    Ok(())
}
