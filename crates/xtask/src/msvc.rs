//! The Visual Studio x64 developer environment for Ninja builds from an ordinary shell on Windows.
//!
//! The environment is loaded once per run and passed only to the commands that need it,
//! since Cargo rebuilds native crates when variables such as `INCLUDE` come and go.
//! Those commands start through the hidden `with-msvc` subcommand,
//! which keeps the many variables out of the logged command lines.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, anyhow, ensure};
use cli_tools_xtask::{CommandSpec, command_exists};

/// The subcommand that starts a command in the developer environment, which the workflows use too.
pub const SUBCOMMAND: &str = "with-msvc";

/// Carries the changed variables to the hidden subcommand. The runner leaves `XTASK_` variables out of its logs.
const ENVIRONMENT_VARIABLE: &str = "XTASK_MSVC_ENVIRONMENT";

/// The changed variables as a JSON object, or the reason that they could not be loaded.
static ENVIRONMENT: OnceLock<Result<String, String>> = OnceLock::new();

/// Returns the command in the developer environment, or unchanged when `cl` is already on `PATH`.
///
/// # Errors
///
/// Returns an error when Visual Studio with the C++ tools cannot be found.
pub fn with_environment(command: CommandSpec) -> Result<CommandSpec> {
    if command_exists("cl") {
        return Ok(command);
    }
    let environment = ENVIRONMENT
        .get_or_init(|| {
            load()
                .and_then(|variables| Ok(serde_json::to_string(&variables)?))
                .map_err(|error| format!("{error:#}"))
        })
        .as_ref()
        .map_err(|error| anyhow!("{error}"))?;
    let runner = std::env::current_exe().context("Failed to find the running xtask binary")?;
    let mut wrapped = CommandSpec::new(runner.to_string_lossy(), command.cwd)
        .args([SUBCOMMAND, "--"])
        .arg(command.program)
        .args(command.args)
        .env(ENVIRONMENT_VARIABLE, environment);
    wrapped.env_set.extend(command.env_set);
    wrapped.env_remove = command.env_remove;
    Ok(wrapped)
}

/// Runs the subcommand: starts `command` in the developer environment and returns its exit code.
/// The task runner passes the environment on, and any other caller gets a new one.
/// Without a need for it, on macOS or with `cl` on `PATH`, the command starts unchanged.
///
/// # Errors
///
/// Returns an error when the environment cannot be loaded, or the command cannot start.
pub fn run(command: &[OsString]) -> Result<ExitCode> {
    let (program, arguments) = command.split_first().context("with-msvc needs a command")?;
    let variables = if let Ok(environment) = std::env::var(ENVIRONMENT_VARIABLE) {
        serde_json::from_str(&environment)?
    } else if cfg!(windows) && !command_exists("cl") {
        load()?
    } else {
        BTreeMap::new()
    };
    let status = Command::new(program)
        .args(arguments)
        .envs(&variables)
        .env_remove(ENVIRONMENT_VARIABLE)
        .status()
        .with_context(|| format!("Failed to start {}", program.display()))?;
    Ok(status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from))
}

/// Runs the Visual Studio setup script and returns the variables that it added or changed.
fn load() -> Result<BTreeMap<String, String>> {
    let program_files = std::env::var("ProgramFiles(x86)").context("ProgramFiles(x86) is not set")?;
    let vswhere = Path::new(&program_files).join("Microsoft Visual Studio/Installer/vswhere.exe");
    ensure!(
        vswhere.is_file(),
        "cl is not on PATH and {} is missing. Install Visual Studio with the C++ tools",
        vswhere.display()
    );
    let output = Command::new(&vswhere)
        .args(["-latest", "-products", "*", "-requires"])
        .arg("Microsoft.VisualStudio.Component.VC.Tools.x86.x64")
        .args(["-property", "installationPath", "-utf8"])
        .output()?;
    let installation = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    ensure!(
        !installation.is_empty(),
        "No Visual Studio installation with the C++ tools found"
    );

    // A batch file avoids the quoting problems of passing a path with spaces through cmd /c.
    let mut script = tempfile::Builder::new().suffix(".bat").tempfile()?;
    write!(
        script,
        "@echo off\r\ncall \"{installation}\\VC\\Auxiliary\\Build\\vcvars64.bat\" > nul 2> nul\r\nset\r\n"
    )?;
    // cmd cannot read the script while this process still has it open for writing.
    let script = script.into_temp_path();
    let output = Command::new("cmd")
        .args(["/d", "/c"])
        .arg(script.as_os_str())
        .output()?;
    let variables = changed_variables(&String::from_utf8_lossy(&output.stdout), |name| {
        std::env::var(name).ok()
    });
    ensure!(
        variables
            .get("PATH")
            .is_some_and(|path| std::env::split_paths(path).any(|directory| directory.join("cl.exe").is_file())),
        "cl is still not on PATH after loading vcvars64.bat of {installation}"
    );
    Ok(variables)
}

/// Returns the `NAME=value` lines whose value differs from the current one, with `PATH` in upper case.
fn changed_variables(dump: &str, current: impl Fn(&str) -> Option<String>) -> BTreeMap<String, String> {
    dump.lines()
        .filter_map(|line| line.trim_end_matches('\r').split_once('='))
        // The entries of cmd for the directory of each drive have an empty name.
        .filter(|(name, _)| !name.is_empty() && !name.eq_ignore_ascii_case("PROMPT"))
        .filter(|(name, value)| current(name).as_deref() != Some(value))
        .map(|(name, value)| {
            let name = if name.eq_ignore_ascii_case("PATH") {
                "PATH"
            } else {
                name
            };
            (name.to_owned(), value.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod test_changed_variables {
    use super::changed_variables;

    #[test]
    fn only_new_and_changed_variables_are_kept() {
        let variables = changed_variables(
            "=C:=C:\\repo\r\nPath=C:\\VC;C:\\Windows\r\nHOME=C:\\me\r\nINCLUDE=a=b\r\nPROMPT=$P$G\r\n",
            |name| match name {
                "HOME" => Some("C:\\me".to_owned()),
                "Path" => Some("C:\\Windows".to_owned()),
                _ => None,
            },
        );
        assert_eq!(
            variables.into_iter().collect::<Vec<_>>(),
            [
                ("INCLUDE".to_owned(), "a=b".to_owned()),
                ("PATH".to_owned(), "C:\\VC;C:\\Windows".to_owned()),
            ]
        );
    }
}
