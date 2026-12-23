//! The repository layout, in the only module of the task runner that spells out repository paths.

use std::path::{Path, PathBuf};

/// Style file of every C++ project.
pub const CLANG_FORMAT: &str = "cpp/.clang-format";

/// Settings of cmake-format.
pub const CMAKE_FORMAT: &str = "cpp/.cmake-format.yaml";

/// Checks of the C++ sources.
pub const CLANG_TIDY: &str = "cpp/.clang-tidy";

/// Checks of the C++ tests, which inherit the ones of the sources.
pub const CLANG_TIDY_TESTS: &str = "cpp/audiobatch/tests/.clang-tidy";

/// Manifest of the separate cargo-fuzz workspace.
pub const FUZZ_MANIFEST: &str = "fuzz/Cargo.toml";

/// This crate.
pub const XTASK_CRATE: &str = "crates/xtask";

/// Shell functions of the C++ application.
pub const CPP_COMMON: &str = "common.sh";

/// Shell functions of the Rust application.
pub const RUST_COMMON: &str = "rust/common.sh";

/// Shell functions of the Rust plugins.
pub const RUST_PLUGINS_COMMON: &str = "plugins/image-control-rs/common.sh";

/// The repository checkout that the tasks work on.
#[derive(Clone, Debug)]
pub struct Project {
    /// Absolute path of the repository root.
    pub root: PathBuf,
    /// Platform whose commands are planned.
    pub platform: Platform,
    /// Cargo's artifact directory, which `CARGO_TARGET_DIR` can move.
    pub target: PathBuf,
}

/// The operating system that the tasks run on, explicit so that tests can plan the commands of both platforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// macOS, with Xcode and Homebrew tools.
    MacOs,
    /// Windows, with Visual Studio and Git Bash.
    Windows,
    /// Any other system, which can only check the formatting.
    Other,
}

/// The `CMake` projects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CppProject {
    /// The application and CLI, which also builds a copy of the test plugin for its tests.
    App,
    /// Both plugins.
    Plugins,
    /// The `AudioBatch Test MS` VST3 that the Rust tests load.
    TestPlugin,
}

/// The toolchain and generator of a `CMake` build directory, each of which gets a directory of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Generator {
    /// Ninja with the native compiler of the platform.
    #[default]
    Ninja,
    /// Ninja with clang-cl and LLD, on Windows.
    #[value(name = "clang")]
    NinjaClang,
    /// The Visual Studio IDE, on Windows.
    VisualStudio,
    /// The Xcode IDE, on macOS.
    Xcode,
}

impl Project {
    /// Creates the project at `root` for this machine, honoring `CARGO_TARGET_DIR` relative to the current directory.
    pub fn native(root: PathBuf) -> Self {
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .filter(|value| !value.is_empty())
            .and_then(|value| std::path::absolute(value).ok())
            .unwrap_or_else(|| root.join("target"));
        Self {
            root,
            platform: Platform::native(),
            target,
        }
    }

    /// Returns the JUCE submodule.
    pub fn juce(&self) -> PathBuf {
        self.root.join("cpp/JUCE")
    }

    /// Returns the `CMake` source directory of every C++ project.
    pub fn cpp_source(&self) -> PathBuf {
        self.root.join("cpp")
    }

    /// Returns the directory for the finished executables and app bundles of both applications.
    pub fn binaries(&self) -> PathBuf {
        self.root.join("build/bin")
    }

    /// Returns the build directory of a `CMake` project for a generator and build type.
    pub fn cpp_build(&self, project: CppProject, generator: Generator, build_type: &str) -> PathBuf {
        let generator = match generator {
            Generator::Ninja => "",
            Generator::NinjaClang => "clang-",
            Generator::VisualStudio => "vs-",
            Generator::Xcode => "xcode-",
        };
        self.instrumented_build(project, &format!("{generator}{}", build_type.to_ascii_lowercase()))
    }

    /// Returns the build directory of a project for a sanitizer or the fuzzer, such as `rtsan`.
    pub fn instrumented_build(&self, project: CppProject, name: &str) -> PathBuf {
        self.root.join(format!("build/{}-{name}", project.name()))
    }

    /// Returns the bundle of the test plugin.
    pub fn test_plugin(&self) -> PathBuf {
        self.cpp_build(CppProject::TestPlugin, Generator::Ninja, "Release")
            .join(CppProject::TestPlugin.directory())
            .join("AudioBatchTestPlugin_artefacts/Release/VST3/AudioBatch Test MS.vst3")
    }
}

impl Platform {
    /// Returns the platform of this machine.
    pub const fn native() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Other
        }
    }

    /// Returns the executable suffix.
    pub const fn executable_suffix(self) -> &'static str {
        match self {
            Self::Windows => ".exe",
            Self::MacOs | Self::Other => "",
        }
    }
}

impl CppProject {
    /// Returns the value of `CPP_PROJECT` that selects the project, which also starts the names of its build directories.
    pub const fn name(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Plugins => "plugins",
            Self::TestPlugin => "test-plugin",
        }
    }

    /// Returns the directory in `cpp/` and in the build directory that holds the project.
    /// `ImageControl` is the project that builds both plugins.
    pub const fn directory(self) -> &'static str {
        match self {
            Self::App => "audiobatch",
            Self::Plugins => "image-control",
            Self::TestPlugin => "test-plugin",
        }
    }
}

/// Returns a path as text with forward slashes, which every tool accepts on both platforms.
pub fn slashed(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}
