//! Lints of the Rust and shell sources. The C++ sources have [`crate::clang_tidy`].

use anyhow::{Result, ensure};
use cli_tools_xtask::CommandSpec;

use crate::cargo;
use crate::files;
use crate::options::Options;
use crate::paths::FUZZ_MANIFEST;
use crate::pool;
use crate::session::Session;

/// Runs Clippy on every target of the selected packages, and on the separate fuzz workspace of the applications.
///
/// # Errors
///
/// Returns an error for every warning.
pub fn rust(session: &Session<'_>, options: Options) -> Result<()> {
    let fix: &[&str] = if options.lint.fix {
        &["--fix", "--allow-dirty", "--allow-staged"]
    } else {
        &[]
    };
    let clippy = |selection: &[&str]| {
        session.run(
            &cargo::command(session, "clippy")
                .args(selection.iter().copied())
                .arg("--all-targets")
                .args(fix.iter().copied())
                .args(["--", "-D", "warnings"]),
        )
    };
    clippy(&cargo::selection(options.scope))?;
    if options.scope.includes_applications() {
        clippy(&["--manifest-path", FUZZ_MANIFEST])?;
    }
    Ok(())
}

/// Runs shellcheck on every shell script, following the files they source.
///
/// # Errors
///
/// Returns an error for every finding.
pub fn shell(session: &Session<'_>, _options: Options) -> Result<()> {
    let files = files::matching(session.project, &["*.sh"])?;
    let commands: Vec<CommandSpec> = files
        .iter()
        .map(|file| {
            CommandSpec::new("shellcheck", &session.project.root)
                .arg("--external-sources")
                .arg(file)
        })
        .collect();
    if !session.executes() {
        return commands.first().map_or(Ok(()), |command| session.run(command));
    }
    let passed = pool::run(&commands, session.jobs, |_, output| {
        if !output.success {
            session.note(format!("{}{}", output.stdout, output.stderr).trim_end())?;
        }
        Ok(output.success)
    })?;
    let failed = passed.iter().filter(|passed| !**passed).count();
    ensure!(
        failed == 0,
        "shellcheck found problems in {failed} of {} scripts",
        files.len()
    );
    Ok(())
}

#[cfg(test)]
mod test_commands {
    use std::path::PathBuf;

    use super::rust;
    use crate::options::{LintOptions, Options, Scope};
    use crate::paths::Project;
    use crate::session::Session;

    /// Returns the commands of the Rust lint.
    fn planned(scope: Scope, fix: bool) -> Vec<String> {
        let project = Project::native(PathBuf::from("/repo"));
        let session = Session::recording(&project, 4);
        let lint = LintOptions {
            fix,
            ..LintOptions::default()
        };
        let options = Options {
            scope,
            lint,
            ..Options::default()
        };
        rust(&session, options).expect("the commands can be planned");
        session.recorded()
    }

    #[test]
    fn a_full_lint_checks_the_workspace_in_one_command() {
        assert_eq!(
            planned(Scope::All, false),
            [
                "CARGO_BUILD_JOBS=4 cargo clippy --workspace --all-features --all-targets -- -D warnings",
                "CARGO_BUILD_JOBS=4 cargo clippy --manifest-path rust/fuzz/Cargo.toml --all-targets -- -D warnings",
            ]
        );
    }

    #[test]
    fn a_scope_leaves_the_packages_of_the_other_projects_out() {
        let applications = planned(Scope::Applications, true);
        assert_eq!(applications.len(), 2);
        assert!(applications[0].contains("--workspace --exclude image-control-dsp "));
        assert!(
            applications
                .iter()
                .all(|command| command.contains(" --fix --allow-dirty "))
        );
        let plugins = planned(Scope::Plugins, false);
        assert_eq!(plugins.len(), 1);
        assert!(plugins[0].contains("clippy --package image-control-dsp "));
        assert!(!plugins[0].contains("--workspace"));
    }
}
