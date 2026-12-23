//! Strict bundler arguments and native format selection, independent of build tool execution.

use std::error::Error;

use crate::{PRODUCTS, Platform, PluginFormat, Product, Profile};

/// Help is processed before metadata, builds, or artifact access.
pub const USAGE: &str = "Usage: image-control-xtask bundle <PACKAGE> [OPTIONS]

Packages native formats without installing or loading the plugin.
Debug is the default. Packages are written to Cargo's target directory under bundled/.

PACKAGES:
    image-control-plugin-rs     ImageControl RS as VST3, CLAP, and AU.
    ms-control-plugin-rs        MS Control RS as VST3 and CLAP.

OPTIONS:
    -h, --help                  Show help without running build tools.
    -r, --release               Build and package the Release profile.
    -d, --debug                 Build and package the Debug profile (default).
    -N, --no-build              Package existing matching-profile artifacts without compiling.
    -f, --format <FORMAT>       all, vst3, clap, or au (default: all).
                               all means every format of the plugin on this platform.
                               AU requires macOS.

Relative CARGO_TARGET_DIR paths are resolved from the invoking directory.
The bundler leaves final signing and validation to the project scripts.";

/// Compilation and artifact choices for one invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Plugin to package.
    pub product: &'static Product,
    /// Cargo and `CMake` configuration selected together.
    pub profile: Profile,
    /// Suppresses every compilation and `CMake` configuration command.
    pub no_build: bool,
    /// Native format subset selected by the caller.
    pub formats: FormatSelection,
}

/// User-facing format selection, resolved against the native platform before builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatSelection {
    All,
    One(PluginFormat),
}

impl Options {
    /// Parses the command, the package of a plugin, and genuine short/long options before performing any work.
    ///
    /// # Errors
    ///
    /// Returns the usage text when the command or a known package is missing,
    /// and rejects conflicting profiles, a missing, repeated, or unsupported format, and unknown arguments.
    pub fn parse(arguments: &[String]) -> Result<Option<Self>, Box<dyn Error>> {
        if arguments
            .iter()
            .any(|argument| argument == "-h" || argument == "--help")
        {
            return Ok(None);
        }
        let mut arguments = arguments.iter().map(String::as_str);
        if arguments.next() != Some("bundle") {
            return Err(USAGE.into());
        }
        let package = arguments.next();
        let product = PRODUCTS
            .into_iter()
            .find(|product| Some(product.package) == package)
            .ok_or(USAGE)?;
        let mut options = Self {
            product,
            profile: Profile::Debug,
            no_build: false,
            formats: FormatSelection::All,
        };
        let mut selected_profile = None;
        let mut selected_format = false;
        while let Some(argument) = arguments.next() {
            match argument {
                "-r" | "--release" | "-d" | "--debug" => {
                    let profile = if matches!(argument, "-r" | "--release") {
                        Profile::Release
                    } else {
                        Profile::Debug
                    };
                    if selected_profile.is_some_and(|selected| selected != profile) {
                        return Err("--debug and --release cannot be combined".into());
                    }
                    selected_profile = Some(profile);
                    options.profile = profile;
                }
                "-N" | "--no-build" => options.no_build = true,
                "-f" | "--format" => {
                    let value = arguments.next().ok_or("--format requires all, vst3, clap, or au")?;
                    options.formats = parse_format(value, &mut selected_format)?;
                }
                _ => {
                    if let Some(value) = argument.strip_prefix("--format=") {
                        options.formats = parse_format(value, &mut selected_format)?;
                    } else {
                        return Err(format!("unsupported bundler argument: {argument}").into());
                    }
                }
            }
        }
        Ok(Some(options))
    }
}

impl FormatSelection {
    /// Rejects unsupported spellings rather than silently omitting a requested format.
    fn parse(value: &str) -> Result<Self, Box<dyn Error>> {
        match value {
            "all" => Ok(Self::All),
            "vst3" => Ok(Self::One(PluginFormat::Vst3)),
            "clap" => Ok(Self::One(PluginFormat::Clap)),
            "au" => Ok(Self::One(PluginFormat::AudioUnit)),
            _ => Err(format!("unsupported plugin format: {value}. Expected all, vst3, clap, or au").into()),
        }
    }

    /// Expands all to only the formats that the plugin has on the native host.
    ///
    /// # Errors
    ///
    /// Rejects an explicit Audio Unit selection on Windows, and for a plugin without an Audio Unit.
    pub fn select(self, product: &Product, platform: Platform) -> Result<Vec<PluginFormat>, Box<dyn Error>> {
        match (self, platform) {
            (Self::One(PluginFormat::AudioUnit), Platform::MacOs) if !product.has_audio_unit => {
                Err(format!("{} has no Audio Unit", product.name).into())
            }
            (Self::All, Platform::MacOs) if product.has_audio_unit => {
                Ok(vec![PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::AudioUnit])
            }
            (Self::All, _) => Ok(vec![PluginFormat::Vst3, PluginFormat::Clap]),
            (Self::One(PluginFormat::AudioUnit), Platform::Windows) => {
                Err("Audio Unit packaging requires macOS".into())
            }
            (Self::One(format), _) => Ok(vec![format]),
        }
    }
}

/// Rejects repeated format selectors so conflicting arguments never package an unintended subset.
fn parse_format(value: &str, selected: &mut bool) -> Result<FormatSelection, Box<dyn Error>> {
    if *selected {
        return Err("specify --format only once".into());
    }
    *selected = true;
    FormatSelection::parse(value)
}
