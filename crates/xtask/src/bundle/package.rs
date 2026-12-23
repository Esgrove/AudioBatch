//! Explicit source-artifact validation and clean, staged packages without executing plugin code.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::{BuildContext, MINIMUM_MACOS_VERSION, PluginFormat, Product};
use crate::paths::Platform;

/// Checks every requested source before replacing any public package, including no-build invocations.
///
/// # Errors
///
/// Returns an error when the Rust dynamic library is missing or empty for VST3 or CLAP,
/// when an Audio Unit is requested off macOS, or when the Audio Unit inputs are missing, mismatched, or stale.
pub fn validate_inputs(context: &BuildContext, formats: &[PluginFormat]) -> Result<()> {
    if formats
        .iter()
        .any(|format| matches!(format, PluginFormat::Vst3 | PluginFormat::Clap))
    {
        require_file(&context.dynamic_library(), "matching-profile Rust dynamic library")?;
    }
    if formats.contains(&PluginFormat::AudioUnit) {
        if context.platform != Platform::MacOs {
            bail!("Audio Unit packaging requires macOS");
        }
        validate_audio_unit(context)?;
    }
    Ok(())
}

/// Requires a real, nonempty regular artifact rather than a directory, symlink, or missing profile output.
///
/// # Errors
///
/// Returns an error when the path cannot be inspected, or is not a nonempty regular file.
pub fn require_file(path: &Path, description: &str) -> Result<()> {
    let metadata = std::fs::symlink_metadata(path).with_context(|| {
        format!(
            "{description} is missing at {}. Build the selected profile first",
            path.display()
        )
    })?;
    if !metadata.is_file() || metadata.len() == 0 {
        bail!("{description} is not a nonempty regular file: {}", path.display());
    }
    Ok(())
}

/// Writes a clean temporary package then publishes it, keeping stale signatures and files out of new builds.
///
/// # Errors
///
/// Returns an error when the bundle path has no parent or filename, when staging, copying,
/// or writing the package contents fails, or when the previous package cannot be replaced.
pub fn package(context: &BuildContext, format: PluginFormat) -> Result<PathBuf> {
    let destination = context.bundle(format);
    let parent = destination.parent().context("bundle directory missing")?;
    std::fs::create_dir_all(parent)?;
    let staging = tempfile::Builder::new().prefix(".plugin-package-").tempdir_in(parent)?;
    let staged = staging
        .path()
        .join(destination.file_name().context("bundle filename missing")?);
    if format == PluginFormat::AudioUnit {
        copy_bundle(&context.au_bundle(), &staged)?;
    } else {
        let executable = context.executable(&staged, format)?;
        std::fs::create_dir_all(executable.parent().context("executable parent missing")?)?;
        std::fs::copy(context.dynamic_library(), &executable)?;
        if context.platform == Platform::MacOs {
            std::fs::write(
                staged.join("Contents/Info.plist"),
                info_plist(&context.product, format, &context.version)?,
            )?;
        }
    }
    if let Ok(metadata) = std::fs::symlink_metadata(&destination) {
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            std::fs::remove_dir_all(&destination)?;
        } else {
            std::fs::remove_file(&destination)?;
        }
    }
    std::fs::rename(staged, &destination)?;
    Ok(destination)
}

/// Confirms the sibling AU was configured for this exact archive, version, architecture, and profile.
fn validate_audio_unit(context: &BuildContext) -> Result<()> {
    let archive = context.static_library();
    require_file(&archive, "matching-profile Rust static library")?;
    let cache_path = context.au_build().join("CMakeCache.txt");
    require_file(&cache_path, "matching-profile AU CMake cache")?;
    let cache = std::fs::read_to_string(&cache_path)?;
    let archive_string = archive
        .to_str()
        .context("AU archive path must be UTF-8 for CMake cache validation")?;
    for (key, expected) in [
        ("CMAKE_BUILD_TYPE", context.build_type.cmake_name()),
        ("CMAKE_OSX_ARCHITECTURES", context.architecture.cmake_name()),
        ("CMAKE_OSX_DEPLOYMENT_TARGET", MINIMUM_MACOS_VERSION),
        ("IMAGE_CONTROL_AU_PRODUCT", context.product.audio_unit),
        ("IMAGE_CONTROL_RUST_LIBRARY", archive_string),
        ("IMAGE_CONTROL_VERSION", context.version.as_str()),
    ] {
        if cache_value(&cache, key) != Some(expected) {
            bail!(
                "AU configuration mismatch for {key} in {}. Build the selected native profile first",
                cache_path.display()
            );
        }
    }
    let bundle = context.au_bundle();
    require_file(&bundle.join("Contents/Info.plist"), "AU Info.plist")?;
    let executable = context.executable(&bundle, PluginFormat::AudioUnit)?;
    require_file(&executable, "matching-profile AU executable")?;
    if std::fs::metadata(&executable)?.modified()? < std::fs::metadata(&archive)?.modified()? {
        bail!(
            "AU executable is older than its Rust archive: {}. Build the selected native profile first",
            executable.display()
        );
    }
    Ok(())
}

/// Reads only exact `CMake` cache keys, ignoring comments and similarly named settings.
fn cache_value<'a>(cache: &'a str, key: &str) -> Option<&'a str> {
    cache.lines().find_map(|line| {
        let (name, entry) = line.split_once(':')?;
        if name != key {
            return None;
        }
        let (_, value) = entry.split_once('=')?;
        Some(value)
    })
}

/// Copies the native AU wrapper's metadata and resources without retaining obsolete bundle signatures.
fn copy_bundle(source: &Path, destination: &Path) -> Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        if entry.file_name() == "_CodeSignature" {
            continue;
        }
        let kind = entry.file_type()?;
        let output = destination.join(entry.file_name());
        if kind.is_dir() {
            copy_bundle(&entry.path(), &output)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), output)?;
        } else {
            bail!("unsupported special file in AU bundle: {}", entry.path().display());
        }
    }
    Ok(())
}

/// Emits VST3 and CLAP bundle metadata. The AU component's `CMake` build writes its own, so packaging never opens it.
fn info_plist(product: &Product, format: PluginFormat, version: &str) -> Result<String> {
    let identifier = match format {
        PluginFormat::Vst3 => product.bundle_id.to_owned(),
        PluginFormat::Clap => format!("{}.clap", product.bundle_id),
        PluginFormat::AudioUnit => bail!("AU metadata must come from its native component build"),
    };
    let name = product.name;
    let version = xml_text(version);
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n\
         <key>CFBundleExecutable</key><string>{name}</string>\n\
         <key>CFBundleIdentifier</key><string>{identifier}</string>\n\
         <key>CFBundleName</key><string>{name}</string>\n\
         <key>CFBundlePackageType</key><string>BNDL</string>\n\
         <key>CFBundleVersion</key><string>{version}</string>\n\
         <key>CFBundleShortVersionString</key><string>{version}</string>\n\
         <key>LSMinimumSystemVersion</key><string>{MINIMUM_MACOS_VERSION}</string>\n\
         </dict></plist>\n"
    ))
}

/// Escapes text values so Cargo prerelease metadata cannot produce invalid XML.
fn xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
