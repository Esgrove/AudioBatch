//! Collects the failures of steps that must all run, so that an early failure does not hide a later one.

use anyhow::{Error, Result, bail};

/// The failed steps of a task.
#[derive(Debug, Default)]
pub struct Failures(Vec<String>);

impl Failures {
    /// Records the result of a named step.
    pub fn add(&mut self, name: &str, result: Result<()>) {
        if let Err(error) = result {
            self.0.push(format!("{name}: {error:#}"));
        }
    }

    /// Records errors that name their step themselves.
    pub fn extend(&mut self, errors: Vec<Error>) {
        self.0.extend(errors.into_iter().map(|error| format!("{error:#}")));
    }

    /// Returns the result of all steps, which `kind` describes in the plural.
    ///
    /// # Errors
    ///
    /// Returns an error that lists the failed steps.
    pub fn finish(self, kind: &str) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        bail!("{} failed {kind}:\n{}", self.0.len(), self.0.join("\n"))
    }
}

#[cfg(test)]
mod test_failures {
    use anyhow::anyhow;

    use super::Failures;

    #[test]
    fn every_failed_step_is_listed() {
        let mut failures = Failures::default();
        failures.add("first", Err(anyhow!("one")));
        failures.add("second", Ok(()));
        failures.extend(vec![anyhow!("third broke")]);
        let error = failures.finish("steps").expect_err("steps failed");
        assert_eq!(error.to_string(), "2 failed steps:\nfirst: one\nthird broke");
        assert!(Failures::default().finish("steps").is_ok());
    }
}
