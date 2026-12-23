//! Runs many short commands of one task in parallel and logs the output of each in one piece.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use anyhow::{Result, anyhow};
use cli_tools_xtask::{CommandOutput, CommandSpec, run_capture};

/// Runs `check` on the output of each command, in up to `jobs` threads, and returns the results in any order.
///
/// # Errors
///
/// Returns the first error of starting a command or checking its output, after the running commands have ended.
pub fn run<T: Send>(
    commands: &[CommandSpec],
    jobs: usize,
    check: impl Fn(usize, &CommandOutput) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(commands.len()));
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs.clamp(1, commands.len().max(1)))
            .map(|_| {
                scope.spawn(|| -> Result<()> {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(command) = commands.get(index) else {
                            return Ok(());
                        };
                        let result = run_capture(command).and_then(|output| check(index, &output));
                        if result.is_err() {
                            // The other threads stop before their next command.
                            next.store(commands.len(), Ordering::Relaxed);
                        }
                        results.lock().unwrap_or_else(PoisonError::into_inner).push(result?);
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .try_for_each(|worker| worker.join().map_err(|_| anyhow!("A worker thread panicked"))?)
    })?;
    Ok(results.into_inner().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(test)]
mod test_run {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use anyhow::bail;
    use cli_tools_xtask::CommandSpec;

    use super::run;

    /// Returns commands that every developer machine can run.
    fn commands(count: usize) -> Vec<CommandSpec> {
        vec![CommandSpec::new("git", ".").arg("--version"); count]
    }

    #[test]
    fn every_command_runs_once() {
        let mut indices = run(&commands(9), 4, |index, output| {
            assert!(output.success && output.stdout.starts_with("git version"));
            Ok(index)
        })
        .expect("the commands succeed");
        indices.sort_unstable();
        assert_eq!(indices, (0..9).collect::<Vec<_>>());
        assert_eq!(
            run(&[], 4, |index, _| Ok(index)).expect("nothing runs"),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn an_error_stops_the_remaining_commands() {
        let checked = AtomicUsize::new(0);
        let result = run(&commands(20), 1, |_, _| -> anyhow::Result<()> {
            checked.fetch_add(1, Ordering::Relaxed);
            bail!("stop")
        });
        assert!(result.is_err());
        assert_eq!(checked.into_inner(), 1);
    }
}
