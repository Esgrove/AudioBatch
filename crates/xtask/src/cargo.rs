//! The one package and feature selection that building, linting, and testing share.
//!
//! Cargo compiles a dependency again for every other set of features that a selection leads to,
//! so different selections for the same crates would multiply the build artifacts.

use std::path::PathBuf;

use cli_tools_xtask::CommandSpec;
use serde_json::Value;

use crate::options::Scope;
use crate::session::Session;

/// The packages of the Rust plugins. Every other workspace member belongs to the applications.
pub const PLUGIN_PACKAGES: [&str; 7] = [
    "image-control-dsp",
    "image-control-plugin-rs",
    "ms-control-dsp",
    "ms-control-plugin-rs",
    "plugin-shared-dsp",
    "plugin-shared-framework",
    "plugin-shared-ui",
];

/// Returns a cargo command in the repository root that uses this task's share of the cores.
pub fn command(session: &Session<'_>, subcommand: &str) -> CommandSpec {
    CommandSpec::new("cargo", &session.project.root)
        .arg(subcommand)
        .env("CARGO_BUILD_JOBS", session.jobs.to_string())
}

/// Returns the arguments that select the packages of a scope with every feature.
pub fn selection(scope: Scope) -> Vec<&'static str> {
    let mut arguments = Vec::new();
    if scope.includes_applications() {
        arguments.push("--workspace");
        if !scope.includes_plugins() {
            arguments.extend(PLUGIN_PACKAGES.iter().flat_map(|package| ["--exclude", package]));
        }
    } else {
        arguments.extend(PLUGIN_PACKAGES.iter().flat_map(|package| ["--package", package]));
    }
    arguments.push("--all-features");
    arguments
}

/// Finds the executable of a target in the JSON messages of a Cargo build.
/// `test` accepts only a test executable, since a library target of the same name has none.
pub fn executable(messages: &str, target: &str, test: bool) -> Option<PathBuf> {
    let field = Value::pointer;
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| {
            field(message, "/reason").and_then(Value::as_str) == Some("compiler-artifact")
                && field(message, "/target/name").and_then(Value::as_str) == Some(target)
        })
        .filter(|message| !test || field(message, "/profile/test") == Some(&Value::Bool(true)))
        .find_map(|message| field(&message, "/executable")?.as_str().map(PathBuf::from))
}

#[cfg(test)]
mod test_plugin_packages {
    use std::path::Path;

    use super::PLUGIN_PACKAGES;
    use crate::files;
    use crate::paths::Project;

    #[test]
    fn every_crate_of_the_plugins_is_listed() {
        let project = Project::native(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        // The applications use the plugin host crate, whose name only looks like the ones of the shared plugin crates.
        let patterns = ["image-control*", "ms-control*", "plugin-*"].map(|name| format!("crates/{name}/Cargo.toml"));
        let patterns: Vec<_> = patterns.iter().map(String::as_str).collect();
        let manifests = files::matching(&project, &patterns).expect("the plugins have crates");
        let mut packages: Vec<String> = manifests
            .iter()
            .filter(|manifest| !manifest.contains("plugin-host-core"))
            .map(|manifest| {
                let manifest = std::fs::read_to_string(project.root.join(manifest)).expect("a manifest is readable");
                let name = manifest.lines().find_map(|line| line.strip_prefix("name = \""));
                name.expect("a package has a name").trim_end_matches('"').to_owned()
            })
            .collect();
        packages.sort_unstable();
        assert_eq!(packages, PLUGIN_PACKAGES);
    }
}

#[cfg(test)]
mod test_executable {
    use std::path::Path;

    use super::executable;

    #[test]
    fn a_test_executable_is_told_apart_from_the_library_of_the_same_name() {
        let messages = concat!(
            "Compiling something\n",
            r#"{"reason":"compiler-artifact","target":{"name":"host"},"profile":{"test":false},"executable":null}"#,
            "\n",
            r#"{"reason":"compiler-artifact","target":{"name":"host"},"profile":{"test":true},"executable":"/t/host-1"}"#,
            "\n",
            r#"{"reason":"compiler-artifact","target":{"name":"probe"},"profile":{"test":false},"executable":"/t/probe"}"#,
        );
        assert_eq!(
            executable(messages, "host", true).as_deref(),
            Some(Path::new("/t/host-1"))
        );
        assert_eq!(
            executable(messages, "probe", false).as_deref(),
            Some(Path::new("/t/probe"))
        );
        assert_eq!(executable(messages, "probe", true), None);
    }
}
