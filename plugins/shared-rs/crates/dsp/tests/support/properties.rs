//! Configuration of the property tests.

use proptest::prelude::ProptestConfig;

/// Returns the property test configuration for a default number of cases, which `PROPTEST_CASES` overrides.
/// Failures are kept as named unit tests, never as persisted seed files.
pub fn property_config(default_cases: u32) -> ProptestConfig {
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(default_cases);
    ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}
