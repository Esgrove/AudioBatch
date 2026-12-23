//! Build script of the `audiobatch-rs` CLI.
//!
//! It records the version, build time, and git commit that the `--version` flag prints, see the `build-info` crate.

/// Emits the build metadata environment variables for the CLI binary.
fn main() {
    build_info::emit();
}
