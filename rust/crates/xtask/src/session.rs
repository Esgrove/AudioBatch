//! Runs the commands of one task, or only records them for a dry run or a test.

use std::path::Path;
use std::sync::Mutex;

use anyhow::Result;
use cli_tools_xtask::{CommandSpec, TaskContext};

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

/// The destination of the commands.
enum Sink<'a> {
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
            Sink::Task { .. } => Vec::new(),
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
            Sink::Task { context, .. } => !context.dry_run,
            Sink::Record(_) => false,
        }
    }

    /// Runs a command and requires it to succeed.
    pub fn run(&self, command: &CommandSpec) -> Result<()> {
        match &self.sink {
            Sink::Task { context, .. } if context.dry_run => {
                let id = context.task_id.as_deref().unwrap_or("task");
                context.reporter.on_task_command(id, &command.display_line());
                Ok(())
            }
            Sink::Task { context, log } => context.run_logged(command, log),
            Sink::Record(commands) => {
                commands
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(command.clone());
                Ok(())
            }
        }
    }

    /// Runs a command that needs the MSVC compiler environment on Windows.
    pub fn run_native(&self, command: CommandSpec) -> Result<()> {
        if self.executes() && self.project.platform == Platform::Windows {
            return self.run(&msvc::with_environment(command)?);
        }
        self.run(&command)
    }

    /// Writes a line to the task log and its live output.
    pub fn note(&self, message: &str) -> Result<()> {
        match &self.sink {
            Sink::Task { context, log } if !context.dry_run => context.log_note(log, message),
            Sink::Task { .. } | Sink::Record(_) => Ok(()),
        }
    }
}
