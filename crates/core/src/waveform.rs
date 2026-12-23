//! Waveform overview built from the decoded samples during analysis.
//!
//! `WaveformBuilder` folds every decoded frame into per-channel min and max buckets,
//! merging neighbouring buckets whenever the count doubles past the limit,
//! so a file of any length ends up with a bounded overview of a few thousand buckets.
//! `WaveformOverview` stores the buckets quantized to 8 bits, keeps coarser levels for fast drawing,
//! and serializes to a compact blob for the analysis cache.

use std::sync::Arc;

/// Bucket count at which the builder merges neighbouring buckets.
/// The finished overview has between half this and this many buckets per channel.
const MAXIMUM_BUCKETS: usize = 8192;

/// Smallest bucket size in frames, used for very short files.
const MINIMUM_FRAMES_PER_BUCKET: u64 = 64;

/// Largest power-of-two bucket stride representable in the serialized `u32` header field.
const MAXIMUM_FRAMES_PER_BUCKET: u64 = 1 << 31;

/// Scale between a sample in the range -1 to 1 and its 8-bit quantized value.
const QUANTIZATION_SCALE: f32 = 127.0;

/// Identifies a serialized overview blob.
const SERIALIZATION_MAGIC: u32 = 0x5746_5641;

/// Version of the serialized layout, stored in the blob and in the cache row.
pub(crate) const SERIALIZATION_VERSION: u32 = 1;

/// Size of the serialized header in bytes.
const HEADER_BYTES: usize = 32;

/// Min and max of one channel over one bucket, quantized to 8 bits.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QuantizedPeak {
    /// Smallest sample, rounded down.
    pub min: i8,
    /// Largest sample, rounded up.
    pub max: i8,
}

/// Bounded min and max overview of a decoded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveformOverview {
    /// Sample rate of the decoded source, which converts the length to seconds.
    sample_rate: u32,
    /// Channel count, the number of peaks stored in each bucket.
    channels: u32,
    /// Decoded length of the source in frames, the time span the buckets cover.
    length_in_frames: u64,
    /// The finest level first, each following level with half the buckets of the previous one.
    levels: Vec<WaveformLevel>,
}

/// Accumulates decoded audio into overview buckets.
/// Feed it with `push` in decode order and turn it into an overview with `finish`.
#[derive(Debug, Clone)]
pub struct WaveformBuilder {
    channels: usize,
    frames_per_bucket: u64,
    frames_in_bucket: u64,
    current_min: Vec<f32>,
    current_max: Vec<f32>,
    peaks: Vec<QuantizedPeak>,
}

/// One resolution level of the overview.
/// Buckets are stored frame by frame, with one peak per channel in each bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WaveformLevel {
    frames_per_bucket: u64,
    peaks: Vec<QuantizedPeak>,
}

/// Small cursor over a little-endian byte slice, returning `None` when the data runs out.
struct ByteReader<'a> {
    bytes: &'a [u8],
}

impl QuantizedPeak {
    /// Quantizes a sample range, rounding outwards so the overview never hides a peak.
    #[must_use]
    pub(crate) fn from_range(min: f32, max: f32) -> Self {
        Self {
            min: quantize(min, f32::floor),
            max: quantize(max, f32::ceil),
        }
    }

    /// Returns the smallest sample as a value from -1 to 1.
    #[must_use]
    pub(crate) fn min_value(self) -> f32 {
        f32::from(self.min) / QUANTIZATION_SCALE
    }

    /// Returns the largest sample as a value from -1 to 1.
    #[must_use]
    pub(crate) fn max_value(self) -> f32 {
        f32::from(self.max) / QUANTIZATION_SCALE
    }

    /// Returns the peak covering both ranges.
    #[must_use]
    pub(crate) fn merge(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

impl WaveformOverview {
    /// Builds an overview with all coarser levels from the finest buckets.
    fn from_base(sample_rate: u32, channels: u32, length_in_frames: u64, base: WaveformLevel) -> Self {
        let channel_count = channels.max(1) as usize;
        let mut levels = vec![base];
        while let Some(previous) = levels.last() {
            let bucket_count = previous.peaks.len() / channel_count;
            if bucket_count <= 1 {
                break;
            }
            let next = WaveformLevel {
                frames_per_bucket: previous.frames_per_bucket * 2,
                peaks: merge_bucket_pairs(&previous.peaks, channel_count),
            };
            levels.push(next);
        }
        Self {
            sample_rate,
            channels,
            length_in_frames,
            levels,
        }
    }

    /// Restores an overview from a blob written by `to_bytes`.
    /// Returns `None` when the blob is truncated, from another version, or inconsistent.
    #[doc(hidden)]
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut reader = ByteReader::new(bytes);
        if reader.u32()? != SERIALIZATION_MAGIC || reader.u32()? != SERIALIZATION_VERSION {
            return None;
        }
        let sample_rate = reader.u32()?;
        let channels = reader.u32()?;
        let length_in_frames = reader.u64()?;
        let frames_per_bucket = u64::from(reader.u32()?);
        let bucket_count = reader.u32()? as usize;
        if !(16..=2_822_400).contains(&sample_rate)
            || !(1..=64).contains(&channels)
            || frames_per_bucket < MINIMUM_FRAMES_PER_BUCKET
            || !frames_per_bucket.is_power_of_two()
            || bucket_count > MAXIMUM_BUCKETS
            || length_in_frames.div_ceil(frames_per_bucket) != bucket_count as u64
        {
            return None;
        }
        let peak_count = bucket_count.checked_mul(channels as usize)?;
        let payload = reader.remaining();
        if payload.len() != peak_count.checked_mul(2)? {
            return None;
        }
        if !payload.as_chunks::<2>().0.iter().all(|&[min, max]| {
            let min = i8::from_le_bytes([min]);
            let max = i8::from_le_bytes([max]);
            min >= -127 && min <= max
        }) {
            return None;
        }
        let peaks = payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[min, max]| QuantizedPeak {
                min: i8::from_le_bytes([min]),
                max: i8::from_le_bytes([max]),
            })
            .collect();
        Some(Self::from_base(
            sample_rate,
            channels,
            length_in_frames,
            WaveformLevel {
                frames_per_bucket,
                peaks,
            },
        ))
    }

    /// Serializes the finest level into an explicit little-endian blob for the cache.
    #[doc(hidden)]
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let base = self.base_level();
        let mut bytes = Vec::with_capacity(HEADER_BYTES + base.peaks.len() * 2);
        bytes.extend_from_slice(&SERIALIZATION_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&SERIALIZATION_VERSION.to_le_bytes());
        bytes.extend_from_slice(&self.sample_rate.to_le_bytes());
        bytes.extend_from_slice(&self.channels.to_le_bytes());
        bytes.extend_from_slice(&self.length_in_frames.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(base.frames_per_bucket).unwrap_or(u32::MAX).to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(self.bucket_count()).unwrap_or(u32::MAX).to_le_bytes());
        for peak in &base.peaks {
            bytes.extend_from_slice(&peak.min.to_le_bytes());
            bytes.extend_from_slice(&peak.max.to_le_bytes());
        }
        bytes
    }

    /// Returns the sample rate of the source in hertz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the number of channels.
    #[must_use]
    pub const fn channels(&self) -> u32 {
        self.channels
    }

    /// Returns the source length in frames.
    #[must_use]
    pub const fn length_in_frames(&self) -> u64 {
        self.length_in_frames
    }

    /// Returns the source duration in seconds.
    #[must_use]
    pub fn duration_seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.length_in_frames as f64 / f64::from(self.sample_rate)
        }
    }

    /// Returns the number of buckets per channel at the finest level.
    #[must_use]
    pub(crate) fn bucket_count(&self) -> usize {
        self.base_level().peaks.len() / self.channels.max(1) as usize
    }

    /// Returns the min and max of one channel for each of `columns` equal slices of the frame range,
    /// as values from -1 to 1.
    /// Picks the coarsest level that still has at least one bucket per column, so drawing stays cheap.
    /// Columns outside the source or for a missing channel are silent.
    #[must_use]
    pub fn column_peaks(&self, channel: usize, start_frame: f64, end_frame: f64, columns: usize) -> Vec<(f32, f32)> {
        let mut result = vec![(0.0, 0.0); columns];
        if columns == 0
            || !start_frame.is_finite()
            || !end_frame.is_finite()
            || end_frame <= start_frame
            || channel >= self.channels as usize
        {
            return result;
        }
        let frames_per_column = (end_frame - start_frame) / columns as f64;
        if !frames_per_column.is_finite() {
            return result;
        }
        let level = self
            .levels
            .iter()
            .rev()
            .find(|level| level.frames_per_bucket as f64 <= frames_per_column)
            .unwrap_or_else(|| self.base_level());
        let channel_count = self.channels as usize;
        let bucket_count = level.peaks.len() / channel_count;
        let bucket_frames = level.frames_per_bucket as f64;

        for (column, value) in result.iter_mut().enumerate() {
            let column_start = (column as f64).mul_add(frames_per_column, start_frame);
            let column_end = column_start + frames_per_column;
            if column_end <= 0.0 || column_start >= self.length_in_frames as f64 {
                continue;
            }
            let first_bucket = (column_start.max(0.0) / bucket_frames).floor() as usize;
            let last_bucket = ((column_end / bucket_frames).ceil() as usize)
                .max(first_bucket + 1)
                .min(bucket_count);
            let merged = (first_bucket..last_bucket)
                .filter_map(|bucket| level.peaks.get(bucket * channel_count + channel))
                .copied()
                .reduce(QuantizedPeak::merge);
            if let Some(peak) = merged {
                *value = (peak.min_value(), peak.max_value());
            }
        }
        result
    }

    /// Returns the finest level, which every overview has.
    fn base_level(&self) -> &WaveformLevel {
        static EMPTY: WaveformLevel = WaveformLevel {
            frames_per_bucket: 1,
            peaks: Vec::new(),
        };
        self.levels.first().unwrap_or(&EMPTY)
    }
}

impl WaveformBuilder {
    /// Creates a builder for the given channel count.
    /// The expected length, when known, picks a starting bucket size that avoids most merges.
    #[must_use]
    pub fn new(channels: usize, expected_frames: Option<u64>) -> Self {
        let channels = channels.max(1);
        let target = expected_frames.unwrap_or(0) / (MAXIMUM_BUCKETS as u64 / 2);
        let frames_per_bucket = if target >= MAXIMUM_FRAMES_PER_BUCKET {
            MAXIMUM_FRAMES_PER_BUCKET
        } else {
            target.max(MINIMUM_FRAMES_PER_BUCKET).next_power_of_two()
        };
        let expected_buckets = expected_frames
            .unwrap_or(0)
            .div_ceil(frames_per_bucket)
            .min(MAXIMUM_BUCKETS as u64) as usize;
        Self {
            channels,
            frames_per_bucket,
            frames_in_bucket: 0,
            current_min: vec![0.0; channels],
            current_max: vec![0.0; channels],
            peaks: Vec::with_capacity(expected_buckets.saturating_mul(channels)),
        }
    }

    /// Folds a block of planar samples into the overview.
    /// Every channel slice must have the same number of frames.
    pub fn push(&mut self, channels: &[&[f32]]) {
        let frame_count = channels.first().map_or(0, |samples| samples.len());
        let mut offset = 0;
        while offset < frame_count {
            let remaining_in_bucket = (self.frames_per_bucket - self.frames_in_bucket) as usize;
            let take = remaining_in_bucket.min(frame_count - offset);
            for (channel, samples) in channels.iter().enumerate().take(self.channels) {
                let Some(segment) = samples.get(offset..offset + take) else {
                    continue;
                };
                let (minimum, maximum) = segment
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), &sample| {
                        (low.min(sample), high.max(sample))
                    });
                if let (Some(current_min), Some(current_max)) =
                    (self.current_min.get_mut(channel), self.current_max.get_mut(channel))
                {
                    if self.frames_in_bucket == 0 {
                        *current_min = minimum;
                        *current_max = maximum;
                    } else {
                        *current_min = current_min.min(minimum);
                        *current_max = current_max.max(maximum);
                    }
                }
            }
            self.frames_in_bucket += take as u64;
            offset += take;
            if self.frames_in_bucket == self.frames_per_bucket {
                self.close_bucket();
            }
        }
    }

    /// Folds a block using per-channel extrema when it fits in the remaining bucket.
    /// The supplied extrema must include zero and ignore NaNs, as a zero-initialized reduction does.
    /// A zero bound is rescanned to distinguish an artificial zero from the actual sample range.
    /// Blocks crossing a bucket boundary use `push` to retain each bucket's exact range.
    pub(crate) fn push_extrema(&mut self, planes: &[&[f32]], minimum: &[f32], maximum: &[f32]) {
        let frame_count = planes.first().map_or(0, |samples| samples.len());
        if frame_count == 0 {
            return;
        }
        let channel_count = planes.len().min(self.channels);
        if frame_count as u64 > self.frames_per_bucket - self.frames_in_bucket
            || minimum.len() < channel_count
            || maximum.len() < channel_count
            || planes
                .iter()
                .take(channel_count)
                .any(|samples| samples.len() != frame_count)
        {
            self.push(planes);
            return;
        }

        for (channel, ((samples, &minimum), &maximum)) in
            planes.iter().zip(minimum).zip(maximum).enumerate().take(self.channels)
        {
            let (minimum, maximum) = if minimum.abs().to_bits() == 0 || maximum.abs().to_bits() == 0 {
                samples
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), &sample| {
                        (low.min(sample), high.max(sample))
                    })
            } else {
                (minimum, maximum)
            };
            if let (Some(current_min), Some(current_max)) =
                (self.current_min.get_mut(channel), self.current_max.get_mut(channel))
            {
                if self.frames_in_bucket == 0 {
                    *current_min = minimum;
                    *current_max = maximum;
                } else {
                    *current_min = current_min.min(minimum);
                    *current_max = current_max.max(maximum);
                }
            }
        }
        self.frames_in_bucket += frame_count as u64;
        if self.frames_in_bucket == self.frames_per_bucket {
            self.close_bucket();
        }
    }

    /// Copies the bounded buckets into a provisional overview without consuming the builder.
    /// The length describes decoded audio only, not the full source timeline or a cache-ready artifact.
    #[must_use]
    pub fn snapshot(&self, sample_rate: u32, decoded_frames: u64) -> Arc<WaveformOverview> {
        self.clone().finish(sample_rate, decoded_frames)
    }

    /// Finishes the overview, closing a partial final bucket.
    #[must_use]
    pub fn finish(mut self, sample_rate: u32, length_in_frames: u64) -> Arc<WaveformOverview> {
        if self.frames_in_bucket > 0 {
            self.close_bucket();
        }
        Arc::new(WaveformOverview::from_base(
            sample_rate,
            self.channels as u32,
            length_in_frames,
            WaveformLevel {
                frames_per_bucket: self.frames_per_bucket,
                peaks: self.peaks,
            },
        ))
    }

    /// Stores the current bucket and merges bucket pairs when the count reaches the limit.
    fn close_bucket(&mut self) {
        for (&minimum, &maximum) in self.current_min.iter().zip(&self.current_max) {
            self.peaks.push(QuantizedPeak::from_range(minimum, maximum));
        }
        self.frames_in_bucket = 0;
        if self.peaks.len() / self.channels >= MAXIMUM_BUCKETS && self.frames_per_bucket < MAXIMUM_FRAMES_PER_BUCKET {
            self.peaks = merge_bucket_pairs(&self.peaks, self.channels);
            self.frames_per_bucket *= 2;
        }
    }
}

impl<'a> ByteReader<'a> {
    /// Starts reading at the beginning of the slice.
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Reads a little-endian `u32`.
    fn u32(&mut self) -> Option<u32> {
        let (head, rest) = self.bytes.split_first_chunk::<4>()?;
        self.bytes = rest;
        Some(u32::from_le_bytes(*head))
    }

    /// Reads a little-endian `u64`.
    fn u64(&mut self) -> Option<u64> {
        let (head, rest) = self.bytes.split_first_chunk::<8>()?;
        self.bytes = rest;
        Some(u64::from_le_bytes(*head))
    }

    /// Returns the unread bytes.
    const fn remaining(&self) -> &'a [u8] {
        self.bytes
    }
}

/// Quantizes a sample to 8 bits with the given rounding, clamping values outside -1 to 1.
fn quantize(sample: f32, round: fn(f32) -> f32) -> i8 {
    if !sample.is_finite() {
        return 0;
    }
    round(sample * QUANTIZATION_SCALE).clamp(-QUANTIZATION_SCALE, QUANTIZATION_SCALE) as i8
}

/// Merges neighbouring buckets pairwise, halving the bucket count.
/// A final unpaired bucket is kept as it is.
fn merge_bucket_pairs(peaks: &[QuantizedPeak], channels: usize) -> Vec<QuantizedPeak> {
    peaks
        .chunks(channels * 2)
        .flat_map(|pair| {
            let (first, second) = pair.split_at(channels.min(pair.len()));
            (0..first.len()).map(move |channel| match (first.get(channel), second.get(channel)) {
                (Some(left), Some(right)) => left.merge(*right),
                (Some(left), None) => *left,
                _ => QuantizedPeak::default(),
            })
        })
        .collect()
}

#[cfg(test)]
mod test_waveform_extrema {
    use super::*;

    /// Pushes the same block through the sample scan and the zero-initialized extrema path.
    fn push_both(reference: &mut WaveformBuilder, optimized: &mut WaveformBuilder, planes: &[&[f32]]) {
        let (minimum, maximum): (Vec<_>, Vec<_>) = planes
            .iter()
            .map(|samples| {
                samples.iter().fold((0.0_f32, 0.0_f32), |(low, high), &sample| {
                    (low.min(sample), high.max(sample))
                })
            })
            .unzip();
        reference.push(planes);
        optimized.push_extrema(planes, &minimum, &maximum);
    }

    /// Checks every resolution level and the exact serialized bytes of both builders.
    fn finish_both(reference: WaveformBuilder, optimized: WaveformBuilder, frames: u64) -> Arc<WaveformOverview> {
        let reference = reference.finish(48_000, frames);
        let optimized = optimized.finish(48_000, frames);
        assert_eq!(reference, optimized);
        assert_eq!(reference.to_bytes(), optimized.to_bytes());
        optimized
    }

    #[test]
    fn extrema_match_across_boundaries_and_a_partial_final_bucket() {
        let left: Vec<_> = (0..170).map(|frame| (frame as f32 * 0.13).sin()).collect();
        let right: Vec<_> = left.iter().map(|sample| -sample * 0.5).collect();
        let mut reference = WaveformBuilder::new(2, Some(170));
        let mut optimized = reference.clone();
        let mut offset = 0;
        for frames in [17, 47, 65, 3, 38] {
            let end = offset + frames;
            push_both(
                &mut reference,
                &mut optimized,
                &[
                    left.get(offset..end).expect("left block"),
                    right.get(offset..end).expect("right block"),
                ],
            );
            assert_eq!(reference.frames_in_bucket, optimized.frames_in_bucket);
            offset = end;
        }
        let overview = finish_both(reference, optimized, 170);
        assert_eq!(overview.base_level().frames_per_bucket, MINIMUM_FRAMES_PER_BUCKET);
        assert_eq!(overview.bucket_count(), 3);
    }

    #[test]
    #[cfg_attr(miri, ignore = "builds a full-size overview, which takes minutes under Miri")]
    fn extrema_match_when_buckets_merge() {
        let block: Vec<_> = (0..64).map(|frame| (frame as f32 * 0.13).sin()).collect();
        let mut reference = WaveformBuilder::new(2, None);
        let mut optimized = reference.clone();
        for _ in 0..MAXIMUM_BUCKETS {
            push_both(&mut reference, &mut optimized, &[&block, &block]);
        }
        assert_eq!(optimized.frames_per_bucket, MINIMUM_FRAMES_PER_BUCKET * 2);
        push_both(&mut reference, &mut optimized, &[&block, &block]);
        let tail = [0.25; 65];
        push_both(&mut reference, &mut optimized, &[&tail, &tail]);
        let overview = finish_both(reference, optimized, MAXIMUM_BUCKETS as u64 * 64 + 129);
        assert_eq!(overview.bucket_count(), MAXIMUM_BUCKETS / 2 + 2);
    }

    #[test]
    fn zero_initialized_extrema_preserve_one_sided_ranges_and_nans() {
        let mut reference = WaveformBuilder::new(3, None);
        let mut optimized = reference.clone();
        let nan = [f32::NAN; 64];
        let positive = [0.25; 64];
        let negative = [-0.25; 64];
        push_both(&mut reference, &mut optimized, &[&positive, &negative, &nan]);

        let mut positive_with_nan = [0.5; 64];
        *positive_with_nan.first_mut().expect("nonempty positive block") = f32::NAN;
        let mut negative_with_nan = [-0.5; 64];
        *negative_with_nan.last_mut().expect("nonempty negative block") = f32::NAN;
        push_both(
            &mut reference,
            &mut optimized,
            &[&nan, &positive_with_nan, &negative_with_nan],
        );
        let nan_tail = nan.get(..16).expect("NaN tail");
        push_both(&mut reference, &mut optimized, &[nan_tail, nan_tail, nan_tail]);
        push_both(
            &mut reference,
            &mut optimized,
            &[
                positive.get(..16).expect("positive tail"),
                negative.get(..16).expect("negative tail"),
                nan_tail,
            ],
        );
        let overview = finish_both(reference, optimized, 160);
        assert_eq!(
            overview.base_level().peaks,
            [
                QuantizedPeak { min: 31, max: 32 },
                QuantizedPeak { min: -32, max: -31 },
                QuantizedPeak { min: 0, max: 0 },
                QuantizedPeak { min: 0, max: 0 },
                QuantizedPeak { min: 63, max: 64 },
                QuantizedPeak { min: -64, max: -63 },
                QuantizedPeak { min: 31, max: 32 },
                QuantizedPeak { min: -32, max: -31 },
                QuantizedPeak { min: 0, max: 0 },
            ]
        );
    }

    #[test]
    fn extrema_preserve_signed_zero_subnormals_and_nonfinite_samples() {
        let mut reference = WaveformBuilder::new(1, None);
        let mut optimized = reference.clone();
        let subnormal = f32::from_bits(1);
        let samples = [
            0.0,
            -0.0,
            subnormal,
            -subnormal,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];
        for sample in samples {
            let block = [sample; 64];
            push_both(&mut reference, &mut optimized, &[&block]);
        }
        let mixed = [f32::NAN, -0.0, subnormal, -subnormal, 0.5, -0.5, 0.0, f32::NAN];
        for block in mixed.chunks(3) {
            push_both(&mut reference, &mut optimized, &[block]);
        }
        let nonfinite = [f32::NAN, f32::NEG_INFINITY, f32::INFINITY];
        push_both(&mut reference, &mut optimized, &[&nonfinite]);
        let overview = finish_both(
            reference,
            optimized,
            samples.len() as u64 * 64 + mixed.len() as u64 + nonfinite.len() as u64,
        );
        assert_eq!(
            overview.base_level().peaks.get(2),
            Some(&QuantizedPeak { min: 0, max: 1 })
        );
        assert_eq!(
            overview.base_level().peaks.get(3),
            Some(&QuantizedPeak { min: -1, max: 0 })
        );
    }

    #[test]
    fn empty_blocks_do_not_change_bucket_state_or_resolution() {
        let mut reference = WaveformBuilder::new(1, Some(65));
        assert!(reference.peaks.capacity() >= 2);
        let mut optimized = reference.clone();
        assert_eq!(optimized.frames_per_bucket, MINIMUM_FRAMES_PER_BUCKET);
        push_both(&mut reference, &mut optimized, &[]);
        push_both(&mut reference, &mut optimized, &[&[]]);
        finish_both(reference, optimized, 0);
    }
}

#[cfg(test)]
mod test_waveform {
    use super::*;

    /// Returns a sine of the length and amplitude that advances 0.05 radians per frame.
    fn sine(frames: usize, amplitude: f32) -> Vec<f32> {
        (0..frames)
            .map(|index| amplitude * (index as f32 * 0.05).sin())
            .collect()
    }

    #[test]
    fn quantization_rounds_outwards() {
        let peak = QuantizedPeak::from_range(-0.5, 0.5);
        assert!(peak.min_value() <= -0.5);
        assert!(peak.max_value() >= 0.5);
        assert_eq!(
            QuantizedPeak::from_range(-2.0, 2.0),
            QuantizedPeak { min: -127, max: 127 }
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "builds a full-size overview, which takes minutes under Miri")]
    fn bucket_count_stays_bounded_for_long_input() {
        let mut builder = WaveformBuilder::new(2, None);
        let block = sine(4096, 0.5);
        for _ in 0..2000 {
            builder.push(&[&block, &block]);
        }
        let overview = builder.finish(44_100, 4096 * 2000);
        assert!(overview.bucket_count() <= MAXIMUM_BUCKETS);
        assert!(overview.bucket_count() >= MAXIMUM_BUCKETS / 4);
        assert_eq!(overview.channels(), 2);
    }

    #[test]
    fn column_peaks_match_signal_amplitude() {
        let mut builder = WaveformBuilder::new(1, Some(44_100));
        let block = sine(44_100, 0.5);
        builder.push(&[&block]);
        let overview = builder.finish(44_100, 44_100);
        let columns = overview.column_peaks(0, 0.0, 44_100.0, 100);
        assert_eq!(columns.len(), 100);
        for (minimum, maximum) in columns {
            assert!((maximum - 0.5).abs() < 0.02, "max {maximum}");
            assert!((minimum + 0.5).abs() < 0.02, "min {minimum}");
        }
    }

    #[test]
    fn serialization_round_trips() {
        let mut builder = WaveformBuilder::new(2, Some(10_000));
        let left = sine(10_000, 0.25);
        let right = sine(10_000, 0.75);
        builder.push(&[&left, &right]);
        let overview = builder.finish(48_000, 10_000);
        let restored = WaveformOverview::from_bytes(&overview.to_bytes()).expect("valid blob");
        assert_eq!(*overview, restored);
    }

    #[test]
    fn corrupt_blobs_are_rejected() {
        assert!(WaveformOverview::from_bytes(&[]).is_none());
        let mut builder = WaveformBuilder::new(1, None);
        builder.push(&[&sine(1000, 0.5)]);
        let mut bytes = builder.finish(44_100, 1000).to_bytes();
        bytes.pop();
        assert!(WaveformOverview::from_bytes(&bytes).is_none());

        let mut empty = WaveformBuilder::new(1, None).finish(44_100, 0).to_bytes();
        empty.splice(16..24, 1000_u64.to_le_bytes());
        assert!(WaveformOverview::from_bytes(&empty).is_none());
    }

    /// Rejects unbounded waveform geometry and inverted quantized ranges before accepting serialized previews.
    #[test]
    fn oversized_geometry_and_invalid_quantized_ranges_are_rejected_before_allocating() {
        let mut builder = WaveformBuilder::new(1, None);
        builder.push(&[&[0.5; 64]]);
        let bytes = builder.finish(44_100, 64).to_bytes();
        for (offset, value) in [(8, 0), (12, 65), (24, 1), (28, u32::MAX)] {
            let mut malformed = bytes.clone();
            malformed
                .get_mut(offset..offset + 4)
                .expect("header field")
                .copy_from_slice(&value.to_le_bytes());
            assert!(WaveformOverview::from_bytes(&malformed).is_none());
        }
        for range in [[128, 127], [127, 0], [0, 128]] {
            let mut malformed = bytes.clone();
            malformed
                .get_mut(HEADER_BYTES..)
                .expect("peak payload")
                .copy_from_slice(&range);
            assert!(WaveformOverview::from_bytes(&malformed).is_none());
        }
    }

    #[test]
    fn missing_channel_and_empty_range_are_silent() {
        let mut builder = WaveformBuilder::new(1, None);
        builder.push(&[&sine(1000, 0.5)]);
        let overview = builder.finish(44_100, 1000);
        assert!(
            overview
                .column_peaks(1, 0.0, 1000.0, 4)
                .iter()
                .all(|&(low, high)| low.abs() < f32::EPSILON && high.abs() < f32::EPSILON)
        );
        assert!(
            overview
                .column_peaks(0, 10.0, 10.0, 4)
                .iter()
                .all(|&(low, high)| low.abs() < f32::EPSILON && high.abs() < f32::EPSILON)
        );
        assert!(
            overview
                .column_peaks(0, -f64::MAX, f64::MAX, 4)
                .iter()
                .all(|&(low, high)| low.abs() < f32::EPSILON && high.abs() < f32::EPSILON)
        );
    }

    #[test]
    fn huge_expected_frames_keep_a_valid_serializable_bucket_stride() {
        let mut builder = WaveformBuilder::new(2, Some(u64::MAX));
        builder.push(&[&[0.25; 64], &[-0.25; 64]]);
        let overview = builder.finish(48_000, 64);
        assert_eq!(overview.base_level().frames_per_bucket, MAXIMUM_FRAMES_PER_BUCKET);
        let restored = WaveformOverview::from_bytes(&overview.to_bytes()).expect("serializable stride");
        assert_eq!(*overview, restored);
    }
}

#[cfg(test)]
mod test_blob_properties {
    use proptest::prelude::*;

    use super::*;
    use crate::test_helpers::proptest_config;

    /// Overviews built by the production builder from short planar signals of one or two channels.
    fn overviews() -> impl Strategy<Value = Arc<WaveformOverview>> {
        (1_usize..=2, 1_usize..2048).prop_flat_map(|(channels, frames)| {
            prop::collection::vec(prop::collection::vec(-1.5_f32..1.5, frames), channels).prop_map(move |planes| {
                let mut builder = WaveformBuilder::new(planes.len(), None);
                let slices: Vec<&[f32]> = planes.iter().map(Vec::as_slice).collect();
                builder.push(&slices);
                builder.finish(48_000, frames as u64)
            })
        })
    }

    proptest! {
        #![proptest_config(proptest_config())]

        #[test]
        #[cfg_attr(miri, ignore = "property cases multiply the run time under Miri")]
        fn waveform_blobs_round_trip_with_the_same_bytes(overview in overviews()) {
            let bytes = overview.to_bytes();
            let restored = WaveformOverview::from_bytes(&bytes);
            prop_assert_eq!(restored.as_ref(), Some(overview.as_ref()));
            prop_assert_eq!(restored.map(|restored| restored.to_bytes()), Some(bytes));
        }

        #[test]
        #[cfg_attr(miri, ignore = "property cases multiply the run time under Miri")]
        fn truncated_or_extended_waveform_blobs_are_misses(
            overview in overviews(),
            cut in 1_usize..8,
            extra in prop::collection::vec(any::<u8>(), 1..8),
        ) {
            let bytes = overview.to_bytes();
            prop_assert_eq!(WaveformOverview::from_bytes(bytes.get(..bytes.len() - cut).unwrap_or_default()), None);
            let mut extended = bytes;
            extended.extend(extra);
            prop_assert_eq!(WaveformOverview::from_bytes(&extended), None);
        }

        #[test]
        #[cfg_attr(miri, ignore = "property cases multiply the run time under Miri")]
        fn buckets_keep_their_minimum_at_or_below_their_maximum(overview in overviews()) {
            for channel in 0..overview.channels as usize {
                for (minimum, maximum) in overview.column_peaks(channel, 0.0, overview.length_in_frames as f64, 64) {
                    prop_assert!(minimum <= maximum, "{minimum} > {maximum}");
                }
            }
        }
    }
}
