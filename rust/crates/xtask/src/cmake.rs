//! Configures and builds the `CMake` projects with Ninja.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Result, ensure};
use cli_tools_xtask::CommandSpec;

use crate::paths::{CppProject, Platform, Project, slashed};
use crate::session::Session;

/// The only generator that the tasks use. It builds fastest, and only Ninja and Make write compile databases.
const GENERATOR: &str = "Ninja";

/// One `CMake` build directory with its settings.
#[derive(Clone, Debug)]
pub struct Workspace {
    /// The `CMake` project.
    source: PathBuf,
    /// Its build directory.
    directory: PathBuf,
    /// `CMake` build type, such as `Debug`.
    build_type: String,
    /// Cache entries that must have these values, so another value configures the directory again.
    definitions: Vec<(String, String)>,
    /// Cache entries that only a new build directory gets.
    initial_definitions: Vec<(String, String)>,
}

impl Workspace {
    /// Selects the standard build directory of a project.
    pub fn new(project: &Project, cpp: CppProject, build_type: &str) -> Self {
        let (c, cxx) = if project.platform == Platform::Windows {
            ("cl", "cl")
        } else {
            ("clang", "clang++")
        };
        let mut initial_definitions = vec![
            ("CMAKE_EXPORT_COMPILE_COMMANDS", "ON"),
            ("CMAKE_C_COMPILER", c),
            ("CMAKE_CXX_COMPILER", cxx),
        ];
        if cpp == CppProject::App && project.platform == Platform::MacOs {
            initial_definitions.push(("CMAKE_OSX_SYSROOT", "macosx"));
        }
        Self {
            source: project.cpp_source(cpp),
            directory: project.cpp_build(cpp, build_type),
            build_type: build_type.to_owned(),
            definitions: vec![("CMAKE_BUILD_TYPE".to_owned(), build_type.to_owned())],
            initial_definitions: initial_definitions
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
        }
    }

    /// Requires a cache entry.
    #[must_use]
    pub fn define(mut self, name: &str, value: &str) -> Self {
        self.definitions.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Configures the build directory unless it is current.
    /// The generated build files track the `CMake` files themselves.
    ///
    /// # Errors
    ///
    /// Returns an error when JUCE is missing, the directory belongs to another generator, or `CMake` fails.
    pub fn configure(&self, session: &Session<'_>) -> Result<()> {
        if session.executes() {
            ensure!(
                session.project.juce().join("CMakeLists.txt").is_file(),
                "JUCE submodule not found, run: git submodule update --init cpp/JUCE"
            );
        }
        let cache = self.cache(session);
        if let Some(cached) = cache.get("CMAKE_GENERATOR") {
            ensure!(
                cached == GENERATOR,
                "{} was configured for {cached} instead of {GENERATOR}. Delete it, or build with --clean",
                self.directory.display()
            );
        }
        // An interrupted first configuration leaves a cache without build files.
        let is_new = cache.is_empty() || !self.directory.join("build.ninja").is_file();
        let is_current = self
            .definitions
            .iter()
            .all(|(name, value)| cache.get(name) == Some(value));
        if !is_new && is_current {
            return Ok(());
        }
        let initial: &[_] = if is_new { &self.initial_definitions } else { &[] };
        let command = CommandSpec::new("cmake", &session.project.root)
            .args([
                "-S",
                &slashed(&self.source),
                "-B",
                &slashed(&self.directory),
                "-G",
                GENERATOR,
            ])
            .args(
                self.definitions
                    .iter()
                    .chain(initial)
                    .map(|(name, value)| format!("-D{name}={value}")),
            );
        session.run_native(command)
    }

    /// Builds the targets, or the default target when there are none.
    ///
    /// # Errors
    ///
    /// Returns an error when the build fails.
    pub fn build(&self, session: &Session<'_>, targets: &[&str]) -> Result<()> {
        let mut command = CommandSpec::new("cmake", &session.project.root)
            .args(["--build", &slashed(&self.directory), "--config", &self.build_type])
            .args(["--parallel", &session.jobs.to_string()]);
        if !targets.is_empty() {
            command = command.arg("--target").args(targets.iter().copied());
        }
        session.run_native(command)
    }

    /// Reads the existing cache, which is empty for a new directory and while only planning commands.
    fn cache(&self, session: &Session<'_>) -> BTreeMap<String, String> {
        if !session.executes() {
            return BTreeMap::new();
        }
        let text = std::fs::read_to_string(self.directory.join("CMakeCache.txt")).unwrap_or_default();
        parse_cache(&text)
    }
}

/// Parses the `NAME:TYPE=value` lines of a `CMake` cache.
pub fn parse_cache(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with("//"))
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let (name, _) = key.split_once(':')?;
            Some((name.to_owned(), value.trim_end().to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod test_parse_cache {
    use super::parse_cache;

    #[test]
    fn comments_are_ignored_and_values_keep_equal_signs() {
        let cache = parse_cache(
            "# This is the CMakeCache file.\n//Build type=x:y\nCMAKE_BUILD_TYPE:STRING=Debug\r\n\
             CMAKE_CXX_FLAGS:STRING=-DA=1\nCMAKE_GENERATOR:INTERNAL=Ninja\n",
        );
        assert_eq!(cache.len(), 3);
        assert_eq!(cache["CMAKE_BUILD_TYPE"], "Debug");
        assert_eq!(cache["CMAKE_CXX_FLAGS"], "-DA=1");
        assert_eq!(cache["CMAKE_GENERATOR"], "Ninja");
    }
}
