//! Packages the native VST3, CLAP, and Audio Unit of the Rust plugins without loading or installing any of them.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use cli_tools_xtask::CommandSpec;

use crate::cargo::Distribution;
use crate::options::{BuildType, PluginSelection};
use crate::paths::{Platform, Project, slashed};
use crate::session::Session;
use crate::user_guide::{self, Guide};

mod package;
#[cfg(test)]
mod tests;

/// `ImageControl RS`.
pub const IMAGE_CONTROL: Product = Product {
    selection: PluginSelection::ImageControl,
    package: "image-control-plugin-rs",
    library: "image_control_plugin_rs",
    name: "ImageControl RS",
    bundle_id: "com.esgrove.imagecontrol-rs-own",
    audio_unit: "image-control",
    audio_unit_subtype: "Egir",
    installer: "ImageControlRS",
    installer_id: "com.esgrove.imagecontrol-rs",
    guide: user_guide::IMAGE_CONTROL,
};
/// `MS Control RS`.
const MS_CONTROL: Product = Product {
    selection: PluginSelection::MsControl,
    package: "ms-control-plugin-rs",
    library: "ms_control_plugin_rs",
    name: "MS Control RS",
    bundle_id: "com.esgrove.mscontrol-rs",
    audio_unit: "ms-control",
    audio_unit_subtype: "Emsr",
    installer: "MSControlRS",
    installer_id: "com.esgrove.mscontrol-rs",
    guide: user_guide::MS_CONTROL,
};
/// Every plugin that the bundler packages.
const PRODUCTS: [Product; 2] = [IMAGE_CONTROL, MS_CONTROL];
/// Matching minimum deployment target for the Rust archive and the native AU wrapper.
const MINIMUM_MACOS_VERSION: &str = "15.0";
/// The `CMake` project of the Audio Units exposes one native, single-configuration AU target.
const AU_TARGET: &str = "ImageControlRSAUFinalize";

/// Identity of one plugin, independent of the C++ plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Product {
    /// The plugin on the command line.
    selection: PluginSelection,
    /// Cargo package.
    pub package: &'static str,
    /// Name of the compiled library without its platform prefix and extension.
    library: &'static str,
    /// Name of the bundles and their executables.
    pub name: &'static str,
    /// macOS identity of the VST3.
    bundle_id: &'static str,
    /// Name that selects the plugin in the `CMake` project of the Audio Units.
    pub audio_unit: &'static str,
    /// Component subtype of the Audio Unit.
    pub audio_unit_subtype: &'static str,
    /// Start of the installer's file name, and the name of its Windows script.
    pub installer: &'static str,
    /// Start of the package ids in the macOS installer.
    pub installer_id: &'static str,
    /// User guide that the installer adds.
    pub guide: Guide,
}

/// Paths and native configuration for packaging one plugin.
#[derive(Clone, Debug)]
pub struct BuildContext {
    /// Plugin to package.
    pub product: Product,
    /// The repository root.
    workspace: PathBuf,
    /// Cargo's artifact directory, shared by all formats.
    target: PathBuf,
    /// Plugin package version.
    pub version: String,
    /// Native host platform, never a cross-compilation destination.
    platform: Platform,
    /// Native architecture passed explicitly to the AU build.
    architecture: Architecture,
    /// Matching Rust and native wrapper configuration.
    build_type: BuildType,
    /// Build for the installers, which replaces the profile of the build type and has directories of its own.
    distribution: Option<Distribution>,
}

/// The plugin formats to package.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum FormatSelection {
    /// Every format that this platform supports.
    #[default]
    All,
    /// VST3.
    Vst3,
    /// CLAP.
    Clap,
    /// Audio Unit, on macOS.
    Au,
}

/// Independently selectable packages sharing the same Rust implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginFormat {
    Vst3,
    Clap,
    AudioUnit,
}

/// Native architectures shared by the Rust library and format wrappers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Architecture {
    Arm64,
    X86_64,
}

impl BuildContext {
    /// Describes one plugin of a checkout on this machine.
    ///
    /// # Errors
    ///
    /// Returns an error when the package version cannot be read or the architecture is unsupported.
    pub fn new(project: &Project, product: Product, build_type: BuildType) -> Result<Self> {
        let manifest = project.root.join(format!("crates/{}/Cargo.toml", product.audio_unit));
        let text =
            std::fs::read_to_string(&manifest).with_context(|| format!("Failed to read {}", manifest.display()))?;
        let version = package_version(&text).with_context(|| format!("No version in {}", manifest.display()))?;
        Ok(Self {
            product,
            workspace: project.root.clone(),
            target: project.target.clone(),
            version: version.to_owned(),
            platform: project.platform,
            architecture: Architecture::native()?,
            build_type,
            distribution: None,
        })
    }

    /// Describes the build of one plugin for the installers.
    ///
    /// # Errors
    ///
    /// Returns an error when the package version cannot be read or the platform has no installers.
    pub fn distribution(project: &Project, product: Product) -> Result<Self> {
        Ok(Self {
            distribution: Some(Distribution::new(project.platform)?),
            architecture: if project.platform == Platform::MacOs {
                Architecture::Arm64
            } else {
                Architecture::X86_64
            },
            ..Self::new(project, product, BuildType::Release)?
        })
    }

    /// Returns the `CMake` build directory of the Audio Unit on macOS.
    pub fn audio_unit_build(&self) -> Option<PathBuf> {
        (self.platform == Platform::MacOs).then(|| self.au_build())
    }

    /// Returns the command that configures the Audio Unit for this architecture and build type.
    pub fn audio_unit_configuration(&self) -> CommandSpec {
        CommandSpec::new("cmake", &self.workspace)
            .args(["-S", &slashed(&self.au_source()), "-B", &slashed(&self.au_build())])
            // Reuse the configured single-configuration generator instead of conflicting with a native test build.
            .arg(format!("-DCMAKE_BUILD_TYPE={}", self.build_type.cmake_name()))
            .arg(format!("-DCMAKE_OSX_ARCHITECTURES={}", self.architecture.cmake_name()))
            .arg(format!("-DCMAKE_OSX_DEPLOYMENT_TARGET={MINIMUM_MACOS_VERSION}"))
            .arg(format!("-DIMAGE_CONTROL_AU_PRODUCT={}", self.product.audio_unit))
            .arg(format!(
                "-DIMAGE_CONTROL_RUST_LIBRARY={}",
                self.static_library().display()
            ))
            .arg(format!("-DIMAGE_CONTROL_VERSION={}", self.version))
            // Configure the isolated host without building or running it during packaging.
            // The build for the installers has no tests.
            .arg(format!(
                "-DIMAGE_CONTROL_AU_BUILD_TESTS={}",
                if self.distribution.is_some() { "OFF" } else { "ON" }
            ))
    }

    /// Keeps all public format artifacts under the same Cargo target root.
    pub fn bundle(&self, format: PluginFormat) -> PathBuf {
        self.bundles()
            .join(format!("{}.{}", self.product.name, format.extension()))
    }

    /// Returns the directory of the finished packages.
    pub fn bundles(&self) -> PathBuf {
        self.target.join(match (self.distribution, self.build_type) {
            (Some(_), _) => "bundled-dist",
            // The tests of a Debug package can run while a Release build replaces its own.
            (None, BuildType::Debug) => "bundled-debug",
            (None, BuildType::Release) => "bundled",
        })
    }

    /// Selects the ABI-prescribed executable path without loading any platform or GUI dependency.
    ///
    /// # Errors
    ///
    /// Returns an error when the platform does not support the format.
    pub fn executable(&self, bundle: &Path, format: PluginFormat) -> Result<PathBuf> {
        match (self.platform, format) {
            (Platform::MacOs, _) => Ok(bundle.join("Contents/MacOS").join(self.product.name)),
            (Platform::Windows, PluginFormat::Clap) => Ok(bundle.to_path_buf()),
            (Platform::Windows, PluginFormat::Vst3) => {
                let architecture = match self.architecture {
                    Architecture::Arm64 => "arm64-win",
                    Architecture::X86_64 => "x86_64-win",
                };
                Ok(bundle
                    .join("Contents")
                    .join(architecture)
                    .join(format!("{}.vst3", self.product.name)))
            }
            (Platform::Windows, PluginFormat::AudioUnit) => bail!("Audio Unit packaging requires macOS"),
            (Platform::Other, _) => bail!("Packaging the Rust plugins supports macOS and Windows"),
        }
    }

    /// Returns the directory of the compiled libraries.
    fn libraries(&self) -> PathBuf {
        self.distribution.map_or_else(
            || self.target.join(self.build_type.cargo_directory()),
            |distribution| distribution.directory(&self.target),
        )
    }

    /// Selects the `CMake` source of `ImageControl RS` without depending on the invoking directory.
    fn au_source(&self) -> PathBuf {
        self.workspace.join("crates/plugin-framework/au")
    }

    /// Separates the native AU configurations of every plugin and profile,
    /// so a previous profile cannot satisfy another invocation.
    fn au_build(&self) -> PathBuf {
        self.target
            .join(format!("{}-au", self.product.audio_unit))
            .join(self.architecture.cmake_name())
            .join(if self.distribution.is_some() {
                "dist"
            } else {
                self.build_type.cargo_directory()
            })
    }

    /// Uses the sibling `CMake` project's stable, explicitly documented bundle output.
    fn au_bundle(&self) -> PathBuf {
        self.au_build().join(format!("{}.component", self.product.name))
    }

    /// Locates only the requested profile's Cargo cdylib, never a previously bundled copy.
    fn dynamic_library(&self) -> PathBuf {
        let filename = match self.platform {
            Platform::MacOs => format!("lib{}.dylib", self.product.library),
            Platform::Windows | Platform::Other => format!("{}.dll", self.product.library),
        };
        self.libraries().join(filename)
    }

    /// Selects the matching-profile static archive consumed by the native macOS AU target.
    fn static_library(&self) -> PathBuf {
        self.libraries().join(format!("lib{}.a", self.product.library))
    }
}

impl FormatSelection {
    /// Returns the selected formats that the platform supports.
    ///
    /// # Errors
    ///
    /// Rejects an Audio Unit anywhere but on macOS, and every format on an unsupported platform.
    pub fn formats(self, platform: Platform) -> Result<Vec<PluginFormat>> {
        Ok(match (self, platform) {
            (_, Platform::Other) => bail!("Packaging the Rust plugins supports macOS and Windows"),
            (Self::All, Platform::MacOs) => vec![PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::AudioUnit],
            (Self::All, Platform::Windows) => vec![PluginFormat::Vst3, PluginFormat::Clap],
            (Self::Vst3, _) => vec![PluginFormat::Vst3],
            (Self::Clap, _) => vec![PluginFormat::Clap],
            (Self::Au, Platform::MacOs) => vec![PluginFormat::AudioUnit],
            (Self::Au, Platform::Windows) => bail!("Audio Unit packaging requires macOS"),
        })
    }
}

impl PluginFormat {
    /// Returns the conventional artifact extension without a leading dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Vst3 => "vst3",
            Self::Clap => "clap",
            Self::AudioUnit => "component",
        }
    }
}

impl Architecture {
    /// Selects the running bundler's architecture rather than an unrelated `CMake` default.
    fn native() -> Result<Self> {
        if cfg!(target_arch = "aarch64") {
            Ok(Self::Arm64)
        } else if cfg!(target_arch = "x86_64") {
            Ok(Self::X86_64)
        } else {
            bail!("Packaging the Rust plugins requires arm64 or x86_64")
        }
    }

    /// Maps Rust's architecture to `CMake`'s macOS architecture spelling.
    const fn cmake_name(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64",
            Self::X86_64 => "x86_64",
        }
    }
}

/// Returns the products of a selection, `ImageControl RS` first.
pub fn products(selection: PluginSelection) -> impl Iterator<Item = Product> {
    PRODUCTS
        .into_iter()
        .filter(move |product| selection == PluginSelection::All || product.selection == selection)
}

/// Builds one plugin unless told otherwise, packages its formats, and returns the paths of the packages.
/// Signing and validation are left to the caller.
///
/// # Errors
///
/// Returns an error when a build fails, or an artifact of the build type is missing or outdated.
pub fn run(
    session: &Session<'_>,
    context: &BuildContext,
    formats: FormatSelection,
    no_build: bool,
) -> Result<Vec<PathBuf>> {
    let formats = formats.formats(context.platform)?;
    if !no_build {
        for command in build_commands(context, &formats) {
            if session.executes() && command.program == "cmake" {
                package::require_file(&context.static_library(), "matching-profile Rust static library")?;
            }
            session.run(&command)?;
        }
    }
    if !session.executes() {
        return Ok(formats.into_iter().map(|format| context.bundle(format)).collect());
    }
    package::validate_inputs(context, &formats)?;
    formats
        .into_iter()
        .map(|format| package::package(context, format))
        .collect()
}

/// Returns the version that a Cargo manifest states.
fn package_version(manifest: &str) -> Option<&str> {
    manifest
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
}

/// Plans every compilation of the formats.
fn build_commands(context: &BuildContext, formats: &[PluginFormat]) -> Vec<CommandSpec> {
    let mut cargo = CommandSpec::new("cargo", &context.workspace)
        .env("CARGO_TARGET_DIR", slashed(&context.target))
        .args(["build", "-p", context.product.package, "--lib"]);
    cargo = match context.distribution {
        Some(distribution) => distribution.configure(cargo),
        None => cargo.args(context.build_type.cargo_arguments().iter().copied()),
    };
    if context.platform == Platform::MacOs {
        cargo = cargo.env("MACOSX_DEPLOYMENT_TARGET", MINIMUM_MACOS_VERSION);
    }
    let mut commands = vec![cargo];
    if formats.contains(&PluginFormat::AudioUnit) {
        let directory = slashed(&context.au_build());
        let build_type = context.build_type.cmake_name();
        commands.push(context.audio_unit_configuration());
        commands.push(
            CommandSpec::new("cmake", &context.workspace)
                .args(["--build", &directory, "--config", build_type, "--target", AU_TARGET]),
        );
    }
    commands
}
