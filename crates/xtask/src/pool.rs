//! Runs many short commands of one task in parallel and logs the output of each in one piece.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use anyhow::{Error, Result, anyhow};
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

/// Runs `step` for every item, in up to `jobs` threads, and returns the errors in the order of the items.
/// A failure does not stop the other steps.
pub fn every<T: Sync>(items: &[T], jobs: usize, step: impl Fn(&T) -> Result<()> + Sync) -> Vec<Error> {
    let next = AtomicUsize::new(0);
    let errors = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, items.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        return;
                    };
                    if let Err(error) = step(item) {
                        errors
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push((index, error));
                    }
                }
            });
        }
    });
    let mut errors = errors.into_inner().unwrap_or_else(PoisonError::into_inner);
    errors.sort_unstable_by_key(|(index, _)| *index);
    errors.into_iter().map(|(_, error)| error).collect()
}

#[cfg(test)]
mod test_every {
    use anyhow::ensure;

    use super::every;

    #[test]
    fn failures_keep_the_order_of_the_items_and_stop_nothing() {
        let errors = every(&[1, 2, 3, 4, 5], 3, |number| {
            ensure!(number % 2 == 0, "{number} is odd");
            Ok(())
        });
        let messages: Vec<_> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(messages, ["1 is odd", "3 is odd", "5 is odd"]);
        assert!(every(&[], 3, |_: &u8| Ok(())).is_empty());
    }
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
