//! Particle source without analysis, whose stream and settings the renderer tests change by hand.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::particle::{Particle, ParticleUpload};
use super::source::{EncodedFrame, ParticleAppearance, ParticleSource, ParticleSourceIdentity};

/// Settings of a test picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TestConfiguration {
    /// Projection of the particles. Only configurations with the same projection are compatible.
    pub(super) projection: u32,
    /// Look of the picture.
    pub(super) appearance: ParticleAppearance,
}

/// Queues particles from the test's thread for the next prepared frame.
#[derive(Clone)]
pub(super) struct TestSource {
    /// Selects the GPU history.
    identity: ParticleSourceIdentity,
    /// State that every clone shares.
    shared: Arc<TestState>,
}

/// State shared by the clones of one test source.
struct TestState {
    /// Current stream generation.
    generation: AtomicU64,
    /// Whether the picture moves.
    running: AtomicBool,
    /// Number of native redraws.
    redraws: AtomicUsize,
    /// Physical size of every encoded frame.
    frames: Mutex<Vec<[u32; 2]>>,
    /// Current settings.
    configuration: Mutex<Arc<TestConfiguration>>,
    /// Particles that wait for the next frame.
    pending: Mutex<PendingBatch>,
}

/// Particles with the stream that they belong to.
struct PendingBatch {
    /// Generation of the particles.
    generation: u64,
    /// Settings of the particles.
    configuration: Arc<TestConfiguration>,
    /// The particles.
    particles: Vec<Particle>,
}

impl TestSource {
    /// Creates an empty running source.
    pub(super) fn new() -> Self {
        let configuration = Arc::new(TestConfiguration {
            projection: 0,
            appearance: ParticleAppearance {
                persistence_seconds: 0.3,
                solid_rendering: false,
            },
        });
        Self {
            identity: ParticleSourceIdentity::new(),
            shared: Arc::new(TestState {
                generation: AtomicU64::new(1),
                running: AtomicBool::new(true),
                redraws: AtomicUsize::new(0),
                frames: Mutex::new(Vec::new()),
                pending: Mutex::new(PendingBatch {
                    generation: 1,
                    configuration: Arc::clone(&configuration),
                    particles: Vec::new(),
                }),
                configuration: Mutex::new(configuration),
            }),
        }
    }

    /// Queues particles that belong to the current stream.
    pub(super) fn queue(&self, particles: &[Particle]) {
        let generation = self.generation();
        let configuration = self.configuration();
        let mut pending = self.pending();
        if pending.generation != generation || !Self::is_compatible(&pending.configuration, &configuration) {
            pending.particles.clear();
        }
        pending.generation = generation;
        pending.configuration = configuration;
        pending.particles.extend_from_slice(particles);
        drop(pending);
    }

    /// Starts another stream generation, which invalidates the particles of the previous one.
    pub(super) fn advance_generation(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Publishes other settings.
    pub(super) fn set_configuration(&self, configuration: TestConfiguration) {
        *self.shared.configuration.lock().expect("configuration") = Arc::new(configuration);
    }

    /// Publishes another look, which is compatible with the drawn picture.
    pub(super) fn set_appearance(&self, appearance: ParticleAppearance) {
        self.set_configuration(TestConfiguration {
            appearance,
            ..*self.configuration()
        });
    }

    /// Pauses or resumes the picture.
    pub(super) fn set_running(&self, running: bool) {
        self.shared.running.store(running, Ordering::Release);
    }

    /// Returns how many redraws reached the source.
    pub(super) fn redraw_count(&self) -> usize {
        self.shared.redraws.load(Ordering::Acquire)
    }

    /// Returns the physical size of every encoded frame.
    pub(super) fn encoded_sizes(&self) -> Vec<[u32; 2]> {
        self.shared.frames.lock().expect("frames").clone()
    }

    /// Borrows the waiting particles.
    fn pending(&self) -> MutexGuard<'_, PendingBatch> {
        self.shared.pending.lock().expect("pending")
    }
}

impl ParticleSource for TestSource {
    type Configuration = TestConfiguration;

    fn is_compatible(first: &TestConfiguration, second: &TestConfiguration) -> bool {
        first.projection == second.projection
    }

    fn appearance(configuration: &TestConfiguration) -> ParticleAppearance {
        configuration.appearance
    }

    fn identity(&self) -> &ParticleSourceIdentity {
        &self.identity
    }

    fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    fn configuration(&self) -> Arc<TestConfiguration> {
        Arc::clone(&self.shared.configuration.lock().expect("configuration"))
    }

    fn take_particles(&self, generation: u64, configuration: &Arc<TestConfiguration>, upload: &mut ParticleUpload) {
        let mut pending = self.pending();
        let current = pending.generation == generation && Self::is_compatible(&pending.configuration, configuration);
        for particle in pending.particles.drain(..).filter(|_| current) {
            upload.push(particle);
        }
    }

    fn is_running(&self) -> bool {
        self.shared.running.load(Ordering::Acquire)
    }

    fn redraw_requested(&self) {
        self.shared.redraws.fetch_add(1, Ordering::AcqRel);
    }

    fn frame_encoded(&self, frame: EncodedFrame) {
        self.shared.frames.lock().expect("frames").push(frame.physical_size);
    }
}
