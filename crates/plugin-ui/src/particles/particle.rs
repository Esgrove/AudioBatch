//! The particle a source draws, its validation, and the bounded upload that packs it for the GPU.

/// Most particles that one frame uploads and draws.
pub const MAX_PARTICLES: usize = 65_536;
/// Number of `f32` instance attributes of a particle: position, spread, color, size, emphasis, and haze share.
pub const PARTICLE_ATTRIBUTES: usize = 9;
/// Bytes of one packed particle instance.
pub(super) const PARTICLE_STRIDE: u64 = PARTICLE_ATTRIBUTES as u64 * 4;

/// One dot of the picture, in shares of the plot, so it depends on neither the plot size nor the display scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Particle {
    /// Center across and down the plot, from 0 at the left and top edges to 1 at the right and bottom edges.
    pub position: [f32; 2],
    /// Horizontal spread that the distance to the neighboring particles asks for, as a share of the plot width.
    /// The renderer never draws a particle narrower than its sharp core.
    pub spread: f32,
    /// Red, green, and blue in linear light, multiplied by the particle's weight, so they may exceed 1.
    pub color: [f32; 3],
    /// Size relative to the loudest particle, which scales the core and the halo.
    pub size: f32,
    /// Brightness of the halo, from 0 for a sharp core alone to 1 for the strongest halo.
    pub emphasis: f32,
    /// Share of the weight drawn as a wide, dim haze instead of the core and halo, from 0 to 1.
    pub haze: f32,
}

/// The packed particles of one frame, bounded by [`MAX_PARTICLES`] and reused from frame to frame.
#[derive(Debug)]
pub struct ParticleUpload {
    /// Attributes of every accepted particle in the native byte order of the GPU instance buffer.
    bytes: Vec<u8>,
}

impl Particle {
    /// Returns the instance attributes in shader order,
    /// or nothing when any of them is not finite or outside its domain.
    #[must_use]
    #[inline]
    pub fn attributes(self) -> Option<[f32; PARTICLE_ATTRIBUTES]> {
        let [x, y] = self.position;
        let [red, green, blue] = self.color;
        let values = self.packed();
        (values.iter().all(|value| value.is_finite())
            && [x, y, self.emphasis, self.haze]
                .iter()
                .all(|value| (0.0..=1.0).contains(value))
            && [self.spread, red, green, blue, self.size]
                .iter()
                .all(|value| *value >= 0.0))
        .then_some(values)
    }

    /// Returns the instance attributes in shader order without checking them.
    const fn packed(self) -> [f32; PARTICLE_ATTRIBUTES] {
        let [x, y] = self.position;
        let [red, green, blue] = self.color;
        [x, y, self.spread, red, green, blue, self.size, self.emphasis, self.haze]
    }
}

impl ParticleUpload {
    /// Allocates room for the largest frame, so no later frame allocates.
    #[must_use]
    pub fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(MAX_PARTICLES * PARTICLE_STRIDE as usize),
        }
    }

    /// Returns whether no particle waits for the GPU.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Returns how many particles the frame draws.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / PARTICLE_STRIDE as usize
    }

    /// Packs one particle, and drops it when it is invalid or the frame is full.
    #[inline]
    pub fn push(&mut self, particle: Particle) {
        if self.len() < MAX_PARTICLES
            && let Some(attributes) = particle.attributes()
        {
            self.append(attributes);
        }
    }

    /// Replaces the frame with particles that were already validated and counted.
    #[cfg(feature = "render-benchmark")]
    pub(super) fn replace_validated(&mut self, particles: &[Particle]) {
        self.clear();
        for particle in particles {
            self.append(particle.packed());
        }
    }

    /// Returns the packed instances for the GPU queue.
    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Starts an empty frame and keeps the allocation.
    pub(super) fn clear(&mut self) {
        self.bytes.clear();
    }

    /// Packs one instance in the native byte order.
    /// The whole instance is appended at once, so the buffer checks its room once per particle.
    #[inline]
    fn append(&mut self, attributes: [f32; PARTICLE_ATTRIBUTES]) {
        let mut instance = [0; PARTICLE_STRIDE as usize];
        let (words, _) = instance.as_chunks_mut::<4>();
        for (word, value) in words.iter_mut().zip(attributes) {
            *word = value.to_ne_bytes();
        }
        self.bytes.extend_from_slice(&instance);
    }
}

impl Default for ParticleUpload {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_PARTICLES, PARTICLE_STRIDE, Particle, ParticleUpload};

    /// Every attribute differs, so a swapped order cannot pass.
    const PARTICLE: Particle = Particle {
        position: [0.25, 0.75],
        spread: 0.01,
        color: [2.0, 3.0, 4.0],
        size: 1.5,
        emphasis: 0.5,
        haze: 0.125,
    };

    #[test]
    fn attributes_keep_the_shader_order_and_energy_above_one() {
        assert_eq!(
            PARTICLE.attributes().map(|values| values.map(f32::to_bits)),
            Some([0.25_f32, 0.75, 0.01, 2.0, 3.0, 4.0, 1.5, 0.5, 0.125].map(f32::to_bits))
        );
        assert_eq!(PARTICLE_STRIDE, 36);
    }

    #[test]
    fn invalid_particles_are_never_uploaded() {
        let mut upload = ParticleUpload::new();
        for invalid in [
            Particle {
                position: [1.1, 0.5],
                ..PARTICLE
            },
            Particle {
                position: [0.5, -0.1],
                ..PARTICLE
            },
            Particle {
                spread: -0.1,
                ..PARTICLE
            },
            Particle {
                color: [0.0, f32::NAN, 0.0],
                ..PARTICLE
            },
            Particle {
                color: [0.0, 0.0, f32::INFINITY],
                ..PARTICLE
            },
            Particle { size: -1.0, ..PARTICLE },
            Particle {
                emphasis: 1.5,
                ..PARTICLE
            },
            Particle { haze: 2.0, ..PARTICLE },
        ] {
            assert!(invalid.attributes().is_none(), "{invalid:?}");
            upload.push(invalid);
        }
        assert!(upload.is_empty());
        upload.push(PARTICLE);
        assert_eq!(upload.len(), 1);
    }

    #[test]
    fn a_full_frame_drops_further_particles_without_growing() {
        let mut upload = ParticleUpload::new();
        let capacity = upload.bytes.capacity();
        for _ in 0..=MAX_PARTICLES {
            upload.push(PARTICLE);
        }
        assert_eq!(upload.len(), MAX_PARTICLES);
        assert_eq!(upload.bytes.capacity(), capacity);
        upload.clear();
        assert!(upload.is_empty());
    }
}
