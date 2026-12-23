//! Static description of a plugin's parameters, its saved sounds, and its preset library.

use crate::parameter::ParameterSpec;
use crate::sound::{ComparisonState, RecalledSound, SoundSnapshot, StateError};
use crate::values::NormalizedValues;

/// Everything the shared state code needs to know about one plugin.
///
/// A sound is every parameter except the audition ones, in id order.
/// Later versions only append parameters, so a version is described by the number of values its sounds hold.
#[derive(Debug)]
pub struct SoundSchema {
    /// Bundle id written into preset files, which keeps the files of other plugins out.
    pub bundle_id: &'static str,
    /// Specifications of every parameter, where each one's position is its id.
    pub parameters: &'static [ParameterSpec],
    /// Ids of the audition controls, such as Bypass and solos,
    /// which stay host parameters and undo targets but never enter a sound.
    pub audition: &'static [u32],
    /// Number of sound values of each version from the first to the current one, in ascending order.
    pub sound_lengths: &'static [usize],
    /// Identity of the preset library.
    pub presets: PresetIdentity,
}

/// Names that keep the preset library of one plugin apart from every other one.
#[derive(Debug)]
pub struct PresetIdentity {
    /// Folder of the plugin below the manufacturer's application data folder.
    pub folder: &'static str,
    /// Name of the lock file, which stays in place so every instance locks the same filesystem object.
    pub lock_filename: &'static str,
    /// Prefix of temporary files, which are never considered library entries.
    pub temporary_prefix: &'static str,
}

impl SoundSchema {
    /// Returns the version that states and presets are written with. Every version from one up to it loads.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.sound_lengths.len() as u32
    }

    /// Returns the specification of a known parameter without allocating.
    #[must_use]
    pub fn parameter(&self, id: u32) -> Option<ParameterSpec> {
        self.parameters.get(id as usize).copied()
    }

    /// Returns the fixed default of every parameter in id order.
    #[must_use]
    pub fn defaults(&self) -> NormalizedValues {
        self.parameters.iter().map(|spec| spec.default_normalized).collect()
    }

    /// Enumerates the ids of the parameters that belong to a sound, in the order of its values.
    pub fn sound_ids(&self) -> impl Iterator<Item = u32> {
        (0..self.parameters.len() as u32).filter(|id| !self.audition.contains(id))
    }

    /// Captures the sound of a complete set of parameter values, leaving out the audition controls.
    #[must_use]
    pub fn sound(&self, values: &NormalizedValues) -> SoundSnapshot {
        SoundSnapshot {
            values: self
                .sound_ids()
                .map(|id| values.get(id as usize).copied().unwrap_or_default())
                .collect(),
        }
    }

    /// Lists every value of a complete sound with the id of its parameter.
    pub fn sound_parameters(&self, sound: &SoundSnapshot) -> impl Iterator<Item = (u32, f64)> {
        self.sound_ids().zip(sound.values.iter().copied())
    }

    /// Extends a sound saved by any version with the defaults of the parameters that later versions added.
    ///
    /// # Errors
    ///
    /// Rejects an unknown version, a length that no version had, values outside zero through one,
    /// and an older sound that sets a parameter its version did not have.
    pub fn complete_sound(&self, sound: SoundSnapshot, version: u32) -> Result<SoundSnapshot, StateError> {
        let known = self.known_values(version)?;
        if !self.sound_lengths.contains(&sound.values.len()) || !sound.values.is_valid() {
            return Err(StateError::Invalid);
        }
        let defaults = self.sound(&self.defaults()).values;
        let values: NormalizedValues = sound
            .values
            .iter()
            .chain(defaults.iter().skip(sound.values.len()))
            .copied()
            .collect();
        if values.iter().skip(known).ne(defaults.iter().skip(known)) {
            return Err(StateError::Invalid);
        }
        Ok(SoundSnapshot { values })
    }

    /// Validates the sound part of a saved state before anything is published.
    /// A state without a comparison starts both slots from its own sound, without provenance.
    ///
    /// # Errors
    ///
    /// Rejects everything that [`Self::complete_sound`] rejects,
    /// an incomplete set of parameters, and invalid comparison metadata.
    pub fn recalled_sound(
        &self,
        version: u32,
        parameters: NormalizedValues,
        comparison: Option<ComparisonState>,
    ) -> Result<RecalledSound, StateError> {
        if parameters.len() != self.parameters.len() || !parameters.is_valid() {
            return Err(StateError::Invalid);
        }
        let sound = self.complete_sound(self.sound(&parameters), version)?;
        let comparison = match comparison {
            Some(comparison) => comparison.completed(self, version)?,
            None => ComparisonState::from_sound(sound),
        };
        Ok(RecalledSound { parameters, comparison })
    }

    /// Returns the number of sound values that a version from one through the current one has.
    fn known_values(&self, version: u32) -> Result<usize, StateError> {
        (version as usize)
            .checked_sub(1)
            .and_then(|index| self.sound_lengths.get(index))
            .copied()
            .ok_or(StateError::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::PresetOrigin;
    use crate::test_schema::{ADDED_WIDTH, CURRENT_LENGTH, FIRST_LENGTH, GAIN, MODE, SCHEMA};

    /// A sound of the first version with values that differ from every default.
    fn first_version_sound() -> SoundSnapshot {
        SoundSnapshot {
            values: (0..FIRST_LENGTH).map(|index| index as f64 / 32.0).collect(),
        }
    }

    /// Every parameter's id is its position, which the store and the snapshots rely on.
    #[test]
    fn parameter_positions_are_their_ids() {
        for (position, spec) in SCHEMA.parameters.iter().enumerate() {
            assert_eq!(spec.id as usize, position);
        }
        assert!(SCHEMA.parameter(SCHEMA.parameters.len() as u32).is_none());
    }

    /// An older sound keeps its values and gains the defaults of the later parameters.
    #[test]
    fn older_sounds_gain_only_the_later_defaults() {
        let sound = first_version_sound();
        let completed = SCHEMA.complete_sound(sound, 1).expect("version-1 sound");
        assert_eq!(completed.values.len(), CURRENT_LENGTH);
        assert_eq!(completed.values[..FIRST_LENGTH], sound.values[..]);
        assert_eq!(
            completed.values[FIRST_LENGTH..],
            SCHEMA.sound(&SCHEMA.defaults()).values[FIRST_LENGTH..]
        );
    }

    /// Unknown versions and lengths are rejected, and so is an older sound that sets a later parameter.
    #[test]
    fn sounds_that_no_version_could_save_are_rejected() {
        let mut values = SCHEMA.defaults();
        values[ADDED_WIDTH as usize] = 0.25;
        let later = SCHEMA.sound(&values);
        assert!(SCHEMA.complete_sound(later, 1).is_err());
        assert!(SCHEMA.complete_sound(later, 2).is_ok());
        values[MODE as usize] = 1.0;
        let later = SCHEMA.sound(&values);
        assert!(SCHEMA.complete_sound(later, 2).is_err());
        assert!(SCHEMA.complete_sound(later, 3).is_ok());
        for version in [0, SCHEMA.version() + 1, u32::MAX] {
            assert!(SCHEMA.complete_sound(later, version).is_err());
        }
        let short = SoundSnapshot {
            values: std::iter::once(0.5).collect(),
        };
        assert!(SCHEMA.complete_sound(short, 2).is_err());
    }

    /// The slots and preset baselines of an older comparison are completed with its sound,
    /// and invalid metadata rejects the whole recall.
    #[test]
    fn recalled_comparisons_are_completed_or_rejected_as_a_whole() {
        let mut parameters = SCHEMA.defaults();
        parameters[GAIN as usize] = 0.25;
        let sound = first_version_sound();
        let comparison = ComparisonState {
            slots: [sound; 2],
            active: 1,
            origins: [
                None,
                Some(PresetOrigin {
                    id: "0123456789abcdef0123456789abcdef".into(),
                    name: "Older".into(),
                    baseline: sound,
                    effective: Some(sound),
                }),
            ],
        };
        let recalled = SCHEMA
            .recalled_sound(1, parameters, Some(comparison.clone()))
            .expect("version-1 state");
        let completed = SCHEMA.complete_sound(sound, 1).expect("version-1 sound");
        assert_eq!(recalled.comparison.slots, [completed; 2]);
        let origin = recalled.comparison.origins[1].as_ref().expect("origin");
        assert_eq!(origin.baseline, completed);
        assert_eq!(origin.effective, Some(completed));

        let mut invalid = comparison.clone();
        invalid.active = 2;
        assert!(SCHEMA.recalled_sound(1, parameters, Some(invalid)).is_err());
        let mut invalid = comparison;
        invalid.origins[1].as_mut().expect("origin").id = "0".repeat(32);
        assert!(SCHEMA.recalled_sound(1, parameters, Some(invalid)).is_err());
    }
}
