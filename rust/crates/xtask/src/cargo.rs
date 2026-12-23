//! The one package and feature selection that building, linting, and testing share.
//!
//! Cargo compiles a dependency again for every other set of features that a selection leads to,
//! so different selections for the same crates would multiply the build artifacts.

use cli_tools_xtask::CommandSpec;

use crate::options::Scope;
use crate::session::Session;

/// The packages of the Rust plugins. Every other workspace member belongs to the applications.
const PLUGIN_PACKAGES: [&str; 8] = [
    "image-control-dsp",
    "image-control-plugin-rs",
    "image-control-xtask",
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

#[cfg(test)]
mod test_plugin_packages {
    use std::path::Path;

    use super::PLUGIN_PACKAGES;
    use crate::files;
    use crate::paths::Project;

    #[test]
    fn every_crate_of_the_plugins_is_listed() {
        let project = Project::native(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let manifests = files::matching(&project, &["plugins/*/Cargo.toml"]).expect("the plugins have crates");
        let mut packages: Vec<String> = manifests
            .iter()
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
