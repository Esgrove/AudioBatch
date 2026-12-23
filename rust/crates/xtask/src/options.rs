//! Choices that the direct subcommands make and the tasks read. The defaults are those of a plain task run.

use std::ffi::OsString;

/// Every choice that the task file cannot express, shared by all tasks of a run.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Projects that the run is limited to.
    pub scope: Scope,
    /// Rewrites the files that a formatter would change, instead of failing.
    pub write_format: bool,
    /// Choices of the lints.
    pub lint: LintOptions,
}

/// Choices of the lint subcommand.
#[derive(Clone, Copy, Debug, Default)]
pub struct LintOptions {
    /// Applies the fixes that Clippy and clang-tidy offer.
    pub fix: bool,
    /// Which C++ sources to lint.
    pub files: FileSelection,
}

/// The C++ sources that a lint covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileSelection {
    /// Every source.
    #[default]
    All,
    /// Sources changed since the last commit, including new ones.
    Changed,
    /// Sources with staged changes.
    Staged,
}

/// The projects that `--scope` selects, for tasks that cover more than one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// Everything.
    #[default]
    All,
    /// One or both applications.
    Applications,
    /// The plugins.
    Plugins,
}

impl Scope {
    /// Returns the scope that a command line for the task runner selects.
    pub fn from_arguments(arguments: impl IntoIterator<Item = OsString>) -> Self {
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let argument = argument.to_string_lossy();
            let name = match argument.as_ref() {
                "-S" | "--scope" => arguments.next().map(|name| name.to_string_lossy().into_owned()),
                _ => argument
                    .strip_prefix("--scope=")
                    .or_else(|| argument.strip_prefix("-S"))
                    .map(str::to_owned),
            };
            if let Some(name) = name {
                return Self::from_name(&name);
            }
        }
        Self::All
    }

    /// Returns the projects of a scope that `xtask.toml` defines.
    fn from_name(name: &str) -> Self {
        match name {
            "cpp" | "rust" | "audiobatch" => Self::Applications,
            "plugins" | "imagecontrol" | "image-control" => Self::Plugins,
            _ => Self::All,
        }
    }

    /// Returns whether the applications are selected.
    pub const fn includes_applications(self) -> bool {
        matches!(self, Self::All | Self::Applications)
    }

    /// Returns whether the plugins are selected.
    pub const fn includes_plugins(self) -> bool {
        matches!(self, Self::All | Self::Plugins)
    }
}

#[cfg(test)]
mod test_scope {
    use std::ffi::OsString;

    use super::Scope;

    #[test]
    fn every_spelling_of_the_option_is_found() {
        for (arguments, scope) in [
            (&["check"][..], Scope::All),
            (&["check", "-S", "rust"], Scope::Applications),
            (&["-Scpp", "check"], Scope::Applications),
            (&["--scope", "plugins"], Scope::Plugins),
            (&["--scope=image-control", "lint"], Scope::Plugins),
            (&["--scope", "shared"], Scope::All),
        ] {
            let found = Scope::from_arguments(arguments.iter().map(OsString::from));
            assert_eq!(found, scope, "{arguments:?}");
        }
    }
}
