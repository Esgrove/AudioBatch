//! Builds the C++ tests with a sanitizer and runs them.
//!
//! Every sanitizer has a build directory of its own and builds with optimizations and debug symbols.

use std::path::Path;

use anyhow::{Result, ensure};
use cli_tools_xtask::CommandSpec;

use crate::cmake;
use crate::msvc;
use crate::paths::{CppProject, Platform, slashed};
use crate::session::Session;

/// Build type of every sanitizer build.
const BUILD_TYPE: &str = "RelWithDebInfo";

/// A sanitizer with the compiler that provides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sanitizer {
    /// `AddressSanitizer`, with `UndefinedBehaviorSanitizer` on macOS. MSVC has only the first one.
    Address,
    /// The `AddressSanitizer` of LLVM, on Windows.
    ClangAddress,
    /// `ThreadSanitizer`, on macOS.
    Thread,
    /// `RealtimeSanitizer`, on macOS with Homebrew LLVM.
    Realtime,
}

impl Sanitizer {
    /// Returns the name in the presets and the build directories.
    const fn name(self) -> &'static str {
        match self {
            Self::Address => "asan",
            Self::ClangAddress => "clang-asan",
            Self::Thread => "tsan",
            Self::Realtime => "rtsan",
        }
    }
}

/// Runs the unit tests of the application, or the focused preview callbacks under `RealtimeSanitizer`.
///
/// # Errors
///
/// Returns an error when this platform has no such sanitizer, the build fails, or a test fails.
pub fn application(session: &Session<'_>, sanitizer: Sanitizer) -> Result<()> {
    let platform = match session.project.platform {
        Platform::Windows => "windows",
        Platform::MacOs | Platform::Other => "macos",
    };
    let supported = match sanitizer {
        Sanitizer::Address => true,
        Sanitizer::ClangAddress => platform == "windows",
        Sanitizer::Thread | Sanitizer::Realtime => platform == "macos",
    };
    ensure!(supported, "This platform has no {sanitizer:?} sanitizer build");
    let name = sanitizer.name();
    let preset = format!("app-{platform}-{name}");
    let (target, label) = if sanitizer == Sanitizer::Realtime {
        ("AudioBatchRealtimeTests", "realtime")
    } else {
        ("AudioBatchTests", "unit")
    };
    session.run_native(cmake::preset(session, "cmake", &preset).arg("-DBUILD_TESTING=ON"))?;
    session.run_native(cmake::preset_build(session, &preset).args(["--target", target]))?;
    let directory = session.project.instrumented_build(CppProject::App, name);
    // The label also excludes the placeholders that CTest has for the targets that were not built.
    let mut tests = cmake::tests(session, &directory, BUILD_TYPE, &["-L", label]);
    if sanitizer == Sanitizer::ClangAddress && session.executes() {
        tests = tests.env("PATH", path_with_clang_runtime(session)?);
    }
    session.run(&tests)?;
    explain(session, sanitizer);
    Ok(())
}

/// Runs the unit tests of both plugins, or their callback probes under `RealtimeSanitizer`.
///
/// # Errors
///
/// Returns an error outside of macOS, or when the build or a test fails.
pub fn plugins(session: &Session<'_>, sanitizer: Sanitizer) -> Result<()> {
    ensure!(
        session.project.platform == Platform::MacOs && sanitizer != Sanitizer::ClangAddress,
        "The sanitizer builds of the plugins need macOS"
    );
    let preset = format!("plugins-macos-{}", sanitizer.name());
    session.run(&cmake::preset(session, "cmake", &preset))?;
    session.run(&cmake::preset_build(session, &preset))?;
    session.run(&cmake::preset(session, "ctest", &preset).args(["--parallel", &session.jobs.to_string()]))?;
    explain(session, sanitizer);
    Ok(())
}

/// Keeps the known findings of `RealtimeSanitizer` apart from a clean result.
fn explain(session: &Session<'_>, sanitizer: Sanitizer) {
    if sanitizer == Sanitizer::Realtime {
        session.summarize(
            "The C++ realtime probes completed. BLOCKED reports are known dependency findings, not clean callbacks",
        );
    }
}

/// Returns `PATH` with the runtime libraries of clang-cl, which the instrumented tests load.
fn path_with_clang_runtime(session: &Session<'_>) -> Result<String> {
    let compiler = CommandSpec::new("clang-cl", &session.project.root).arg("/clang:--print-resource-dir");
    let resources = session.query(&msvc::with_environment(compiler)?)?;
    let runtime = Path::new(&resources).join("lib/windows");
    ensure!(
        runtime.is_dir(),
        "clang-cl has no runtime libraries in {}",
        runtime.display()
    );
    let path = std::env::var("PATH").unwrap_or_default();
    Ok(format!("{};{path}", slashed(&runtime)))
}

#[cfg(test)]
mod test_plans {
    use std::path::PathBuf;

    use super::{Sanitizer, application, plugins};
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    /// Plans commands for a platform without running them.
    fn plan(platform: Platform, task: impl FnOnce(&Session<'_>)) -> Vec<String> {
        let project = Project {
            root: PathBuf::from("/repo"),
            platform,
            target: PathBuf::from("/repo/target"),
        };
        let session = Session::recording(&project, 4);
        task(&session);
        session.recorded()
    }

    #[test]
    fn each_platform_and_sanitizer_has_its_own_preset_and_directory() {
        let commands = plan(Platform::MacOs, |session| {
            application(session, Sanitizer::Realtime).expect("the commands are planned");
        });
        assert_eq!(
            commands,
            [
                "cmake --preset app-macos-rtsan -DBUILD_TESTING=ON",
                "cmake --build --preset app-macos-rtsan --parallel 4 --target AudioBatchRealtimeTests",
                "ctest --test-dir build/app-rtsan --build-config RelWithDebInfo --parallel 4 -L realtime \
                 --output-on-failure --no-tests=error",
            ]
        );
        let commands = plan(Platform::Windows, |session| {
            application(session, Sanitizer::ClangAddress).expect("the commands are planned");
            assert!(application(session, Sanitizer::Thread).is_err());
            assert!(plugins(session, Sanitizer::Address).is_err());
        });
        assert_eq!(commands.len(), 3);
        assert!(commands[0].contains("--preset app-windows-clang-asan"));
        assert!(commands[2].contains("--test-dir build/app-clang-asan"));
    }

    #[test]
    fn the_plugins_select_their_tests_through_the_preset() {
        let commands = plan(Platform::MacOs, |session| {
            plugins(session, Sanitizer::Thread).expect("the commands are planned");
        });
        assert_eq!(
            commands,
            [
                "cmake --preset plugins-macos-tsan",
                "cmake --build --preset plugins-macos-tsan --parallel 4",
                "ctest --preset plugins-macos-tsan --parallel 4",
            ]
        );
    }
}
