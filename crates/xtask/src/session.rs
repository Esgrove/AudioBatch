//! Runs the commands of one task, or only records them for a dry run or a test.

use std::fs::File;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, PoisonError};

use anyhow::{Context as _, Result, ensure};
use cli_tools_xtask::{CommandSpec, TaskContext, run_capture};

use crate::msvc;
use crate::paths::{Platform, Project};

/// The commands of one task in one repository checkout.
pub struct Session<'a> {
    /// The repository checkout.
    pub project: &'a Project,
    /// Number of parallel jobs that the tools of this task may start.
    pub jobs: usize,
    /// Where the commands go.
    sink: Sink<'a>,
}

/// The output of a command that goes to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Only the standard output, for a report that the command writes. Its messages stay visible.
    Standard,
    /// Everything, for a log.
    All,
}

/// The destination of the commands.
enum Sink<'a> {
    /// Runs them in the terminal, outside of the task runner.
    Terminal,
    /// Runs them with their output in the task log.
    Task { context: &'a TaskContext, log: &'a Path },
    /// Collects them for a test.
    #[cfg_attr(not(test), expect(dead_code, reason = "only the tests record commands"))]
    Record(Mutex<Vec<CommandSpec>>),
}

impl<'a> Session<'a> {
    /// Creates the session of a scheduled task.
    pub const fn new(project: &'a Project, jobs: usize, context: &'a TaskContext, log: &'a Path) -> Self {
        Self {
            project,
            jobs,
            sink: Sink::Task { context, log },
        }
    }

    /// Creates the session of a subcommand that runs in the terminal.
    pub const fn terminal(project: &'a Project, jobs: usize) -> Self {
        Self {
            project,
            jobs,
            sink: Sink::Terminal,
        }
    }

    /// Creates a session that only records its commands.
    #[cfg(test)]
    pub const fn recording(project: &'a Project, jobs: usize) -> Self {
        Self {
            project,
            jobs,
            sink: Sink::Record(Mutex::new(Vec::new())),
        }
    }

    /// Returns the recorded commands as readable lines without the repository root.
    #[cfg(test)]
    pub fn recorded(self) -> Vec<String> {
        let root = format!("{}/", crate::paths::slashed(&self.project.root));
        match self.sink {
            Sink::Terminal | Sink::Task { .. } => Vec::new(),
            Sink::Record(commands) => commands
                .into_inner()
                .expect("no command panicked")
                .iter()
                .map(|command| command.display_line().replace('\\', "/").replace(&root, ""))
                .collect(),
        }
    }

    /// Returns whether commands really run, so that their results can be checked.
    pub const fn executes(&self) -> bool {
        match &self.sink {
            Sink::Terminal => true,
            Sink::Task { context, .. } => !context.dry_run,
            Sink::Record(_) => false,
        }
    }

    /// Runs a command and requires it to succeed.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot start or fails.
    pub fn run(&self, command: &CommandSpec) -> Result<()> {
        match &self.sink {
            Sink::Task { context, .. } if context.dry_run => {
                let id = context.task_id.as_deref().unwrap_or("task");
                context.reporter.on_task_command(id, &command.display_line());
                Ok(())
            }
            Sink::Task { context, log } => context.run_logged(command, log),
            Sink::Terminal => run_in_terminal(command),
            Sink::Record(commands) => {
                commands
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(command.clone());
                Ok(())
            }
        }
    }

    /// Runs a command in the terminal and returns its exit status, for tools that report results through it.
    /// The status is only known there, so a scheduled task sees 0 or 1.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot start or a signal ends it.
    pub fn status(&self, command: &CommandSpec) -> Result<i32> {
        if !matches!(self.sink, Sink::Terminal) {
            return Ok(i32::from(self.run(command).is_err()));
        }
        process(command)
            .status()
            .with_context(|| format!("Failed to start {}", command.program))?
            .code()
            .with_context(|| format!("A signal ended {}", command.program))
    }

    /// Runs a command with its output in a file and requires it to succeed.
    /// Several of them can run at the same time without mixing their output.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written, or the command cannot start or fails.
    pub fn run_to_file(&self, command: &CommandSpec, path: &Path, output: Output) -> Result<()> {
        if !self.executes() {
            return self.run(command);
        }
        let file = create(path)?;
        self.note(&format!("$ {} > {}", command.display_line(), path.display()))?;
        let mut process = process(command);
        if output == Output::All {
            process.stderr(file.try_clone()?);
        }
        let status = process
            .stdout(file)
            .status()
            .with_context(|| format!("Failed to start {}", command.program))?;
        ensure!(status.success(), "{} failed with {status}", command.program);
        Ok(())
    }

    /// Runs a command with its output and its messages in files, and returns its exit status.
    ///
    /// # Errors
    ///
    /// Returns an error when a file cannot be written, the command cannot start, or a signal ends it.
    pub fn run_to_files(&self, command: &CommandSpec, output: &Path, messages: &Path) -> Result<i32> {
        if !self.executes() {
            return self.run(command).map(|()| 0);
        }
        self.note(&format!("$ {} > {}", command.display_line(), output.display()))?;
        process(command)
            .stdout(create(output)?)
            .stderr(create(messages)?)
            .status()
            .with_context(|| format!("Failed to start {}", command.program))?
            .code()
            .with_context(|| format!("A signal ended {}", command.program))
    }

    /// Returns the output of a short command that only looks something up.
    /// A planned command shows the lookup in its place, because nothing runs then.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot start or fails.
    pub fn query(&self, command: &CommandSpec) -> Result<String> {
        if !self.executes() {
            return Ok(format!("$({})", command.display_line()));
        }
        let output = run_capture(command)?;
        ensure!(
            output.success,
            "{} failed:\n{}",
            command.display_line(),
            output.stderr.trim_end()
        );
        Ok(output.stdout.trim().to_owned())
    }

    /// Runs a command that needs the MSVC compiler environment on Windows.
    ///
    /// # Errors
    ///
    /// Returns an error when the command cannot start or fails.
    pub fn run_native(&self, command: CommandSpec) -> Result<()> {
        if self.executes() && self.project.platform == Platform::Windows {
            return self.run(&msvc::with_environment(command)?);
        }
        self.run(&command)
    }

    /// Runs a command whose arguments can hold a password or a signing identity, so only `description` is logged.
    ///
    /// # Errors
    ///
    /// Returns an error, without the arguments, when the command cannot start or fails.
    pub fn run_private(&self, command: &CommandSpec, description: &str) -> Result<()> {
        let mut process = process(command);
        match &self.sink {
            Sink::Record(_) => return self.run(command),
            Sink::Task { context, .. } if context.dry_run => {
                let id = context.task_id.as_deref().unwrap_or("task");
                context.reporter.on_task_command(id, description);
                return Ok(());
            }
            Sink::Task { log, .. } => {
                self.note(description)?;
                let log = File::options().append(true).create(true).open(log)?;
                process.stdout(log.try_clone()?).stderr(log);
            }
            Sink::Terminal => self.note(description)?,
        }
        let status = process
            .status()
            .with_context(|| format!("Failed to start {}", command.program))?;
        ensure!(status.success(), "{} failed with {status}", command.program);
        Ok(())
    }

    /// Returns the output of a command whose arguments can hold a password, so only `description` is logged.
    ///
    /// # Errors
    ///
    /// Returns an error, without the arguments, when the command cannot start or fails.
    pub fn query_private(&self, command: &CommandSpec, description: &str) -> Result<String> {
        if !self.executes() {
            return self.run_private(command, description).map(|()| String::new());
        }
        self.note(description)?;
        let output = run_capture(command)?;
        ensure!(
            output.success,
            "{} failed:\n{}{}",
            command.program,
            output.stderr,
            output.stdout
        );
        Ok(output.stdout)
    }

    /// Adds a value to a list that later tasks read. A run in the terminal has no later tasks.
    pub fn share(&self, name: &str, value: String) {
        if let Sink::Task { context, .. } = &self.sink {
            let mut shared = context.shared.lock().unwrap_or_else(PoisonError::into_inner);
            shared.variables.entry(name.to_owned()).or_default().push(value);
        }
    }

    /// Returns the values that earlier tasks shared under a name.
    pub fn shared(&self, name: &str) -> Vec<String> {
        match &self.sink {
            Sink::Task { context, .. } => context.variable(name).unwrap_or_default(),
            Sink::Terminal | Sink::Record(_) => Vec::new(),
        }
    }

    /// Returns a value that an earlier task set for the later ones.
    pub fn variable(&self, name: &str) -> Option<String> {
        match &self.sink {
            Sink::Task { context, .. } => context.variable(name)?.into_iter().next(),
            Sink::Terminal | Sink::Record(_) => None,
        }
    }

    /// Writes a line to the task log and its live output.
    ///
    /// # Errors
    ///
    /// Returns an error when the note cannot be recorded.
    pub fn note(&self, message: &str) -> Result<()> {
        match &self.sink {
            Sink::Task { context, log } if !context.dry_run => context.log_note(log, message),
            Sink::Terminal => {
                eprintln!("{message}");
                Ok(())
            }
            Sink::Task { .. } | Sink::Record(_) => Ok(()),
        }
    }

    /// Adds a line to the warnings at the end of the run.
    pub fn warn(&self, message: &str) {
        match &self.sink {
            Sink::Terminal => eprintln!("{message}"),
            Sink::Task { context, .. } => context.add_warning(message),
            Sink::Record(_) => {}
        }
    }

    /// Sets the command that the end of the run recommends when this task fails, instead of running the task alone.
    pub fn recommend_on_failure(&self, command: &str) {
        if let Sink::Task { context, .. } = &self.sink {
            context.set_rerun_hint(command);
        }
    }

    /// Adds a line to the notes at the end of the run.
    pub fn summarize(&self, message: &str) {
        if let Sink::Task { context, .. } = &self.sink
            && !context.dry_run
        {
            context.add_note(message);
        }
    }
}

/// Creates a file and the directories above it.
fn create(path: &Path) -> Result<File> {
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    File::create(path).with_context(|| format!("Failed to write {}", path.display()))
}

/// Runs a command with its output in the terminal and requires it to succeed.
fn run_in_terminal(command: &CommandSpec) -> Result<()> {
    let status = process(command)
        .status()
        .with_context(|| format!("Failed to start {}", command.program))?;
    ensure!(status.success(), "{} failed with {status}", command.program);
    Ok(())
}

/// Returns the process of a command, which still inherits the output of this one.
fn process(command: &CommandSpec) -> Command {
    let mut process = Command::new(&command.program);
    process
        .args(&command.args)
        .current_dir(&command.cwd)
        .envs(&command.env_set);
    for name in &command.env_remove {
        process.env_remove(name);
    }
    process
}
