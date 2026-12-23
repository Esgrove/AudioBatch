//! Analysis worker of the open editor and the particle source that hands its observations to the shared renderer.
//!
//! Only the editor owns the analysis worker. The audio callback never touches a widget, GPU object, or display mutex.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use iced_baseview::Element;
use image_control_dsp::{
    AnalysisShutdown, AnalysisStatus, AnalysisWorker, DisplayConfiguration, PositionProfile, SharedState,
    SpatialParticle,
};
use plugin_shared_ui::particles::{
    EncodedFrame, MAX_PARTICLES, Particle, ParticleAppearance, ParticleSource, ParticleSourceIdentity, ParticleUpload,
    particle_view,
};

use crate::editor::editor_render_telemetry::FrameSamples;

#[cfg(test)]
#[path = "spectrogram_rendering_tests.rs"]
mod rendering_tests;

/// Owns exactly one analysis consumer for an open editor and publishes only bounded GPU instance work.
/// Construct, tick, and destroy this on the editor thread, never in a processing callback.
pub struct Spectrogram {
    /// The only strong reference to the worker besides its shutdown handles.
    worker: Arc<AnalysisWorker>,
    /// Source that every cached widget clones.
    source: SpectrogramSource,
}

/// Particles of the analysis worker, shared by the widget tree and the renderer but never with the audio callback.
#[derive(Clone)]
struct SpectrogramSource {
    /// Selects this spectrogram's picture in the shared renderer.
    identity: ParticleSourceIdentity,
    /// Particles drained from analysis and waiting for the next GPU upload.
    pending: Arc<Mutex<PendingParticles>>,
    /// Plugin state that provides the analysis generation, status, and display preferences.
    shared: Arc<SharedState>,
    /// A cached widget never retains the analysis owner after the editor closes.
    worker: Weak<AnalysisWorker>,
    /// Reusable drain buffer that keeps the redraw path free of new allocations.
    scratch: Arc<Mutex<Vec<SpatialParticle>>>,
    /// Successfully encoded spectrum composites, not GPU completion or physical presentation.
    rendered_frames: Arc<AtomicU64>,
    /// The editor alone retains bounded native encoding observations. Cached widgets cannot extend that lifetime.
    frame_telemetry: Option<Weak<Mutex<FrameSamples>>>,
}

/// Observations that wait for the renderer, with the stream that they belong to.
#[derive(Debug)]
struct PendingParticles {
    /// The waiting observations, at most [`MAX_PARTICLES`].
    points: Vec<SpatialParticle>,
    /// Analysis generation of the observations.
    generation: u64,
    /// Display preferences that the observations were projected with.
    preferences: Arc<DisplayConfiguration>,
}

impl Spectrogram {
    /// Starts the bounded worker and leaves all GPU allocation to Iced's active renderer.
    ///
    /// # Errors
    /// Returns the worker creation error, including an already-owned analysis consumer.
    pub fn new(shared: Arc<SharedState>) -> Result<Self, std::io::Error> {
        let worker = Arc::new(AnalysisWorker::new(Arc::clone(&shared))?);
        let source = SpectrogramSource {
            identity: ParticleSourceIdentity::new(),
            pending: Arc::new(Mutex::new(PendingParticles {
                points: Vec::with_capacity(MAX_PARTICLES),
                generation: shared.analysis_generation(),
                preferences: shared.display_preferences_snapshot(),
            })),
            shared,
            worker: Arc::downgrade(&worker),
            scratch: Arc::new(Mutex::new(Vec::with_capacity(MAX_PARTICLES))),
            rendered_frames: Arc::new(AtomicU64::new(0)),
            frame_telemetry: None,
        };
        Ok(Self { worker, source })
    }

    /// Returns a GUI-bridge shutdown handle that does not borrow this spectrogram or its editor state.
    ///
    /// Retain it outside the Iced program so editor removal can join analysis during an active GUI poll.
    /// Call its shutdown only off the audio thread. Dropping this spectrogram also joins the worker.
    #[must_use]
    pub fn shutdown_handle(&self) -> AnalysisShutdown {
        self.worker.shutdown_handle()
    }

    /// Exercises the same frame-local drain without a native window in analysis handoff tests.
    #[cfg(test)]
    pub fn tick(&self) -> bool {
        self.source.drain_particles();
        true
    }

    /// Attaches opt-in native encoding telemetry before creating any cached shader view.
    /// Only the editor owns its storage, and neither analysis nor audio receives this weak reference.
    pub(crate) fn set_frame_telemetry(&mut self, samples: Weak<Mutex<FrameSamples>>) {
        self.source.frame_telemetry = Some(samples);
    }

    /// Reads the shared worker status without treating missing observations as a processing failure.
    #[must_use]
    pub fn status(&self) -> AnalysisStatus {
        self.source.shared.analysis_status()
    }

    /// Turns the position profile on or off. The worker averages nothing while it is off.
    pub fn set_position_profile_enabled(&self, enabled: bool) {
        self.worker.set_position_profile_enabled(enabled);
    }

    /// Returns the newest position profile, which is empty while it is off.
    #[must_use]
    pub fn position_profile(&self) -> PositionProfile {
        self.worker.position_profile()
    }

    /// Counts completed command encoding, without claiming GPU completion or display presentation.
    #[must_use]
    pub fn rendered_frame_count(&self) -> u64 {
        self.source.rendered_frames.load(Ordering::Relaxed)
    }

    /// Returns a real Iced shader widget. The surrounding editor owns axes, labels, and refresh scheduling.
    pub fn view<'a, Message: 'a>(&'a self) -> Element<'a, Message> {
        particle_view(self.source.clone()).into()
    }
}

impl Drop for Spectrogram {
    /// Releases bounded particle storage even if the upstream window shell retains its final widget cache.
    /// This owner is destroyed on the editor thread.
    /// Audio never accesses this mutex or vector.
    fn drop(&mut self) {
        self.source.pending().points = Vec::new();
        *self.source.scratch.lock().unwrap_or_else(PoisonError::into_inner) = Vec::new();
    }
}

impl SpectrogramSource {
    /// Consumes completed analysis directly on the UI redraw path without rebuilding the application view.
    fn drain_particles(&self) {
        let Some(worker) = self.worker.upgrade() else { return };
        worker.wake();
        let mut scratch = self.scratch.lock().unwrap_or_else(PoisonError::into_inner);
        let update = worker.drain_batch(&mut scratch);
        let generation = self.shared.analysis_generation();
        let preferences = self.shared.display_preferences_snapshot();
        let mut pending = self.pending();
        pending.synchronize(generation, &preferences);
        if update.matches(generation, &preferences) {
            if pending.points.len() + scratch.len() > MAX_PARTICLES {
                pending.points.clear();
            }
            pending.points.extend(scratch.iter().take(MAX_PARTICLES).copied());
        }
    }

    /// Borrows the waiting observations. The renderer and the redraw path share them on GUI threads only.
    fn pending(&self) -> MutexGuard<'_, PendingParticles> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the editor's native encoding observations while an instrumented editor is open.
    fn frame_samples(&self) -> Option<Arc<Mutex<FrameSamples>>> {
        self.frame_telemetry.as_ref().and_then(Weak::upgrade)
    }
}

impl ParticleSource for SpectrogramSource {
    type Configuration = DisplayConfiguration;

    fn is_compatible(first: &DisplayConfiguration, second: &DisplayConfiguration) -> bool {
        first.analysis_matches(second)
    }

    fn appearance(configuration: &DisplayConfiguration) -> ParticleAppearance {
        ParticleAppearance {
            persistence_seconds: configuration.persistence_seconds,
            solid_rendering: configuration.solid_rendering,
        }
    }

    fn identity(&self) -> &ParticleSourceIdentity {
        &self.identity
    }

    fn generation(&self) -> u64 {
        self.shared.analysis_generation()
    }

    fn configuration(&self) -> Arc<DisplayConfiguration> {
        self.shared.display_preferences_snapshot()
    }

    fn take_particles(&self, generation: u64, configuration: &Arc<DisplayConfiguration>, upload: &mut ParticleUpload) {
        let mut pending = self.pending();
        pending.synchronize(generation, configuration);
        for point in pending.points.drain(..) {
            upload.push(particle(point));
        }
    }

    /// Drains current analysis on a native redraw, after the opt-in appearance sweep of an instrumented editor.
    fn redraw_requested(&self) {
        if let Some(samples) = self.frame_samples() {
            samples
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sweep(&self.shared);
        }
        self.drain_particles();
    }

    fn frame_encoded(&self, frame: EncodedFrame) {
        let successful_frames = self.rendered_frames.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(samples) = self.frame_samples() {
            samples.lock().unwrap_or_else(PoisonError::into_inner).observe(
                frame.encoding_started,
                successful_frames,
                frame.physical_size,
            );
        }
    }
}

impl PendingParticles {
    /// Retains compatible particles at their original energy and discards only discontinuous projection epochs.
    fn synchronize(&mut self, generation: u64, preferences: &Arc<DisplayConfiguration>) {
        if self.generation != generation || !self.preferences.analysis_matches(preferences) {
            self.points.clear();
        }
        self.generation = generation;
        self.preferences = Arc::clone(preferences);
    }
}

/// Hands one observation to the renderer, which validates it.
const fn particle(point: SpatialParticle) -> Particle {
    Particle {
        position: point.position(),
        spread: point.spread(),
        color: point.color(),
        size: point.size(),
        emphasis: point.emphasis(),
        haze: point.haze(),
    }
}

#[cfg(test)]
mod tests {
    use image_control_dsp::{
        ColorMode, DisplaySettings, FrequencyScale, Imager, ParticleBuilder, SpectralFrameInfo, SpectralPoint,
    };

    use super::{MAX_PARTICLES, Spectrogram, particle};

    #[test]
    fn closing_owner_releases_particles_even_if_a_widget_cache_survives() {
        let imager = Imager::new();
        let spectrogram = Spectrogram::new(imager.shared()).expect("analysis worker");
        let cached = spectrogram.source.clone();
        assert!(cached.pending().points.capacity() >= MAX_PARTICLES);
        drop(spectrogram);
        assert_eq!(cached.pending().points.capacity(), 0);
        let reopened = Spectrogram::new(imager.shared()).expect("previous worker released ownership");
        drop(reopened);
    }

    #[test]
    fn external_shutdown_allows_reopening_before_retained_spectrogram_is_dropped() {
        let imager = Imager::new();
        let spectrogram = Spectrogram::new(imager.shared()).expect("analysis worker");
        let shutdown = spectrogram.shutdown_handle();
        shutdown.shutdown();
        let reopened = Spectrogram::new(imager.shared()).expect("external shutdown joined worker");
        drop(spectrogram);
        shutdown.shutdown();
        assert!(
            Spectrogram::new(imager.shared()).is_err(),
            "replacement retains ownership"
        );
        drop(reopened);
        assert!(Spectrogram::new(imager.shared()).is_ok());
    }

    #[test]
    fn gpu_attributes_preserve_spacing_size_and_energy_above_one() {
        let mut builder = ParticleBuilder::new();
        builder.set_settings(
            DisplaySettings::new(ColorMode::Phase, FrequencyScale::Logarithmic, 0.05, 0.6).expect("display"),
        );
        let point = SpectralPoint::new(1000.0, 1000.0, 10.0, 0.5, 1.0, 1.0).expect("point");
        builder.add_frame(
            &[point],
            SpectralFrameInfo {
                tier_index: 0,
                frame_seconds: 1.0,
                end_seconds: 1.0,
                last_at_time: true,
            },
        );
        let observation = *builder.particles().first().expect("particle");
        let attributes = particle(observation)
            .attributes()
            .expect("weighted energy is valid GPU input");
        let [x, y] = observation.position();
        let [red, green, blue] = observation.color();
        assert_eq!(
            attributes.map(f32::to_bits),
            [
                x,
                y,
                observation.spread(),
                red,
                green,
                blue,
                observation.size(),
                observation.emphasis(),
                observation.haze()
            ]
            .map(f32::to_bits)
        );
        assert!(observation.color().into_iter().any(|energy| energy > 1.0));
    }
}
