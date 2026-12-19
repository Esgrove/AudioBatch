//! Captures compiled optimization provenance for plugin benchmark admission and reports,
//! and the version, build date, and commit that the settings panel footer shows.

#[path = "../../benchmarks/build_flags.rs"]
mod build_flags;

/// Records the same effective build contract as the framework-independent DSP benchmarks,
/// and the build metadata of the `build-info` crate.
fn main() {
    build_flags::emit();
    build_info::emit();
}
