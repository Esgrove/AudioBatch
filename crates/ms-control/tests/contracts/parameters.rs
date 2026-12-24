//! The registered parameters against the literal table, their texts, and their way to the processor.

use ms_control_dsp::{BandParameters, CrossoverSlope, Listen, PanLaw, PhaseMode, StripParameters};
use ms_control_plugin_rs::params::strip_parameters;
use ms_control_plugin_rs::{PARAMETER_COUNT, Parameters, SOUND_SCHEMA};

use crate::table::{self, EXPECTED};

/// Sets a parameter from the text that a user would enter.
fn enter(parameters: &Parameters, id: u32, text: &str) {
    let spec = SOUND_SCHEMA.parameter(id).expect("parameter");
    let value = spec.parse(text).expect("valid text");
    assert!(parameters.set(id, value), "{text}");
}

/// Order, names, units, ranges, defaults, steps, automation, and sounds are the ones of the C++ plugin.
#[test]
fn the_registry_matches_the_literal_table() {
    assert_eq!(PARAMETER_COUNT, table::PARAMETER_COUNT as usize);
    assert_eq!(SOUND_SCHEMA.version(), 2);
    let parameters = Parameters::new();
    for (id, expected) in (0..).zip(EXPECTED) {
        let spec = SOUND_SCHEMA.parameter(id).expect("parameter");
        assert_eq!((spec.id, spec.title, spec.units), (id, expected.title, expected.units));
        assert_eq!(spec.normalized_to_plain(0.0), expected.minimum, "{id}");
        assert_eq!(spec.normalized_to_plain(1.0), expected.maximum, "{id}");
        let default = spec.normalized_to_plain(spec.default_normalized);
        assert!(
            (default - expected.default).abs() <= expected.default.abs() * 1e-13,
            "{id}: {default}"
        );
        assert_eq!(spec.step_count(), expected.steps, "{id}");
        assert_eq!(spec.automatable, expected.automatable, "{id}");
        assert_eq!(parameters.get(id), Some(spec.default_normalized));
    }
    let sounds: Vec<u32> = (0..)
        .zip(EXPECTED)
        .filter_map(|(id, expected)| expected.in_sounds.then_some(id))
        .collect();
    assert_eq!(SOUND_SCHEMA.sound_ids().collect::<Vec<_>>(), sounds);
    assert!(SOUND_SCHEMA.parameter(table::PARAMETER_COUNT).is_none());
}

/// Hosts show the texts of the C++ plugin and accept them back.
#[test]
fn texts_match_the_cpp_plugin() {
    for (id, normalized, text) in [
        (0, 0.0, "-inf dB"),
        (0, 5.0 / 6.0, "0.0 dB"),
        (1, 1.0, "12.0 dB"),
        (2, 0.5, "1.00"),
        (3, 0.0, "0%"),
        (3, 0.5, "100%"),
        (4, 0.5, "C"),
        (4, 0.0, "100L"),
        (4, 0.625, "25R"),
        (5, 0.0, "Transfer"),
        (5, 1.0, "Balance"),
        (6, 0.0, "2"),
        (6, 0.5, "3"),
        (6, 1.0, "4"),
        (7, 0.259_383_750_127_881_23, "120 Hz"),
        (8, 0.465_980_002_890_679_2, "500 Hz"),
        (31, 0.799_313_336_224_012_6, "5.00 kHz"),
        (31, 1.0, "20.0 kHz"),
        (18, 0.0, "Off"),
        (18, 1.0, "On"),
        (21, 0.0, "-24.0 dB"),
        (22, 0.0, "Stereo"),
        (22, 1.0 / 3.0, "Mid"),
        (22, 2.0 / 3.0, "Side"),
        (22, 1.0, "Delta"),
        (24, 0.0, "Linear"),
        (24, 1.0, "Minimum"),
        (25, 0.0, "24 dB/oct"),
        (25, 1.0, "48 dB/oct"),
    ] {
        let spec = SOUND_SCHEMA.parameter(id).expect("parameter");
        assert_eq!(spec.format(normalized), text, "{id}");
        let parsed = spec.parse(text).expect("shown text parses");
        assert!((parsed - normalized).abs() < 1e-5, "{id}: {text} is {parsed}");
    }
}

/// The band count is entered as the shown count, which a host does not confuse with the index of its choice.
#[test]
fn band_counts_are_entered_as_counts() {
    let parameters = Parameters::new();
    for (text, count) in [("2", 2), ("3", 3), ("4", 4)] {
        enter(&parameters, 6, text);
        assert_eq!(strip_parameters(&parameters.values()).band_count, count);
    }
}

/// The defaults are the neutral parameters of the processor.
#[test]
fn defaults_are_the_neutral_parameters() {
    assert_eq!(strip_parameters(&SOUND_SCHEMA.defaults()), StripParameters::default());
}

/// Every parameter reaches its own control in plain units.
#[test]
fn every_parameter_reaches_its_control() {
    let parameters = Parameters::new();
    for (id, text) in [
        (0, "-6"),
        (1, "3"),
        (2, "1.5"),
        (3, "50"),
        (4, "25L"),
        (5, "Balance"),
        (6, "4"),
        (9, "-1"),
        (10, "-2"),
        (11, "0.25"),
        (12, "-3"),
        (13, "-4"),
        (14, "0.5"),
        (15, "-5"),
        (16, "-7"),
        (17, "0.75"),
        (18, "on"),
        (20, "on"),
        (21, "-12"),
        (22, "Side"),
        (23, "on"),
        (24, "Linear"),
        (25, "48 dB/oct"),
        (27, "on"),
        (29, "on"),
        (32, "-8"),
        (33, "off"),
        (34, "1.25"),
        (35, "on"),
        (36, "on"),
        (40, "on"),
        (47, "on"),
    ] {
        enter(&parameters, id, text);
    }
    let band = |mid_decibels, side_decibels, width, solo| BandParameters {
        mid_decibels,
        side_decibels,
        width,
        solo,
        ..BandParameters::default()
    };
    let mut expected = StripParameters {
        mid_decibels: -6.0,
        side_decibels: 3.0,
        width: 1.5,
        recover_percent: 50.0,
        pan_percent: -25.0,
        output_decibels: -12.0,
        crossovers: [120.0, 500.0, 5000.0],
        bands: [
            band(-1.0, -2.0, 0.25, false),
            band(-3.0, -4.0, 0.5, true),
            band(-5.0, -7.0, 0.75, false),
            band(-8.0, -60.0, 1.25, true),
        ],
        band_count: 4,
        phase_mode: PhaseMode::Linear,
        slope: CrossoverSlope::Decibels48,
        pan_law: PanLaw::Balance,
        listen: Listen::Side,
        swap: true,
        invert_left: false,
        invert_right: true,
        delta: false,
        mono: true,
        bypass: true,
    };
    expected.bands[0].swap = true;
    expected.bands[1].invert_left = true;
    expected.bands[3].invert_right = true;
    let actual = strip_parameters(&parameters.values());
    assert_eq!(actual, expected);
}
