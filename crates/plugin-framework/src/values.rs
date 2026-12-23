//! Fixed-capacity copyable parameter values and event offsets, which need no allocation on the audio thread.

use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Serialize};

/// Highest number of parameters a plugin can register.
pub const MAXIMUM_PARAMETERS: usize = 64;

/// Normalized values in a stable order, dereferencing to the slice of the values in use.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "Vec<f64>", into = "Vec<f64>")]
pub struct NormalizedValues {
    /// Storage whose entries past the count stay zero, so equal values compare equal.
    values: [f64; MAXIMUM_PARAMETERS],
    /// Number of values in use.
    count: usize,
}

/// Frame offset of each parameter's last host event within the current block, zero without an event.
/// Built on the audio thread from the block's events without allocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParameterOffsets([u32; MAXIMUM_PARAMETERS]);

impl NormalizedValues {
    /// Reports whether every value is finite and within zero through one.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.iter()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
    }

    /// Compares every value by its bits, which tells signed zeros apart.
    #[must_use]
    pub fn has_same_bits(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .zip(other.iter())
                .all(|(left, right)| left.to_bits() == right.to_bits())
    }
}

impl Deref for NormalizedValues {
    type Target = [f64];

    fn deref(&self) -> &[f64] {
        self.values.get(..self.count).unwrap_or_default()
    }
}

impl DerefMut for NormalizedValues {
    fn deref_mut(&mut self) -> &mut [f64] {
        self.values.get_mut(..self.count).unwrap_or_default()
    }
}

impl FromIterator<f64> for NormalizedValues {
    /// Collects up to [`MAXIMUM_PARAMETERS`] values without allocating. Later values are dropped.
    fn from_iter<I: IntoIterator<Item = f64>>(source: I) -> Self {
        let mut values = [0.0; MAXIMUM_PARAMETERS];
        let mut count = 0;
        for (slot, value) in values.iter_mut().zip(source) {
            *slot = value;
            count += 1;
        }
        Self { values, count }
    }
}

impl TryFrom<Vec<f64>> for NormalizedValues {
    type Error = &'static str;

    /// Rejects more values than any plugin registers, so a document never loses values silently.
    fn try_from(values: Vec<f64>) -> Result<Self, Self::Error> {
        if values.len() > MAXIMUM_PARAMETERS {
            return Err("a sound holds more values than a plugin can register");
        }
        Ok(values.into_iter().collect())
    }
}

impl Default for ParameterOffsets {
    fn default() -> Self {
        Self([0; MAXIMUM_PARAMETERS])
    }
}

impl ParameterOffsets {
    /// Records the offset of a later event of a known parameter. Unknown ids are ignored.
    pub fn record(&mut self, id: u32, offset: u32) {
        if let Some(slot) = self.0.get_mut(id as usize) {
            *slot = offset;
        }
    }

    /// Returns the offset recorded for a parameter, zero without an event.
    #[must_use]
    pub fn get(&self, id: u32) -> u32 {
        self.0.get(id as usize).copied().unwrap_or_default()
    }
}

impl From<NormalizedValues> for Vec<f64> {
    fn from(values: NormalizedValues) -> Self {
        values.to_vec()
    }
}
