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
use crate::{audits, cpp, cpp_plugins, format, installer, lint, miri, mutants, nextest, rtsan, rust};

/// Every task with its name.
pub const TASKS: [(&str, Task); 80] = [
    // Formatting
    ("format-cpp", |s, o| format::cpp(s, o.write_format)),
    ("format-cmake", |s, o| format::cmake(s, o.write_format)),
    ("format-rust", |s, o| format::rust(s, o.write_format)),
    ("format-shell", |s, o| format::shell(s, o.write_format)),
    ("format-python", |s, o| format::python(s, o.write_format)),
    ("format-json", |s, o| format::json(s, o.write_format)),
    ("format-prose", |s, o| format::prose(s, o.write_format)),
    // Lints
    ("lint-rust", lint::rust),
    ("lint-shell", lint::shell),
    ("lint-cpp", |s, o| clang_tidy::run(s, o, Databases::Debug)),
    ("lint-cpp-realtime", |s, o| clang_tidy::run(s, o, Databases::Realtime)),
    ("lint-cpp-fuzz", |s, o| clang_tidy::run(s, o, Databases::Fuzz)),
    // Builds
    ("build-cpp-debug", |s, o| cpp::build(s, Debug, o.build)),
    ("build-cpp-release", |s, o| cpp::build(s, Release, o.build)),
    ("build-rust-debug", |s, o| rust::build(s, Debug, o.build)),
    ("build-rust-release", |s, o| rust::build(s, Release, o.build)),
    ("build-plugins-debug", |s, o| cpp_plugins::build(s, Debug, o.build)),
    ("build-plugins-release", |s, o| cpp_plugins::build(s, Release, o.build)),
    ("build-plugins-rust-debug", |s, o| {
        rust::build_plugins(s, Debug, o.build)
    }),
    ("build-plugins-rust-release", |s, o| {
        rust::build_plugins(s, Release, o.build)
    }),
    ("build-test-plugin", |s, o| cpp_plugins::build_test_plugin(s, o.build)),
    ("build-rust-tests", nextest::build),
    // Tests
    ("test-cpp-debug", |s, _| cpp::unit(s, Debug)),
    ("test-cpp-release", |s, _| cpp::unit(s, Release)),
    ("test-cpp-cli-debug", |s, _| cpp::cli(s, Debug)),
    ("test-cpp-cli-release", |s, _| cpp::cli(s, Release)),
    ("test-cpp-gui-debug", |s, o| cpp::gui(s, Debug, o.test)),
    ("test-cpp-gui-release", |s, o| cpp::gui(s, Release, o.test)),
    ("test-rust", nextest::unit),
    ("test-rust-cli", nextest::cli),
    ("test-rust-gui", nextest::gui),
    ("test-rust-optimized", nextest::optimized),
    ("test-rust-doc", nextest::doc),
    ("test-plugins-debug", |s, _| cpp_plugins::test(s, Debug)),
    ("test-plugins-release", |s, _| cpp_plugins::test(s, Release)),
    ("test-plugins-rust-debug", |s, _| rust::test_plugins(s, Debug)),
    ("test-plugins-rust-release", |s, _| rust::test_plugins(s, Release)),
    // Validation of the plugin formats
    ("validate-plugins-debug", |s, o| cpp_plugins::validate(s, Debug, o.test)),
    ("validate-plugins-release", |s, o| {
        cpp_plugins::validate(s, Release, o.test)
    }),
    ("validate-plugins-rust-debug", |s, o| {
        rust::validate_plugins(s, Debug, o.test)
    }),
    ("validate-plugins-rust-release", |s, o| {
        rust::validate_plugins(s, Release, o.test)
    }),
    // Installers
    ("package-cpp", installer::cpp_application),
    ("package-rust", installer::rust_application),
    ("package-plugins", installer::cpp_plugins),
    // Audits
    ("deny-rust", audits::applications),
    ("deny-plugins-rust", audits::plugins),
    ("miri-plugins-rust", miri::plugins),
    ("rust-miri", miri::applications),
    ("rust-rtsan", |s, _| rtsan::application(s, false)),
    ("rust-rtsan-diagnostic", |s, _| rtsan::application(s, true)),
    ("plugins-rust-rtsan-vst3", |s, _| {
        rtsan::image_control(s, FormatSelection::Vst3)
    }),
    ("plugins-rust-rtsan-clap", |s, _| {
        rtsan::image_control(s, FormatSelection::Clap)
    }),
    ("plugins-rust-rtsan-au", |s, _| {
        rtsan::image_control(s, FormatSelection::Au)
    }),
    ("plugins-rust-rtsan-ms-control", |s, _| rtsan::ms_control(s)),
    ("cpp-asan", |s, _| sanitize::application(s, Sanitizer::Address)),
    ("cpp-clang-asan", |s, _| {
        sanitize::application(s, Sanitizer::ClangAddress)
    }),
    ("cpp-tsan", |s, _| sanitize::application(s, Sanitizer::Thread)),
    ("cpp-rtsan", |s, _| sanitize::application(s, Sanitizer::Realtime)),
    ("plugins-asan", |s, _| sanitize::plugins(s, Sanitizer::Address)),
    ("plugins-tsan", |s, _| sanitize::plugins(s, Sanitizer::Thread)),
    ("plugins-rtsan", |s, _| sanitize::plugins(s, Sanitizer::Realtime)),
    // Fuzzing, coverage, and mutation testing
    ("rust-fuzz-replay", |s, _| {
        fuzz::run(s, &FuzzArguments::new(AuditScope::Rust).only_replaying())
    }),
    ("rust-fuzz-parsers", |s, _| fuzz_rust(s, TargetSelection::Parsers)),
    ("rust-fuzz-decoder", |s, _| fuzz_rust(s, TargetSelection::Decoder)),
    ("cpp-fuzz-replay", |s, _| {
        fuzz::run(s, &FuzzArguments::new(AuditScope::Cpp).only_replaying())
    }),
    ("cpp-fuzz", |s, _| {
        fuzz::run(s, &FuzzArguments::new(AuditScope::Cpp).only_fuzzing())
    }),
    ("plugins-fuzz", |s, _| {
        fuzz::run(s, &FuzzArguments::new(AuditScope::PluginsCpp))
    }),
    ("rust-coverage", |s, _| {
        coverage::run(s, &CoverageArguments::new(AuditScope::Rust))
    }),
    ("cpp-coverage", |s, _| {
        coverage::run(s, &CoverageArguments::new(AuditScope::Cpp))
    }),
    ("plugins-coverage", |s, _| {
        coverage::run(s, &CoverageArguments::new(AuditScope::PluginsCpp))
    }),
    ("rust-mutants", |s, _| mutants::task(s)),
    // Parity of both applications
    ("cross-plugins-parity", |s, _| cpp_plugins::parity(s)),
    ("build-rust-cli-release", |s, _| parity::build_rust_cli(s, Release)),
    ("cross-parity-fixtures", |s, _| {
        compare(s, Input::Fixtures, Target::None)
    }),
    ("cross-parity-corpus", |s, _| compare(s, Input::Corpus, Target::None)),
    ("cross-parity-peak-0", |s, _| {
        compare(s, Input::Corpus, Target::Peak(0.0))
    }),
    ("cross-parity-peak-1", |s, _| {
        compare(s, Input::Corpus, Target::Peak(-1.0))
    }),
    ("cross-parity-lufs-14", |s, _| {
        compare(s, Input::Corpus, Target::Lufs(-14.0))
    }),
    ("cross-parity-lufs-23", |s, _| {
        compare(s, Input::Corpus, Target::Lufs(-23.0))
    }),
    ("test-rust-no-default-features", |s, _| {
        rust::test_plugins_without_features(s)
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
