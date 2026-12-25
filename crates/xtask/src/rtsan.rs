//! Checks the realtime callbacks of the Rust projects with `RealtimeSanitizer`, on macOS with nightly Rust.
//!
//! Every case runs in its own process through `tests/realtime_sanitizer.py`.
//! Detector controls must report a violation, clean cases must report none,
//! and `BLOCKED` audits of known dependency findings are never a clean result.
//! The checks detect the unsafe calls that a case makes, and do not establish audio deadlines.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::CommandSpec;

use crate::bundle::{self, BuildContext, FormatSelection, PluginFormat};
use crate::cargo;
use crate::failures::Failures;
use crate::options::BuildType;
use crate::paths::{Platform, Project, slashed};
use crate::session::{Output, Session};

/// Selects the nightly toolchain when the default one does not match the LLVM of Homebrew.
const TOOLCHAIN_VARIABLE: &str = "AUDIOBATCH_RTSAN_TOOLCHAIN";
/// Selects a clang with the same LLVM version as the nightly toolchain, instead of the one of Homebrew.
const CLANG_VARIABLE: &str = "AUDIOBATCH_RTSAN_CLANG";
/// Selects another build of the test plugin.
const TEST_PLUGIN_VARIABLE: &str = "AUDIOBATCH_TEST_VST3";
/// Environment variables that would change what the sanitizer or the compiler does.
const REMOVED_VARIABLES: [&str; 3] = ["RUSTFLAGS", "RTSAN_OPTIONS", "DYLD_INSERT_LIBRARIES"];

/// The cases of the playback renderer and stream errors that must be clean, with the detector controls.
const PLAYBACK_CASES: [Case; 27] = [
    Case::clean("realtime_tests::clean_control"),
    Case::control(
        "realtime_tests::rust_allocation_control",
        "malloc",
        "rust_allocation_region",
    ),
    Case::control("realtime_tests::rust_free_control", "free", "rust_free_region"),
    Case::control(
        "realtime_tests::native_allocation_control",
        "malloc",
        "native_allocation_region",
    ),
    Case::control("realtime_tests::mutex_control", "pthread_mutex_lock", "mutex_region"),
    Case::control(
        "realtime_tests::nested_allocation_control",
        "malloc",
        "nested_allocation_region",
    ),
    Case::clean("realtime_tests::nested_scope_cleanup"),
    Case::clean("realtime_tests::unwind_outside_scope_cleanup"),
    Case::control("realtime_tests::unwind_scope_baseline", "malloc", "unwind_region"),
    Case::clean("output::insert::test_insert_playback::rtsan_full_callback_contended_silence"),
    Case::clean("output::insert::test_insert_playback::rtsan_renderer_retirement_and_tail_storage"),
    Case::clean("output::test_output_renderer::paused_output_is_silent"),
    Case::clean("output::test_output_renderer::stale_frames_are_skipped_and_the_insert_gain_is_left_to_the_insert"),
    Case::clean("output::test_output_renderer::end_of_file_stops_playback"),
    Case::clean("output::test_output_renderer::empty_buffer_before_the_end_counts_an_underrun"),
    Case::clean("output::insert::test_insert_playback::compensation_discards_exactly_the_latency"),
    Case::clean("output::insert::test_insert_playback::a_pause_fades_out_and_a_resume_preserves_unheard_input"),
    Case::clean("output::insert::test_insert_playback::the_end_drains_the_latency_and_the_tail"),
    Case::clean("output::insert::test_insert_playback::non_finite_output_stops_playback"),
    Case::clean("output::insert::test_insert_playback::a_seek_cancels_unheard_pre_roll_and_resets_at_the_target"),
    Case::clean(
        "output::insert::test_insert_playback::a_full_retire_queue_stalls_changes_until_control_thread_collection",
    ),
    Case::clean("output::insert::test_insert_playback::blocked_changes_preserve_the_active_inserts_tail"),
    Case::clean("output::insert::test_insert_playback::rtsan_full_callback_clean_all_formats"),
    Case::clean("output::insert::test_insert_playback::rtsan_full_callback_silence_all_formats"),
    Case::clean("output::insert::test_insert_playback::rtsan_full_callback_idle_and_retired_silence"),
    Case::clean("stream_errors::test_realtime::rtsan_owned_success_is_clean"),
    Case::clean("stream_errors::test_realtime::rtsan_borrowed_ignored_is_clean"),
];
/// The cases of the VST3 host.
const HOST_CASES: [Case; 1] = [Case::clean(
    "processor::test_in_place_processing::rtsan_gain_owned_and_borrowed_automation_reset",
)];
/// The cases of the preview chain with the built-in gain and the deterministic in-process CLAP.
/// They say nothing about arbitrary plugins.
const PREVIEW_CASES: [Case; 5] = [
    Case::clean("preview_gain_first_automation"),
    Case::clean("preview_gain_reset"),
    Case::clean("preview_clap_cold_automation"),
    Case::clean("preview_clap_reset"),
    Case::clean("preview_clap_retirement"),
];
/// The disposal of owned stream errors, whose allocation belongs to cpal.
const BLOCKED_ERROR_CASES: [&str; 3] = [
    "stream_errors::test_realtime::rtsan_owned_ignored_is_blocked",
    "stream_errors::test_realtime::rtsan_owned_full_is_blocked",
    "stream_errors::test_realtime::rtsan_owned_disconnected_is_blocked",
];
/// The stack of the disposal, with the owner of the released memory.
const ERROR_STACK: &str =
    r"(?s)function `free`.*(?:alloc::string::String|cpal::error::Error|cpal::Error).*StreamErrors.*report";
/// The preview cases that load the test plugin, whose JUCE wrapper allocates and locks.
const BLOCKED_NATIVE_CASES: [&str; 2] = ["preview_native_first_automation", "preview_native_reset"];
/// Pairs each native call with its observed owner, and never accepts another JUCE method as an interchangeable stack.
/// Release inline frames fold the thread-local access of `setValueAndNotifyIfChanged` into `processParameterChanges`.
const NATIVE_STACK: &str = concat!(
    r"(?s)(?:function `calloc`.*libdyld\.dylib.*",
    r"juce::JuceVST3Component::processParameterChanges\(Steinberg::Vst::IParameterChanges&\)",
    r"|function `pthread_mutex_lock`.*juce::CriticalSection::enter\(\) const.*",
    r"juce::JuceVST3Component::processAudio<float>\(Steinberg::Vst::ProcessData&\)",
    r"|function `pthread_mutex_unlock`.*juce::CriticalSection::exit\(\) const.*",
    r"juce::JuceVST3Component::processAudio<float>\(Steinberg::Vst::ProcessData&\))"
);
/// The clean cases of the packaged VST3.
const VST3_CASES: [&str; 4] = [
    "native-cold-automation",
    "native-reset",
    "native-state-interaction",
    "native-editor-lifecycle",
];
/// The clean cases of the packaged CLAP.
const CLAP_CASES: [&str; 3] = ["clap-cold-automation", "clap-reset", "clap-state-interaction"];
/// The clean cases of the Audio Unit.
const AUDIO_UNIT_CASES: [&str; 4] = [
    "au-cold-automation",
    "au-reset",
    "au-state-interaction",
    "au-schedule-burst",
];
/// The clean callback tests of `MS Control RS`, which has no packaged hosts.
/// They call the block core that every format shares and the VST3 processing call in process.
const MS_CONTROL_CASES: [&str; 4] = [
    "neutral_and_active_blocks_leave_the_heap_alone",
    "every_transition_leaves_the_heap_alone",
    "a_drained_and_a_full_scope_queue_leave_the_heap_alone",
    "vst3_automation_leaves_the_heap_alone_and_reports_latency_elsewhere",
];

/// One test function that runs in its own process.
#[derive(Clone, Copy, Debug)]
struct Case {
    /// Full name of the test.
    name: &'static str,
    /// The intercepted call and a pattern of its stack, for a control that proves the detector works.
    control: Option<(&'static str, &'static str)>,
}

/// A nightly toolchain with the matching LLVM tools and an artifact directory.
struct Toolchain<'a> {
    /// The run that starts the commands.
    session: &'a Session<'a>,
    /// Name of the Rust toolchain.
    rust: String,
    /// Target triple of this machine.
    host: String,
    /// Clang with the same LLVM version.
    clang: PathBuf,
    /// The sanitizer runtime of clang.
    runtime: PathBuf,
    /// Cargo's artifact directory for this instrumentation.
    target: PathBuf,
    /// Directory of the reports.
    artifacts: PathBuf,
}

/// A package and the program that loads it for the callback cases.
struct HostedPackage {
    /// The instrumented plugin package.
    bundle: PathBuf,
    /// The callback host.
    executable: PathBuf,
}

impl Case {
    /// Returns a case that must not report anything.
    const fn clean(name: &'static str) -> Self {
        Self { name, control: None }
    }

    /// Returns a case that must report a call.
    const fn control(name: &'static str, call: &'static str, stack: &'static str) -> Self {
        Self {
            name,
            control: Some((call, stack)),
        }
    }
}

impl<'a> Toolchain<'a> {
    /// Finds the nightly toolchain and a clang with the same LLVM version, and records both with the reports.
    /// `target` names the artifact directory in Cargo's one, and `name` the reports of this run.
    fn find(session: &'a Session<'a>, target: &str, name: &str) -> Result<Self> {
        let project = session.project;
        ensure!(
            project.platform == Platform::MacOs,
            "The Rust RealtimeSanitizer checks need macOS"
        );
        let rust = std::env::var(TOOLCHAIN_VARIABLE).unwrap_or_else(|_| "nightly".to_owned());
        let command = |program: &str| CommandSpec::new(program, &project.root);
        let version = session
            .query(&command("rustc").args([&format!("+{rust}"), "--version", "--verbose"]))
            .with_context(|| format!("The toolchain {rust} is not installed"))?;
        let clang = match std::env::var(CLANG_VARIABLE) {
            Ok(clang) => PathBuf::from(clang),
            Err(_) => Path::new(&session.query(&command("brew").args(["--prefix", "llvm"]))?).join("bin/clang"),
        };
        let clang_command = || CommandSpec::new(slashed(&clang), &project.root);
        let clang_version = session.query(&clang_command().arg("--version"))?;
        let runtime = PathBuf::from(
            session.query(&clang_command().arg("--print-file-name=libclang_rt.rtsan_osx_dynamic.dylib"))?,
        );
        let mut host = "aarch64-apple-darwin".to_owned();
        if session.executes() {
            ensure!(
                version.contains("nightly"),
                "RealtimeSanitizer needs a nightly toolchain"
            );
            field(&version, "host: ")
                .context("rustc reports no host")?
                .clone_into(&mut host);
            let llvm = field(&version, "LLVM version: ").context("rustc reports no LLVM version")?;
            // The interface of the runtime is stable within a minor release,
            // so patch releases of nightly Rust and Homebrew can differ.
            ensure!(
                same_minor_version(llvm, &clang_version),
                "Rust LLVM {llvm} and {} must have the same major and minor version",
                clang.display()
            );
            ensure!(
                runtime.is_file(),
                "clang has no RealtimeSanitizer runtime: {}",
                runtime.display()
            );
            ensure!(
                clang.with_file_name("llvm-symbolizer").is_file(),
                "There is no llvm-symbolizer beside {}",
                clang.display()
            );
        }
        let target = project.target.join(target);
        let artifacts = target.join("artifacts").join(name);
        if session.executes() {
            std::fs::create_dir_all(&artifacts)?;
            let versions = format!(
                "{version}\n{clang_version}\nRuntime: {}\nTarget: {host}\n",
                runtime.display()
            );
            std::fs::write(artifacts.join("versions.txt"), &versions)?;
            session.note(&versions)?;
        }
        Ok(Self {
            session,
            rust,
            host,
            clang,
            runtime,
            target,
            artifacts,
        })
    }

    /// Returns a cargo command that instruments the code of this machine.
    /// The explicit target keeps the instrumentation out of build scripts and procedural macros.
    fn cargo(&self, subcommand: &str) -> CommandSpec {
        // Rust passes -nodefaultlibs, so the single matching runtime is linked explicitly.
        // It also intercepts the calls of plugins without instrumentation.
        let directory = self.runtime.parent().unwrap_or(&self.runtime);
        let flags = [
            "--cfg".to_owned(),
            "audiobatch_rtsan".to_owned(),
            "-Zsanitizer=realtime".to_owned(),
            "-Zexternal-clangrt".to_owned(),
            "-Cdebuginfo=2".to_owned(),
            "-Cforce-frame-pointers=yes".to_owned(),
            format!("-Clinker={}", self.clang.display()),
            format!("-Clink-arg={}", self.runtime.display()),
            format!("-Clink-arg=-Wl,-rpath,{}", directory.display()),
        ];
        let command = CommandSpec::new("cargo", &self.session.project.root)
            .args([&format!("+{}", self.rust), subcommand, "--locked"])
            .args(["--target", &self.host])
            .env("CARGO_TARGET_DIR", slashed(&self.target))
            .env("CARGO_BUILD_JOBS", self.session.jobs.to_string())
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
            .env("MACOSX_DEPLOYMENT_TARGET", "15.0");
        Self::clean_environment(command)
    }

    /// Builds with a command and returns the executables of the named targets in their order.
    /// `tests` accepts only test executables, since a library has the same name without being one.
    fn build(&self, command: CommandSpec, log: &str, names: &[&str], tests: bool) -> Result<Vec<PathBuf>> {
        let path = self.artifacts.join(format!("{log}.jsonl"));
        let command = command.arg("--message-format=json-render-diagnostics");
        self.session.run_to_file(&command, &path, Output::Standard)?;
        if !self.session.executes() {
            return Ok(names.iter().map(PathBuf::from).collect());
        }
        let messages = std::fs::read_to_string(&path)?;
        names
            .iter()
            .map(|name| {
                cargo::executable(&messages, name, tests)
                    .with_context(|| format!("Cargo did not produce the executable of {name}"))
            })
            .collect()
    }

    /// Requires that an executable loads exactly one sanitizer runtime.
    fn check_runtime(&self, executable: &Path) -> Result<()> {
        let links = self
            .session
            .query(&CommandSpec::new("otool", &self.session.project.root).args(["-L", &slashed(executable)]))?;
        self.session.note(&links)?;
        let runtimes = links
            .lines()
            .filter(|line| line.contains("libclang_rt") && line.contains("rtsan"))
            .count();
        ensure!(
            !self.session.executes() || runtimes == 1,
            "{} loads {runtimes} RealtimeSanitizer runtimes instead of one",
            executable.display()
        );
        Ok(())
    }

    /// Returns the command that runs one case in its own process.
    fn runner(&self, executable: &Path, case: &str, timeout: &str) -> CommandSpec {
        let command = CommandSpec::new("uv", &self.session.project.root)
            .args(["run", "--script", "tests/realtime_sanitizer.py"])
            .args(["--executable", &slashed(executable), "--case", case])
            .args(["--artifacts", &slashed(&self.artifacts), "--timeout", timeout])
            .env(
                "RTSAN_SYMBOLIZER_PATH",
                slashed(&self.clang.with_file_name("llvm-symbolizer")),
            )
            .env("AUDIOBATCH_RTSAN_RUNTIME", slashed(&self.runtime))
            .env(TEST_PLUGIN_VARIABLE, slashed(&self.test_plugin()));
        Self::clean_environment(command)
    }

    /// Runs one test function of a test executable, which must pass unless the options expect a control to end it.
    fn test_case(&self, executable: &Path, name: &str, options: Vec<String>, outputs: &[&str]) -> Result<()> {
        let mut command = self
            .runner(executable, &format!("rust-{}", name.replace("::", ".")), "30")
            // These arguments select the test, and the name of the case only labels the report.
            .arg("--argument=--exact")
            .arg(format!("--argument={name}"))
            .args(["--argument=--nocapture", "--argument=--test-threads=1"]);
        if !options.iter().any(|option| option == "--control") {
            command = command
                .arg("--require-output")
                .arg(format!(r"^test {name} \.\.\. (?:[^\n]*\n)*?ok$"))
                .arg("--require-output")
                .arg(r"^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; [0-9]+ filtered out;");
        }
        for output in outputs {
            command = command.args(["--require-output", output]);
        }
        self.session.run(&command.args(options))
    }

    /// Runs the audits of the known findings, which must stay exactly these.
    fn blocked_cases(&self, playback: &Path, preview: &Path, failures: &mut Failures) {
        let owned = |options: &[&str]| options.iter().map(|&option| option.to_owned()).collect::<Vec<_>>();
        // These audit the complete disposal of owned errors, not the normal callback.
        for name in BLOCKED_ERROR_CASES {
            let options = owned(&["--diagnostic", "--expect", "free", "--stack", ERROR_STACK]);
            failures.add(name, self.test_case(playback, name, options, &[]));
        }
        let plugin = self.test_plugin();
        if self.session.executes() && !plugin.is_dir() {
            failures.add(
                "test plugin",
                Err(anyhow::anyhow!(
                    "{} is missing. Build it with: cargo xtask build-test-plugin",
                    plugin.display()
                )),
            );
            return;
        }
        let loaded = ["before-plugin", "after-plugin", "after-processing"]
            .map(|phase| format!("AUDIOBATCH_RTSAN_RUNTIME_LOADED phase={phase} count=1"));
        let [before, after, processed] = loaded.each_ref().map(String::as_str);
        let identity = "preview_native_loaded_runtime_identity";
        failures.add(
            identity,
            self.test_case(preview, identity, Vec::new(), &[before, after]),
        );
        for name in BLOCKED_NATIVE_CASES {
            let mut options = owned(&[
                "--diagnostic",
                "--stack",
                NATIVE_STACK,
                "--stack",
                "PreviewChain.*process",
            ]);
            for call in ["calloc", "pthread_mutex_lock", "pthread_mutex_unlock"] {
                options.extend(owned(&["--expect", call]));
            }
            failures.add(
                name,
                self.test_case(preview, name, options, &[before, after, processed]),
            );
        }
    }

    /// Runs the controls and the clean cases of a packaged format.
    fn packaged_cases(&self, name: &str, format: PluginFormat, bundle: &Path, executable: &Path) -> Result<()> {
        let (cases, allocation) = match format {
            PluginFormat::Vst3 => (&VST3_CASES[..], "rust_allocation_region"),
            PluginFormat::Clap => (&CLAP_CASES[..], "rust_allocation_region"),
            PluginFormat::AudioUnit => (&AUDIO_UNIT_CASES[..], "allocation_region"),
        };
        if format == PluginFormat::AudioUnit && self.session.executes() {
            // A host without the instrumented scenarios cannot produce realtime evidence for the Audio Unit.
            let help = self
                .session
                .query(&CommandSpec::new(slashed(executable), &self.session.project.root).arg("--help"))?;
            for case in cases
                .iter()
                .chain(&["clean-control", "allocation-control", "mutex-control"])
            {
                ensure!(help.contains(case), "The Audio Unit host has no realtime case {case}");
            }
        }
        let mut failures = Failures::default();
        let mut run = |case: &str, options: &[&str]| {
            let command = self
                .runner(executable, &format!("own-{name}-{case}"), "45")
                .args(["--argument=--case".to_owned(), format!("--argument={case}")])
                .args([
                    "--argument=--bundle".to_owned(),
                    format!("--argument={}", slashed(bundle)),
                ])
                .args(options.iter().copied())
                // The host accepts only packages in the artifact directory that it is told about.
                .env("CARGO_TARGET_DIR", slashed(&self.target));
            failures.add(case, self.session.run(&command));
        };
        run("clean-control", &["--require-output", "CASE_OK clean-control"]);
        run(
            "allocation-control",
            &["--control", "--expect", "malloc", "--stack", allocation],
        );
        run(
            "mutex-control",
            &["--control", "--expect", "pthread_mutex_lock", "--stack", "mutex_region"],
        );
        for case in cases {
            run(case, &["--require-output", &format!("CASE_OK {case}")]);
        }
        failures.finish("realtime cases")
    }

    /// Builds the Audio Unit and its callback host with the same compiler, runtime, and instrumentation as the library.
    fn build_audio_unit(&self) -> Result<HostedPackage> {
        let project = Project {
            target: self.target.join(&self.host),
            ..self.session.project.clone()
        };
        let context = BuildContext::new(&project, bundle::IMAGE_CONTROL, BuildType::Release)?;
        let directory = context.audio_unit_build().context("Audio Units need macOS")?;
        let build = slashed(&directory);
        let clang = slashed(&self.clang);
        let clang_cpp = format!("{clang}++");
        let flags = "-fsanitize=realtime -g -fno-omit-frame-pointer";
        let runtime = slashed(self.runtime.parent().unwrap_or(&self.runtime));
        let mut configure = context
            .audio_unit_configuration()
            .args(["-G", "Unix Makefiles"])
            .arg(format!("-DCMAKE_BUILD_RPATH={runtime}"))
            .arg("-DIMAGE_CONTROL_AU_RTSAN=ON");
        for (language, compiler) in [
            ("C", &clang),
            ("CXX", &clang_cpp),
            ("OBJC", &clang),
            ("OBJCXX", &clang_cpp),
        ] {
            configure = configure
                .arg(format!("-DCMAKE_{language}_COMPILER={compiler}"))
                .arg(format!("-DCMAKE_{language}_FLAGS={flags}"));
        }
        self.session.run(&configure)?;
        self.session.run(
            &CommandSpec::new("cmake", &self.session.project.root)
                .args([
                    "--build",
                    &build,
                    "--config",
                    "Release",
                    "--target",
                    "ImageControlRSAURealtime",
                ])
                .args(["--parallel", &self.session.jobs.to_string()]),
        )?;
        Ok(HostedPackage {
            bundle: directory.join("ImageControl RS.component"),
            executable: directory.join("ImageControlRSAURealtime"),
        })
    }

    /// Returns the test plugin, which the environment can replace.
    fn test_plugin(&self) -> PathBuf {
        std::env::var_os(TEST_PLUGIN_VARIABLE).map_or_else(|| self.session.project.test_plugin(), PathBuf::from)
    }

    /// Removes the variables that would change the instrumentation.
    fn clean_environment(command: CommandSpec) -> CommandSpec {
        REMOVED_VARIABLES.into_iter().fold(command, CommandSpec::env_remove)
    }
}

/// Runs the callbacks of the application, which must be clean.
/// The diagnostic run adds the known findings in dependencies and in the JUCE wrapper of the test plugin.
///
/// # Errors
///
/// Returns an error when the toolchain does not match, the build fails, or a case has an unexpected result.
pub fn application(session: &Session<'_>, diagnostic: bool) -> Result<()> {
    let name = if diagnostic { "diagnostic" } else { "first-party" };
    let toolchain = Toolchain::find(session, "rtsan", name)?;
    let mut build = toolchain.cargo("test");
    build = build.args(["--no-run", "-p", "audiobatch-playback", "-p", "vst3-host"]);
    build = build.args(["-p", "audiobatch-plugins", "--lib", "--test", "realtime"]);
    let executables = toolchain.build(build, "build", &["audiobatch_playback", "vst3_host", "realtime"], true)?;
    let [playback, host, preview] = executables.as_slice() else {
        anyhow::bail!("Cargo did not produce the requested test executables");
    };
    let mut failures = Failures::default();
    for executable in [playback, host, preview] {
        failures.add("runtime", toolchain.check_runtime(executable));
    }
    for (executable, cases) in [
        (playback, &PLAYBACK_CASES[..]),
        (host, &HOST_CASES),
        (preview, &PREVIEW_CASES),
    ] {
        for case in cases {
            let options = case.control.map_or_else(Vec::new, |(call, stack)| {
                ["--control", "--expect", call, "--stack", stack]
                    .map(str::to_owned)
                    .to_vec()
            });
            failures.add(case.name, toolchain.test_case(executable, case.name, options, &[]));
        }
    }
    if diagnostic {
        toolchain.blocked_cases(playback, preview, &mut failures);
        session.summarize("BLOCKED reports are known dependency findings, not clean callbacks");
    }
    failures.finish("realtime cases")
}

/// Audits one packaged format of `ImageControl RS` with an instrumented build and its own callback host.
///
/// # Errors
///
/// Returns an error when the toolchain does not match, a build fails, or a case has an unexpected result.
pub fn image_control(session: &Session<'_>, format: FormatSelection) -> Result<()> {
    let (name, format) = match format {
        FormatSelection::All | FormatSelection::Vst3 => ("vst3", PluginFormat::Vst3),
        FormatSelection::Clap => ("clap", PluginFormat::Clap),
        FormatSelection::Au => ("au", PluginFormat::AudioUnit),
    };
    let toolchain = Toolchain::find(session, "rtsan-own", name)?;
    let library = toolchain
        .cargo("build")
        .args(["--release", "-p", bundle::IMAGE_CONTROL.package, "--lib"]);
    toolchain.build(library, "plugin-build", &[], false)?;

    let HostedPackage { bundle, executable } = if format == PluginFormat::AudioUnit {
        toolchain.build_audio_unit()?
    } else {
        // The bundler only copies the instrumented artifacts. It never loads them.
        let project = Project {
            target: toolchain.target.join(&toolchain.host),
            ..session.project.clone()
        };
        let context = BuildContext::new(&project, bundle::IMAGE_CONTROL, BuildType::Release)?;
        let selection = if format == PluginFormat::Clap {
            FormatSelection::Clap
        } else {
            FormatSelection::Vst3
        };
        bundle::run(session, &context, selection, true)?;
        let example = if format == PluginFormat::Clap {
            "clap_host"
        } else {
            "realtime_host"
        };
        let host = toolchain
            .cargo("build")
            .args(["-p", bundle::IMAGE_CONTROL.package, "--example", example]);
        let executable = toolchain.build(host, "host-build", &[example], false)?;
        let executable = executable
            .into_iter()
            .next()
            .context("Cargo did not produce the callback host")?;
        HostedPackage {
            bundle: context.bundle(format),
            executable,
        }
    };
    ensure!(
        !session.executes() || bundle.join("Contents").is_dir(),
        "The instrumented package is missing: {}",
        bundle.display()
    );
    toolchain.packaged_cases(name, format, &bundle, &executable)
}

/// Audits the callback tests of `MS Control RS`.
///
/// # Errors
///
/// Returns an error when the toolchain does not match, the build fails, or a case has an unexpected result.
pub fn ms_control(session: &Session<'_>) -> Result<()> {
    let toolchain = Toolchain::find(session, "rtsan-ms-control", "callbacks")?;
    let tests = toolchain.cargo("test").args([
        "--no-run",
        "--release",
        "-p",
        "ms-control-plugin-rs",
        "--test",
        "realtime",
    ]);
    let executables = toolchain.build(tests, "realtime-build", &["realtime"], false)?;
    let executable = executables
        .first()
        .context("Cargo did not produce the callback tests")?;
    let mut failures = Failures::default();
    let run = |case: &str, options: &[&str]| {
        session.run(
            &toolchain
                .runner(executable, case, "120")
                .args(["--argument=--exact", "--argument=--nocapture"])
                .args(options.iter().copied()),
        )
    };
    // The control is an ignored test, because the sanitizer ends its process.
    let control = ["--argument=--ignored", "--argument=allocation_control", "--control"];
    let expected = ["--expect", "malloc", "--stack", "allocation_region"];
    failures.add(
        "allocation_control",
        run("ms-control-allocation-control", &[&control[..], &expected].concat()),
    );
    for name in MS_CONTROL_CASES {
        let argument = format!("--argument={name}");
        let case = format!("ms-control-{}", name.replace('_', "-"));
        let options = [argument.as_str(), "--require-output", r"test result: ok\. 1 passed"];
        failures.add(name, run(&case, &options));
    }
    failures.finish("realtime cases")
}

/// Returns the rest of the line that starts with a label.
fn field<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    text.lines().find_map(|line| line.strip_prefix(label)).map(str::trim)
}

/// Returns whether a Rust LLVM version and the version output of clang agree on the major and minor version.
fn same_minor_version(llvm: &str, clang: &str) -> bool {
    let minor = |version: &str| {
        let mut parts = version.split('.').map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u32>().ok()
        });
        Some((parts.next()??, parts.next()??))
    };
    let clang = clang
        .split_once("clang version ")
        .and_then(|(_, version)| minor(version));
    clang.is_some() && clang == minor(llvm)
}
