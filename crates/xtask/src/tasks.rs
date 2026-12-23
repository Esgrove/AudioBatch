//! The builtins of `xtask.toml` that only run commands, by the name the task file refers to them by.

use anyhow::Result;

use crate::clang_tidy::{self, Databases};
use crate::options::BuildType::{Debug, Release};
use crate::options::Options;
use crate::session::Session;
use crate::{audits, cpp, cpp_plugins, format, lint, nextest, rust};

/// Every task with its name.
pub const TASKS: [(&str, Task); 45] = [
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
    // Audits
    ("deny-rust", audits::applications),
    ("deny-plugins-rust", audits::plugins),
    ("miri-plugins-rust", audits::plugins_miri),
    ("test-rust-no-default-features", |s, _| {
        rust::test_plugins_without_features(s)
    }),
];

/// A task that runs its commands through a session.
pub type Task = fn(&Session<'_>, Options) -> Result<()>;
