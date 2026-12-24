//! Framework-independent signal processing that the Rust audio plugins share.
//!
//! It holds the linear-phase crossover bank with its background designer, the minimum-phase crossover splitter
//! and quadrature allpass pair, the switch between both phase modes, control ramps, stereo moments,
//! the spatial analyzer with its sample queue, and the denormal guard.
//! Nothing here knows a plugin's parameters, its state, or any plugin or GUI framework.

mod analyzer;
mod channels;
mod convolver;
mod crossover;
mod denormal;
mod kernel_worker;
mod linear_bank;
mod linkwitz_riley;
mod moments;
mod phase_switch;
mod quadrature_allpass;
mod ramp;
mod sample_queue;

pub use analyzer::{
    ANALYSIS_TIER_COUNT, AnalysisError, AnalysisLayout, SpatialAnalyzer, SpectralFrameInfo, SpectralPoint,
    StereoPositionCurve,
};
pub use channels::BandSignal;
pub use convolver::{KernelSpectra, PartitionedConvolver};
pub use crossover::{
    BLACKMAN_HARRIS, CrossoverError, PARTITION_SIZE, TRANSITION_OCTAVES, crossover_lowpass_magnitude, design_kernels,
    half_length, order_crossovers, same_crossovers,
};
pub use denormal::DenormalGuard;
pub use linear_bank::{BankRequest, BankSample, LinearBank};
pub use linkwitz_riley::{
    CrossoverSlope, LinkwitzRileySplitter, MAX_DESIGN_FREQUENCY_RATIO, SplitBands, SplitCoefficients,
};
pub use moments::StereoMoments;
pub use phase_switch::{PhaseMode, PhaseSelection, PhaseSwitch, PhaseSwitchStage};
pub use quadrature_allpass::{
    AllpassCoefficients, AllpassPath, QUADRATURE_HIGHEST_FREQUENCY, QUADRATURE_HIGHEST_SHARE,
    QUADRATURE_LOWEST_FREQUENCY, QUADRATURE_PHASE_TOLERANCE_DEGREES, QuadratureDesign,
};
pub use ramp::{ControlRamp, ramp_samples};
pub use sample_queue::{ANALYSIS_QUEUE_CAPACITY, AnalysisQueue, AnalysisSample};
