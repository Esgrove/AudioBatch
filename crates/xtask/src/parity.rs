//! Compares the results of the C++ and Rust CLIs for the same files.
//!
//! Without normalizing, the levels that both report must agree.
//! With it, each CLI normalizes a copy of the files,
//! and the levels, the tags, and the samples of the outputs must agree.
//! The Python scripts in `scripts/` decide both from the outputs of the CLIs and independent expectations.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context as _, Result, bail, ensure};
use clap::Args;
use cli_tools_xtask::CommandSpec;

use crate::cargo;
use crate::cpp_artifacts::CLI_VARIABLE;
use crate::failures::Failures;
use crate::options::BuildType;
use crate::paths::{Platform, slashed};
use crate::session::{Output, Session};

/// Name of the Rust CLI.
const RUST_CLI: &str = "audiobatch-rs";
/// Extensions of the codecs that JUCE cannot read on Windows.
const WINDOWS_UNSUPPORTED: [&str; 4] = ["aac", "m4a", "mp4", "alac"];
/// Exit status of both CLIs when a file fails, which the comparison reports for each file.
const FILES_FAILED: i32 = 2;

/// Arguments of the parity subcommand.
#[derive(Args, Clone, Debug)]
pub struct ParityArguments {
    /// Files and folders to compare
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    /// Include the folders inside the folders
    #[arg(short, long)]
    recurse: bool,
    /// Allowed difference of the levels in dB or LU
    #[arg(short, long, default_value = "0.05")]
    tolerance: String,
    /// Normalize copies of the files with both CLIs and compare the outputs
    #[arg(short, long)]
    normalize: bool,
    /// Sample peak in dBFS to normalize to, 0 by default
    #[arg(
        short,
        long,
        allow_negative_numbers = true,
        requires = "normalize",
        conflicts_with = "lufs"
    )]
    peak: Option<f64>,
    /// Integrated loudness in LUFS to normalize to, instead of a peak
    #[arg(short, long, allow_negative_numbers = true, requires = "normalize")]
    lufs: Option<f64>,
    /// Compare Release builds, whose wall times are meaningful when nothing else runs
    #[arg(short = 'R', long)]
    release: bool,
    /// Use the Rust CLI of an earlier build
    #[arg(short = 'N', long)]
    no_build: bool,
}

/// The two CLIs with the files that each one reads.
struct Comparison<'a> {
    /// The run that starts the commands.
    session: &'a Session<'a>,
    /// The arguments of the comparison.
    arguments: &'a ParityArguments,
    /// Temporary directory of this comparison alone.
    work: PathBuf,
    /// The C++ and the Rust CLI, in this order.
    sides: [Side; 2],
}

/// One CLI with the files and folders that it reads.
struct Side {
    /// Name of its files and failures.
    name: &'static str,
    /// Path of the executable.
    executable: PathBuf,
    /// Files and folders, or only the folder with the copies to normalize.
    inputs: Vec<String>,
}

/// Which source files a comparison reads, relative to the repository root.
#[derive(Clone, Copy, Debug)]
pub enum Input {
    /// The ordinary fixtures.
    Fixtures,
    /// The normalization corpus.
    Corpus,
}

/// How a task normalizes the files.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// Only analyzes them.
    None,
    /// To a sample peak in dBFS.
    Peak(f64),
    /// To an integrated loudness in LUFS.
    Lufs(f64),
}

impl ParityArguments {
    /// Returns the arguments of a task, which compares Release builds that an earlier task made.
    pub fn for_task(session: &Session<'_>, input: Input, target: Target) -> Self {
        let path = match input {
            Input::Fixtures => "fixtures",
            Input::Corpus => "fixtures/normalization",
        };
        let (peak, lufs) = match target {
            Target::None => (None, None),
            Target::Peak(peak) => (Some(peak), None),
            Target::Lufs(lufs) => (None, Some(lufs)),
        };
        Self {
            paths: vec![session.project.root.join(path)],
            recurse: false,
            tolerance: "0.05".to_owned(),
            normalize: !matches!(target, Target::None),
            peak,
            lufs,
            release: true,
            no_build: true,
        }
    }

    /// Returns the options of the normalization target for the CLIs and the scripts.
    fn target(&self) -> Vec<String> {
        match (self.normalize, self.lufs) {
            (false, _) => Vec::new(),
            (true, Some(lufs)) => vec!["--lufs".to_owned(), lufs.to_string()],
            (true, None) => vec!["--peak".to_owned(), self.peak.unwrap_or_default().to_string()],
        }
    }
}

impl Comparison<'_> {
    /// Gives each CLI its own copies, since normalizing replaces and permanently deletes the inputs.
    fn copy_inputs(&mut self) -> Result<()> {
        for side in &mut self.sides {
            let base = self.work.join(side.name);
            if self.session.executes() {
                // Every path has a numbered folder, so paths with the same name do not overwrite each other.
                for (index, input) in side.inputs.iter().enumerate() {
                    let input = Path::new(input);
                    let name = input.file_name().context("A path has no name")?;
                    copy_following_links(input, &base.join((index + 1).to_string()).join(name))?;
                }
            }
            side.inputs = vec![slashed(&base)];
        }
        Ok(())
    }

    /// Runs both CLIs and every comparison, even after one of them found a difference.
    fn compare(&self) -> Result<()> {
        let normalize = self.arguments.normalize;
        let target = self.arguments.target();
        let recurse: &[&str] = if self.arguments.recurse || normalize {
            &["--recurse"]
        } else {
            &[]
        };
        let [cpp, rust] = &self.sides;
        let expectations = self.file("expectations.json");
        let lossy = self.work.join("lossy.txt");

        // The expected paths and outcomes are recorded before either CLI can remove a source.
        let mut expect = self
            .script("compare_levels.py")
            .args(["--write-expectations", &expectations])
            .args(recurse.iter().copied());
        if normalize {
            let list = self.script("compare_outputs.py").args(["--list-lossy", cpp.base()]);
            self.session.run_to_file(&list, &lossy, Output::Standard)?;
            expect = expect.args(["--base", cpp.base()]).args(target.clone());
        }
        self.session
            .run(&expect.arg("--inputs").args(cpp.inputs.iter().cloned()))?;
        if normalize {
            for side in &self.sides {
                let snapshot = self.script("compare_outputs.py").args([
                    "--snapshot",
                    side.base(),
                    "--expectations",
                    &expectations,
                ]);
                let path = self.work.join(side.snapshot());
                self.session.run_to_file(&snapshot, &path, Output::Standard)?;
            }
        }

        let mut failures = Failures::default();
        let mut seconds = Vec::new();
        for side in &self.sides {
            let mut command = CommandSpec::new(slashed(&side.executable), &self.session.project.root)
                .arg("--refresh")
                .args(recurse.iter().copied());
            if normalize {
                // Replaced temporary copies do not go to the trash.
                command = command.args(["--normalize", "--delete"]).args(target.clone());
            }
            command = command
                .args(["--output", "json"])
                .args(side.inputs.iter().cloned())
                // The runs never touch the shared cache, the logs, or the plugin data of the user.
                .env("AUDIOBATCH_DATA_ROOT", self.file("storage"));
            let messages = self.work.join(format!("{}.log", side.name));
            let output = self.work.join(format!("{}.json", side.name));
            let start = Instant::now();
            let status = self.session.run_to_files(&command, &output, &messages)?;
            seconds.push(start.elapsed().as_secs_f64());
            if status != 0 {
                self.session
                    .note(std::fs::read_to_string(&messages).unwrap_or_default().trim_end())?;
            }
            if status != 0 && status != FILES_FAILED {
                failures.add(
                    side.name,
                    Err(anyhow::anyhow!("the CLI ended with the unexpected status {status}")),
                );
            }
        }
        if let [cpp, rust] = seconds.as_slice()
            && self.session.executes()
        {
            self.session.note(&format!(
                "Wall time: C++ {cpp:.3} s, Rust {rust:.3} s, Rust/C++ {:.3}x",
                rust / cpp
            ))?;
        }

        let mut levels = self
            .script("compare_levels.py")
            .args([self.file("cpp.json"), self.file("rust.json")])
            .args([
                "--tolerance",
                &self.arguments.tolerance,
                "--expectations",
                &expectations,
            ]);
        if normalize {
            levels = levels.args(["--folders", cpp.base(), rust.base()]).args(target);
        }
        failures.add("levels", self.session.run(&levels));
        if normalize {
            let mode = if self.arguments.lufs.is_some() { "lufs" } else { "peak" };
            let outputs = self
                .script("compare_outputs.py")
                .args([cpp.base(), rust.base(), "--mode", mode, "--lossy", &slashed(&lossy)])
                .arg("--snapshots")
                .args([cpp, rust].map(|side| self.file(&side.snapshot())));
            failures.add("outputs", self.session.run(&outputs));
        }
        failures.finish("parity comparisons")
    }

    /// Returns the path of a file in the temporary directory for a command line.
    fn file(&self, name: &str) -> String {
        slashed(&self.work.join(name))
    }

    /// Returns a command that starts one of the comparison scripts.
    fn script(&self, name: &str) -> CommandSpec {
        CommandSpec::new("uv", &self.session.project.root)
            .args(["run", "--quiet", "--script"])
            .arg(format!("scripts/{name}"))
    }
}

impl Side {
    /// Returns the folder with the copies to normalize.
    fn base(&self) -> &str {
        self.inputs.first().map_or("", String::as_str)
    }

    /// Returns the name of the file that describes the copies before normalizing.
    fn snapshot(&self) -> String {
        format!("{}-before.json", self.name)
    }
}

/// Builds the Rust CLI, runs it and the C++ CLI on the files, and compares the results.
///
/// # Errors
///
/// Returns an error when a CLI is missing or ends unexpectedly, or lists the comparisons that found a difference.
pub fn run(session: &Session<'_>, arguments: &ParityArguments) -> Result<()> {
    let project = session.project;
    let build_type = if arguments.release {
        BuildType::Release
    } else {
        session.note("The wall times of a debug build say nothing about the performance")?;
        BuildType::Debug
    };
    let mut inputs = Vec::new();
    for path in &arguments.paths {
        let path = std::path::absolute(path)?;
        if project.platform == Platform::Windows {
            add_supported_files(session, &path, arguments.recurse, &mut inputs)?;
        } else {
            inputs.push(path);
        }
    }
    ensure!(!inputs.is_empty(), "There are no files that both CLIs support");
    let cpp = find_cpp_cli(session, build_type)?;
    if !arguments.no_build {
        build_rust_cli(session, build_type)?;
    }
    let suffix = project.platform.executable_suffix();
    let rust = project
        .target
        .join(build_type.cargo_directory())
        .join(format!("{RUST_CLI}{suffix}"));
    session.note(&format!("C++ CLI:  {}\nRust CLI: {}", cpp.display(), rust.display()))?;

    let directory = tempfile::tempdir()?;
    let inputs: Vec<String> = inputs.iter().map(|path| slashed(path)).collect();
    let mut comparison = Comparison {
        session,
        arguments,
        work: directory.path().to_path_buf(),
        sides: [
            Side {
                name: "cpp",
                executable: cpp,
                inputs: inputs.clone(),
            },
            Side {
                name: "rust",
                executable: rust,
                inputs,
            },
        ],
    };
    if arguments.normalize {
        comparison.copy_inputs()?;
    }
    comparison.compare()
}

/// Builds the Rust CLI alone, with the features that its dependencies have in the full build.
///
/// # Errors
///
/// Returns an error when the build fails.
pub fn build_rust_cli(session: &Session<'_>, build_type: BuildType) -> Result<()> {
    session.run(
        &cargo::command(session, "build")
            .args(build_type.cargo_arguments().iter().copied())
            .args(["-p", "audiobatch-cli", "-p", "audiobatch-gui", "--bin", RUST_CLI]),
    )
}

/// Finds the C++ CLI: the one that `AUDIOBATCH_CPP_CLI` names, or the newest build.
/// A comparison of Release builds accepts only an executable that is known to be one.
fn find_cpp_cli(session: &Session<'_>, build_type: BuildType) -> Result<PathBuf> {
    let named = session
        .variable(CLI_VARIABLE)
        .or_else(|| std::env::var(CLI_VARIABLE).ok());
    if let Some(named) = named.filter(|path| !path.is_empty()) {
        let path = std::path::absolute(named)?;
        ensure!(
            path.is_file(),
            "{CLI_VARIABLE} names a missing file: {}",
            path.display()
        );
        let attested =
            std::env::var("AUDIOBATCH_CPP_BUILD_TYPE").is_ok_and(|value| value.eq_ignore_ascii_case("release"));
        ensure!(
            build_type == BuildType::Debug || attested || is_release(&path),
            "{} is not known to be a Release build. Set AUDIOBATCH_CPP_BUILD_TYPE=Release when it is one",
            path.display()
        );
        return Ok(path);
    }
    let suffix = session.project.platform.executable_suffix();
    let builds = std::fs::read_dir(session.project.root.join("build"));
    let mut candidates: Vec<PathBuf> = builds
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("app-"))
        .flat_map(|entry| {
            ["Debug", "Release"].map(|configuration| {
                entry
                    .path()
                    .join("audiobatch/AudioBatchCli_artefacts")
                    .join(configuration)
                    .join(format!("audiobatch{suffix}"))
            })
        })
        .filter(|path| path.is_file())
        .filter(|path| build_type == BuildType::Debug || is_release(path))
        .collect();
    // Prefers a Release build, and then the newest one.
    candidates.sort_by_key(|path| (is_release(path), path.metadata().and_then(|file| file.modified()).ok()));
    let Some(newest) = candidates.pop() else {
        bail!("There is no C++ CLI. Build it with cargo xtask build --scope cpp, or name one with {CLI_VARIABLE}");
    };
    Ok(newest)
}

/// Returns whether an executable is in the directory of a Release configuration.
fn is_release(path: &Path) -> bool {
    path.parent().is_some_and(|directory| directory.ends_with("Release"))
}

/// Adds the files of a path that JUCE can read on Windows.
fn add_supported_files(session: &Session<'_>, path: &Path, recurse: bool, files: &mut Vec<PathBuf>) -> Result<()> {
    if !path.is_dir() {
        let extension = path
            .extension()
            .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
        if extension.is_some_and(|extension| WINDOWS_UNSUPPORTED.contains(&extension.as_str())) {
            return session.note(&format!(
                "Skipping a codec that JUCE does not support on Windows: {}",
                path.display()
            ));
        }
        files.push(path.to_path_buf());
        return Ok(());
    }
    let mut entries = std::fs::read_dir(path)
        .with_context(|| format!("Failed to read {}", path.display()))?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    entries.sort_unstable();
    for entry in entries {
        if recurse || !entry.is_dir() {
            add_supported_files(session, &entry, recurse, files)?;
        }
    }
    Ok(())
}

/// Copies a file or folder with the targets of its links, so that deleting a copy cannot follow a link to a user file.
fn copy_following_links(source: &Path, destination: &Path) -> Result<()> {
    if source.is_dir() {
        std::fs::create_dir_all(destination)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy_following_links(&entry.path(), &destination.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if let Some(directory) = destination.parent() {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::copy(source, destination).with_context(|| format!("Failed to copy {}", source.display()))?;
    Ok(())
}

#[cfg(test)]
mod test_arguments {
    use clap::Parser;

    use super::ParityArguments;

    /// Parses the arguments on their own.
    #[derive(Debug, Parser)]
    struct Cli {
        /// Arguments of the subcommand.
        #[command(flatten)]
        arguments: ParityArguments,
    }

    /// Returns the target options of a command line.
    fn target(arguments: &[&str]) -> Result<Vec<String>, clap::Error> {
        let command_line = std::iter::once(&"parity").chain(arguments).chain(&["fixtures"]);
        Cli::try_parse_from(command_line).map(|cli| cli.arguments.target())
    }

    #[test]
    fn negative_targets_need_no_equal_sign() {
        assert_eq!(
            target(&["-n", "--peak", "-1"]).expect("the arguments are valid"),
            ["--peak", "-1"]
        );
        assert_eq!(
            target(&["-n", "--lufs", "-14.5"]).expect("the arguments are valid"),
            ["--lufs", "-14.5"]
        );
        assert_eq!(target(&["-n"]).expect("the arguments are valid"), ["--peak", "0"]);
        assert_eq!(target(&[]).expect("the arguments are valid"), [""; 0]);
    }

    #[test]
    fn a_target_needs_normalizing_and_excludes_the_other_one() {
        assert!(target(&["--peak", "-1"]).is_err());
        assert!(target(&["-n", "--peak", "-1", "--lufs", "-14"]).is_err());
    }
}
