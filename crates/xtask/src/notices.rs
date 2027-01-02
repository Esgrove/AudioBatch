//! Writes the third-party notices that every distributed application and plugin carries.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::{CommandSpec, command_exists};
use serde_json::Value;

use crate::bundle::Product;
use crate::paths::{Platform, Project, slashed};
use crate::session::Session;

/// File name of the notices in every license directory.
pub const FILE_NAME: &str = "THIRD-PARTY-NOTICES.txt";
/// The license directory in a macOS bundle and in the bundle layout of a VST3 on Windows.
const BUNDLE_DIRECTORY: &str = "Contents/Resources/licenses";
/// Marks the section boundaries.
const RULE: &str = "================================================================================";
/// License of the K-weighting and true peak code that the Rust core adapted.
const EBUR128_LICENSE: &str = "crates/core/licenses/ebur128.txt";
/// Statement for the code that has no license text.
const SQLITE: &str = "SQLite is in the public domain. See https://sqlite.org/copyright.html.";
/// How to get the tool that collects the licenses of the crates.
const CARGO_ABOUT_HINT: &str = "Install it with: cargo install --locked cargo-about --features cli";

/// The notices of one product.
/// License files are copied byte for byte, because some of them are not valid UTF-8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notices {
    /// The complete text.
    text: Vec<u8>,
}

/// One license text with the crates that use it.
struct CrateLicense {
    name: String,
    id: String,
    text: String,
    crates: BTreeSet<String>,
}

/// The C++ products, whose `JUCE` modules differ in the platform code that they compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JuceProduct {
    Application,
    Plugin,
}

impl Notices {
    /// Starts the notices with the license and source of the product itself.
    fn new(product: &str) -> Self {
        let text = format!(
            "Third-party software notices for {product}\n\n\
             {product} is free software licensed under the GNU General Public License version 3.\n\
             Its complete source code is available at https://github.com/Esgrove/AudioBatch.\n\
             {product} includes the following third-party software, each under its own license.\n\n"
        );
        Self {
            text: text.into_bytes(),
        }
    }

    /// Writes the notices to a file, creating its directory.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written.
    pub fn write(&self, path: &Path) -> Result<()> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        std::fs::write(path, &self.text).with_context(|| format!("Failed to write {}", path.display()))
    }

    /// Writes the notices into a bundle, which has to happen before the bundle is signed.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written.
    pub fn write_into_bundle(&self, bundle: &Path) -> Result<()> {
        self.write(&bundle.join(BUNDLE_DIRECTORY).join(FILE_NAME))
    }

    /// Appends the heading of a section.
    fn heading(&mut self, title: &str) {
        self.text.extend(format!("{RULE}\n{title}\n{RULE}\n\n").bytes());
    }

    /// Appends a section with the full text of license files.
    fn license(&mut self, title: &str, files: &[PathBuf]) -> Result<()> {
        self.heading(title);
        for file in files {
            let license = std::fs::read(file).with_context(|| format!("License file not found: {}", file.display()))?;
            self.text.extend(license);
            self.text.extend(b"\n\n");
        }
        Ok(())
    }

    /// Appends a section with a statement instead of a license file.
    fn statement(&mut self, title: &str, statement: &str) {
        self.heading(title);
        self.text.extend(format!("{statement}\n\n").bytes());
    }

    /// Appends the licenses of the fonts that every application and plugin embeds.
    fn fonts(&mut self, project: &Project) -> Result<()> {
        let assets = project.root.join("assets");
        self.license("Roboto font (OFL-1.1)", &[assets.join("Roboto-OFL.txt")])?;
        self.license("Roboto Mono font (OFL-1.1)", &[assets.join("RobotoMono-OFL.txt")])
    }

    /// Appends the notices of `JUCE` and of the code that its modules compile into the binaries.
    fn juce(&mut self, project: &Project, product: JuceProduct) -> Result<()> {
        let modules = project.juce().join("modules");
        let codecs = modules.join("juce_audio_formats/codecs");
        let graphics = modules.join("juce_graphics");
        let images = graphics.join("image_formats");
        self.license(
            "JUCE (AGPL-3.0-only)",
            &[
                project.juce().join("LICENSE.md"),
                modules.join("juce_gui_extra/native/typescript/webview-interop/LICENSE-AGPL.md"),
            ],
        )?;
        self.license(
            "VST3 SDK (MIT)",
            &[modules.join("juce_audio_processors_headless/format_types/VST3_SDK/LICENSE.txt")],
        )?;
        match (product, project.platform) {
            (JuceProduct::Plugin, Platform::MacOs) => self.license(
                "AudioUnitSDK (Apache-2.0)",
                &[modules.join("juce_audio_plugin_client/AU/AudioUnitSDK/LICENSE.txt")],
            )?,
            (JuceProduct::Application, Platform::Windows) => self.license(
                "Steinberg ASIO SDK",
                &[modules.join("juce_audio_devices/native/asio/LICENSE.txt")],
            )?,
            _ => {}
        }
        for (title, file) in [
            ("FLAC (BSD-3-Clause)", codecs.join("flac/Flac Licence.txt")),
            ("Ogg (BSD-3-Clause)", codecs.join("ogg/COPYING")),
            ("Vorbis (BSD-3-Clause)", codecs.join("vorbis/COPYING")),
            ("Opus (BSD-3-Clause)", codecs.join("opus/opus/COPYING")),
            ("opusfile (BSD-3-Clause)", codecs.join("opus/opusfile/COPYING")),
            ("libopusenc (BSD-3-Clause)", codecs.join("opus/libopusenc/COPYING")),
            ("zlib (Zlib)", modules.join("juce_core/zip/zlib/LICENSE")),
            ("libpng (libpng-2.0)", images.join("pnglib/LICENSE")),
        ] {
            self.license(title, &[file])?;
        }
        // The bundled IJG libjpeg has no license file, so its terms come from its README.
        let readme = images.join("jpglib/README");
        let text = std::fs::read(&readme).with_context(|| format!("License file not found: {}", readme.display()))?;
        self.heading("libjpeg (IJG)");
        self.text.extend(libjpeg_terms(&text));
        self.text.push(b'\n');
        self.license(
            "libwebp (BSD-3-Clause)",
            &[images.join("libwebp/COPYING"), images.join("libwebp/PATENTS")],
        )?;
        for (title, file) in [
            ("HarfBuzz (MIT)", "fonts/harfbuzz/COPYING"),
            ("SheenBidi (Apache-2.0)", "unicode/sheenbidi/LICENSE"),
            ("lunasvg (MIT)", "drawables/lunasvg/LICENSE"),
            ("plutovg (MIT)", "drawables/lunasvg/plutovg/LICENSE"),
        ] {
            self.license(title, &[graphics.join(file)])?;
        }
        Ok(())
    }

    /// Appends the licenses of crates.
    fn crates(&mut self, licenses: &[CrateLicense]) {
        for license in licenses {
            let crates: Vec<&str> = license.crates.iter().map(String::as_str).collect();
            self.text.extend(
                format!(
                    "{RULE}\n{} ({})\nUsed by: {}\n{RULE}\n\n{}\n\n\n",
                    license.name,
                    license.id,
                    crates.join(", "),
                    license.text.strip_suffix('\n').unwrap_or(&license.text)
                )
                .bytes(),
            );
        }
    }
}

/// Creates the notices of the C++ application and CLI from the dependencies that its build directory fetched.
///
/// # Errors
///
/// Returns an error when a license file is missing.
pub fn cpp_application(project: &Project, build: &Path) -> Result<Notices> {
    let dependencies = build.join("_deps");
    let taglib = dependencies.join("taglib-src");
    let mut notices = Notices::new("AudioBatch");
    notices.juce(project, JuceProduct::Application)?;
    notices.license(
        "TagLib (LGPL-2.1-only OR MPL-1.1)",
        &[taglib.join("COPYING.LGPL"), taglib.join("COPYING.MPL")],
    )?;
    notices.statement(
        "TagLib source and relinking",
        "TagLib is statically linked into AudioBatch. Its source code is available at https://github.com/taglib/taglib.\n\
         AudioBatch can be rebuilt against a modified TagLib from its complete source at \
         https://github.com/Esgrove/AudioBatch.",
    );
    notices.license("utfcpp (BSL-1.0)", &[taglib.join("3rdparty/utfcpp/LICENSE")])?;
    notices.license("libebur128 (MIT)", &[dependencies.join("libebur128-src/COPYING")])?;
    notices.license("{fmt} (MIT)", &[dependencies.join("fmt-src/LICENSE")])?;
    notices.license("zstd (BSD-3-Clause)", &[dependencies.join("zstd-src/LICENSE")])?;
    // Builds without a system SQLite compile the fetched amalgamation into the binaries.
    if dependencies.join("sqlite3-src").is_dir() {
        notices.statement("SQLite (public domain)", SQLITE);
    }
    // Builds without an installed zlib link the fetched copy through TagLib.
    let zlib = dependencies.join("zlib-src");
    if zlib.is_dir() {
        notices.license("zlib for TagLib (Zlib)", &[zlib.join("LICENSE")])?;
    }
    notices.fonts(project)?;
    Ok(notices)
}

/// Creates the notices of a C++ plugin. Both of them compile the same `JUCE` modules and embed the same fonts.
///
/// # Errors
///
/// Returns an error when a license file is missing.
pub fn cpp_plugin(project: &Project, name: &str) -> Result<Notices> {
    let mut notices = Notices::new(name);
    notices.juce(project, JuceProduct::Plugin)?;
    notices.fonts(project)?;
    Ok(notices)
}

/// Creates the notices of the Rust application and CLI, or returns nothing while only planning commands.
///
/// # Errors
///
/// Returns an error when cargo-about fails or a license file is missing.
pub fn rust_application(session: &Session<'_>) -> Result<Option<Notices>> {
    let project = session.project;
    let Some(crates) = crate_licenses(session, &["crates/gui/Cargo.toml", "crates/cli/Cargo.toml"])? else {
        return Ok(None);
    };
    let mut notices = Notices::new("AudioBatchRs");
    notices.crates(&crates);
    notices.license(
        "ebur128 (MIT), adapted K-weighting and true peak code",
        &[project.root.join(EBUR128_LICENSE)],
    )?;
    // rusqlite's bundled feature compiles the SQLite amalgamation into the binaries.
    notices.statement("SQLite (public domain)", SQLITE);
    notices.fonts(project)?;
    Ok(Some(notices))
}

/// Creates the notices of a Rust plugin, or returns nothing while only planning commands.
/// The build directory of its Audio Unit has the fetched source of the `AudioUnitSDK` on macOS.
///
/// # Errors
///
/// Returns an error when cargo-about fails or a license file is missing.
pub fn rust_plugin(session: &Session<'_>, product: Product, audio_unit: Option<&Path>) -> Result<Option<Notices>> {
    let manifest = format!("crates/{}/Cargo.toml", product.audio_unit);
    let Some(crates) = crate_licenses(session, &[&manifest])? else {
        return Ok(None);
    };
    let mut notices = Notices::new(product.name);
    notices.crates(&crates);
    if let Some(build) = audio_unit {
        let source = build.join("_deps/image_control_audio_unit_sdk-src");
        let license = std::fs::read_dir(&source)
            .with_context(|| format!("AudioUnitSDK not found in {}", source.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("LICENSE"))
            })
            .with_context(|| format!("License of AudioUnitSDK not found in {}", source.display()))?;
        notices.license("AudioUnitSDK (Apache-2.0)", &[license])?;
    }
    notices.fonts(session.project)?;
    Ok(Some(notices))
}

/// Copies the license files of the Rust application into a directory, with its notices when there are any.
///
/// # Errors
///
/// Returns an error when a file cannot be written.
pub fn write_rust_licenses(project: &Project, notices: Option<&Notices>, directory: &Path) -> Result<()> {
    std::fs::create_dir_all(directory)?;
    std::fs::copy(project.root.join(EBUR128_LICENSE), directory.join("ebur128.txt"))?;
    notices.map_or(Ok(()), |notices| notices.write(&directory.join(FILE_NAME)))
}

/// Returns whether the tool for the licenses of the crates is installed, with a warning for a local build without it.
/// A distribution calls [`require_tools`] instead.
pub fn has_tools(session: &Session<'_>, product: &str) -> bool {
    if !session.executes() || command_exists("cargo-about") {
        return true;
    }
    session.warn(&format!(
        "{product} has no complete third-party notices because cargo-about is missing. {CARGO_ABOUT_HINT}"
    ));
    false
}

/// Requires the tool for the licenses of the crates.
///
/// # Errors
///
/// Returns an error when it is missing.
pub fn require_tools() -> Result<()> {
    ensure!(
        command_exists("cargo-about"),
        "cargo-about is required for the third-party notices. {CARGO_ABOUT_HINT}"
    );
    Ok(())
}

/// Collects the licenses of the crates that the packages compile, or returns nothing while only planning commands.
fn crate_licenses(session: &Session<'_>, manifests: &[&str]) -> Result<Option<Vec<CrateLicense>>> {
    let root = &session.project.root;
    let directory = tempfile::tempdir()?;
    let mut reports = Vec::new();
    for (index, manifest) in manifests.iter().enumerate() {
        let report = directory.path().join(format!("{index}.json"));
        session.run(
            &CommandSpec::new("cargo", root)
                .args(["about", "-L", "error", "generate", "--locked", "--format", "json"])
                .args(["--config", &slashed(&root.join("about.toml"))])
                .args(["--manifest-path", &slashed(&root.join(manifest))])
                .args(["--output-file", &slashed(&report)]),
        )?;
        if session.executes() {
            reports.push(serde_json::from_str(&std::fs::read_to_string(&report)?)?);
        }
    }
    if !session.executes() {
        return Ok(None);
    }
    merge_licenses(&reports).map(Some)
}

/// Merges cargo-about reports, so that every distinct text appears once with all the crates that use it.
fn merge_licenses(reports: &[Value]) -> Result<Vec<CrateLicense>> {
    let mut merged: BTreeMap<(String, String), CrateLicense> = BTreeMap::new();
    for report in reports {
        for license in report["licenses"].as_array().context("A report lists no licenses")? {
            let field = |value: &Value, name: &str| {
                value[name]
                    .as_str()
                    .map(str::to_owned)
                    .with_context(|| format!("A license has no {name}"))
            };
            let (name, id, text) = (field(license, "name")?, field(license, "id")?, field(license, "text")?);
            let entry = merged
                .entry((id.clone(), text.clone()))
                .or_insert_with(|| CrateLicense {
                    name,
                    id,
                    text,
                    crates: BTreeSet::new(),
                });
            for user in license["used_by"].as_array().context("A license has no users")? {
                let package = &user["crate"];
                entry
                    .crates
                    .insert(format!("{} {}", field(package, "name")?, field(package, "version")?));
            }
        }
    }
    let mut licenses: Vec<CrateLicense> = merged.into_values().collect();
    licenses.sort_by(|left, right| (&left.id, left.crates.first()).cmp(&(&right.id, right.crates.first())));
    Ok(licenses)
}

/// Returns the lines of the libjpeg README from its legal section up to its references.
fn libjpeg_terms(readme: &[u8]) -> Vec<u8> {
    readme
        .split_inclusive(|&byte| byte == b'\n')
        .skip_while(|line| line.trim_ascii_end() != b"LEGAL ISSUES")
        .take_while(|line| line.trim_ascii_end() != b"REFERENCES")
        .flatten()
        .copied()
        .collect()
}

#[cfg(test)]
mod test_notices {
    use serde_json::json;

    use super::{Notices, libjpeg_terms, merge_licenses};

    #[test]
    fn a_license_text_appears_once_with_all_its_crates() {
        let license = |id: &str, text: &str, name: &str| {
            json!({
                "name": format!("{id} License"), "id": id, "text": text,
                "used_by": [{"crate": {"name": name, "version": "1.0.0"}}],
            })
        };
        let reports = [
            json!({"licenses": [license("MIT", "same\n", "b"), license("Apache-2.0", "other", "z")]}),
            json!({"licenses": [license("MIT", "same\n", "a"), license("MIT", "different", "c")]}),
        ];
        let mut notices = Notices { text: Vec::new() };
        notices.crates(&merge_licenses(&reports).expect("the reports are valid"));
        let text = String::from_utf8(notices.text).expect("the notices are text");
        let titles: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("Used by") || line.ends_with(')'))
            .collect();
        assert_eq!(
            titles,
            [
                "Apache-2.0 License (Apache-2.0)",
                "Used by: z 1.0.0",
                "MIT License (MIT)",
                "Used by: a 1.0.0, b 1.0.0",
                "MIT License (MIT)",
                "Used by: c 1.0.0",
            ]
        );
        assert_eq!(text.matches("same").count(), 1);
    }

    #[test]
    fn only_the_legal_section_of_the_libjpeg_readme_is_copied() {
        let readme = b"OVERVIEW\n\nLEGAL ISSUES\n============\nterms\n\nREFERENCES\n==========\nbooks\n";
        assert_eq!(libjpeg_terms(readme), b"LEGAL ISSUES\n============\nterms\n\n");
    }
}
