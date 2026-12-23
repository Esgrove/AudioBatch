//! How much of the signal sits at each stereo position, averaged on the analysis worker.
//!
//! The worker owns the averages and publishes their sum after each pass. The editor copies the newest sum.
//! While no editor asks for the profile, the worker averages and publishes nothing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use plugin_shared_dsp::{ANALYSIS_TIER_COUNT, SpectralFrameInfo, SpectralPoint};

use crate::particles::{DEFAULT_PERSISTENCE_SECONDS, MIN_DISPLAY_POWER};

/// Number of position bins of a profile, from full left in the first to full right in the last.
pub const POSITION_PROFILE_BINS: usize = 128;
/// Level range below the peak of a profile that is drawn, in decibels.
const PROFILE_RANGE_DECIBELS: f32 = 36.0;
/// Time without audio after which the host counts as stopped, so the profile fades.
const HOST_STALL_TIME: Duration = Duration::from_millis(250);

/// Mean power at each stereo position, on the scale of the analyzed points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionProfile {
    /// Mean power of each bin, all zeros while nothing is averaged.
    levels: [f32; POSITION_PROFILE_BINS],
}

/// Newest profile and its request, shared between the worker and the editor.
#[derive(Debug, Default)]
pub struct ProfileExchange {
    /// Whether the editor asks for the profile.
    enabled: AtomicBool,
    /// Newest completed profile. Both threads hold the lock only for a copy.
    published: Mutex<PublishedProfile>,
}

/// Averages of the worker, with the state that publishes and fades them.
#[derive(Debug)]
pub struct ProfileWorker {
    /// Average of each tier, whose sum is the profile.
    tiers: [PositionProfile; ANALYSIS_TIER_COUNT],
    /// Time constant of the averages, in seconds.
    persistence_seconds: f64,
    /// Whether the profile is averaged.
    active: bool,
    /// Whether the last published profile may hold energy.
    holds_energy: bool,
    /// Time up to which the profile has audio, or has faded for the lack of it.
    current_until: Instant,
}

/// A profile with the audio stream it describes.
#[derive(Clone, Copy, Debug, Default)]
struct PublishedProfile {
    /// Identity of the analyzed stream.
    generation: u64,
    /// Sum of the averages of every tier.
    profile: PositionProfile,
}

impl PositionProfile {
    /// A profile without any energy, which draws nothing.
    pub const EMPTY: Self = Self {
        levels: [0.0; POSITION_PROFILE_BINS],
    };

    /// Returns the mean power of each bin.
    #[must_use]
    pub const fn levels(&self) -> &[f32; POSITION_PROFILE_BINS] {
        &self.levels
    }

    /// Returns how far each bin reaches, from zero to one, in decibels over 36 dB below the peak of the profile.
    ///
    /// A profile whose peak is below the quietest displayed level draws nothing,
    /// so what is left of a signal that ended does not stay on screen.
    #[must_use]
    pub fn shares(&self) -> [f32; POSITION_PROFILE_BINS] {
        let peak = self.levels.iter().copied().fold(0.0, f32::max);
        if peak < MIN_DISPLAY_POWER {
            return [0.0; POSITION_PROFILE_BINS];
        }
        self.levels.map(|level| {
            if level <= 0.0 {
                0.0
            } else {
                (10.0 * (level / peak).log10() / PROFILE_RANGE_DECIBELS + 1.0).clamp(0.0, 1.0)
            }
        })
    }

    /// Returns the stereo position that a bin stands for, from zero at the left to one at the right,
    /// like the position of a particle.
    #[must_use]
    pub fn bin_position(bin: usize) -> f32 {
        bin as f32 / (POSITION_PROFILE_BINS - 1) as f32
    }

    /// Scales every bin.
    fn scale(&mut self, factor: f32) {
        for level in &mut self.levels {
            *level *= factor;
        }
    }

    /// Adds power to the bin nearest to a position from zero to one.
    fn add(&mut self, position: f32, power: f32) {
        let bin = (position.clamp(0.0, 1.0) * (POSITION_PROFILE_BINS - 1) as f32).round() as usize;
        if let Some(level) = self.levels.get_mut(bin) {
            *level += power;
        }
    }
}

impl Default for PositionProfile {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl ProfileExchange {
    /// Asks the worker to average the profile, or to stop and forget it.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
    }

    /// Returns whether the editor asks for the profile.
    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    /// Returns the newest profile of a stream, empty while the profile is off or belongs to another stream.
    pub fn latest(&self, generation: u64) -> PositionProfile {
        let published = *self.published.lock().unwrap_or_else(PoisonError::into_inner);
        if self.enabled() && published.generation == generation {
            published.profile
        } else {
            PositionProfile::EMPTY
        }
    }

    /// Replaces the newest profile.
    fn publish(&self, generation: u64, profile: &PositionProfile) {
        *self.published.lock().unwrap_or_else(PoisonError::into_inner) = PublishedProfile {
            generation,
            profile: *profile,
        };
    }
}

impl ProfileWorker {
    /// Starts with the profile off, at the time of the worker's start.
    pub const fn new(now: Instant) -> Self {
        Self {
            tiers: [PositionProfile::EMPTY; ANALYSIS_TIER_COUNT],
            persistence_seconds: DEFAULT_PERSISTENCE_SECONDS,
            active: false,
            holds_energy: false,
            current_until: now,
        }
    }

    /// Applies the request of the editor and a validated Persistence in seconds, and forgets the averages when off.
    pub const fn configure(&mut self, active: bool, persistence_seconds: f64) {
        self.persistence_seconds = persistence_seconds;
        if self.active && !active {
            self.clear();
        }
        self.active = active;
    }

    /// Forgets every frame, at a new stream or while the profile is off.
    pub const fn clear(&mut self) {
        self.tiers = [PositionProfile::EMPTY; ANALYSIS_TIER_COUNT];
    }

    /// Moves the average of a tier towards its frame, by the share of the Persistence that its hop stands for.
    ///
    /// Each tier averages its own frames, so steady content reads the same whichever tier analyzes it,
    /// although the tiers run at different rates.
    /// Points too quiet for display are left out, so noise never shows.
    pub fn add_frame(&mut self, points: &[SpectralPoint], frame: SpectralFrameInfo) {
        if !self.active || !frame.frame_seconds.is_finite() || frame.frame_seconds <= 0.0 {
            return;
        }
        let retained = self.retained_after(frame.frame_seconds);
        let Some(tier) = self.tiers.get_mut(frame.tier_index) else {
            return;
        };
        tier.scale(retained);
        for point in points.iter().filter(|point| point.power() >= MIN_DISPLAY_POWER) {
            tier.add(point.position(), (1.0 - retained) * point.power());
        }
    }

    /// Publishes the profile after a pass, and an empty one once after it stops.
    ///
    /// While no audio arrives, such as after the host stops processing,
    /// the profile fades in real time as the particles on screen do.
    pub fn finish_pass(&mut self, exchange: &ProfileExchange, generation: u64, received_audio: bool, now: Instant) {
        if !self.active {
            if self.holds_energy {
                exchange.publish(generation, &PositionProfile::EMPTY);
                self.holds_energy = false;
            }
            return;
        }
        let elapsed = now.saturating_duration_since(self.current_until);
        if received_audio {
            self.current_until = now;
        } else if elapsed >= HOST_STALL_TIME {
            let retained = self.retained_after(elapsed.as_secs_f64());
            for tier in &mut self.tiers {
                tier.scale(retained);
            }
            self.current_until = now;
        }
        exchange.publish(generation, &self.profile());
        self.holds_energy = true;
    }

    /// Returns the share of an average that a time in seconds leaves.
    fn retained_after(&self, seconds: f64) -> f32 {
        (-seconds / self.persistence_seconds).exp() as f32
    }

    /// Returns the sum of the averages of every tier.
    fn profile(&self) -> PositionProfile {
        let mut sum = PositionProfile::EMPTY;
        for (sum, bin) in sum.levels.iter_mut().zip(0..) {
            *sum = self.tiers.iter().filter_map(|tier| tier.levels.get(bin)).sum();
        }
        sum
    }
}

#[cfg(test)]
mod test_position_profile {
    use std::time::{Duration, Instant};

    use plugin_shared_dsp::{SpectralFrameInfo, SpectralPoint};

    use super::{POSITION_PROFILE_BINS, PositionProfile, ProfileExchange, ProfileWorker};

    /// Stream identity of the tests.
    const GENERATION: u64 = 8;

    /// Returns a point at a position with a power.
    fn point(position: f32, power: f32) -> SpectralPoint {
        SpectralPoint::new(1000.0, 1000.0, 10.0, position, power, 1.0).expect("valid point")
    }

    /// Returns the metadata of a frame of a tier.
    fn frame(tier_index: usize, frame_seconds: f64) -> SpectralFrameInfo {
        SpectralFrameInfo {
            tier_index,
            frame_seconds,
            end_seconds: 1.0,
            last_at_time: true,
        }
    }

    /// Returns an active worker with a Persistence in seconds, started at a time.
    fn active_worker(persistence_seconds: f64, start: Instant) -> ProfileWorker {
        let mut worker = ProfileWorker::new(start);
        worker.configure(true, persistence_seconds);
        worker
    }

    /// Returns the largest level of a profile.
    fn peak(profile: &PositionProfile) -> f32 {
        profile.levels().iter().copied().fold(0.0, f32::max)
    }

    /// The first bin is full left, the last one full right, and the center falls between the middle two.
    #[test]
    fn positions_land_in_their_bins() {
        for (position, expected) in [(0.0, 0), (0.5, 64), (1.0, 127), (0.25, 32)] {
            let mut worker = active_worker(0.3, Instant::now());
            worker.add_frame(&[point(position, 1.0)], frame(0, 0.01));
            let profile = worker.profile();
            let filled: Vec<_> = (0..POSITION_PROFILE_BINS)
                .filter(|&bin| profile.levels()[bin] > 0.0)
                .collect();
            assert_eq!(filled, [expected]);
            assert!((PositionProfile::bin_position(expected) - position).abs() < 1.0 / 127.0);
        }
    }

    /// A steady level approaches its own power with Persistence as the time constant, whatever the hop of its tier.
    #[test]
    fn averages_follow_persistence_in_every_tier() {
        for persistence in [0.05, 0.3, 3.0] {
            for (tier, hop) in [(0, 0.04), (5, 0.001)] {
                let mut worker = active_worker(persistence, Instant::now());
                let frames = (persistence / hop).round() as usize;
                let expected = 0.5 * -(-(frames as f64 * hop) / persistence).exp_m1();
                for _ in 0..frames {
                    worker.add_frame(&[point(0.5, 0.5)], frame(tier, hop));
                }
                let level = f64::from(peak(&worker.profile()));
                assert!((level - expected).abs() < 1.0e-3, "tier {tier}: {level} and {expected}");
            }
        }
    }

    /// Tiers add up, and points below the display threshold leave no trace.
    #[test]
    fn tiers_add_up_and_quiet_points_stay_out() {
        let mut worker = active_worker(0.3, Instant::now());
        worker.add_frame(&[point(0.2, 1.0)], frame(1, 0.01));
        let single = peak(&worker.profile());
        worker.add_frame(&[point(0.2, 1.0), point(0.9, 0.9e-9)], frame(4, 0.01));
        let profile = worker.profile();
        assert!(2.0_f32.mul_add(-single, peak(&profile)).abs() < 1.0e-6);
        assert_eq!(profile.levels().iter().filter(|&&level| level > 0.0).count(), 1);
        for malformed in [frame(6, 0.01), frame(0, 0.0), frame(0, f64::NAN)] {
            worker.add_frame(&[point(0.5, 1.0)], malformed);
        }
        assert_eq!(worker.profile(), profile);
    }

    /// While off, frames change nothing and nothing is published. Turning the profile off forgets it.
    #[test]
    fn nothing_is_averaged_while_off() {
        let start = Instant::now();
        let exchange = ProfileExchange::default();
        let mut worker = ProfileWorker::new(start);
        worker.add_frame(&[point(0.5, 1.0)], frame(0, 0.01));
        worker.finish_pass(&exchange, GENERATION, true, start);
        assert_eq!(worker.profile(), PositionProfile::EMPTY);
        assert_eq!(exchange.published.lock().expect("profile").generation, 0);
        exchange.set_enabled(true);
        worker.configure(exchange.enabled(), 0.3);
        worker.add_frame(&[point(0.5, 1.0)], frame(0, 0.01));
        worker.finish_pass(&exchange, GENERATION, true, start);
        assert!(peak(&exchange.latest(GENERATION)) > 0.0);
        assert_eq!(exchange.latest(GENERATION + 8), PositionProfile::EMPTY);
        exchange.set_enabled(false);
        assert_eq!(exchange.latest(GENERATION), PositionProfile::EMPTY);
        worker.configure(exchange.enabled(), 0.3);
        worker.finish_pass(&exchange, GENERATION, true, start);
        assert_eq!(worker.profile(), PositionProfile::EMPTY);
        exchange.set_enabled(true);
        assert_eq!(exchange.latest(GENERATION), PositionProfile::EMPTY);
    }

    /// Short gaps between host blocks keep the profile. A stopped host lets it fade by the time that passes.
    #[test]
    fn the_profile_fades_after_audio_stops() {
        let start = Instant::now();
        let exchange = ProfileExchange::default();
        exchange.set_enabled(true);
        let mut worker = active_worker(0.5, start);
        worker.add_frame(&[point(0.5, 1.0)], frame(0, 0.1));
        worker.finish_pass(&exchange, GENERATION, true, start);
        let full = peak(&exchange.latest(GENERATION));
        worker.finish_pass(&exchange, GENERATION, false, start + Duration::from_millis(249));
        assert_eq!(peak(&exchange.latest(GENERATION)).to_bits(), full.to_bits());
        for elapsed in [500, 1000] {
            worker.finish_pass(&exchange, GENERATION, false, start + Duration::from_millis(elapsed));
            let expected = full * (-(elapsed as f32) / 500.0).exp();
            assert!((peak(&exchange.latest(GENERATION)) - expected).abs() < 1.0e-6);
        }
        worker.finish_pass(&exchange, GENERATION, false, start + Duration::from_secs(20));
        assert_eq!(exchange.latest(GENERATION).shares(), [0.0; POSITION_PROFILE_BINS]);
    }

    /// The drawn shares span 36 dB below the peak and keep their shape while the profile fades.
    #[test]
    fn shares_span_the_drawn_range() {
        let mut profile = PositionProfile::EMPTY;
        for (position, decibels) in [(0.0, 0.0_f32), (0.5, -18.0), (0.75, -36.0), (1.0, -50.0)] {
            profile.add(position, 10.0_f32.powf(decibels / 10.0));
        }
        for factor in [1.0, 1.0e-3] {
            profile.scale(factor);
            let shares = profile.shares();
            for (bin, expected) in [(0, 1.0), (64, 0.5), (95, 0.0), (127, 0.0), (30, 0.0)] {
                assert!((shares[bin] - expected).abs() < 1.0e-4, "bin {bin}: {}", shares[bin]);
            }
        }
    }
}
