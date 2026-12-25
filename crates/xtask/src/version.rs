//! Reads and bumps the project versions, which the manifests and the `CMake` projects declare.

use std::ops::Range;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use clap::Args;
use cli_tools_xtask::{ColorStyle, CommandSpec};

use crate::paths::FUZZ_MANIFEST;
use crate::session::Session;

/// Lockfile of the Rust workspace.
const LOCKFILE: &str = "Cargo.lock";
/// Lockfile of the separate fuzz workspace, which pins the packages of the repository that it uses.
const FUZZ_LOCKFILE: &str = "fuzz/Cargo.lock";
/// The packages of the shared application version that the fuzz workspace pins.
const FUZZ_APPLICATION_PACKAGES: [&str; 7] = [
    "audiobatch-cli",
    "audiobatch-core",
    "audiobatch-plugins",
    "build-info",
    "clap-host",
    "plugin-host-core",
    "vst3-host",
];

/// Version of both applications. The other two declarations of them follow it, even when they have drifted.
pub const APPLICATIONS: Declaration = Declaration::new("Cargo.toml", Syntax::CargoWorkspace);
/// The `CMake` projects that share the version of the applications.
const APPLICATION_FOLLOWERS: [Declaration; 2] = [
    Declaration::new("cpp/audiobatch/CMakeLists.txt", Syntax::CMakeProject),
    Declaration::new("cpp/test-plugin/CMakeLists.txt", Syntax::CMakeProject),
];
/// Version of the C++ `ImageControl`.
pub const IMAGE_CONTROL: Declaration = Declaration::new("cpp/image-control/CMakeLists.txt", Syntax::CMakeProject);
/// Version of the C++ `MS Control`.
pub const MS_CONTROL: Declaration = Declaration::new(
    "cpp/ms-control/MSControl.cmake",
    Syntax::CMakeVariable("MS_CONTROL_VERSION"),
);

/// Arguments of the bump subcommand.
#[derive(Args, Clone, Debug)]
pub struct BumpArguments {
    /// What to bump
    #[arg(value_enum, default_value_t)]
    component: Component,
    /// Bump the major version instead of the patch version
    #[arg(short, long)]
    major: bool,
    /// Bump the minor version instead of the patch version
    #[arg(short = 'n', long, conflicts_with = "major")]
    minor: bool,
    /// Commit only the version files and add an annotated tag for each bumped version
    #[arg(short, long)]
    commit: bool,
}

/// The one place in a file that declares the version of a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// Path from the repository root.
    path: &'static str,
    /// How the file states the version.
    syntax: Syntax,
}

/// A planned change of the version files, with the commit that would hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Plan {
    /// Files to write with their new content.
    files: Vec<(&'static str, String)>,
    /// `cargo update` arguments that refresh the lockfiles without upgrading anything else.
    updates: Vec<Vec<String>>,
    /// Commit message, which the tags repeat.
    message: String,
    /// Tags of the commit.
    tags: Vec<String>,
}

/// One version that is bumped on its own.
struct Independent {
    /// Where the version is declared.
    declaration: Declaration,
    /// The Cargo package that the lockfiles list, for a Rust version.
    package: Option<&'static str>,
    /// Name in the tag, before the version.
    tag: &'static str,
}

/// The content of a file with another declared version.
struct Replacement {
    /// The whole text with the new version in place.
    text: String,
    /// The new version.
    version: String,
}

/// The parts of the repository that have a version of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
enum Component {
    /// Both applications and the test plugin, which share the version of the Rust workspace
    #[default]
    Audiobatch,
    /// Both versions of `ImageControl`, each from its own value
    #[value(alias = "imagecontrol")]
    ImageControl,
    /// The C++ `ImageControl`
    ImageControlCpp,
    /// `ImageControl RS`
    ImageControlRs,
    /// The C++ `MS Control`
    MsControl,
    /// `MS Control RS`
    MsControlRs,
}

/// The part of a version that is increased. The parts after it are reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Major,
    Minor,
    Patch,
}

/// The ways to declare a version.
/// Only the project metadata matches, not the versions of dependencies or examples in comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Syntax {
    /// The `version` of `[workspace.package]`.
    CargoWorkspace,
    /// The `version` of `[package]`.
    CargoPackage,
    /// The `VERSION` of the `project` command.
    CMakeProject,
    /// The value of a variable that a `set` command at the start of a line defines.
    CMakeVariable(&'static str),
}

impl Declaration {
    /// Describes a declaration.
    const fn new(path: &'static str, syntax: Syntax) -> Self {
        Self { path, syntax }
    }

    /// Returns the declared version.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read or does not declare exactly one version.
    pub fn read(self, root: &Path) -> Result<String> {
        let text =
            std::fs::read_to_string(root.join(self.path)).with_context(|| format!("Failed to read {}", self.path))?;
        self.find(&text).map(|(_, version)| version.to_owned())
    }

    /// Returns the declared version and where the text has it.
    fn find(self, text: &str) -> Result<(Range<usize>, &str)> {
        let mut found = Vec::new();
        // The TOML table or the command that the current line belongs to.
        let mut inside = false;
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let start = offset;
            offset += line.len();
            let content = line.trim_end();
            let prefix = match self.syntax {
                Syntax::CargoWorkspace | Syntax::CargoPackage => {
                    if content.starts_with('[') {
                        let table = if self.syntax == Syntax::CargoPackage {
                            "[package]"
                        } else {
                            "[workspace.package]"
                        };
                        inside = content == table;
                    }
                    inside.then_some("version = \"".to_owned())
                }
                Syntax::CMakeProject => {
                    if content.starts_with("project(") {
                        inside = true;
                    }
                    let version = inside.then_some("VERSION ".to_owned());
                    if content.ends_with(')') {
                        inside = false;
                    }
                    version
                }
                Syntax::CMakeVariable(name) => Some(format!("set({name} ")),
            };
            let value = prefix.and_then(|prefix| match self.syntax {
                Syntax::CMakeProject => line.split_once(&prefix).map(|(_, value)| value),
                _ => line.strip_prefix(&prefix),
            });
            if let Some(value) = value {
                let version = value
                    .split(|character: char| !character.is_ascii_digit() && character != '.')
                    .next()
                    .unwrap_or_default();
                parse(version).with_context(|| format!("In {}", self.path))?;
                let position = start + line.len() - value.len();
                found.push((position..position + version.len(), version));
            }
        }
        let [version] = found.as_slice() else {
            bail!(
                "Expected exactly one project version in {} and found {}",
                self.path,
                found.len()
            );
        };
        Ok(version.clone())
    }

    /// Replaces the declared version in the text by the one that `next` makes of it.
    fn replace(self, text: &str, next: impl FnOnce(&str) -> Result<String>) -> Result<Replacement> {
        let (range, current) = self.find(text)?;
        let version = next(current)?;
        let mut text = text.to_owned();
        text.replace_range(range, &version);
        Ok(Replacement { text, version })
    }
}

impl Plan {
    /// Plans a bump, reading every declaration before anything is written.
    fn new(component: Component, part: Part, read: impl Fn(&str) -> Result<String>) -> Result<Self> {
        if component == Component::Audiobatch {
            return Self::applications(part, read);
        }
        let mut plan = Self {
            files: Vec::new(),
            updates: Vec::new(),
            message: String::new(),
            tags: Vec::new(),
        };
        let mut versions = Vec::new();
        for independent in component.independent() {
            let path = independent.declaration.path;
            let Replacement { text, version } = independent
                .declaration
                .replace(&read(path)?, |current| increase(current, part))?;
            plan.files.push((path, text));
            plan.tags.push(format!("{}-v{version}", independent.tag));
            if let Some(package) = independent.package {
                let package = ["--package".to_owned(), package.to_owned()];
                plan.updates.push(package.to_vec());
                plan.updates.push([fuzz_manifest(), package.to_vec()].concat());
            }
            versions.push(version);
        }
        plan.message = component.message(&versions);
        Ok(plan)
    }

    /// Plans the shared version of both applications and the test plugin.
    fn applications(part: Part, read: impl Fn(&str) -> Result<String>) -> Result<Self> {
        let Replacement { text, version } =
            APPLICATIONS.replace(&read(APPLICATIONS.path)?, |current| increase(current, part))?;
        let mut files = vec![(APPLICATIONS.path, text)];
        for follower in APPLICATION_FOLLOWERS {
            let replacement = follower.replace(&read(follower.path)?, |_| Ok(version.clone()))?;
            files.push((follower.path, replacement.text));
        }
        let packages = FUZZ_APPLICATION_PACKAGES
            .iter()
            .flat_map(|package| ["--package".to_owned(), (*package).to_owned()]);
        Ok(Self {
            files,
            updates: vec![
                vec!["--workspace".to_owned()],
                fuzz_manifest().into_iter().chain(packages).collect(),
            ],
            message: format!("Version {version}"),
            tags: vec![format!("v{version}")],
        })
    }

    /// Returns the commands that commit the version files alone, leaving other staged work out, and tag the commit.
    fn commit_commands(&self, root: &Path) -> Vec<CommandSpec> {
        let mut files: Vec<&str> = self.files.iter().map(|&(path, _)| path).collect();
        if !self.updates.is_empty() {
            files.extend([LOCKFILE, FUZZ_LOCKFILE]);
        }
        let git = |command: &str| CommandSpec::new("git", root).arg(command);
        let mut commands = vec![
            git("add").arg("--").args(files.iter().copied()),
            git("commit")
                .args(["--only", "-m", self.message.as_str(), "--"])
                .args(files.iter().copied()),
        ];
        commands.extend(
            self.tags
                .iter()
                .map(|tag| git("tag").args(["-a", tag.as_str(), "-m", self.message.as_str(), "HEAD"])),
        );
        commands
    }
}

impl Component {
    /// Returns the separately bumped versions, which are none for the shared version of the applications.
    fn independent(self) -> Vec<Independent> {
        let image_control = || Independent {
            declaration: IMAGE_CONTROL,
            package: None,
            tag: "image-control",
        };
        let image_control_rs = || Independent {
            declaration: Declaration::new("crates/image-control/Cargo.toml", Syntax::CargoPackage),
            package: Some("image-control-plugin-rs"),
            tag: "image-control-rs",
        };
        match self {
            Self::Audiobatch => Vec::new(),
            Self::ImageControl => vec![image_control(), image_control_rs()],
            Self::ImageControlCpp => vec![image_control()],
            Self::ImageControlRs => vec![image_control_rs()],
            Self::MsControl => vec![Independent {
                declaration: MS_CONTROL,
                package: None,
                tag: "ms-control",
            }],
            Self::MsControlRs => vec![Independent {
                declaration: Declaration::new("crates/ms-control/Cargo.toml", Syntax::CargoPackage),
                package: Some("ms-control-plugin-rs"),
                tag: "ms-control-rs",
            }],
        }
    }

    /// Returns the commit message for the new versions of [`Self::independent`].
    fn message(self, versions: &[String]) -> String {
        match (self, versions) {
            (Self::ImageControl, [cpp, rust]) => format!("image-control: version {cpp}, Rust version {rust}"),
            (Self::ImageControlRs, [rust]) => format!("image-control: Rust version {rust}"),
            (Self::MsControl, [version]) => format!("ms-control: version {version}"),
            (Self::MsControlRs, [version]) => format!("ms-control-rs: version {version}"),
            _ => format!("image-control: version {}", versions.join(", ")),
        }
    }
}

/// Bumps the versions of a component, refreshes the lockfiles, and commits the change when requested.
///
/// # Errors
///
/// Returns an error when a declaration is missing or ambiguous, before any file changes,
/// or when Cargo or Git fails.
pub fn bump(session: &Session<'_>, arguments: &BumpArguments) -> Result<()> {
    let part = match (arguments.major, arguments.minor) {
        (true, _) => Part::Major,
        (_, true) => Part::Minor,
        _ => Part::Patch,
    };
    let root = &session.project.root;
    let plan = Plan::new(arguments.component, part, |path| {
        std::fs::read_to_string(root.join(path)).with_context(|| format!("Failed to read {path}"))
    })?;
    for (path, content) in &plan.files {
        std::fs::write(root.join(path), content).with_context(|| format!("Failed to write {path}"))?;
    }
    for update in &plan.updates {
        let command = CommandSpec::new("cargo", root).arg("update").args(update);
        session
            .run(&command)
            .with_context(|| format!("The versions changed, but {} failed", command.display_line()))?;
    }
    println!("{}", ColorStyle::stdout().green(&plan.message));
    if arguments.commit {
        for command in plan.commit_commands(root) {
            session.run(&command)?;
        }
    }
    Ok(())
}

/// Returns the arguments that select the fuzz workspace.
fn fuzz_manifest() -> Vec<String> {
    vec!["--manifest-path".to_owned(), FUZZ_MANIFEST.to_owned()]
}

/// Returns the next version, with the parts after the increased one reset.
fn increase(version: &str, part: Part) -> Result<String> {
    let [major, minor, patch] = parse(version)?;
    let [major, minor, patch] = match part {
        Part::Major => [major + 1, 0, 0],
        Part::Minor => [major, minor + 1, 0],
        Part::Patch => [major, minor, patch + 1],
    };
    Ok(format!("{major}.{minor}.{patch}"))
}

/// Parses the three parts of a version.
fn parse(version: &str) -> Result<[u32; 3]> {
    let parts: Option<Vec<u32>> = version.split('.').map(|part| part.parse().ok()).collect();
    parts
        .and_then(|parts| parts.try_into().ok())
        .with_context(|| format!("Expected a version with three numbers, found '{version}'"))
}

#[cfg(test)]
mod test_declarations {
    use std::path::Path;

    use super::{APPLICATION_FOLLOWERS, APPLICATIONS, Component, Declaration, Syntax, parse};

    #[test]
    fn every_declaration_of_the_repository_is_found() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let shared = APPLICATIONS.read(&root).expect("the workspace has a version");
        assert_eq!(shared, env!("CARGO_PKG_VERSION"));
        for follower in APPLICATION_FOLLOWERS {
            assert_eq!(follower.read(&root).expect("a version"), shared, "{}", follower.path);
        }
        for component in [
            Component::ImageControl,
            Component::ImageControlCpp,
            Component::ImageControlRs,
            Component::MsControl,
            Component::MsControlRs,
        ] {
            for independent in component.independent() {
                let version = independent.declaration.read(&root).expect("a version");
                parse(&version).expect("a valid version");
            }
        }
    }

    #[test]
    fn only_the_project_metadata_matches() {
        let find = |syntax, text: &str| {
            Declaration::new("file", syntax)
                .find(text)
                .map(|(_, version)| version.to_owned())
                .map_err(|error| error.to_string())
        };
        assert_eq!(
            find(
                Syntax::CargoPackage,
                "[package]\nname = \"a\"\nversion = \"1.2.3\"\n[dependencies.b]\nversion = \"9.9.9\"\n"
            ),
            Ok("1.2.3".to_owned())
        );
        assert_eq!(
            find(
                Syntax::CMakeProject,
                "cmake_minimum_required(VERSION 4.0.0)\r\nproject(\r\n    \"A\"\r\n    VERSION 0.10.2\r\n)\r\nfoo(VERSION 7.0.0)\r\n"
            ),
            Ok("0.10.2".to_owned())
        );
        assert_eq!(
            find(
                Syntax::CMakeVariable("A_VERSION"),
                "# set(A_VERSION 9.0.0)\nset(A_VERSION 1.0.0)\n"
            ),
            Ok("1.0.0".to_owned())
        );
        for (syntax, text) in [
            (Syntax::CargoWorkspace, "[package]\nversion = \"1.2.3\"\n"),
            (
                Syntax::CMakeProject,
                "project(\"A\" VERSION 1.0.0)\nproject(\"B\" VERSION 1.0.0)\n",
            ),
            (Syntax::CMakeVariable("V"), "set(V 1.0)\n"),
        ] {
            assert!(find(syntax, text).is_err(), "{text}");
        }
    }
}

#[cfg(test)]
mod test_plans {
    use std::path::Path;

    use super::{Component, Part, Plan, increase};

    /// Plans a bump of made-up files.
    fn plan(component: Component, part: Part) -> Plan {
        Plan::new(component, part, |path| {
            Ok(match path {
                "Cargo.toml" => "[workspace.package]\nversion = \"2.1.3\"\n",
                "cpp/audiobatch/CMakeLists.txt" => "project(\n    \"A\"\n    VERSION 2.1.3\n)\n",
                "cpp/test-plugin/CMakeLists.txt" => "project(\n    \"T\"\n    VERSION 2.0.9\n)\n",
                "cpp/image-control/CMakeLists.txt" => "project(\n    \"I\"\n    VERSION 1.1.0\n)\n",
                "cpp/ms-control/MSControl.cmake" => "set(MS_CONTROL_VERSION 1.0.0)\n",
                _ => "[package]\nversion = \"1.0.4\"\n",
            }
            .to_owned())
        })
        .expect("the files have versions")
    }

    #[test]
    fn a_bump_resets_the_lower_parts() {
        for (part, expected) in [(Part::Major, "3.0.0"), (Part::Minor, "2.10.0"), (Part::Patch, "2.9.10")] {
            assert_eq!(increase("2.9.9", part).expect("the version is valid"), expected);
        }
    }

    #[test]
    fn the_applications_and_the_test_plugin_get_one_version() {
        let plan = plan(Component::Audiobatch, Part::Minor);
        assert_eq!(plan.files.len(), 3);
        for (path, content) in &plan.files {
            assert!(content.contains("2.2.0"), "{path}");
        }
        let commands: Vec<String> = plan
            .commit_commands(Path::new("."))
            .iter()
            .map(cli_tools_xtask::CommandSpec::display_line)
            .collect();
        let files =
            "Cargo.toml cpp/audiobatch/CMakeLists.txt cpp/test-plugin/CMakeLists.txt Cargo.lock fuzz/Cargo.lock";
        assert_eq!(
            commands,
            [
                format!("git add -- {files}"),
                format!("git commit --only -m 'Version 2.2.0' -- {files}"),
                "git tag -a v2.2.0 -m 'Version 2.2.0' HEAD".to_owned(),
            ]
        );
    }

    #[test]
    fn each_plugin_is_bumped_from_its_own_version() {
        for (component, message, tags, updates) in [
            (
                Component::ImageControl,
                "image-control: version 1.1.1, Rust version 1.0.5",
                &["image-control-v1.1.1", "image-control-rs-v1.0.5"][..],
                2,
            ),
            (
                Component::ImageControlCpp,
                "image-control: version 1.1.1",
                &["image-control-v1.1.1"],
                0,
            ),
            (
                Component::ImageControlRs,
                "image-control: Rust version 1.0.5",
                &["image-control-rs-v1.0.5"],
                2,
            ),
            (
                Component::MsControl,
                "ms-control: version 1.0.1",
                &["ms-control-v1.0.1"],
                0,
            ),
            (
                Component::MsControlRs,
                "ms-control-rs: version 1.0.5",
                &["ms-control-rs-v1.0.5"],
                2,
            ),
        ] {
            let plan = plan(component, Part::Patch);
            assert_eq!(plan.message, message);
            assert_eq!(plan.tags, tags);
            assert_eq!(plan.updates.len(), updates, "{message}");
        }
    }
}
