//! Value rules of local edits: linked band trims and the order of the crossovers.

use plugin_shared_framework::ParameterStore;
use plugin_shared_ui::sound_editor::EditRules;

use crate::params::{CROSSOVER_PARAMETERS, band_parameter_id, parameter_spec};

/// Smallest frequency ratio between two crossovers, a third of an octave.
const MINIMUM_CROSSOVER_RATIO: f64 = 1.259_921_1_f32 as f64;
/// Lowest crossover frequency, in hertz.
const MINIMUM_CROSSOVER: f64 = 20.0;
/// Highest crossover frequency, in hertz.
const MAXIMUM_CROSSOVER: f64 = 20_000.0;

/// `ImageControl`'s edit rules, with the Link choice of each band.
#[derive(Clone, Copy, Debug)]
pub struct ImagerRules {
    /// Whether each band moves its Side trim along with its Mid trim.
    pub linked: [bool; 4],
}

impl EditRules for ImagerRules {
    /// Keeps an edited crossover at least a third of an octave from its neighbours.
    fn constrain(&self, parameters: &ParameterStore, id: u32, value: f64) -> f64 {
        let Some(index) = CROSSOVER_PARAMETERS.iter().position(|candidate| *candidate == id) else {
            return value;
        };
        let crossovers = ordered_crossovers(parameters);
        let lower = index
            .checked_sub(1)
            .and_then(|previous| crossovers.get(previous))
            .map_or(MINIMUM_CROSSOVER, |frequency| frequency * MINIMUM_CROSSOVER_RATIO);
        let upper = crossovers
            .get(index + 1)
            .map_or(MAXIMUM_CROSSOVER, |frequency| frequency / MINIMUM_CROSSOVER_RATIO);
        parameter_spec(id).map_or(value, |spec| {
            spec.plain_to_normalized(spec.normalized_to_plain(value).clamp(lower, upper.max(lower)))
        })
    }

    /// Returns the Side trim of a linked band whose Mid trim is edited.
    fn follower(&self, id: u32) -> Option<u32> {
        self.linked
            .iter()
            .enumerate()
            .find(|&(band, linked)| *linked && band_parameter_id(band, 0) == Some(id))
            .and_then(|(band, _)| band_parameter_id(band, 1))
    }
}

/// Returns the three crossover frequencies in the ascending order the processing uses, in hertz.
pub(super) fn ordered_crossovers(parameters: &ParameterStore) -> [f64; 3] {
    let requested = CROSSOVER_PARAMETERS.map(|id| {
        parameter_spec(id).map_or(0.0, |spec| {
            spec.normalized_to_plain(parameters.get(id).unwrap_or(spec.default_normalized))
        }) as f32
    });
    image_control_dsp::order_crossovers(requested)
        .expect("finite registry crossover values")
        .map(f64::from)
}
