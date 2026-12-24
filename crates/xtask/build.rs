//! Embeds a digest of the crate's sources, which tells an installed binary whether it still matches a checkout.

use std::path::Path;

#[path = "src/digest.rs"]
mod digest;

/// Passes the digest of the sources to the crate, and rebuilds it when they change.
fn main() -> std::io::Result<()> {
    for path in digest::SOURCES {
        println!("cargo::rerun-if-changed={path}");
    }
    println!("cargo::rerun-if-changed={}", digest::LOCKFILE);
    println!(
        "cargo::rustc-env=XTASK_SOURCE_DIGEST={}",
        digest::sources(Path::new("."))?
    );
    Ok(())
}
