//! The particles that wait for the next frame of the scope, as a source of the shared particle renderer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ms_control_dsp::scope::{ScopeDisplay, ScopeParticle};
use plugin_shared_ui::particles::{
    MAX_PARTICLES, Particle, ParticleAppearance, ParticleSource, ParticleSourceIdentity, ParticleStyle, ParticleUpload,
};

/// Size of a particle relative to the largest one of the renderer, small enough to keep the lines of a dense trace apart.
const PARTICLE_SIZE: f32 = 0.8;

/// What a picture shows and how it looks.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureConfiguration {
    /// Displays of the panes. Other displays start from an empty picture, whatever their size.
    pub displays: Vec<ScopeDisplay>,
    /// Fade and rendering, which change without clearing the picture.
    pub appearance: ParticleAppearance,
}

/// The picture of one open scope. Its clones share the waiting particles.
#[derive(Clone)]
pub struct ScopePicture {
    /// Selects the picture that the renderer keeps.
    identity: ParticleSourceIdentity,
    /// State that every clone shares.
    shared: Arc<PictureState>,
}

/// State that the clones of a picture share. Only the thread of the editor uses it.
struct PictureState {
    /// Whether the picture moves.
    running: AtomicBool,
    /// What the next frame draws.
    content: Mutex<PictureContent>,
}

/// Particles with the configuration that they belong to.
struct PictureContent {
    /// What the picture shows.
    configuration: Arc<PictureConfiguration>,
    /// Particles since the last frame, of which there are never more than one frame can draw.
    waiting: VecDeque<ScopeParticle>,
}

impl ScopePicture {
    /// Starts an empty picture that does not move.
    pub fn new(configuration: PictureConfiguration) -> Self {
        Self {
            identity: ParticleSourceIdentity::new(),
            shared: Arc::new(PictureState {
                running: AtomicBool::new(false),
                content: Mutex::new(PictureContent {
                    configuration: Arc::new(configuration),
                    waiting: VecDeque::new(),
                }),
            }),
        }
    }

    /// Changes what the picture shows, and drops the particles of other displays.
    pub fn configure(&self, configuration: PictureConfiguration) {
        let mut content = self.content();
        if content.configuration.displays != configuration.displays {
            content.waiting.clear();
        }
        if *content.configuration != configuration {
            content.configuration = Arc::new(configuration);
        }
    }

    /// Lets the picture move, or keeps it as it is.
    pub fn set_running(&self, running: bool) {
        self.shared.running.store(running, Ordering::Release);
    }

    /// Adds particles for the next frame. More than one frame can draw drop the oldest ones.
    pub fn queue(&self, particles: &[ScopeParticle]) {
        let mut content = self.content();
        let outdated = particles.len().saturating_sub(MAX_PARTICLES);
        content.waiting.extend(particles.iter().skip(outdated).copied());
        let excess = content.waiting.len().saturating_sub(MAX_PARTICLES);
        content.waiting.drain(..excess);
    }

    /// Borrows the content. A panic elsewhere leaves nothing half changed.
    fn content(&self) -> MutexGuard<'_, PictureContent> {
        self.shared.content.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ParticleSource for ScopePicture {
    type Configuration = PictureConfiguration;

    /// The scope draws far more particles into each place than the spectrogram that the default look suits,
    /// so it keeps the colors of its densest content.
    /// The width of a trace shows how much Side a signal has, so nothing may spread it:
    /// there is no glow or halo, and the solid layers end where the particles do.
    const STYLE: ParticleStyle = ParticleStyle {
        solid_reach_gain: 4.0,
        exposure: 5.0,
        glow_strength: 0.0,
        halo_weight: 0.0,
        highlight_mix: 0.1,
        ..ParticleStyle::DEFAULT
    };

    /// Panes with the same displays share a picture at any size.
    fn is_compatible(first: &PictureConfiguration, second: &PictureConfiguration) -> bool {
        first.displays == second.displays
    }

    fn appearance(configuration: &PictureConfiguration) -> ParticleAppearance {
        configuration.appearance
    }

    fn identity(&self) -> &ParticleSourceIdentity {
        &self.identity
    }

    /// The picture fades from one stream of audio to the next, so all streams share one generation.
    fn generation(&self) -> u64 {
        0
    }

    fn configuration(&self) -> Arc<PictureConfiguration> {
        Arc::clone(&self.content().configuration)
    }

    fn take_particles(&self, _: u64, configuration: &Arc<PictureConfiguration>, upload: &mut ParticleUpload) {
        let mut content = self.content();
        let is_current = Self::is_compatible(&content.configuration, configuration);
        for ScopeParticle { position, color } in content.waiting.drain(..).filter(|_| is_current) {
            upload.push(Particle {
                position,
                spread: 0.0,
                color,
                size: PARTICLE_SIZE,
                emphasis: 1.0,
                haze: 0.0,
            });
        }
    }

    fn is_running(&self) -> bool {
        self.shared.running.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a configuration of some displays.
    fn configuration(displays: &[ScopeDisplay]) -> PictureConfiguration {
        PictureConfiguration {
            displays: displays.to_vec(),
            appearance: ParticleAppearance {
                persistence_seconds: 0.3,
                solid_rendering: false,
            },
        }
    }

    /// Returns a number of particles in one place and color.
    fn particles(count: usize, red: f32) -> Vec<ScopeParticle> {
        vec![
            ScopeParticle {
                position: [0.5, 0.25],
                color: [red, 0.0, 0.0],
            };
            count
        ]
    }

    /// Returns the number of particles that the next frame draws.
    fn drawn(picture: &ScopePicture) -> usize {
        let mut upload = ParticleUpload::new();
        picture.take_particles(0, &picture.configuration(), &mut upload);
        upload.len()
    }

    /// Every particle is drawn once, and frames that never come cannot collect more than one frame draws.
    #[test]
    fn waiting_particles_are_bounded_and_drawn_once() {
        let picture = ScopePicture::new(configuration(&[ScopeDisplay::Lissajous]));
        assert_eq!(drawn(&picture), 0);
        picture.queue(&particles(10, 1.0));
        picture.queue(&particles(5, 1.0));
        assert_eq!(drawn(&picture), 15);
        assert_eq!(drawn(&picture), 0);
        picture.queue(&particles(MAX_PARTICLES * 2, 1.0));
        picture.queue(&particles(7, 2.0));
        {
            let content = picture.content();
            assert_eq!(content.waiting.len(), MAX_PARTICLES);
            let newest = content.waiting.iter().filter(|particle| particle.color[0] > 1.0);
            assert_eq!(newest.count(), 7);
            drop(content);
        }
        assert_eq!(drawn(&picture), MAX_PARTICLES);
    }

    /// Another look keeps what waits, and other displays drop it.
    #[test]
    fn other_displays_drop_what_waits() {
        let picture = ScopePicture::new(configuration(&[ScopeDisplay::Lissajous]));
        picture.queue(&particles(3, 1.0));
        let mut solid = configuration(&[ScopeDisplay::Lissajous]);
        solid.appearance.solid_rendering = true;
        picture.configure(solid.clone());
        assert_eq!(*picture.configuration(), solid);
        assert_eq!(drawn(&picture), 3);
        picture.queue(&particles(3, 1.0));
        picture.configure(configuration(&[ScopeDisplay::PolarLevel]));
        assert!(!ScopePicture::is_compatible(&solid, &picture.configuration()));
        assert_eq!(drawn(&picture), 0);
    }
}
