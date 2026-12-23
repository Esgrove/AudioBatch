//! Command line arguments of `audiobatch-rs`.
//!
//! The analysis options, their short forms, and their validation messages are the same
//! as those of the C++ `audiobatch` CLI, so `cargo xtask parity` can run both with the same arguments.
//! The normalization options are checked after parsing, so their errors can use those messages.
//!
//! The plugin listing is the `list` subcommand, and shell completions the `completion` subcommand,
//! the same as in the C++ CLI, so each has its own help and its own options.
//! Analysis options given before `list` make it an input path, the same as for any other subcommand name.
//! `cargo xtask parity` does not compare plugin listings.

use std::path::PathBuf;
use std::thread;

use audiobatch_core::SortMode;
use audiobatch_core::normalize::{
    MAXIMUM_TARGET_LUFS, MAXIMUM_TARGET_PEAK_DBFS, MINIMUM_TARGET_LUFS, MINIMUM_TARGET_PEAK_DBFS, NormalizationMode,
    NormalizationOptions,
};
use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

/// Lowest upper limit for the worker count, used on machines with few cores.
const MINIMUM_WORKER_LIMIT: usize = 64;

/// Analyze audio files for sample peak, true peak, and integrated loudness (EBU R128).
#[derive(Parser, Debug, Clone)]
#[command(
    name = "audiobatch-rs",
    author,
    version = env!("VERSION_INFO"),
    args_conflicts_with_subcommands = true
)]
pub struct CliArgs {
    /// Subcommand to run instead of the analysis
    #[command(subcommand)]
    pub command: Option<CliCommand>,

    /// Files and directories to analyze, the current directory when none are given
    #[arg(value_hint = clap::ValueHint::AnyPath)]
    pub paths: Vec<PathBuf>,

    /// Recurse into directories
    #[arg(short = 'r', long = "recurse")]
    pub recurse: bool,

    /// Ignore cached analysis and re-analyze files
    #[arg(short = 'f', long)]
    pub refresh: bool,

    /// Normalize analyzed files, then report the re-analyzed output peaks
    #[arg(short = 'n', long)]
    pub normalize: bool,

    /// Let normalize replace an existing output file
    #[arg(short = 'F', long)]
    pub force: bool,

    /// Permanently delete replaced originals instead of moving them to the trash
    #[arg(short = 'D', long, env = "AUDIOBATCH_DELETE", value_parser = clap::builder::BoolishValueParser::new())]
    pub delete: bool,

    /// Normalize to this sample peak, -12 to 0 (default 0)
    #[arg(long, value_name = "DBFS", allow_hyphen_values = true)]
    pub peak: Option<String>,

    /// Normalize to this integrated loudness, -24 to -6, with a -0.3 dBTP ceiling
    #[arg(long, value_name = "LUFS", allow_hyphen_values = true)]
    pub lufs: Option<String>,

    /// Override worker count
    #[arg(short = 'j', long, value_name = "COUNT", value_parser = parse_worker_count)]
    pub jobs: Option<usize>,

    /// Sort by peak, lufs, name, or path
    #[arg(short = 's', long, value_name = "MODE", default_value = "peak", value_parser = parse_sort_mode)]
    pub sort: SortMode,

    /// Sort in descending order
    #[arg(short = 'S', long)]
    pub reverse: bool,

    /// Print results as table, csv, or json
    #[arg(short = 'o', long, value_enum, ignore_case = true, value_name = "FORMAT", default_value_t = OutputFormat::Table)]
    pub output: OutputFormat,
}

/// Processing options reuse discovery and reporting without accepting nested subcommands.
#[derive(Args, Debug, Clone, PartialEq, Eq)]
pub struct ProcessArgs {
    /// Saved chain preset name or native preset file path
    #[arg(short = 'p', long, value_name = "PRESET", required = true)]
    pub preset: String,

    /// Files and directories to process, the current directory when none are given
    #[arg(value_hint = clap::ValueHint::AnyPath)]
    pub paths: Vec<PathBuf>,

    /// Recurse into directories
    #[arg(short = 'r', long)]
    pub recurse: bool,

    /// Ignore cached analysis and re-analyze files
    #[arg(short = 'f', long)]
    pub refresh: bool,

    /// Normalize before the plugin chain (default peak target 0 dBFS)
    #[arg(short = 'n', long)]
    pub normalize: bool,

    /// Let processing replace an existing output file
    #[arg(short = 'F', long)]
    pub force: bool,

    /// Permanently delete replaced originals instead of moving them to the trash
    #[arg(short = 'D', long, env = "AUDIOBATCH_DELETE", value_parser = clap::builder::BoolishValueParser::new())]
    pub delete: bool,

    /// Normalize to this sample peak, -12 to 0 (default 0)
    #[arg(long, value_name = "DBFS", allow_hyphen_values = true)]
    pub peak: Option<String>,

    /// Normalize to this integrated loudness, -24 to -6, with a -0.3 dBTP ceiling
    #[arg(long, value_name = "LUFS", allow_hyphen_values = true)]
    pub lufs: Option<String>,

    /// Override worker count
    #[arg(short = 'j', long, value_name = "COUNT", value_parser = parse_worker_count)]
    pub jobs: Option<usize>,

    /// Sort by peak, lufs, name, or path
    #[arg(short = 's', long, value_name = "MODE", default_value = "peak", value_parser = parse_sort_mode)]
    pub sort: SortMode,

    /// Sort in descending order
    #[arg(short = 'S', long)]
    pub reverse: bool,

    /// Print results as table, csv, or json
    #[arg(short = 'o', long, value_enum, ignore_case = true, value_name = "FORMAT", default_value_t = OutputFormat::Table)]
    pub output: OutputFormat,
}

/// Options of the `list` subcommand.
#[derive(Args, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PluginListing {
    /// Scan for new or changed plugins before listing them
    #[arg(short = 'R', long)]
    pub rescan: bool,

    /// Arrange the plugins in one table, or in sections by manufacturer, type, or format
    #[arg(
        short = 'g',
        long = "group-by",
        value_enum,
        ignore_case = true,
        value_name = "MODE",
        default_value_t
    )]
    pub grouping: PluginGrouping,
}

/// Formats for the analysis results printed to stdout.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Aligned columns for reading in a terminal.
    #[default]
    Table,
    /// One header row and one row per file, for spreadsheets.
    Csv,
    /// An array with one object per file, for scripts.
    Json,
}

/// How the plugin listing arranges the plugins.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PluginGrouping {
    /// One alphabetical table.
    #[default]
    Name,
    /// One section per manufacturer.
    Manufacturer,
    /// One section per processing type, such as Dynamics or EQ.
    Type,
    /// One section per plugin format.
    Format,
}

/// Subcommands that run instead of the analysis.
#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    /// Render audio through a saved plugin chain as 16-bit AIFF
    Process(ProcessArgs),

    /// List the available VST3 and CLAP plugins
    #[command(name = "list")]
    List(PluginListing),

    /// Generate shell completion script
    #[command(name = "completion")]
    Completion {
        /// Shell to generate completion for
        #[arg(value_enum, ignore_case = true)]
        shell: Shell,

        /// Install completion script to the shell's completion directory
        #[arg(short = 'I', long)]
        install: bool,

        /// Print where the completion script was installed
        #[arg(short = 'v', long)]
        verbose: bool,
    },
}

impl CliArgs {
    /// Returns the number of worker threads, the CPU count unless overridden.
    #[must_use]
    pub fn worker_count(&self) -> usize {
        self.jobs.unwrap_or_else(available_cpus)
    }

    /// Returns the normalization options of `--normalize`, or `None` without it.
    ///
    /// Keeps the default 0 dBFS sample peak target when neither `--peak` nor `--lufs` is given.
    ///
    /// # Errors
    ///
    /// Returns an error message when `--force`, `--delete`, `--peak`, or `--lufs` is given without `--normalize`,
    /// when both targets are given, or when a target is not a number in its range.
    pub fn normalization(&self) -> Result<Option<NormalizationOptions>, String> {
        if self.force && !self.normalize {
            return Err(String::from("--force can only be used with --normalize"));
        }
        if self.delete && !self.normalize {
            return Err(String::from("--delete can only be used with --normalize"));
        }
        if (self.peak.is_some() || self.lufs.is_some()) && !self.normalize {
            return Err(String::from("--peak and --lufs can only be used with --normalize"));
        }
        if !self.normalize {
            return Ok(None);
        }
        let mut options = NormalizationOptions {
            overwrite_existing: self.force,
            ..NormalizationOptions::default()
        };
        match (&self.peak, &self.lufs) {
            (Some(_), Some(_)) => return Err(String::from("--peak and --lufs cannot be used together")),
            (Some(peak), None) => {
                options.mode = NormalizationMode::Peak;
                options.target_peak_dbfs =
                    parse_target_level("--peak", peak, MINIMUM_TARGET_PEAK_DBFS, MAXIMUM_TARGET_PEAK_DBFS)?;
            }
            (None, Some(lufs)) => {
                options.mode = NormalizationMode::Loudness;
                options.target_lufs = parse_target_level("--lufs", lufs, MINIMUM_TARGET_LUFS, MAXIMUM_TARGET_LUFS)?;
            }
            (None, None) => {}
        }
        Ok(Some(options))
    }
}

impl ProcessArgs {
    /// Supplies common analysis and pre-chain normalization options without conflating output replacement.
    #[must_use]
    pub fn analysis_args(&self) -> CliArgs {
        CliArgs {
            command: None,
            paths: self.paths.clone(),
            recurse: self.recurse,
            refresh: self.refresh,
            normalize: self.normalize,
            force: false,
            delete: false,
            peak: self.peak.clone(),
            lufs: self.lufs.clone(),
            jobs: self.jobs,
            sort: self.sort,
            reverse: self.reverse,
            output: self.output,
        }
    }
}

/// Parses a target level for `--peak` or `--lufs` within the given range.
///
/// Accepts an optional sign, digits, and at most one decimal point.
/// Exponents, infinities, and other forms Rust's float parser allows are rejected.
fn parse_target_level(option: &str, value: &str, minimum: f64, maximum: f64) -> Result<f64, String> {
    let text = value.trim();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let numeric = !digits.is_empty()
        && digits
            .chars()
            .all(|character| character.is_ascii_digit() || character == '.')
        && digits.chars().any(|character| character.is_ascii_digit())
        && digits.matches('.').count() <= 1;
    let target = numeric
        .then(|| text.parse::<f64>().ok())
        .flatten()
        .ok_or_else(|| format!("{option} needs a number, for example {option} {minimum}"))?;
    if target < minimum || target > maximum {
        return Err(format!("{option} must be between {minimum} and {maximum}"));
    }
    Ok(target)
}

/// Returns the number of CPUs available to the process.
fn available_cpus() -> usize {
    thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// Returns the highest accepted worker count.
/// The pool creates every worker up front, so the count is capped well above any useful value.
fn maximum_worker_count() -> usize {
    MINIMUM_WORKER_LIMIT.max(available_cpus() * 4)
}

/// Parses and validates the worker count option.
fn parse_worker_count(value: &str) -> Result<usize, String> {
    let text = value.trim();
    if text.is_empty() || !text.chars().all(|character| character.is_ascii_digit()) {
        return Err(String::from("Worker count must be a whole number greater than zero"));
    }
    let maximum = maximum_worker_count();
    let count = text
        .parse::<usize>()
        .map_err(|_| format!("Worker count must be at most {maximum}"))?;
    if count == 0 {
        return Err(String::from("Worker count must be greater than zero"));
    }
    if count > maximum {
        return Err(format!("Worker count must be at most {maximum}"));
    }
    Ok(count)
}

/// Parses a sort mode name.
fn parse_sort_mode(value: &str) -> Result<SortMode, String> {
    value.parse()
}

#[cfg(test)]
mod test_parse_arguments {
    use super::*;
    use clap::CommandFactory;

    /// Parses the arguments after the program name.
    fn parse(arguments: &[&str]) -> Result<CliArgs, clap::Error> {
        CliArgs::try_parse_from(std::iter::once("audiobatch-rs").chain(arguments.iter().copied()))
    }

    #[test]
    fn defaults_without_options() {
        let args = parse(&[]).expect("parses");
        assert_eq!(args.paths, Vec::<PathBuf>::new());
        assert!(!args.recurse);
        assert!(!args.refresh);
        assert_eq!(args.sort, SortMode::Peak);
        assert_eq!(args.output, OutputFormat::Table);
        assert!(args.worker_count() >= 1);
    }

    #[test]
    fn short_and_long_options_parse() {
        let args = parse(&[
            "-r",
            "--refresh",
            "-j",
            "3",
            "--sort",
            "lufs",
            "--reverse",
            "-o",
            "json",
            "a.wav",
        ])
        .expect("parses");
        assert!(args.recurse);
        assert!(args.refresh);
        assert_eq!(args.jobs, Some(3));
        assert_eq!(args.sort, SortMode::Loudness);
        assert!(args.reverse);
        assert_eq!(args.output, OutputFormat::Json);
        assert_eq!(args.paths, vec![PathBuf::from("a.wav")]);
        assert_eq!(parse(&["-o", "CSV"]).expect("parses").output, OutputFormat::Csv);
    }

    #[test]
    fn invalid_worker_counts_are_rejected() {
        assert!(parse(&["-j", "0"]).is_err());
        assert!(parse(&["-j", "abc"]).is_err());
        assert!(parse(&["-j", "99999999999999999999"]).is_err());
        assert!(parse(&["--jobs=-1"]).is_err());
    }

    #[test]
    fn unknown_values_are_rejected() {
        assert!(parse(&["--sort", "size"]).is_err());
        assert!(parse(&["--output", "xml"]).is_err());
    }

    /// Parses the arguments and returns the normalization options or their error.
    fn normalization(arguments: &[&str]) -> Result<Option<NormalizationOptions>, String> {
        parse(arguments).expect("parses").normalization()
    }

    #[test]
    fn normalize_defaults_to_a_zero_peak_target() {
        assert!(normalization(&[]).expect("valid").is_none());
        let options = normalization(&["-n"]).expect("valid").expect("normalizes");
        assert_eq!(options.mode, NormalizationMode::Peak);
        assert!(options.target_peak_dbfs.abs() < f64::EPSILON);
        assert!(!options.overwrite_existing);
    }

    #[test]
    fn normalize_targets_parse() {
        let options = normalization(&["--normalize", "--peak", "-1.5", "-F"])
            .expect("valid")
            .expect("normalizes");
        assert_eq!(options.mode, NormalizationMode::Peak);
        assert!((options.target_peak_dbfs + 1.5).abs() < f64::EPSILON);
        assert!(options.overwrite_existing);

        let options = normalization(&["-n", "--lufs", "-16"])
            .expect("valid")
            .expect("normalizes");
        assert_eq!(options.mode, NormalizationMode::Loudness);
        assert!((options.target_lufs + 16.0).abs() < f64::EPSILON);
    }

    #[test]
    fn delete_options_parse() {
        for option in ["-D", "--delete"] {
            assert!(parse(&["-n", option]).expect("parses").delete);
            assert_eq!(
                normalization(&[option]).err().as_deref(),
                Some("--delete can only be used with --normalize")
            );
        }
    }

    #[test]
    fn normalize_options_need_normalize() {
        assert_eq!(
            normalization(&["--force"]).err().as_deref(),
            Some("--force can only be used with --normalize")
        );
        assert_eq!(
            normalization(&["--peak", "-1"]).err().as_deref(),
            Some("--peak and --lufs can only be used with --normalize")
        );
    }

    #[test]
    fn invalid_normalize_targets_are_rejected() {
        assert_eq!(
            normalization(&["-n", "--peak", "-1", "--lufs", "-14"]).err().as_deref(),
            Some("--peak and --lufs cannot be used together")
        );
        assert_eq!(
            normalization(&["-n", "--peak", "loud"]).err().as_deref(),
            Some("--peak needs a number, for example --peak -12")
        );
        assert_eq!(
            normalization(&["-n", "--peak", "1"]).err().as_deref(),
            Some("--peak must be between -12 and 0")
        );
        assert_eq!(
            normalization(&["-n", "--lufs", "-30"]).err().as_deref(),
            Some("--lufs must be between -24 and -6")
        );
        assert!(normalization(&["-n", "--lufs", "1e1"]).is_err());
        assert!(normalization(&["-n", "--lufs", "-1.2.3"]).is_err());
    }

    #[test]
    fn process_keeps_output_policy_separate_from_prechain_normalization() {
        let args = parse(&["process", "-p", "Master", "-rFDj2", "-o", "json", "song.wav"]).expect("parses");
        let Some(CliCommand::Process(process)) = args.command else {
            panic!("process command");
        };
        assert_eq!(process.preset, "Master");
        assert!(process.force && process.delete && process.recurse);
        assert_eq!(process.jobs, Some(2));
        assert!(
            process
                .analysis_args()
                .normalization()
                .expect("valid without normalize")
                .is_none()
        );
        assert!(parse(&["process"]).is_err());
        assert!(parse(&["-r", "process"]).expect("path").command.is_none());
    }

    #[test]
    fn completion_command_parses() {
        let args = parse(&["completion", "zsh", "-I", "--verbose"]).expect("parses");
        assert_eq!(
            args.command,
            Some(CliCommand::Completion {
                shell: Shell::Zsh,
                install: true,
                verbose: true,
            })
        );
        assert!(parse(&["completion", "tcsh"]).is_err());
    }

    #[test]
    fn list_command_parses_its_options() {
        let args = parse(&["list"]).expect("parses");
        assert_eq!(args.command, Some(CliCommand::List(PluginListing::default())));
        let args = parse(&["list", "-R", "--group-by", "Manufacturer"]).expect("parses");
        assert_eq!(
            args.command,
            Some(CliCommand::List(PluginListing {
                rescan: true,
                grouping: PluginGrouping::Manufacturer,
            }))
        );
        let args = parse(&["list", "-g", "type"]).expect("parses");
        assert_eq!(
            args.command,
            Some(CliCommand::List(PluginListing {
                rescan: false,
                grouping: PluginGrouping::Type,
            }))
        );
    }

    #[test]
    fn list_command_rejects_analysis_options_and_unknown_groupings() {
        assert!(parse(&["list", "-g", "size"]).is_err());
        assert!(parse(&["list", "-r"]).is_err());
        assert!(parse(&["list", "--sort", "name"]).is_err());
        assert!(parse(&["list", "a.wav"]).is_err());
        let args = parse(&["-r", "list"]).expect("parses");
        assert_eq!(args.command, None);
        assert_eq!(args.paths, vec![PathBuf::from("list")]);
        assert!(parse(&["-R"]).is_err());
        assert!(parse(&["--group-by", "type"]).is_err());
    }

    #[test]
    fn paths_without_a_command_still_parse() {
        let args = parse(&["a.wav", "b.flac"]).expect("parses");
        assert_eq!(args.command, None);
        assert_eq!(args.paths, vec![PathBuf::from("a.wav"), PathBuf::from("b.flac")]);
    }

    #[test]
    fn clap_command_is_valid() {
        CliArgs::command().debug_assert();
    }
}
