//! Framework-independent signal processing that the Rust audio plugins share.
//!
//! It holds the linear-phase crossover bank with its background designer, the minimum-phase crossover splitter,
//! control ramps, stereo moments, the spatial analyzer with its sample queue, and the denormal guard.
//! Nothing here knows a plugin's parameters, its state, or any plugin or GUI framework.

mod analyzer;
mod convolver;
mod crossover;
mod denormal;
mod kernel_worker;
mod linear_bank;
mod linkwitz_riley;
mod moments;
mod ramp;
mod sample_queue;

pub use analyzer::{
    ANALYSIS_TIER_COUNT, AnalysisError, SpatialAnalyzer, SpectralFrameInfo, SpectralPoint, StereoPositionCurve,
};
pub use convolver::{KernelSpectra, PartitionedConvolver};
pub use crossover::{CrossoverError, PARTITION_SIZE, design_kernels, half_length, order_crossovers, same_crossovers};
pub use denormal::DenormalGuard;
pub use linear_bank::{BankRequest, BankSample, LinearBank};
pub use linkwitz_riley::{
    CrossoverSlope, LinkwitzRileySplitter, MAX_DESIGN_FREQUENCY_RATIO, SplitBands, SplitCoefficients,
};
pub use moments::StereoMoments;
pub use ramp::{ControlRamp, ramp_samples};
pub use sample_queue::{ANALYSIS_QUEUE_CAPACITY, AnalysisQueue, AnalysisSample};
