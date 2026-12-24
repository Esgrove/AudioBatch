//! The parameter table that hosts see, written out as literals independently of the plugin's registry.

/// Number of parameters.
pub const PARAMETER_COUNT: u32 = 48;

/// Every parameter in host order.
pub const EXPECTED: [ExpectedParameter; PARAMETER_COUNT as usize] = [
    ExpectedParameter::new("Mid", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Side", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Width", "", [0.0, 1.0, 2.0]),
    ExpectedParameter::new("Recover", "%", [0.0, 0.0, 200.0]),
    ExpectedParameter::new("Pan", "", [-100.0, 0.0, 100.0]),
    ExpectedParameter::fixed_choice("Pan Law", 0.0, 1.0),
    ExpectedParameter::fixed_choice("Bands", 0.0, 2.0),
    ExpectedParameter::new("Low Crossover", "Hz", [20.0, 120.0, 20_000.0]),
    ExpectedParameter::new("Mid Crossover", "Hz", [20.0, 500.0, 20_000.0]),
    ExpectedParameter::new("Band 1: Mid", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 1: Side", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 1: Width", "", [0.0, 1.0, 2.0]),
    ExpectedParameter::new("Band 2: Mid", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 2: Side", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 2: Width", "", [0.0, 1.0, 2.0]),
    ExpectedParameter::new("Band 3: Mid", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 3: Side", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 3: Width", "", [0.0, 1.0, 2.0]),
    ExpectedParameter::switch("Swap L/R"),
    ExpectedParameter::switch("Invert Left"),
    ExpectedParameter::switch("Invert Right"),
    ExpectedParameter::new("Output Gain", "dB", [-24.0, 0.0, 12.0]),
    ExpectedParameter {
        steps: 3,
        ..ExpectedParameter::new("Listen", "", [0.0, 0.0, 3.0]).audition()
    },
    ExpectedParameter::switch("Bypass").audition(),
    ExpectedParameter::fixed_choice("Phase", 1.0, 1.0),
    ExpectedParameter::fixed_choice("Slope", 0.0, 1.0),
    ExpectedParameter::switch("Delta").audition(),
    ExpectedParameter::switch("Mono").audition(),
    ExpectedParameter::switch("Band 1: Solo").audition(),
    ExpectedParameter::switch("Band 2: Solo").audition(),
    ExpectedParameter::switch("Band 3: Solo").audition(),
    ExpectedParameter::new("High Crossover", "Hz", [20.0, 5000.0, 20_000.0]),
    ExpectedParameter::new("Band 4: Mid", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 4: Side", "dB", [-60.0, 0.0, 12.0]),
    ExpectedParameter::new("Band 4: Width", "", [0.0, 1.0, 2.0]),
    ExpectedParameter::switch("Band 4: Solo").audition(),
    ExpectedParameter::switch("Band 1: Swap L/R"),
    ExpectedParameter::switch("Band 1: Invert Left"),
    ExpectedParameter::switch("Band 1: Invert Right"),
    ExpectedParameter::switch("Band 2: Swap L/R"),
    ExpectedParameter::switch("Band 2: Invert Left"),
    ExpectedParameter::switch("Band 2: Invert Right"),
    ExpectedParameter::switch("Band 3: Swap L/R"),
    ExpectedParameter::switch("Band 3: Invert Left"),
    ExpectedParameter::switch("Band 3: Invert Right"),
    ExpectedParameter::switch("Band 4: Swap L/R"),
    ExpectedParameter::switch("Band 4: Invert Left"),
    ExpectedParameter::switch("Band 4: Invert Right"),
];

/// What a host sees of one parameter, and whether sounds hold it.
#[derive(Clone, Copy, Debug)]
pub struct ExpectedParameter {
    /// Display name.
    pub title: &'static str,
    /// Unit label.
    pub units: &'static str,
    /// Smallest plain value.
    pub minimum: f64,
    /// Plain default.
    pub default: f64,
    /// Largest plain value.
    pub maximum: f64,
    /// Number of steps, zero for a continuous parameter.
    pub steps: u32,
    /// Whether hosts can automate it.
    pub automatable: bool,
    /// Whether presets and comparisons hold it.
    pub in_sounds: bool,
}

impl ExpectedParameter {
    /// Describes a continuous parameter that sounds hold.
    const fn new(title: &'static str, units: &'static str, [minimum, default, maximum]: [f64; 3]) -> Self {
        Self {
            title,
            units,
            minimum,
            default,
            maximum,
            steps: 0,
            automatable: true,
            in_sounds: true,
        }
    }

    /// Describes a choice that sounds hold and hosts cannot automate.
    const fn fixed_choice(title: &'static str, default: f64, maximum: f64) -> Self {
        Self {
            steps: maximum as u32,
            automatable: false,
            ..Self::new(title, "", [0.0, default, maximum])
        }
    }

    /// Describes a switch that starts off.
    const fn switch(title: &'static str) -> Self {
        Self {
            steps: 1,
            ..Self::new(title, "", [0.0, 0.0, 1.0])
        }
    }

    /// Keeps the parameter out of sounds.
    const fn audition(mut self) -> Self {
        self.in_sounds = false;
        self
    }
}
