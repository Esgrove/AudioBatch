//! Configures and builds the `CMake` projects.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::CommandSpec;

use crate::paths::{CppProject, Generator, Platform, Project, slashed};
use crate::session::Session;

/// One `CMake` build directory with its toolchain and settings.
#[derive(Clone, Debug)]
pub struct Workspace {
    /// The `CMake` project.
    source: PathBuf,
    /// Its build directory.
    pub directory: PathBuf,
    /// The part of the build directory with the targets of the project, such as its `JUCE` artefacts.
    pub outputs: PathBuf,
    /// `CMake` build type, such as `Debug`.
    pub build_type: String,
    /// Generator and compiler.
    generator: Generator,
    /// Cache entries that must have these values, so another value configures the directory again.
    definitions: Vec<(String, String)>,
    /// Cache entries that only a new build directory gets.
    initial_definitions: Vec<(String, String)>,
}

impl Workspace {
    /// Selects the standard build directory of a project.
    pub fn new(project: &Project, cpp: CppProject, generator: Generator, build_type: &str) -> Self {
        let selection = ("CPP_PROJECT".to_owned(), cpp.name().to_owned());
        let mut definitions = vec![
            ("CMAKE_BUILD_TYPE".to_owned(), build_type.to_owned()),
            selection.clone(),
        ];
        let mut initial_definitions = vec![("CMAKE_EXPORT_COMPILE_COMMANDS".to_owned(), "ON".to_owned())];
        let compilers = match (generator, project.platform) {
            (Generator::Ninja, Platform::Windows) => Some(("cl", "cl")),
            (Generator::Ninja, _) => Some(("clang", "clang++")),
            (Generator::NinjaClang, _) => {
                initial_definitions.push(("CMAKE_LINKER_TYPE".to_owned(), "LLD".to_owned()));
                Some(("clang-cl", "clang-cl"))
            }
            (Generator::VisualStudio | Generator::Xcode, _) => None,
        };
        if let Some((c, cxx)) = compilers {
            initial_definitions.push(("CMAKE_C_COMPILER".to_owned(), c.to_owned()));
            initial_definitions.push(("CMAKE_CXX_COMPILER".to_owned(), cxx.to_owned()));
        } else {
            // The IDE generators hold every configuration, so the build type is only used when building.
            definitions = vec![selection];
        }
        let directory = project.cpp_build(cpp, generator, build_type);
        Self {
            source: project.cpp_source(),
            outputs: directory.join(cpp.directory()),
            directory,
            build_type: build_type.to_owned(),
            generator,
            definitions,
            initial_definitions,
        }
    }

    /// Selects another build directory, for a build that must not mix with the standard one.
    #[must_use]
    pub fn in_directory(mut self, directory: PathBuf) -> Self {
        if let Ok(outputs) = self.outputs.strip_prefix(&self.directory) {
            self.outputs = directory.join(outputs);
        }
        self.directory = directory;
        self
    }

    /// Requires a cache entry.
    #[must_use]
    pub fn define(mut self, name: &str, value: &str) -> Self {
        self.definitions.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Sets a cache entry only when the build directory is created, so a later build keeps a different value.
    #[must_use]
    pub fn define_initially(mut self, name: &str, value: &str) -> Self {
        self.initial_definitions.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Configures the build directory unless it is current.
    /// The generated build files track the `CMake` files themselves.
    ///
    /// # Errors
    ///
    /// Returns an error when JUCE is missing, the directory belongs to another generator, or `CMake` fails.
    pub fn configure(&self, session: &Session<'_>, clean: bool) -> Result<()> {
        if session.executes() {
            ensure!(
                session.project.juce().join("CMakeLists.txt").is_file(),
                "JUCE submodule not found, run: git submodule update --init cpp/JUCE"
            );
            if clean && self.directory.exists() {
                session.note(&format!("Deleting {}", self.directory.display()))?;
                std::fs::remove_dir_all(&self.directory)
                    .with_context(|| format!("Failed to delete {}", self.directory.display()))?;
            }
        }
        let cache = self.cache(session);
        if let Some(cached) = cache.get("CMAKE_GENERATOR") {
            ensure!(
                cached == self.generator_name(),
                "{} was configured for {cached} instead of {}. Build with --clean to replace it",
                self.directory.display(),
                self.generator_name()
            );
        }
        // An interrupted first configuration leaves a cache without build files.
        let generated = !matches!(self.generator, Generator::Ninja | Generator::NinjaClang)
            || self.directory.join("build.ninja").is_file();
        if generated && self.matches(&cache) {
            return Ok(());
        }
        let mut command = CommandSpec::new("cmake", &session.project.root)
            .args(["-S", &slashed(&self.source), "-B", &slashed(&self.directory)])
            .args(["-G", self.generator_name()]);
        if self.generator == Generator::VisualStudio {
            command = command.args(["-A", "x64"]);
        }
        let initial = if generated && !cache.is_empty() {
            &[][..]
        } else {
            &self.initial_definitions
        };
        for (name, value) in self.definitions.iter().chain(initial) {
            command = command.arg(format!("-D{name}={value}"));
        }
        session.run_native(command)
    }

    /// Requires an existing build directory with the settings of this one.
    ///
    /// # Errors
    ///
    /// Returns an error when the directory is missing or has other settings.
    pub fn require_current(&self, session: &Session<'_>) -> Result<()> {
        ensure!(
            !session.executes() || self.matches(&self.cache(session)),
            "{} is missing or has other settings. Run this without --no-build",
            self.directory.display()
        );
        Ok(())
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

    /// Returns the command that runs registered tests, which fails when there are none.
    pub fn test_command(&self, session: &Session<'_>, options: &[&str]) -> CommandSpec {
        tests(session, &self.directory, &self.build_type, options)
    }

    /// Opens the generated project in its IDE.
    ///
    /// # Errors
    ///
    /// Returns an error when `CMake` cannot open the project.
    pub fn open(&self, session: &Session<'_>) -> Result<()> {
        session.run(&CommandSpec::new("cmake", &session.project.root).args(["--open", &slashed(&self.directory)]))
    }

    /// Returns the name that `CMake` gives the generator.
    const fn generator_name(&self) -> &'static str {
        match self.generator {
            Generator::Ninja | Generator::NinjaClang => "Ninja",
            Generator::VisualStudio => "Visual Studio 18 2026",
            Generator::Xcode => "Xcode",
        }
    }

    /// Returns whether a cache has the required entries.
    fn matches(&self, cache: &BTreeMap<String, String>) -> bool {
        !cache.is_empty()
            && self
                .definitions
                .iter()
                .all(|(name, value)| cache.get(name).is_some_and(|cached| cached == value))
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

/// Returns a command in `cpp/` that runs a preset of `cpp/CMakePresets.json`, with `cmake` to configure or `ctest`.
/// The instrumented builds use presets, so that an IDE can open the same build directories.
pub fn preset(session: &Session<'_>, program: &str, name: &str) -> CommandSpec {
    CommandSpec::new(program, session.project.cpp_source()).args(["--preset", name])
}

/// Returns the command that builds a preset.
pub fn preset_build(session: &Session<'_>, name: &str) -> CommandSpec {
    CommandSpec::new("cmake", session.project.cpp_source())
        .args(["--build", "--preset", name])
        .args(["--parallel", &session.jobs.to_string()])
}

/// Returns the command that runs the registered tests of a build directory, which fails when there are none.
pub fn tests(session: &Session<'_>, directory: &Path, build_type: &str, options: &[&str]) -> CommandSpec {
    CommandSpec::new("ctest", &session.project.root)
        .args(["--test-dir", &slashed(directory), "--build-config", build_type])
        .args(["--parallel", &session.jobs.to_string()])
        .args(options.iter().copied())
        .args(["--output-on-failure", "--no-tests=error"])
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
