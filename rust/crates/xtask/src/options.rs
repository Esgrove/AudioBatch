//! Choices that the direct subcommands make and the tasks read. The defaults are those of a plain task run.

/// Every choice that the task file cannot express, shared by all tasks of a run.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Rewrites the files that a formatter would change, instead of failing.
    pub write_format: bool,
}
