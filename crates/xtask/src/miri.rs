//! Interprets the unsafe code of the Rust projects with Miri, on the nightly toolchain.
//!
//! Stacked Borrows, leak detection, and the checks at the end of a thread stay enabled except where a step says why not.

use anyhow::Result;
use cli_tools_xtask::CommandSpec;

use crate::failures::Failures;
use crate::options::Options;
use crate::session::Session;

/// Selects the tests that start the UI thread of vst3-host, which lives as long as its process.
/// These are all instance tests, four processor tests, three dispatcher tests, and the test of `UiBound`.
const UI_THREAD_TESTS: &str = concat!(
    "test(/^instance::/) | test(/^processor::test_in_place_processing::(",
    "failed_processing_restores_owned_bus_descriptions|in_place_matches_buffered_gain_delay_and_echo|",
    "invalid_buffers_are_rejected_without_touching_audio|short_blocks_preserve_suffixes_and_owned_buffers)$/)",
    " | test(/^ui_bound::/) | test(/^thread::test_dispatcher::(",
    "another_thread_cannot_register_as_the_ui_thread|call_returns_the_result_from_the_ui_thread|",
    "post_runs_jobs_in_order)$/)"
);
/// Selects the tests of the playback callbacks that need no audio device.
const CALLBACK_TESTS: &str =
    "test(/^callback_access::/) | test(/^callback_lifecycle_tests::/) | test(/^callback_transport_tests::/)";
/// Selects the readers of the cache blobs.
/// The rest of the core decodes audio files, uses `SQLite`, or runs minutes of DSP, which Miri cannot do in time.
const CACHE_TESTS: &str = "(kind(lib) & (test(/^overload::/) | test(/^waveform::/))) \
                           | (binary(spectrogram) & test(/^test_codec::/))";
/// Allows allocations that live until the process ends, for the tests whose UI thread still runs then.
/// The checks of pointers and aliasing stay as strict.
const IGNORE_LEAKS: &str = "-Zmiri-ignore-leaks";

/// Runs the tests of the hosts, the test plugins, and the parsers of the application that Miri can interpret.
/// Every step runs, even after another one failed.
///
/// # Errors
///
/// Returns an error that lists the steps with a failed test or undefined behavior.
pub fn applications(session: &Session<'_>, _options: Options) -> Result<()> {
    let mut failures = Failures::default();
    let mut step = |name: &str, flags: &str, arguments: &[&str]| {
        let mut command = CommandSpec::new("cargo", &session.project.root)
            .args(["+nightly", "miri", "nextest", "run", "--no-fail-fast"])
            .args(arguments.iter().copied())
            // Miri interprets the code, so the native CPU flags of .cargo/config.toml do not apply.
            .env("RUSTFLAGS", "");
        if !flags.is_empty() {
            command = command.env("MIRIFLAGS", miri_flags(flags));
        }
        failures.add(name, session.run(&command));
    };
    let host = ["-p", "vst3-host", "-p", "plugin-host-core", "--lib"];
    let without_ui_thread = format!("not ({UI_THREAD_TESTS})");
    step(
        "Host objects",
        "",
        &[&host[..], &["-p", "audiobatch-test-plugin", "-E", &without_ui_thread]].concat(),
    );
    step(
        "VST3 UI thread",
        IGNORE_LEAKS,
        &[&host[..], &["-E", UI_THREAD_TESTS]].concat(),
    );
    // The tests that load a native module are ignored under Miri.
    // The others rely on the pointer provenance fixes in the pinned clack fork.
    step(
        "CLAP plugin contracts",
        "",
        &["-p", "audiobatch-test-clap-plugin", "--test", "contracts"],
    );
    step(
        "CLAP host contracts",
        IGNORE_LEAKS,
        &["-p", "clap-host", "--test", "contracts", "--test", "request_delivery"],
    );
    step(
        "Callback admission and retirement",
        "",
        &["-p", "audiobatch-playback", "--lib", "-E", CALLBACK_TESTS],
    );
    step(
        "Cache blob readers",
        "",
        &[
            "-p",
            "audiobatch-core",
            "--lib",
            "--test",
            "spectrogram",
            "-E",
            CACHE_TESTS,
        ],
    );
    failures.finish("Miri steps")
}

/// Runs the plugin tests that Miri can interpret, with the nightly toolchain.
///
/// # Errors
///
/// Returns an error when a test fails or has undefined behavior.
pub fn plugins(session: &Session<'_>, _options: Options) -> Result<()> {
    let framework = [
        "-p",
        "plugin-shared-framework",
        "--no-default-features",
        "--features",
        "au,clap,test-support",
        "--lib",
        "--",
    ];
    let miri = |flags: &str, arguments: &[&str]| {
        let mut command = CommandSpec::new("cargo", &session.project.root)
            .args(["+nightly", "miri", "test"])
            .args(arguments.iter().copied());
        if !flags.is_empty() {
            command = command.env("MIRIFLAGS", miri_flags(flags));
        }
        session.run(&command)
    };
    let contracts = ["--test", "parameters", "--test", "controller_contracts"];
    miri(
        "",
        &[
            &["-p", "image-control-plugin-rs", "--no-default-features"],
            &contracts[..],
        ]
        .concat(),
    )?;
    for package in ["image-control-plugin-rs", "ms-control-plugin-rs"] {
        miri(
            "",
            &["-p", package, "--no-default-features", "--lib", "--", "params::tests"],
        )?;
    }
    // The callback admission, parameters, state, and VST3 and AU adapters of both plugins, with a small test plugin.
    // The property tests look up the working directory, which Miri isolates by default.
    // The preset library works on real files, which its native tests cover.
    miri(
        "-Zmiri-disable-isolation",
        &[&framework[..], &["--skip", "presets", "--skip", "clap_adapter"]].concat(),
    )?;
    // The CLAP wrapper reaches its host data through pointers that only Tree Borrows accepts.
    miri("-Zmiri-tree-borrows", &[&framework[..], &["clap_adapter"]].concat())?;
    // Full partitioned FIR preparation is covered natively, not interpreted for minutes under Miri.
    miri(
        "",
        &[
            "-p",
            "image-control-dsp",
            "--lib",
            "--",
            "test_processing::malformed_controls_and_rate_are_rejected",
        ],
    )
}

/// Returns the flags for Miri after the ones of the environment.
fn miri_flags(flags: &str) -> String {
    let inherited = std::env::var("MIRIFLAGS").unwrap_or_default();
    format!("{inherited} {flags}").trim().to_owned()
}
