//! The repository layout, in the only module of the task runner that spells out repository paths.

use std::path::{Path, PathBuf};

/// Style file of every C++ project.
pub const CLANG_FORMAT: &str = "cpp/.clang-format";

/// Settings of cmake-format.
pub const CMAKE_FORMAT: &str = "cpp/.cmake-format.yaml";

/// Checks of the C++ sources.
pub const CLANG_TIDY: &str = "cpp/.clang-tidy";

/// Checks of the C++ tests, which inherit the ones of the sources.
pub const CLANG_TIDY_TESTS: &str = "cpp/tests/.clang-tidy";

/// Links to the style file, which Git for Windows checks out as text files without symlink support.
pub const CLANG_FORMAT_LINKS: [&str; 2] = ["plugins/.clang-format", "test-plugin/.clang-format"];

/// Manifest of the separate cargo-fuzz workspace.
pub const FUZZ_MANIFEST: &str = "rust/fuzz/Cargo.toml";

/// The repository checkout that the tasks work on.
#[derive(Clone, Debug)]
pub struct Project {
    /// Absolute path of the repository root.
    pub root: PathBuf,
    /// Platform whose commands are planned.
    pub platform: Platform,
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
    /// The application and CLI, with the test plugin.
    App,
    /// Both plugins.
    Plugins,
}

impl Project {
    /// Creates the project at `root` for this machine.
    pub const fn native(root: PathBuf) -> Self {
        Self {
            root,
            platform: Platform::native(),
        }
    }

    /// Returns the JUCE submodule.
    pub fn juce(&self) -> PathBuf {
        self.root.join("cpp/JUCE")
    }

    /// Returns the source directory of a `CMake` project.
    pub fn cpp_source(&self, project: CppProject) -> PathBuf {
        self.root.join(match project {
            CppProject::App => "cpp",
            CppProject::Plugins => "plugins",
        })
    }

    /// Returns the build directory of a `CMake` project for a build type, or for a sanitizer or fuzzer build on macOS.
    pub fn cpp_build(&self, project: CppProject, build_type: &str) -> PathBuf {
        let instrumented = matches!(build_type, "rtsan" | "fuzz");
        let platform = match (project, self.platform) {
            (CppProject::App, Platform::Windows) => "windows-",
            (CppProject::App, _) => "mac-",
            (CppProject::Plugins, _) if instrumented => "mac-",
            (CppProject::Plugins, _) => "",
        };
        self.cpp_source(project)
            .join(format!("cmake-build-{platform}{}", build_type.to_ascii_lowercase()))
    }
}

impl Platform {
    /// Returns the platform of this process.
    pub const fn native() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Other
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
