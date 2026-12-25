//! Lints the C++ sources of all projects with clang-tidy in one pool of parallel processes.
//!
//! Every project has a compile database of its own.
//! The realtime probes and fuzz harnesses are only in the databases of their instrumented macOS builds.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use cli_tools_xtask::{CommandSpec, run_capture};
use serde_json::Value;

use crate::cmake::Workspace;
use crate::files;
use crate::options::{FileSelection, Options};
use crate::paths::{CLANG_TIDY, CLANG_TIDY_TESTS, CppProject, Generator, Platform, slashed};
use crate::pool;
use crate::session::Session;
use crate::tools;

/// Generated headers of the application, which are enough for linting without compiling anything.
/// The configuration step writes the other ones.
const APP_HEADERS: [&str; 1] = ["audiobatch/juce_binarydata_Assets/JuceLibraryCode/BinaryData.h"];

/// Generated headers of the plugins. The backend of the particle renderer names its shader headers itself.
const PLUGIN_HEADERS: [&str; 4] = [
    "image-control/juce_binarydata_ImageControlGuide/JuceLibraryCode/ImageControlGuideData.h",
    "image-control/juce_binarydata_MSControlGuide/JuceLibraryCode/MSControlGuideData.h",
    "image-control/juce_binarydata_PluginFonts/JuceLibraryCode/PluginFontsData.h",
    "PluginParticleShaderHeaders",
];

/// Graphics APIs of the particle renderer, as the names of the sources that use only one of them contain them.
const GRAPHICS_APIS: [&str; 2] = ["Direct3D", "Metal"];

/// Tests of the particle picture and its window, which only the Metal backend compiles.
const METAL_TESTS: [&str; 2] = ["ParticlePictureTests.cpp", "ParticlePresenterTests.cpp"];

/// Tests of the application with a native implementation per platform, which only the Windows build compiles.
const WINDOWS_TESTS: [&str; 1] = ["cpp/audiobatch/tests/MessagePump.cpp"];

/// One source with its compile database.
#[derive(Debug)]
struct Source {
    /// Path relative to the repository root.
    file: String,
    /// Build directory with the compile database.
    build: String,
}

/// The compile databases that a lint uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Databases {
    /// The ordinary Debug builds, which are prepared first.
    Debug,
    /// The existing `RealtimeSanitizer` build of the application, with the sources as that build compiles them.
    Realtime,
    /// The existing fuzzer build of the application.
    Fuzz,
}

/// The builds that compile a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Every build.
    Ordinary,
    /// Only the `RealtimeSanitizer` build.
    Realtime,
    /// Only the fuzzer build.
    Harness,
    /// Only the builds that draw the particles of the plugins with one graphics API.
    Graphics,
    /// Only the builds on Windows.
    Windows,
}

impl Kind {
    /// Returns which builds compile a source.
    fn of(file: &str) -> Self {
        if file.contains("/tests/fuzz/") {
            Self::Harness
        } else if file.ends_with("/RealtimeTests.cpp") {
            Self::Realtime
        } else if project_of(file) == Some(CppProject::Plugins) && uses_one_graphics_api(file) {
            Self::Graphics
        } else if WINDOWS_TESTS.contains(&file) {
            Self::Windows
        } else {
            Self::Ordinary
        }
    }
}

/// Lints the C++ sources and reports each finding once, also when several sources include its header.
///
/// # Errors
///
/// Returns an error when a source has findings, is missing from its database, or cannot be parsed.
pub fn run(session: &Session<'_>, options: Options, databases: Databases) -> Result<()> {
    if databases == Databases::Debug {
        prepare(session, options)?;
    }
    let files = selected_files(session, options.lint.files)?;
    let sources = with_databases(session, options, databases, &files)?;
    if sources.is_empty() {
        return session.note("No C++ sources to lint");
    }

    let common = common_arguments(session.project.platform, options.lint.fix);
    let clang_tidy = slashed(&tools::clang_tidy()?);
    let commands: Vec<CommandSpec> = sources
        .iter()
        .map(|source| {
            CommandSpec::new(&clang_tidy, &session.project.root)
                .args(["-p", &source.build, "--quiet"])
                .arg(format!("--config-file={}", config_file(&source.file)))
                .args(&common)
                .arg(&source.file)
        })
        .collect();
    if !session.executes() {
        // One command stands for the hundreds that differ only in their source.
        return commands.first().map_or(Ok(()), |command| session.run(command));
    }
    // Parallel processes would write their fixes for a shared header over each other.
    let jobs = if options.lint.fix {
        1
    } else {
        session.jobs.min(commands.len())
    };
    session.note(&format!("Linting {} C++ sources in {jobs} processes", commands.len()))?;
    let findings = count_findings(session, &sources, &commands, jobs)?;
    ensure!(findings == 0, "clang-tidy reported {findings} findings");
    Ok(())
}

/// Configures the Debug builds of the selected projects with their tests and generates the headers.
fn prepare(session: &Session<'_>, options: Options) -> Result<()> {
    if options.scope.includes_applications() {
        let workspace =
            Workspace::new(session.project, CppProject::App, Generator::Ninja, "Debug").define("BUILD_TESTING", "ON");
        workspace.configure(session, false)?;
        workspace.build(session, &APP_HEADERS)?;
    }
    if options.scope.includes_plugins() {
        let workspace = Workspace::new(session.project, CppProject::Plugins, Generator::Ninja, "Debug")
            .define("IMAGE_CONTROL_BUILD_TESTS", "ON");
        workspace.configure(session, false)?;
        workspace.build(session, &PLUGIN_HEADERS)?;
    }
    Ok(())
}

/// Returns the C++ sources that git knows, limited to changed ones when asked for.
fn selected_files(session: &Session<'_>, selection: FileSelection) -> Result<Vec<String>> {
    let sources = files::matching(session.project, &["*.cpp"])?;
    if selection == FileSelection::All {
        return Ok(sources);
    }
    let changed = files::changed(session.project, selection == FileSelection::Staged)?;
    Ok(changed_sources(&sources, &changed))
}

/// Returns the sources that changed themselves or whose header of the same name did.
fn changed_sources(sources: &[String], changed: &[String]) -> Vec<String> {
    sources
        .iter()
        .filter(|source| {
            let header = format!("{}.h", source.trim_end_matches(".cpp"));
            changed.iter().any(|file| file == *source || *file == header)
        })
        .cloned()
        .collect()
}

/// Finds the database of each source, leaving out the ones that only other builds compile.
fn with_databases(
    session: &Session<'_>,
    options: Options,
    databases: Databases,
    files: &[String],
) -> Result<Vec<Source>> {
    let project = session.project;
    let mut sources = Vec::new();
    for cpp in [CppProject::App, CppProject::Plugins] {
        let included = match cpp {
            CppProject::App => options.scope.includes_applications(),
            CppProject::Plugins => options.scope.includes_plugins() && databases == Databases::Debug,
            CppProject::TestPlugin => false,
        };
        if !included {
            continue;
        }
        let build = match databases {
            Databases::Debug => project.cpp_build(cpp, Generator::Ninja, "Debug"),
            Databases::Realtime => project.instrumented_build(cpp, "rtsan"),
            Databases::Fuzz => project.instrumented_build(cpp, "fuzz"),
        };
        let compiled = if session.executes() {
            compiled_files(&build)?
        } else {
            BTreeSet::new()
        };
        let realtime = project.instrumented_build(cpp, "rtsan");
        for file in files.iter().filter(|file| project_of(file) == Some(cpp)) {
            let in_database = if session.executes() {
                compiled.contains(&normalized(&project.root.join(file)))
            } else {
                matches!(Kind::of(file), Kind::Ordinary | Kind::Graphics | Kind::Windows)
            };
            let selected = match (databases, Kind::of(file)) {
                (Databases::Fuzz, Kind::Harness) | (Databases::Realtime | Databases::Debug, _) if in_database => &build,
                (Databases::Fuzz | Databases::Realtime, _) => continue,
                (Databases::Debug, Kind::Ordinary) => {
                    bail!("The compile database in {} has no entry for {file}", build.display())
                }
                // clang-tidy derives the arguments of the plugin harnesses from their neighbours.
                (Databases::Debug, Kind::Harness) if cpp == CppProject::Plugins => &build,
                (Databases::Debug, Kind::Realtime)
                    if cpp == CppProject::Plugins && realtime.join("compile_commands.json").is_file() =>
                {
                    &realtime
                }
                (Databases::Debug, Kind::Graphics) => {
                    session.note(&format!(
                        "Skipped {file}, which this build does not draw the particles with"
                    ))?;
                    continue;
                }
                (Databases::Debug, Kind::Windows) => {
                    session.note(&format!("Skipped {file}, which only the Windows build compiles"))?;
                    continue;
                }
                (Databases::Debug, Kind::Harness | Kind::Realtime) => {
                    session.note(&format!(
                        "Skipped {file}, which only an instrumented build on macOS compiles"
                    ))?;
                    continue;
                }
            };
            sources.push(Source {
                file: file.clone(),
                build: slashed(selected),
            });
        }
    }
    Ok(sources)
}

/// Returns the `CMake` project that compiles a source, or nothing for the compiler checks of `CMake` itself.
fn project_of(file: &str) -> Option<CppProject> {
    match file.strip_prefix("cpp/")?.split('/').next()? {
        // The tests of the application also compile the test plugin.
        "audiobatch" | "test-plugin" => Some(CppProject::App),
        "image-control" | "ms-control" | "plugin-shared" => Some(CppProject::Plugins),
        _ => None,
    }
}

/// Returns whether only one backend of the particle renderer compiles a source.
fn uses_one_graphics_api(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    METAL_TESTS.contains(&name) || GRAPHICS_APIS.iter().any(|api| name.contains(api))
}

/// Returns the configuration of a source, explicitly because a link to it can be a text file on Windows.
fn config_file(file: &str) -> &'static str {
    if file.contains("/tests/") {
        CLANG_TIDY_TESTS
    } else {
        CLANG_TIDY
    }
}

/// Returns the arguments of every clang-tidy process.
fn common_arguments(platform: Platform, fix: bool) -> Vec<String> {
    // The databases hold arguments that the lint does not use, such as those of the linker.
    let mut arguments = vec!["--extra-arg=-Wno-unused-command-line-argument".to_owned()];
    match platform {
        // clang-cl maps /std:c++latest to an older draft than the standard that the projects use.
        Platform::Windows => arguments.push("--extra-arg=/clang:-std=c++23".to_owned()),
        Platform::MacOs => {
            // Homebrew's clang-tidy does not know the SDK of the active Xcode.
            if let Ok(output) = run_capture(&CommandSpec::new("xcrun", ".").arg("--show-sdk-path"))
                && output.success
            {
                arguments.push("--extra-arg=-isysroot".to_owned());
                arguments.push(format!("--extra-arg={}", output.stdout.trim()));
            }
        }
        Platform::Other => {}
    }
    if fix {
        arguments.push("--fix".to_owned());
    }
    arguments
}

/// Returns the sources of a compile database in a comparable form.
fn compiled_files(build: &Path) -> Result<BTreeSet<String>> {
    let path = build.join("compile_commands.json");
    let text = std::fs::read_to_string(&path).with_context(|| format!("No compile database at {}", path.display()))?;
    let entries: Vec<Value> = serde_json::from_str(&text)?;
    Ok(entries
        .iter()
        .filter_map(|entry| entry.get("file")?.as_str())
        .map(|file| normalized(Path::new(file)))
        .collect())
}

/// Returns a path in a comparable form, since Windows paths differ in case and separators.
fn normalized(path: &Path) -> String {
    let text = slashed(path);
    if cfg!(windows) { text.to_lowercase() } else { text }
}

/// Runs clang-tidy on the sources in parallel, logs what it reports, and returns the number of different findings.
fn count_findings(session: &Session<'_>, sources: &[Source], commands: &[CommandSpec], jobs: usize) -> Result<usize> {
    let root = slashed(&session.project.root);
    let findings = pool::run(commands, jobs, |index, output| {
        let file = sources.get(index).map_or("", |source| source.file.as_str());
        let text = relative_output(&output.stdout, &root);
        let found = diagnostics(&text);
        if !found.is_empty() {
            session.note(&format!("{file}\n{}", text.trim_end()))?;
        } else if output.success {
            session.note(&format!("Linted {file}"))?;
        } else {
            // The remaining sources would most likely fail for the same reason, such as a missing header.
            bail!("clang-tidy failed on {file}\n{}", output.stderr.trim_end());
        }
        Ok(found)
    })?;
    Ok(findings.into_iter().flatten().collect::<BTreeSet<_>>().len())
}

/// Returns the output with slashed paths relative to the repository root.
fn relative_output(output: &str, root: &str) -> String {
    if !cfg!(windows) {
        return output.replace(&format!("{root}/"), "");
    }
    let native_root = format!("{}\\", root.replace('/', "\\"));
    output
        .lines()
        .map(
            |line| match line.strip_prefix(&native_root).and_then(|line| line.split_once(':')) {
                Some((path, rest)) => format!("{}:{rest}\n", path.replace('\\', "/")),
                None => format!("{line}\n"),
            },
        )
        .collect()
}

/// Returns the lines that state a warning or an error, without the notes and code excerpts around them.
fn diagnostics(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter(|line| {
            ["warning: ", "error: "]
                .iter()
                .any(|kind| line.starts_with(kind) || line.contains(&format!(": {kind}")))
        })
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod test_sources {
    use super::{changed_sources, config_file, project_of};
    use crate::paths::CppProject;

    /// Returns owned strings.
    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|&value| value.to_owned()).collect()
    }

    #[test]
    fn a_changed_header_selects_its_source() {
        let sources = strings(&[
            "cpp/audiobatch/src/A.cpp",
            "cpp/audiobatch/src/B.cpp",
            "cpp/audiobatch/src/C.cpp",
        ]);
        let changed = strings(&[
            "cpp/audiobatch/src/A.h",
            "cpp/audiobatch/src/C.cpp",
            "cpp/audiobatch/src/Only.h",
            "README.md",
        ]);
        assert_eq!(
            changed_sources(&sources, &changed),
            ["cpp/audiobatch/src/A.cpp", "cpp/audiobatch/src/C.cpp"]
        );
    }

    #[test]
    fn sources_belong_to_the_project_that_compiles_them() {
        assert_eq!(project_of("cpp/audiobatch/src/Main.cpp"), Some(CppProject::App));
        assert_eq!(project_of("cpp/test-plugin/src/Processor.cpp"), Some(CppProject::App));
        assert_eq!(
            project_of("cpp/plugin-shared/dsp/Filter.cpp"),
            Some(CppProject::Plugins)
        );
        assert_eq!(project_of("cpp/cmake/DetectNativeCpu.cpp"), None);
        assert_eq!(
            config_file("cpp/ms-control/tests/A.cpp"),
            "cpp/audiobatch/tests/.clang-tidy"
        );
        assert_eq!(config_file("cpp/plugin-shared/dsp/Filter.cpp"), "cpp/.clang-tidy");
    }
}

#[cfg(test)]
mod test_kinds {
    use super::Kind;

    #[test]
    fn only_sources_of_one_graphics_api_can_be_missing_from_an_ordinary_build() {
        for file in [
            "cpp/plugin-shared/ui/particles/metal/MetalParticlePasses.mm",
            "cpp/plugin-shared/ui/particles/direct3d/Direct3DParticlePasses.cpp",
            "cpp/image-control/tests/Direct3DParticleTests.cpp",
            "cpp/image-control/tests/ParticlePictureTests.cpp",
            "cpp/image-control/tests/ParticlePresenterTests.cpp",
        ] {
            assert_eq!(Kind::of(file), Kind::Graphics, "{file}");
        }
        for file in [
            "cpp/plugin-shared/ui/particles/ParticleRenderer.cpp",
            "cpp/audiobatch/src/gui/MetalView.cpp",
        ] {
            assert_eq!(Kind::of(file), Kind::Ordinary, "{file}");
        }
        assert_eq!(Kind::of("cpp/audiobatch/tests/MessagePump.cpp"), Kind::Windows);
        assert_eq!(Kind::of("cpp/ms-control/tests/RealtimeTests.cpp"), Kind::Realtime);
        assert_eq!(Kind::of("cpp/ms-control/tests/fuzz/Fuzzer.cpp"), Kind::Harness);
    }
}

#[cfg(test)]
mod test_diagnostics {
    use super::{diagnostics, relative_output};

    #[test]
    fn paths_are_relative_to_the_repository() {
        let native = if cfg!(windows) {
            "C:\\repo\\cpp\\audiobatch\\src\\A.h"
        } else {
            "C:/repo/cpp/audiobatch/src/A.h"
        };
        assert_eq!(
            relative_output(&format!("{native}:1:2: warning: a\\b\n"), "C:/repo"),
            "cpp/audiobatch/src/A.h:1:2: warning: a\\b\n"
        );
    }

    #[test]
    fn repeated_findings_count_once_and_notes_do_not_count() {
        let output = "cpp/audiobatch/src/A.h:1:2: warning: unused [misc-unused]\n    1 | int a;\ncpp/audiobatch/src/A.h:1:2: note: here\n\
                      cpp/audiobatch/src/A.h:1:2: warning: unused [misc-unused]\nerror: no such file\n";
        assert_eq!(
            diagnostics(output).into_iter().collect::<Vec<_>>(),
            [
                "cpp/audiobatch/src/A.h:1:2: warning: unused [misc-unused]",
                "error: no such file"
            ]
        );
    }
}
