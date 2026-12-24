//! Builds the libFuzzer targets of every project, replays their committed corpora, and fuzzes them for a bounded time.
//!
//! The Rust targets and the C++ harnesses that share an input layout also share their seeds and dictionaries.
//! New inputs only go to ignored directories, so the committed corpora never change.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use clap::Args;
use cli_tools_xtask::CommandSpec;

use crate::cmake;
use crate::failures::Failures;
use crate::options::AuditScope;
use crate::paths::{CppProject, Platform, slashed};
use crate::pool;
use crate::session::{Output, Session};

/// Limits that turn resource exhaustion in the Rust targets into findings.
/// The size of an input does not bound the allocations or the time of a hostile decoder within one call.
/// The allocation hook reports a single allocation of at least 128 MiB,
/// and libFuzzer samples the resident memory, which is not a hard limit of the operating system.
const RUST_LIMITS: &[&str] = &[
    "-timeout=5",
    "-malloc_limit_mb=128",
    "-rss_limit_mb=512",
    "-max_len=262145",
];
/// Keeps the detection of freed memory without letting the default quarantine of 256 MiB dominate the memory limit.
const RUST_ASAN_OPTIONS: &str = "quarantine_size_mb=64:thread_local_quarantine_size_kb=64";

/// Rust targets whose findings are always defects of this repository.
const RUST_PARSERS: &[Target] = &[
    Target::new(
        "serato_tags",
        &[
            "fuzz/corpus/serato_tags",
            "cpp/audiobatch/tests/fuzz/corpus/SeratoTagFuzzer",
        ],
        Some("cpp/audiobatch/tests/fuzz/dictionaries/SeratoTagFuzzer.dict"),
    ),
    Target::new(
        "cli_arguments",
        &[
            "fuzz/corpus/cli_arguments",
            "cpp/audiobatch/tests/fuzz/corpus/CliArgumentsFuzzer",
        ],
        Some("cpp/audiobatch/tests/fuzz/dictionaries/CliArgumentsFuzzer.dict"),
    ),
    Target::new(
        "cache_blobs",
        &["fuzz/corpus/cache_blobs"],
        Some("fuzz/dictionaries/cache_blobs.dict"),
    ),
    Target::new(
        "geob_frames",
        &["fuzz/corpus/geob_frames"],
        Some("fuzz/dictionaries/geob_frames.dict"),
    ),
    Target::new(
        "plugin_data",
        &["fuzz/corpus/plugin_data"],
        Some("fuzz/dictionaries/plugin_data.dict"),
    ),
    Target::new(
        "scan_protocol",
        &["fuzz/corpus/scan_protocol"],
        Some("fuzz/dictionaries/scan_protocol.dict"),
    ),
    Target::new(
        "module_info",
        &["fuzz/corpus/module_info"],
        Some("fuzz/dictionaries/module_info.dict"),
    ),
    Target::new(
        "aiff_chunks",
        &["fuzz/corpus/aiff_chunks"],
        Some("fuzz/dictionaries/aiff_chunks.dict"),
    ),
    Target::new("aiff_writer", &["fuzz/corpus/aiff_writer"], None),
    Target::new(
        "image_control_documents",
        &[
            "fuzz/corpus/image_control_documents",
            "crates/image-control/tests/documents",
        ],
        Some("fuzz/dictionaries/image_control_documents.dict"),
    ),
    Target::new(
        "ms_control_documents",
        &["fuzz/corpus/ms_control_documents", "crates/ms-control/tests/documents"],
        Some("fuzz/dictionaries/ms_control_documents.dict"),
    ),
    Target::new(
        "theme_preference",
        &["cpp/plugin-shared/tests/fuzz/corpus/ThemePreferenceFuzzer"],
        None,
    ),
];

/// The Rust decoder, where the third-party code can always hold new findings, so CI does not block on it.
const RUST_DECODER: &[Target] = &[Target::new(
    "decode_audio",
    &["fuzz/corpus/decode_audio"],
    Some("fuzz/dictionaries/decode_audio.dict"),
)];

/// The harnesses of the C++ application.
const CPP_HARNESSES: &[Target] = &[
    Target::new(
        "SeratoTagFuzzer",
        &["cpp/audiobatch/tests/fuzz/corpus/SeratoTagFuzzer"],
        Some("cpp/audiobatch/tests/fuzz/dictionaries/SeratoTagFuzzer.dict"),
    ),
    Target::new(
        "CliArgumentsFuzzer",
        &["cpp/audiobatch/tests/fuzz/corpus/CliArgumentsFuzzer"],
        Some("cpp/audiobatch/tests/fuzz/dictionaries/CliArgumentsFuzzer.dict"),
    ),
];

/// The harnesses of the C++ plugins, for their state codecs and their shared theme preference.
const PLUGIN_HARNESSES: &[Target] = &[
    Target::new(
        "SoundStateFuzzer",
        &["cpp/image-control/tests/fuzz/corpus/SoundStateFuzzer"],
        Some("cpp/image-control/tests/fuzz/SoundStateFuzzer.dict"),
    ),
    Target::new(
        "MSControlStateFuzzer",
        &["cpp/ms-control/tests/fuzz/corpus/MSControlStateFuzzer"],
        Some("cpp/ms-control/tests/fuzz/MSControlStateFuzzer.dict"),
    ),
    Target::new(
        "ThemePreferenceFuzzer",
        &["cpp/plugin-shared/tests/fuzz/corpus/ThemePreferenceFuzzer"],
        None,
    ),
];

/// Arguments of the fuzz subcommand.
#[derive(Args, Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent command line option"
)]
pub struct FuzzArguments {
    /// Project whose targets to fuzz: rust, cpp, or plugins-cpp
    #[arg(short = 'S', long, value_enum)]
    pub scope: AuditScope,
    /// Rust targets to build and run
    #[arg(short = 'T', long, value_enum, default_value_t)]
    pub targets: TargetSelection,
    /// Build the targets without running them
    #[arg(short = 'B', long, conflicts_with_all = ["no_build", "replay", "fuzz"])]
    pub build_only: bool,
    /// Run the targets of an earlier build
    #[arg(short = 'N', long)]
    pub no_build: bool,
    /// Only replay the committed corpora
    #[arg(short, long, conflicts_with = "fuzz")]
    pub replay: bool,
    /// Only fuzz, without replaying the committed corpora first
    #[arg(short, long)]
    pub fuzz: bool,
    /// Seconds to fuzz each target for
    #[arg(short, long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(1..))]
    pub seconds: u32,
    /// Processes that fuzz each target. Several targets run at the same time when there are cores left
    #[arg(short, long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..))]
    pub jobs: u16,
    /// Directory that keeps the new inputs of each target, instead of an ignored one in the repository
    #[arg(short = 'C', long)]
    pub corpus: Option<PathBuf>,
    /// Keep only the new inputs that add coverage
    #[arg(short, long)]
    pub minimize: bool,
}

/// One fuzz target with its seeds, whose paths are relative to the repository root.
#[derive(Clone, Copy, Debug)]
struct Target {
    /// Name of the target and its executable.
    name: &'static str,
    /// Committed corpora that it starts from.
    corpora: &'static [&'static str],
    /// Dictionary of its input format.
    dictionary: Option<&'static str>,
}

/// The built targets of one project and the directories that their runs write to.
struct Campaign {
    /// Selected targets.
    targets: Vec<Target>,
    /// Returns the executable of a target.
    executable: Box<dyn Fn(&str) -> PathBuf + Sync>,
    /// Directory for the inputs that fail and the logs.
    findings: PathBuf,
    /// Directory for the new inputs of each target.
    corpus: PathBuf,
    /// Limits that every run has, and that a replay of a finding needs.
    limits: &'static [&'static str],
}

/// The Rust targets of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum TargetSelection {
    /// Every target.
    #[default]
    All,
    /// Every target except the decoder.
    Parsers,
    /// The decoder, where third-party code can hold new findings.
    Decoder,
}

impl FuzzArguments {
    /// Returns the default choices for a project.
    pub const fn new(scope: AuditScope) -> Self {
        Self {
            scope,
            targets: TargetSelection::All,
            build_only: false,
            no_build: false,
            replay: false,
            fuzz: false,
            seconds: 60,
            jobs: 1,
            corpus: None,
            minimize: false,
        }
    }

    /// Selects only the Rust targets that this repository is responsible for, or only the decoder.
    #[must_use]
    pub const fn with_targets(mut self, targets: TargetSelection) -> Self {
        self.targets = targets;
        self
    }

    /// Builds the targets and only replays their corpora.
    #[must_use]
    pub const fn only_replaying(mut self) -> Self {
        self.replay = true;
        self
    }

    /// Fuzzes the targets of an earlier build without replaying their corpora.
    #[must_use]
    pub const fn only_fuzzing(mut self) -> Self {
        self.no_build = true;
        self.fuzz = true;
        self
    }
}

impl Target {
    /// Describes a target.
    const fn new(name: &'static str, corpora: &'static [&'static str], dictionary: Option<&'static str>) -> Self {
        Self {
            name,
            corpora,
            dictionary,
        }
    }

    /// Returns the committed corpora as absolute paths.
    fn seeds(&self, root: &Path) -> Vec<String> {
        self.corpora.iter().map(|corpus| slashed(&root.join(corpus))).collect()
    }
}

impl Campaign {
    /// Returns the command of a target with the limits and the prefix for the inputs that fail.
    fn command(&self, session: &Session<'_>, target: &Target) -> CommandSpec {
        let mut command = CommandSpec::new(slashed(&(self.executable)(target.name)), &session.project.root)
            .args(self.limits.iter().copied())
            .arg(format!(
                "-artifact_prefix={}-",
                slashed(&self.findings.join(target.name))
            ));
        if !self.limits.is_empty() {
            let inherited = std::env::var("ASAN_OPTIONS").unwrap_or_default();
            let separator = if inherited.is_empty() { "" } else { ":" };
            command = command.env("ASAN_OPTIONS", format!("{inherited}{separator}{RUST_ASAN_OPTIONS}"));
        }
        command
    }

    /// Runs every committed input once. libFuzzer writes nothing to the directories then.
    fn replay(&self, session: &Session<'_>, target: &Target) -> Result<()> {
        let command = self
            .command(session, target)
            .arg("-runs=0")
            .args(target.seeds(&session.project.root));
        self.run(session, &format!("{}-replay", target.name), &command)
    }

    /// Fuzzes one target. libFuzzer writes new inputs only to its first directory.
    /// To minimize, they first go to a temporary directory, and only those that add coverage are kept.
    fn fuzz(&self, session: &Session<'_>, target: &Target, arguments: &FuzzArguments) -> Result<()> {
        let seeds = target.seeds(&session.project.root);
        let corpus = self.corpus.join(target.name);
        let new_inputs = self.corpus.join(format!(".new-{}", target.name));
        if session.executes() {
            std::fs::create_dir_all(&corpus)?;
            if arguments.minimize {
                // An interrupted run leaves its new inputs, which the next one adds to.
                std::fs::create_dir_all(&new_inputs)?;
            }
        }
        let mut command = self.command(session, target);
        if let Some(dictionary) = target.dictionary {
            command = command.arg(format!("-dict={}", slashed(&session.project.root.join(dictionary))));
        }
        if arguments.jobs > 1 {
            // Fork mode ignores findings and keeps fuzzing unless told to stop, which would hide them.
            command = command.arg(format!("-fork={}", arguments.jobs)).args([
                "-ignore_crashes=0",
                "-ignore_timeouts=0",
                "-ignore_ooms=0",
            ]);
        }
        command = command.arg(format!("-max_total_time={}", arguments.seconds));
        if !arguments.minimize {
            command = command.arg(slashed(&corpus)).args(seeds);
            return self.run(session, &format!("{}-fuzz", target.name), &command);
        }
        command = command.args([slashed(&new_inputs), slashed(&corpus)]).args(seeds);
        let fuzzed = self.run(session, &format!("{}-fuzz", target.name), &command);
        let merge = self
            .command(session, target)
            .arg("-merge=1")
            .args([slashed(&corpus), slashed(&new_inputs)]);
        let merged = self.run(session, &format!("{}-merge", target.name), &merge);
        if session.executes() && merged.is_ok() {
            std::fs::remove_dir_all(&new_inputs)?;
        }
        fuzzed.and(merged)
    }

    /// Runs one command with its output in a log file, and explains a failure with the input that causes it.
    fn run(&self, session: &Session<'_>, name: &str, command: &CommandSpec) -> Result<()> {
        let log = self.findings.join("logs").join(format!("{name}.log"));
        let result = session.run_to_file(command, &log, Output::All);
        if !session.executes() {
            return result;
        }
        let output = std::fs::read(&log).with_context(|| format!("Failed to read {}", log.display()))?;
        let output = String::from_utf8_lossy(&output);
        if result.is_ok() && !reports_finding(&output) {
            return Ok(());
        }
        let mut message = format!("{name} failed, the full output is in {}", log.display());
        for line in output.lines().filter(|line| {
            ["ERROR", "SUMMARY", "Test unit written to"]
                .iter()
                .any(|text| line.contains(text))
        }) {
            message.push_str("\n  ");
            message.push_str(line);
        }
        if let Some(input) = failing_input(&output) {
            let replay = [&[command.program.as_str()], self.limits, &[input]].concat();
            message.push_str("\n  Replay it with: ");
            message.push_str(&replay.join(" "));
        }
        bail!(message)
    }
}

/// Builds, replays, and fuzzes the targets as the arguments select, and runs all of them even when one fails.
///
/// # Errors
///
/// Returns an error when a target does not build, or lists the runs that found something.
pub fn run(session: &Session<'_>, arguments: &FuzzArguments) -> Result<()> {
    ensure!(
        session.project.platform == Platform::MacOs,
        "The fuzz targets are only supported on macOS"
    );
    ensure!(
        arguments.targets == TargetSelection::All || arguments.scope == AuditScope::Rust,
        "--targets selects Rust targets, so it needs --scope rust"
    );
    let mut failures = Failures::default();
    let mut campaign = match arguments.scope {
        AuditScope::Rust => rust_campaign(session, arguments)?,
        AuditScope::Cpp => cpp_campaign(session, arguments, CppProject::App)?,
        AuditScope::PluginsCpp => cpp_campaign(session, arguments, CppProject::Plugins)?,
        AuditScope::PluginsRust => bail!("The Rust plugins are fuzzed with the application, in --scope rust"),
    };
    if arguments.build_only {
        return Ok(());
    }
    if let Some(corpus) = &arguments.corpus {
        campaign.corpus = std::path::absolute(corpus)?;
    }
    if session.executes() {
        for target in &campaign.targets {
            let executable = (campaign.executable)(target.name);
            ensure!(
                executable.is_file(),
                "{} is missing, run without --no-build first",
                executable.display()
            );
        }
    }
    let parallel = session.jobs / usize::from(arguments.jobs);
    if !arguments.fuzz {
        session.note("Replaying the committed corpora")?;
        let test = match arguments.scope {
            AuditScope::Cpp => {
                let directory = session.project.instrumented_build(CppProject::App, "fuzz");
                Some(cmake::tests(session, &directory, "RelWithDebInfo", &[]))
            }
            AuditScope::PluginsCpp => Some(cmake::preset(session, "ctest", "plugins-macos-fuzz")),
            AuditScope::Rust | AuditScope::PluginsRust => None,
        };
        if let Some(test) = test {
            failures.add("corpus replay", session.run(&test));
        } else {
            failures.extend(pool::every(&campaign.targets, session.jobs, |target| {
                campaign.replay(session, target)
            }));
        }
    }
    if !arguments.replay {
        session.note(&format!(
            "Fuzzing {} targets for {} seconds each, {} at a time",
            campaign.targets.len(),
            arguments.seconds,
            parallel.clamp(1, campaign.targets.len())
        ))?;
        failures.extend(pool::every(&campaign.targets, parallel, |target| {
            campaign.fuzz(session, target, arguments)
        }));
    }
    failures.finish("fuzz runs")
}

/// Builds the selected Rust targets with the nightly toolchain.
fn rust_campaign(session: &Session<'_>, arguments: &FuzzArguments) -> Result<Campaign> {
    let directory = session.project.root.join("fuzz");
    // The fuzz crate is a workspace of its own, with artifacts apart from the ones of the root workspace.
    let target_directory = directory.join("target");
    // cargo-fuzz defaults to the platform of its own executable, which differs from the host under Rosetta.
    let host = session.query(&CommandSpec::new("rustc", &directory).args(["+nightly", "--print", "host-tuple"]))?;
    let targets: Vec<Target> = match arguments.targets {
        TargetSelection::All => [RUST_PARSERS, RUST_DECODER].concat(),
        TargetSelection::Parsers => RUST_PARSERS.to_vec(),
        TargetSelection::Decoder => RUST_DECODER.to_vec(),
    };
    if !arguments.no_build {
        let build = CommandSpec::new("cargo", &directory)
            .args(["+nightly", "fuzz", "build", "--fuzz-dir", &slashed(&directory)])
            .args(["--target", &host])
            .env("CARGO_TARGET_DIR", slashed(&target_directory))
            // The native CPU flags of .cargo/config.toml would make the targets depend on the build machine.
            .env("RUSTFLAGS", "");
        if arguments.targets == TargetSelection::All {
            session.run(&build)?;
        } else {
            for target in &targets {
                session.run(&build.clone().arg(target.name))?;
            }
        }
    }
    let executables = target_directory.join(host).join("release");
    Ok(Campaign {
        targets,
        executable: Box::new(move |name| executables.join(name)),
        findings: directory.join("artifacts"),
        corpus: directory.join("scratch"),
        limits: RUST_LIMITS,
    })
}

/// Builds the harnesses of a C++ project with the libFuzzer runtime of Homebrew LLVM.
fn cpp_campaign(session: &Session<'_>, arguments: &FuzzArguments, project: CppProject) -> Result<Campaign> {
    let preset = format!("{}-macos-fuzz", project.name());
    if !arguments.no_build {
        session.run(&cmake::preset(session, "cmake", &preset))?;
        session.run(&cmake::preset_build(session, &preset))?;
    }
    let directory = session.project.instrumented_build(project, "fuzz");
    let outputs = directory.join(project.directory());
    let application = project == CppProject::App;
    Ok(Campaign {
        targets: if application { CPP_HARNESSES } else { PLUGIN_HARNESSES }.to_vec(),
        executable: Box::new(move |name| {
            if application {
                outputs.join(format!("{name}_artefacts/RelWithDebInfo/{name}"))
            } else {
                outputs.join(name)
            }
        }),
        findings: directory.join("fuzz-artifacts"),
        corpus: directory.join("fuzz-corpus"),
        limits: &[],
    })
}

/// Returns whether the output of a run that ended with success still reports a finding.
/// Fork mode exits with the raw wait status of the failed process,
/// which is truncated to eight bits and can become zero.
fn reports_finding(output: &str) -> bool {
    output.lines().any(|line| {
        line.contains("Test unit written to")
            || line
                .strip_prefix("INFO: exiting: ")
                .is_some_and(|status| status.starts_with(|digit: char| ('1'..='9').contains(&digit)))
    })
}

/// Returns the last input that a run saved for a finding.
fn failing_input(output: &str) -> Option<&str> {
    output
        .lines()
        .rev()
        .find_map(|line| line.split_once("Test unit written to "))
        .map(|(_, path)| path.trim())
}

#[cfg(test)]
mod test_targets {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use super::{CPP_HARNESSES, PLUGIN_HARNESSES, RUST_DECODER, RUST_PARSERS};

    /// Returns the repository root.
    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn every_corpus_and_dictionary_exists() {
        for target in [RUST_PARSERS, RUST_DECODER, CPP_HARNESSES, PLUGIN_HARNESSES].concat() {
            for corpus in target.corpora {
                assert!(root().join(corpus).is_dir(), "{corpus} of {}", target.name);
            }
            if let Some(dictionary) = target.dictionary {
                assert!(root().join(dictionary).is_file(), "{dictionary} of {}", target.name);
            }
        }
    }

    #[test]
    fn every_rust_target_and_dictionary_is_used() {
        let names = |directory: &str| -> BTreeSet<String> {
            std::fs::read_dir(root().join(directory))
                .expect("the directory exists")
                .map(|entry| entry.expect("the directory is readable").path())
                .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
                .collect()
        };
        let targets = [RUST_PARSERS, RUST_DECODER].concat();
        let listed: BTreeSet<_> = targets.iter().map(|target| target.name.to_owned()).collect();
        assert_eq!(names("fuzz/fuzz_targets"), listed);
        let dictionaries: BTreeSet<_> = targets
            .iter()
            .filter(|target| target.dictionary.is_some_and(|path| path.starts_with("fuzz/")))
            .map(|target| target.name.to_owned())
            .collect();
        assert_eq!(names("fuzz/dictionaries"), dictionaries);
    }
}

#[cfg(test)]
mod test_findings {
    use super::{failing_input, reports_finding};

    #[test]
    fn a_saved_input_or_a_failed_fork_is_a_finding_despite_a_successful_exit() {
        assert!(reports_finding(
            "#12 NEW\nartifact_prefix='x'; Test unit written to fuzz/artifacts/a-crash-1\n"
        ));
        assert!(reports_finding("INFO: exiting: 77 time: 1s\n"));
        assert!(!reports_finding(
            "INFO: exiting: 0 time: 60s\nDone 100 runs in 60 second(s)\n"
        ));
    }

    #[test]
    fn the_last_saved_input_is_replayed() {
        let output = "Test unit written to a-slow-unit-1\n==1== ERROR\nprefix; Test unit written to a-crash-2 \n";
        assert_eq!(failing_input(output), Some("a-crash-2"));
        assert_eq!(failing_input("Done"), None);
    }
}

#[cfg(test)]
mod test_plans {
    use std::path::PathBuf;

    use super::{AuditScope, FuzzArguments, TargetSelection, run};
    use crate::paths::{Platform, Project};
    use crate::session::Session;

    /// Plans the commands of a run on macOS, with one job so that their order is fixed.
    fn plan(arguments: &FuzzArguments) -> Vec<String> {
        let project = Project {
            root: PathBuf::from("/repo"),
            platform: Platform::MacOs,
            target: PathBuf::from("/repo/target"),
        };
        let session = Session::recording(&project, 1);
        run(&session, arguments).expect("the run is planned");
        session.recorded()
    }

    #[test]
    fn the_rust_decoder_builds_alone_and_shares_the_limits_of_the_parsers() {
        let commands = plan(&FuzzArguments::new(AuditScope::Rust).with_targets(TargetSelection::Decoder));
        assert_eq!(commands.len(), 3);
        assert!(commands[0].starts_with("CARGO_TARGET_DIR=fuzz/target RUSTFLAGS="));
        assert!(commands[0].contains("cargo +nightly fuzz build --fuzz-dir fuzz --target"));
        assert!(commands[0].ends_with(" decode_audio"));
        assert!(commands[1].contains("-timeout=5 -malloc_limit_mb=128 -rss_limit_mb=512 -max_len=262145"));
        assert!(
            commands[1].ends_with("-artifact_prefix=fuzz/artifacts/decode_audio- -runs=0 fuzz/corpus/decode_audio")
        );
        assert!(commands[2].ends_with(
            "-dict=fuzz/dictionaries/decode_audio.dict -max_total_time=60 \
             fuzz/scratch/decode_audio fuzz/corpus/decode_audio"
        ));
    }

    #[test]
    fn minimizing_merges_the_new_inputs_into_the_kept_corpus() {
        let mut arguments = FuzzArguments::new(AuditScope::Cpp).only_fuzzing();
        arguments.minimize = true;
        arguments.jobs = 4;
        let commands = plan(&arguments);
        assert_eq!(commands.len(), 4);
        assert!(
            commands[0].starts_with("build/app-fuzz/audiobatch/SeratoTagFuzzer_artefacts/RelWithDebInfo/SeratoTag")
        );
        assert!(commands[0].contains("-fork=4 -ignore_crashes=0 -ignore_timeouts=0 -ignore_ooms=0"));
        assert!(commands[0].ends_with(
            "build/app-fuzz/fuzz-corpus/.new-SeratoTagFuzzer build/app-fuzz/fuzz-corpus/SeratoTagFuzzer \
             cpp/audiobatch/tests/fuzz/corpus/SeratoTagFuzzer"
        ));
        assert!(commands[1].ends_with(
            "-merge=1 build/app-fuzz/fuzz-corpus/SeratoTagFuzzer build/app-fuzz/fuzz-corpus/.new-SeratoTagFuzzer"
        ));
    }

    #[test]
    fn the_plugin_harnesses_replay_through_ctest() {
        let commands = plan(&FuzzArguments::new(AuditScope::PluginsCpp).only_replaying());
        assert!(commands[0].ends_with("cmake --preset plugins-macos-fuzz"));
        assert!(commands[1].contains("cmake --build --preset plugins-macos-fuzz --parallel"));
        assert!(commands[2].ends_with("ctest --preset plugins-macos-fuzz"));
        assert_eq!(commands.len(), 3);
    }
}
