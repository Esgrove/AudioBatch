//! Captures the build date and the commit that the Settings of the editor show.

/// Emits the build metadata as environment variables of the compilation.
fn main() {
    build_info::emit();
}
