//! The builtins of `xtask.toml` that only run commands, by the name the task file refers to them by.

use anyhow::Result;

use crate::bundle::FormatSelection;
use crate::clang_tidy::{self, Databases};
use crate::coverage::{self, CoverageArguments};
use crate::fuzz::{self, FuzzArguments, TargetSelection};
use crate::options::AuditScope;
use crate::options::BuildType::{Debug, Release};
use crate::options::Options;
use crate::parity::{self, Input, ParityArguments, Target};
use crate::sanitize::{self, Sanitizer};
use crate::session::Session;
use crate::{audits, cpp, cpp_plugins, format, installer, lint, miri, mutants, nextest, rtsan, rust, user_guide};

/// Every task with its name.
pub const TASKS: [(&str, Task); 83] = [
    // Formatting
    ("format-cpp", |session, options| {
        format::cpp(session, options.write_format)
    }),
    ("format-cmake", |session, options| {
        format::cmake(session, options.write_format)
    }),
    ("format-rust", |session, options| {
        format::rust(session, options.write_format)
    }),
    ("format-shell", |session, options| {
        format::shell(session, options.write_format)
    }),
    ("format-python", |session, options| {
        format::python(session, options.write_format)
    }),
    ("format-json", |session, options| {
        format::json(session, options.write_format)
    }),
    ("format-prose", |session, options| {
        format::prose(session, options.write_format)
    }),
    ("format-guides", |session, options| {
        user_guide::build(session, options.write_format)
    }),
    // Lints
    ("lint-rust", lint::rust),
    ("lint-shell", lint::shell),
    ("lint-cpp", |session, options| {
        clang_tidy::run(session, options, Databases::Debug)
    }),
    ("lint-cpp-realtime", |session, options| {
        clang_tidy::run(session, options, Databases::Realtime)
    }),
    ("lint-cpp-fuzz", |session, options| {
        clang_tidy::run(session, options, Databases::Fuzz)
    }),
    // Builds
    ("build-cpp-debug", |session, options| {
        cpp::build(session, Debug, options.build)
    }),
    ("build-cpp-release", |session, options| {
        cpp::build(session, Release, options.build)
    }),
    ("build-rust-debug", |session, options| {
        rust::build(session, Debug, options.build)
    }),
    ("build-rust-release", |session, options| {
        rust::build(session, Release, options.build)
    }),
    ("build-plugins-debug", |session, options| {
        cpp_plugins::build(session, Debug, options.build)
    }),
    ("build-plugins-release", |session, options| {
        cpp_plugins::build(session, Release, options.build)
    }),
    ("build-plugins-rust-debug", |session, options| {
        rust::build_plugins(session, Debug, options.build)
    }),
    ("build-plugins-rust-release", |session, options| {
        rust::build_plugins(session, Release, options.build)
    }),
    ("build-test-plugin", |session, options| {
        cpp_plugins::build_test_plugin(session, options.build)
    }),
    ("build-rust-tests", nextest::build),
    // Tests
    ("test-cpp-debug", |session, _| cpp::unit(session, Debug)),
    ("test-cpp-release", |session, _| cpp::unit(session, Release)),
    ("test-cpp-cli-debug", |session, _| cpp::cli(session, Debug)),
    ("test-cpp-cli-release", |session, _| cpp::cli(session, Release)),
    ("test-cpp-gui-debug", |session, options| {
        cpp::gui(session, Debug, options.test)
    }),
    ("test-cpp-gui-release", |session, options| {
        cpp::gui(session, Release, options.test)
    }),
    ("test-rust", nextest::unit),
    ("test-rust-cli", nextest::cli),
    ("test-rust-gui", nextest::gui),
    ("test-rust-optimized", nextest::optimized),
    ("test-rust-doc", nextest::doc),
    ("test-plugins-debug", |session, _| cpp_plugins::test(session, Debug)),
    ("test-plugins-release", |session, _| cpp_plugins::test(session, Release)),
    ("test-plugins-rust-debug", |session, _| {
        rust::test_plugins(session, Debug)
    }),
    ("test-plugins-rust-release", |session, _| {
        rust::test_plugins(session, Release)
    }),
    // Validation of the plugin formats
    ("validate-plugins-debug", |session, options| {
        cpp_plugins::validate(session, Debug, options.test)
    }),
    ("validate-plugins-release", |session, options| {
        cpp_plugins::validate(session, Release, options.test)
    }),
    ("validate-plugins-rust-debug", |session, options| {
        rust::validate_plugins(session, Debug, options.test)
    }),
    ("validate-plugins-rust-release", |session, options| {
        rust::validate_plugins(session, Release, options.test)
    }),
    // Installers
    ("package-cpp", installer::cpp_application),
    ("package-rust", installer::rust_application),
    ("package-plugins", installer::cpp_plugins),
    ("package-plugins-rust", installer::rust_plugins),
    ("notarize-installers", installer::finish_notarizations),
    // Audits
    ("deny-rust", audits::applications),
    ("deny-plugins-rust", audits::plugins),
    ("miri-plugins-rust", miri::plugins),
    ("rust-miri", miri::applications),
    ("rust-rtsan", |session, _| rtsan::application(session, false)),
    ("rust-rtsan-diagnostic", |session, _| rtsan::application(session, true)),
    ("plugins-rust-rtsan-vst3", |session, _| {
        rtsan::image_control(session, FormatSelection::Vst3)
    }),
    ("plugins-rust-rtsan-clap", |session, _| {
        rtsan::image_control(session, FormatSelection::Clap)
    }),
    ("plugins-rust-rtsan-au", |session, _| {
        rtsan::image_control(session, FormatSelection::Au)
    }),
    ("plugins-rust-rtsan-ms-control", |session, _| rtsan::ms_control(session)),
    ("cpp-asan", |session, _| {
        sanitize::application(session, Sanitizer::Address)
    }),
    ("cpp-clang-asan", |session, _| {
        sanitize::application(session, Sanitizer::ClangAddress)
    }),
    ("cpp-tsan", |session, _| {
        sanitize::application(session, Sanitizer::Thread)
    }),
    ("cpp-rtsan", |session, _| {
        sanitize::application(session, Sanitizer::Realtime)
    }),
    ("plugins-asan", |session, _| {
        sanitize::plugins(session, Sanitizer::Address)
    }),
    ("plugins-tsan", |session, _| {
        sanitize::plugins(session, Sanitizer::Thread)
    }),
    ("plugins-rtsan", |session, _| {
        sanitize::plugins(session, Sanitizer::Realtime)
    }),
    // Fuzzing, coverage, and mutation testing
    ("rust-fuzz-replay", |session, _| {
        fuzz::run(session, &FuzzArguments::new(AuditScope::Rust).only_replaying())
    }),
    ("rust-fuzz-parsers", |session, _| {
        fuzz_rust(session, TargetSelection::Parsers)
    }),
    ("rust-fuzz-decoder", |session, _| {
        fuzz_rust(session, TargetSelection::Decoder)
    }),
    ("cpp-fuzz-replay", |session, _| {
        fuzz::run(session, &FuzzArguments::new(AuditScope::Cpp).only_replaying())
    }),
    ("cpp-fuzz", |session, _| {
        fuzz::run(session, &FuzzArguments::new(AuditScope::Cpp).only_fuzzing())
    }),
    ("plugins-fuzz", |session, _| {
        fuzz::run(session, &FuzzArguments::new(AuditScope::PluginsCpp))
    }),
    ("rust-coverage", |session, _| {
        coverage::run(session, &CoverageArguments::new(AuditScope::Rust))
    }),
    ("cpp-coverage", |session, _| {
        coverage::run(session, &CoverageArguments::new(AuditScope::Cpp))
    }),
    ("plugins-coverage", |session, _| {
        coverage::run(session, &CoverageArguments::new(AuditScope::PluginsCpp))
    }),
    ("rust-mutants", |session, _| mutants::task(session)),
    // Parity of both applications
    ("cross-plugins-parity", |session, _| cpp_plugins::parity(session)),
    ("build-rust-cli-release", |session, _| {
        parity::build_rust_cli(session, Release)
    }),
    ("cross-parity-fixtures", |session, _| {
        compare(session, Input::Fixtures, Target::None)
    }),
    ("cross-parity-corpus", |session, _| {
        compare(session, Input::Corpus, Target::None)
    }),
    ("cross-parity-peak-0", |session, _| {
        compare(session, Input::Corpus, Target::Peak(0.0))
    }),
    ("cross-parity-peak-1", |session, _| {
        compare(session, Input::Corpus, Target::Peak(-1.0))
    }),
    ("cross-parity-lufs-14", |session, _| {
        compare(session, Input::Corpus, Target::Lufs(-14.0))
    }),
    ("cross-parity-lufs-23", |session, _| {
        compare(session, Input::Corpus, Target::Lufs(-23.0))
    }),
    ("test-rust-no-default-features", |session, _| {
        rust::test_plugins_without_features(session)
    }),
];

/// A task that runs its commands through a session.
pub type Task = fn(&Session<'_>, Options) -> Result<()>;

/// Fuzzes the selected Rust targets that the replay task built.
fn fuzz_rust(session: &Session<'_>, targets: TargetSelection) -> Result<()> {
    let arguments = FuzzArguments::new(AuditScope::Rust);
    fuzz::run(session, &arguments.with_targets(targets).only_fuzzing())
}

/// Compares the Release builds of both CLIs.
fn compare(session: &Session<'_>, input: Input, target: Target) -> Result<()> {
    parity::run(session, &ParityArguments::for_task(session, input, target))
}
