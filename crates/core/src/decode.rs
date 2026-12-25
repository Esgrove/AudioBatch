//! Audio file decoding on top of symphonia, shared by analysis and the preview player.
//!
//! `AudioFileDecoder` probes a file, picks its default audio track,
//! and decodes it into planar `f32` samples, with encoder delay and padding trimmed.
//! On macOS,
//! single-track mono/stereo AAC-LC MP4 files use Core Audio to reconcile
//! perceptual noise substitution with the C++ application's native decoder.
//! All other streams and platforms use Symphonia.
//! Symphonia trims MP3 files with a LAME tag itself.
//! The decoder trims MP4 files from their edit list, which symphonia leaves alone,
//! and leaves the synthesis delay out of other MP3 files.
//! Both trims align decoded audio with the source timeline, as the C++ application's decoders do.
//! Lossy sample values can still differ between decoders and platforms.
//! `DecodeFailureTracker` holds the shared rules for packets that fail to decode:
//! isolated failures are tolerated and replaced with silence,
//! while several failures in a row stop decoding with an error,
//! so no pass silently works on truncated audio.
//! The FLAC reader skips damaged frames, so the decoder finds them from the frame numbers
//! and replaces them with silence too.

use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_PCM_F32BE,
    CODEC_ID_PCM_F32BE_PLANAR, CODEC_ID_PCM_F32LE, CODEC_ID_PCM_F32LE_PLANAR, CODEC_ID_PCM_F64BE,
    CODEC_ID_PCM_F64BE_PLANAR, CODEC_ID_PCM_F64LE, CODEC_ID_PCM_F64LE_PLANAR, CODEC_ID_VORBIS,
};
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Duration, Time, TimeBase};
use symphonia_common::apple::audio::alac::MagicCookie;

use crate::record::AnalysisError;

mod gapless;
#[cfg(target_os = "macos")]
mod native_aac;

/// Bit depth assumed for lossy files, whose formats store no source bit depth.
/// It is also the depth their normalized output is written in.
pub(crate) const DEFAULT_LOSSY_BITS_PER_SAMPLE: u32 = 16;

/// Samples of layer III synthesis delay at the start of a decoded MP3 stream.
/// A LAME tag includes them in the delay it records.
/// Without one, JUCE's MP3 reader and Core Audio leave them out, so this decoder does too.
const MP3_DECODER_DELAY_FRAMES: u64 = 529;

/// A stream that ends more than this fraction of a second short of its stated length counts as truncated.
/// The allowance covers the priming and padding that lossy decoders account for differently.
const TRUNCATION_TOLERANCE_DIVISOR: u64 = 10;

/// Longest run of silence inserted for one failed packet, in seconds.
/// Guards against a corrupt packet duration turning into a huge allocation.
const MAXIMUM_FAILED_PACKET_SECONDS: u64 = 1;

/// Most frames of silence in one chunk of a section that is missing from the stream.
const MISSING_CHUNK_FRAMES: u64 = 65_536;

/// Stream properties of an opened audio file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    /// Sample rate in hertz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u32,
    /// Source bit depth, the lossy default for formats that store none, or 0 for other lossy codecs.
    pub bits_per_sample: u32,
    /// Container format name, for example "WAV file".
    pub format_name: String,
    /// Playable length in frames, when the container states it.
    pub expected_frames: Option<u64>,
}

/// Tracks packet decode failures for one decode pass over a file.
///
/// Isolated failures are tolerated, because some decoders fail mid-stream on files that others handle fine.
/// A failed packet that reaches the stated end of the stream is tolerated without being counted,
/// because MP3 files often overshoot the decodable audio.
/// Several failures in a row mean the rest of the file cannot be decoded, and the pass must stop.
/// A stream that ends well short of its stated length is tolerated too, and reported in the notice.
#[derive(Debug, Default, Clone)]
pub struct DecodeFailureTracker {
    total_frames: Option<u64>,
    failed_packets: u32,
    consecutive_failures: u32,
    first_failure_position: Option<u64>,
    stopped_at: Option<u64>,
    truncated_at: Option<u64>,
}

/// Decodes one audio file into planar `f32` samples, packet by packet.
pub struct AudioFileDecoder {
    /// Span naming the file, entered while decoding so log messages from worker threads name it.
    log_span: tracing::Span,
    /// Symphonia container reader that supplies the packets.
    format: Box<dyn FormatReader>,
    /// Symphonia codec decoder, absent when the native AAC decoder handles the stream.
    decoder: Option<Box<dyn AudioDecoder>>,
    /// Core Audio decoder for single-track AAC-LC MP4, used instead of Symphonia when present.
    #[cfg(target_os = "macos")]
    native_aac: Option<native_aac::NativeAacDecoder>,
    /// Id of the decoded audio track, so packets of other tracks are skipped.
    track_id: u32,
    /// Stream properties reported to callers.
    info: StreamInfo,
    /// Samples of the most recent packet, one vector per channel.
    planar: Vec<Vec<f32>>,
    /// Packet failure counts of the current pass, which decide when decoding must stop.
    failures: DecodeFailureTracker,
    /// Frames produced so far, including silence for failed packets.
    position: u64,
    /// Frames at the start of the stream that are left out, such as AAC priming.
    leading_frames: u64,
    /// Leading frames still to drop from the next decoded packets.
    frames_to_skip: u64,
    /// Total frames to produce, when the container states where the playable audio ends.
    frame_limit: Option<u64>,
    /// Time base of the packet timestamps and durations, which is not always one over the sample rate in MP4.
    time_base: Option<TimeBase>,
    /// True for an MP3 file without a LAME delay, whose stated length may be symphonia's guess from the file size.
    /// Packet trimming and the failure rules then ignore the stated length, which may cut real audio short.
    ignore_packet_trim: bool,
    /// Timestamps of a stream whose damaged packets the container reader skips.
    timeline: Option<PacketTimeline>,
}

/// Finds the packets that are missing from a stream by the timestamps of the remaining ones.
#[derive(Debug, Default)]
struct PacketTimeline {
    /// Timestamp of the first packet, which is not zero in a file that was cut out of a longer one
    /// without encoding it again.
    start: Option<i64>,
    /// The packet that follows the missing ones, held back until silence has filled their place.
    held_packet: Option<Packet>,
}

/// A failure to open, decode, or seek an audio stream.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// The source file could not be opened.
    #[error("File could not be opened for reading")]
    Open(#[source] std::io::Error),
    /// The container could not be identified.
    #[error("Unsupported or unreadable audio file")]
    Probe(#[source] SymphoniaError),
    /// The container has no supported audio track.
    #[error("Unsupported or unreadable audio file")]
    MissingTrack,
    /// The stream has no usable channel count or sample rate.
    #[error("Unsupported audio stream parameters")]
    Parameters,
    /// No decoder supports the audio codec.
    #[error("Unsupported audio codec")]
    Codec(#[source] SymphoniaError),
    /// Too many consecutive packets failed to decode.
    #[error("Audio decoding failed at sample {position}{}", total.map_or_else(String::new, |total| format!(" of {total}")))]
    PacketLimit {
        /// Frame position where decoding stopped.
        position: u64,
        /// Length stated by the container, if reliable.
        total: Option<u64>,
        /// The last packet or container failure.
        #[source]
        source: SymphoniaError,
    },
    /// The decoder returned a fatal error.
    #[error("Audio decoding failed at sample {position}: {source}")]
    Decode {
        /// Frame position where decoding failed.
        position: u64,
        /// Underlying decoder failure.
        #[source]
        source: SymphoniaError,
    },
    /// Decoded source PCM contains NaN or infinity and cannot be measured or rendered.
    #[error("Non-finite decoded sample")]
    NonFinitePcm,
    /// The native AAC decoder rejected the stream or a read.
    #[cfg(target_os = "macos")]
    #[error("Audio decoding failed at sample {position}: Core Audio status {status}")]
    NativeAac {
        /// Frame position where decoding failed.
        position: u64,
        /// Native `OSStatus` without losing the original failure code.
        status: i32,
    },
    /// The requested seek time cannot be represented.
    #[error("Invalid seek time {0}")]
    InvalidSeek(f64),
    /// The container rejected the seek.
    #[error("Seek failed: {0}")]
    Seek(#[source] SymphoniaError),
}

impl DecodeFailureTracker {
    /// Number of consecutive failed packets after which decoding stops.
    pub(crate) const MAXIMUM_CONSECUTIVE_FAILURES: u32 = 3;

    /// Creates a tracker for a stream with the given length in frames, when the container states it.
    #[must_use]
    pub const fn new(total_frames: Option<u64>) -> Self {
        Self {
            total_frames,
            failed_packets: 0,
            consecutive_failures: 0,
            first_failure_position: None,
            stopped_at: None,
            truncated_at: None,
        }
    }

    /// Records a packet that decoded.
    pub(crate) const fn record_success(&mut self) {
        self.consecutive_failures = 0;
    }

    /// Records a packet of the given length that failed to decode at the given frame position.
    /// Returns false when decoding must stop, after which `error_message` describes the failure.
    pub(crate) fn record_failure(&mut self, position: u64, frames: u64) -> bool {
        if self
            .total_frames
            .is_some_and(|total| position.saturating_add(frames) >= total)
        {
            return true;
        }
        self.failed_packets += 1;
        self.consecutive_failures += 1;
        self.first_failure_position.get_or_insert(position);
        if self.consecutive_failures >= Self::MAXIMUM_CONSECUTIVE_FAILURES {
            self.stopped_at = Some(position);
            return false;
        }
        true
    }

    /// Records a section that is missing from the stream, starting at the given frame position.
    /// The packet after it is intact, so it does not count towards the limit of consecutive failures.
    pub(crate) fn record_missing_section(&mut self, position: u64) {
        self.failed_packets += 1;
        self.first_failure_position.get_or_insert(position);
    }

    /// Records that the stream ended at the given frame position, well short of its stated length.
    pub(crate) const fn record_truncation(&mut self, position: u64) {
        self.truncated_at = Some(position);
    }

    /// Returns the number of failed packets that were counted,
    /// which leaves out failures at the stated end of the stream.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn failed_packet_count(&self) -> u32 {
        self.failed_packets
    }

    /// Returns the frame position of the first failed packet, if any failed.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn first_failure_position(&self) -> Option<u64> {
        self.first_failure_position
    }

    /// Returns the frame position where a truncated stream ended, if it ended short of its stated length.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn truncated_at(&self) -> Option<u64> {
        self.truncated_at
    }

    /// Returns a user-facing notice about tolerated failures and truncation,
    /// or `None` when every packet decoded and the stream reached its stated length.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        let failures = self.first_failure_position.map(|position| {
            format!(
                "{} audio section(s) failed to decode, first at sample {position}",
                self.failed_packets
            )
        });
        let truncation = self
            .truncated_at
            .zip(self.total_frames)
            .map(|(position, total)| format!("The audio ended at sample {position} of the {total} the file states"));
        match (failures, truncation) {
            (Some(failures), Some(truncation)) => Some(format!("{failures}. {truncation}")),
            (failures, truncation) => failures.or(truncation),
        }
    }

    /// Returns the user-facing error after `record_failure` returned false.
    #[must_use]
    pub fn error_message(&self) -> String {
        let position = self.stopped_at.unwrap_or_default();
        self.total_frames.map_or_else(
            || format!("Audio decoding failed at sample {position}"),
            |total| format!("Audio decoding failed at sample {position} of {total}"),
        )
    }
}

impl AudioFileDecoder {
    /// Opens a file and prepares a decoder for its default audio track.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be opened, has no supported audio track,
    /// or has stream parameters the analysis cannot use.
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        let log_span = tracing::info_span!("decode", file = %path.display());
        let _span = log_span.clone().entered();
        let file = File::open(path).map_err(DecodeError::Open)?;
        #[cfg(target_os = "macos")]
        let native_file = file.try_clone().map_err(DecodeError::Open)?;
        let source = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
            hint.with_extension(extension);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, source, FormatOptions::default(), MetadataOptions::default())
            .map_err(DecodeError::Probe)?;

        let track = format
            .default_track(TrackType::Audio)
            .ok_or(DecodeError::MissingTrack)?;
        let track_id = track.id;
        let time_base = track.time_base;
        let mut expected_frames = track.num_frames;
        let has_recorded_delay = track.delay.is_some();
        let parameters = match &track.codec_params {
            Some(CodecParameters::Audio(parameters)) => parameters.clone(),
            _ => return Err(DecodeError::MissingTrack),
        };

        let sample_rate = parameters.sample_rate.unwrap_or(0);
        let channels = parameters
            .channels
            .as_ref()
            .map_or(0, |channels| u32::try_from(channels.count()).unwrap_or(0));
        if sample_rate == 0 || channels == 0 {
            return Err(DecodeError::Parameters);
        }

        let bits_per_sample = source_bits_per_sample(&parameters);
        let mp3_without_delay = parameters.codec == CODEC_ID_MP3 && !has_recorded_delay;
        let container = format.format_info().short_name;
        let timeline = (container == "flac").then(PacketTimeline::default);
        let mut leading_frames = 0;
        let mut frame_limit = None;

        #[cfg(target_os = "macos")]
        let (decoder, native_aac, ignore_packet_trim) =
            if format.tracks().len() == 1 && native_aac::supports(&parameters, container) {
                let native = native_aac::NativeAacDecoder::open(native_file, sample_rate, channels)?;
                expected_frames = Some(native.frames());
                frame_limit = expected_frames;
                (None, Some(native), false)
            } else {
                let decoder = open_symphonia_decoder(
                    &parameters,
                    container,
                    path,
                    sample_rate,
                    mp3_without_delay,
                    &mut leading_frames,
                    &mut frame_limit,
                    &mut expected_frames,
                )?;
                (Some(decoder), None, mp3_without_delay)
            };

        #[cfg(not(target_os = "macos"))]
        let (decoder, ignore_packet_trim) = {
            let decoder = open_symphonia_decoder(
                &parameters,
                container,
                path,
                sample_rate,
                mp3_without_delay,
                &mut leading_frames,
                &mut frame_limit,
                &mut expected_frames,
            )?;
            (Some(decoder), mp3_without_delay)
        };

        let info = StreamInfo {
            sample_rate,
            channels,
            bits_per_sample,
            format_name: format_display_name(container, path),
            expected_frames,
        };

        let mut decoder = Self {
            log_span,
            format,
            decoder,
            #[cfg(target_os = "macos")]
            native_aac,
            track_id,
            info,
            planar: vec![Vec::new(); channels as usize],
            failures: DecodeFailureTracker::default(),
            position: 0,
            leading_frames,
            frames_to_skip: leading_frames,
            frame_limit,
            time_base,
            ignore_packet_trim,
            timeline,
        };
        decoder.failures = DecodeFailureTracker::new(decoder.stated_frames());
        Ok(decoder)
    }

    /// Returns the stream properties.
    #[must_use]
    pub const fn info(&self) -> &StreamInfo {
        &self.info
    }

    /// Returns the number of frames produced so far.
    #[must_use]
    pub const fn position(&self) -> u64 {
        self.position
    }

    /// Returns the failure record of this pass.
    #[must_use]
    pub const fn failures(&self) -> &DecodeFailureTracker {
        &self.failures
    }

    /// Decodes the next packet of the track and returns its samples, one slice per channel,
    /// or `None` at the end of the stream.
    /// A packet that fails to decode is replaced with silence of the same length,
    /// following the `DecodeFailureTracker` rules.
    ///
    /// # Errors
    ///
    /// Returns an error when the container cannot be read further,
    /// or when too many packets in a row fail to decode.
    pub fn next_chunk(&mut self) -> Result<Option<&[Vec<f32>]>, DecodeError> {
        let _span = self.log_span.clone().entered();
        #[cfg(target_os = "macos")]
        if let Some(native) = &mut self.native_aac {
            let frames = native.read(&mut self.planar, self.position)?;
            if frames == 0 {
                self.record_end_of_stream();
                return Ok(None);
            }
            validate_finite_pcm(&self.planar)?;
            self.position += frames;
            return Ok(Some(&self.planar));
        }
        self.next_symphonia_chunk()
    }

    /// Seeks to the given time in seconds and returns the new frame position.
    /// The decoder is reset, so the next chunk starts at or slightly before the requested time.
    ///
    /// # Errors
    ///
    /// Returns an error when the container cannot seek.
    pub fn seek(&mut self, seconds: f64) -> Result<u64, DecodeError> {
        let _span = self.log_span.clone().entered();
        if !seconds.is_finite() {
            return Err(DecodeError::InvalidSeek(seconds));
        }
        #[cfg(target_os = "macos")]
        if let Some(native) = &mut self.native_aac {
            let position = (seconds.max(0.0) * f64::from(self.info.sample_rate)).floor() as u64;
            native.seek(position)?;
            self.position = position.min(native.frames());
            self.failures = DecodeFailureTracker::new(self.info.expected_frames);
            return Ok(self.position);
        }
        let timeline_start = self.timeline_start();
        let stream_start = self.leading_frames + self.frames_of(timeline_start);
        let stream_seconds = seconds.max(0.0) + stream_start as f64 / f64::from(self.info.sample_rate);
        let time = Time::try_from_secs_f64(stream_seconds).ok_or(DecodeError::InvalidSeek(seconds))?;
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(DecodeError::Seek)?;
        if let Some(decoder) = self.decoder.as_mut() {
            decoder.reset();
        }
        self.failures = DecodeFailureTracker::new(self.stated_frames());
        if let Some(timeline) = &mut self.timeline {
            timeline.held_packet = None;
        }
        let stream_position = self.frames_of(seeked.actual_ts.get().saturating_sub(timeline_start));
        self.frames_to_skip = self.leading_frames.saturating_sub(stream_position);
        self.position = stream_position.saturating_sub(self.leading_frames);
        Ok(self.position)
    }

    /// Decodes packets through Symphonia, retaining its bounded error concealment and timeline trimming.
    fn next_symphonia_chunk(&mut self) -> Result<Option<&[Vec<f32>]>, DecodeError> {
        loop {
            if self.frame_limit.is_some_and(|limit| self.position >= limit) {
                return Ok(None);
            }
            if let Some(frames) = self.missing_frames() {
                self.fill_silence(frames);
                self.position += frames as u64;
                return Ok(Some(&self.planar));
            }
            let held_packet = self.timeline.as_mut().and_then(|timeline| timeline.held_packet.take());
            let next_packet = held_packet.map_or_else(|| self.format.next_packet(), |packet| Ok(Some(packet)));
            let mut packet = match next_packet {
                Ok(Some(packet)) => packet,
                // A truncated final packet and a chained stream both end the track for this purpose.
                Ok(None) | Err(SymphoniaError::ResetRequired) => {
                    self.record_end_of_stream();
                    return Ok(None);
                }
                Err(SymphoniaError::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                    self.record_end_of_stream();
                    return Ok(None);
                }
                // A read error of the container counts as a failed packet,
                // so one bad read on a network drive does not fail the whole file,
                // while repeated errors still stop decoding.
                // Past the stated length it ends the track, like a failed final packet.
                Err(source @ (SymphoniaError::IoError(_) | SymphoniaError::DecodeError(_))) => {
                    if self.stated_frames().is_some_and(|total| self.position >= total) {
                        return Ok(None);
                    }
                    self.record_failed_packet(0, source)?;
                    continue;
                }
                Err(source) => {
                    return Err(DecodeError::Decode {
                        position: self.position,
                        source,
                    });
                }
            };
            if packet.track_id != self.track_id {
                continue;
            }
            if self.follows_missing_section(&packet) {
                if let Some(timeline) = &mut self.timeline {
                    timeline.held_packet = Some(packet);
                }
                self.failures.record_missing_section(self.position);
                continue;
            }
            if self.ignore_packet_trim {
                packet.dur = Duration::new(packet.dur.get().saturating_add(packet.trim_end.get()));
                packet.trim_end = Duration::ZERO;
            }

            let Some(decoder) = self.decoder.as_mut() else {
                return Ok(None);
            };
            match decoder.decode(&packet) {
                Ok(buffer) => {
                    self.failures.record_success();
                    if buffer.frames() == 0 {
                        continue;
                    }
                    buffer.copy_to_vecs_planar::<f32>(&mut self.planar);
                    self.fill_missing_channels();
                    let frames = self.trim_chunk();
                    if frames == 0 {
                        continue;
                    }
                    validate_finite_pcm(&self.planar)?;
                    self.position += frames;
                    return Ok(Some(&self.planar));
                }
                Err(source @ (SymphoniaError::DecodeError(_) | SymphoniaError::IoError(_))) => {
                    let packet_frames = self.frames_of(i64::try_from(packet.dur.get()).unwrap_or(i64::MAX));
                    self.record_failed_packet(packet_frames, source)?;
                    self.fill_silence(self.concealed_frames(packet_frames));
                    let frames = self.trim_chunk();
                    if frames == 0 {
                        continue;
                    }
                    self.position += frames;
                    return Ok(Some(&self.planar));
                }
                Err(source) => {
                    return Err(DecodeError::Decode {
                        position: self.position,
                        source,
                    });
                }
            }
        }
    }

    /// Counts a failed packet of the given length, and fails the pass when too many followed each other.
    fn record_failed_packet(&mut self, frames: u64, source: SymphoniaError) -> Result<(), DecodeError> {
        if self.failures.record_failure(self.position, frames) {
            Ok(())
        } else {
            Err(DecodeError::PacketLimit {
                position: self.position,
                total: self.failures.total_frames,
                source,
            })
        }
    }

    /// Returns the length of the silence for a failed packet.
    /// Silence for a failed final packet stops at the stated length, so the file keeps its length.
    fn concealed_frames(&self, packet_frames: u64) -> usize {
        let remaining = self
            .stated_frames()
            .map_or(u64::MAX, |total| total.saturating_sub(self.position));
        packet_frames
            .min(u64::from(self.info.sample_rate) * MAXIMUM_FAILED_PACKET_SECONDS)
            .min(remaining) as usize
    }

    /// Returns the timestamp of the first packet, which is read for it when nothing has been decoded yet.
    /// The packet is lost, so the caller must seek afterwards.
    fn timeline_start(&mut self) -> i64 {
        let Some(timeline) = &mut self.timeline else {
            return 0;
        };
        if timeline.start.is_none()
            && let Ok(Some(packet)) = self.format.next_packet()
        {
            timeline.start = Some(packet.pts.get());
        }
        timeline.start.unwrap_or_default()
    }

    /// Returns true when the packet starts after the current position, because the stream lost the packets before it.
    /// The first packet sets the start of the timeline.
    /// A section that would continue past the stated end of the stream is not missing audio, but a false timestamp.
    fn follows_missing_section(&mut self, packet: &Packet) -> bool {
        let Some(timeline) = &mut self.timeline else {
            return false;
        };
        let start = *timeline.start.get_or_insert_with(|| packet.pts.get());
        let position = self.frames_of(packet.pts.get().saturating_sub(start));
        self.position < position && self.stated_frames().is_none_or(|total| position < total)
    }

    /// Returns the number of silent frames for the next chunk
    /// while a packet waits for the missing section before it to be filled.
    fn missing_frames(&self) -> Option<usize> {
        let timeline = self.timeline.as_ref()?;
        let packet = timeline.held_packet.as_ref()?;
        let position = self.frames_of(packet.pts.get().saturating_sub(timeline.start?));
        let missing = position.saturating_sub(self.position).min(MISSING_CHUNK_FRAMES);
        usize::try_from(missing).ok().filter(|frames| *frames > 0)
    }

    /// Replaces the latest packet with the given number of silent frames.
    fn fill_silence(&mut self, frames: usize) {
        self.planar.resize_with(self.info.channels as usize, Vec::new);
        for channel in &mut self.planar {
            channel.clear();
            channel.resize(frames, 0.0);
        }
    }

    /// Returns the length the container states, when the failure rules and the truncation check may rely on it.
    /// The stated length of an MP3 file without a LAME delay may be symphonia's guess from the file size,
    /// so it is not used for them.
    const fn stated_frames(&self) -> Option<u64> {
        if self.ignore_packet_trim {
            None
        } else {
            self.info.expected_frames
        }
    }

    /// Notes a stream that ended well short of the length its container states, such as a truncated download,
    /// so the notice of the pass reports it instead of the shorter audio passing silently.
    fn record_end_of_stream(&mut self) {
        if let Some(total) = self.stated_frames() {
            let tolerance = u64::from(self.info.sample_rate) / TRUNCATION_TOLERANCE_DIVISOR;
            if self.position.saturating_add(tolerance) < total {
                self.failures.record_truncation(self.position);
            }
        }
    }

    /// Gives every channel of the stream as many samples as the latest packet,
    /// filling channels the packet did not carry with silence,
    /// so no caller ever reads the samples of an earlier packet for them.
    fn fill_missing_channels(&mut self) {
        let channels = self.info.channels as usize;
        let frames = self.planar.first().map_or(0, Vec::len);
        self.planar.resize_with(channels, Vec::new);
        for channel in &mut self.planar {
            channel.resize(frames, 0.0);
        }
    }

    /// Converts a timestamp or duration in the track's time base to frames at the sample rate.
    fn frames_of(&self, timestamp: i64) -> u64 {
        let Some(time_base) = self.time_base else {
            return u64::try_from(timestamp).unwrap_or(0);
        };
        let numerator = i128::from(timestamp) * i128::from(time_base.numer.get()) * i128::from(self.info.sample_rate);
        let denominator = i128::from(time_base.denom.get());
        u64::try_from((numerator + denominator / 2) / denominator).unwrap_or(if numerator < 0 { 0 } else { u64::MAX })
    }

    /// Drops the leading frames still to skip and the frames past the frame limit from the latest packet,
    /// and returns how many frames remain.
    fn trim_chunk(&mut self) -> u64 {
        let frames = self.planar.first().map_or(0, Vec::len) as u64;
        let skipped = self.frames_to_skip.min(frames);
        let remaining = self
            .frame_limit
            .map_or(u64::MAX, |limit| limit.saturating_sub(self.position));
        let kept = (frames - skipped).min(remaining);
        if skipped > 0 || kept < frames {
            let start = usize::try_from(skipped).unwrap_or(usize::MAX);
            let length = usize::try_from(kept).unwrap_or(usize::MAX);
            for channel in &mut self.planar {
                channel.drain(..start);
                channel.truncate(length);
            }
        }
        self.frames_to_skip -= skipped;
        kept
    }
}

impl DecodeError {
    /// Returns the analysis classification used by the cache.
    ///
    /// A read that fails while the container is identified says nothing about the format,
    /// so it is unreadable like a file that cannot be opened, and is tried again on the next run.
    /// A file that ends before it can be identified fails the same way every time, and stays unsupported.
    #[must_use]
    pub fn analysis_kind(&self) -> AnalysisError {
        match self {
            Self::Open(_) => AnalysisError::Unreadable,
            Self::Probe(SymphoniaError::IoError(error)) if error.kind() != ErrorKind::UnexpectedEof => {
                AnalysisError::Unreadable
            }
            Self::NonFinitePcm | Self::Probe(_) | Self::MissingTrack | Self::Parameters | Self::Codec(_) => {
                AnalysisError::Unsupported
            }
            Self::PacketLimit { .. } => AnalysisError::DecodeFailed,
            #[cfg(target_os = "macos")]
            Self::NativeAac { .. } => AnalysisError::DecodeFailed,
            Self::Decode { .. } | Self::InvalidSeek(_) | Self::Seek(_) => AnalysisError::MeasurementFailed,
        }
    }
}

/// Rejects non-finite source PCM before measurement, normalization, or plugin input.
///
/// # Errors
///
/// Returns a structured failure for NaN or either infinity in any channel.
pub fn validate_finite_pcm<P: AsRef<[f32]>>(planes: &[P]) -> Result<(), DecodeError> {
    if planes
        .iter()
        .any(|plane| plane.as_ref().iter().any(|sample| !sample.is_finite()))
    {
        return Err(DecodeError::NonFinitePcm);
    }
    Ok(())
}

/// Returns true when the path has the extension of an MPEG audio file.
#[must_use]
pub(crate) fn is_mp3_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"))
}

/// Initializes the Symphonia audio decoder and applies MP4 edit-list or MP3 synthesis-delay trimming.
#[expect(
    clippy::too_many_arguments,
    reason = "shared decoder open path updates stream trim and expected length fields"
)]
fn open_symphonia_decoder(
    parameters: &AudioCodecParameters,
    container: &str,
    path: &Path,
    sample_rate: u32,
    mp3_without_delay: bool,
    leading_frames: &mut u64,
    frame_limit: &mut Option<u64>,
    expected_frames: &mut Option<u64>,
) -> Result<Box<dyn AudioDecoder>, DecodeError> {
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(parameters, &AudioDecoderOptions::default())
        .map_err(DecodeError::Codec)?;
    if let Some(mp4_gapless) = (container == "isomp4")
        .then(|| gapless::read_mp4_gapless(path, sample_rate))
        .flatten()
    {
        *leading_frames = mp4_gapless.priming;
        *frame_limit = mp4_gapless.frames;
        *expected_frames = frame_limit.or_else(|| expected_frames.map(|frames| frames.saturating_sub(*leading_frames)));
    } else if mp3_without_delay {
        *leading_frames = MP3_DECODER_DELAY_FRAMES;
        *expected_frames = expected_frames.map(|frames| frames.saturating_sub(*leading_frames));
    }
    Ok(decoder)
}

/// Determines the best available source bit depth of a track.
///
/// MPEG audio, AAC, and Vorbis get the default of 16, because the formats store no sample depth.
/// ALAC states its depth in the magic cookie of its codec configuration,
/// and gets the default too when the cookie does not parse.
/// Floating point PCM states no bit depth in its parameters, so it gets the width of its sample type.
/// Other lossy codecs report 0, since their decoded depth says nothing about the source.
fn source_bits_per_sample(parameters: &AudioCodecParameters) -> u32 {
    if [CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_AAC, CODEC_ID_VORBIS].contains(&parameters.codec) {
        return DEFAULT_LOSSY_BITS_PER_SAMPLE;
    }
    if parameters.codec == CODEC_ID_ALAC {
        return parameters
            .extra_data
            .as_deref()
            .and_then(|extra_data| MagicCookie::read(extra_data).ok())
            .map_or(DEFAULT_LOSSY_BITS_PER_SAMPLE, |cookie| u32::from(cookie.bit_depth));
    }
    if let Some(bits) = parameters.bits_per_sample {
        return bits;
    }
    let float32 = [
        CODEC_ID_PCM_F32LE,
        CODEC_ID_PCM_F32LE_PLANAR,
        CODEC_ID_PCM_F32BE,
        CODEC_ID_PCM_F32BE_PLANAR,
    ];
    let float64 = [
        CODEC_ID_PCM_F64LE,
        CODEC_ID_PCM_F64LE_PLANAR,
        CODEC_ID_PCM_F64BE,
        CODEC_ID_PCM_F64BE_PLANAR,
    ];
    if float32.contains(&parameters.codec) {
        32
    } else if float64.contains(&parameters.codec) {
        64
    } else {
        0
    }
}

/// Returns the container name in the style of the JUCE format names the C++ application reports,
/// so the CLI output of the two versions can be compared directly.
fn format_display_name(short_name: &str, path: &Path) -> String {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map_or_else(String::new, str::to_ascii_lowercase);
    let name = match (short_name, extension.as_str()) {
        ("wave" | "wav", _) | (_, "wav" | "wave" | "bwf") => "WAV",
        ("aiff", _) | (_, "aif" | "aiff" | "aifc") => "AIFF",
        ("flac", _) | (_, "flac") => "FLAC",
        ("ogg", _) | (_, "ogg" | "oga") => "Ogg-Vorbis",
        (_, "mp3") => "MP3",
        (_, "m4a" | "mp4" | "aac") => "M4A",
        _ => return format!("{} file", short_name.to_ascii_uppercase()),
    };
    format!("{name} file")
}

#[cfg(test)]
mod test_decode_failure_tracker {
    use super::*;

    #[test]
    fn isolated_failures_are_tolerated() {
        let mut tracker = DecodeFailureTracker::default();
        assert!(tracker.record_failure(100, 10));
        tracker.record_success();
        assert!(tracker.record_failure(200, 10));
        tracker.record_success();
        assert_eq!(tracker.failed_packet_count(), 2);
        assert_eq!(tracker.first_failure_position(), Some(100));
        assert!(
            tracker
                .notice()
                .is_some_and(|notice| notice.contains("first at sample 100"))
        );
    }

    #[test]
    fn consecutive_failures_stop_decoding() {
        let mut tracker = DecodeFailureTracker::new(Some(1000));
        assert!(tracker.record_failure(10, 10));
        assert!(tracker.record_failure(20, 10));
        assert!(!tracker.record_failure(30, 10));
        assert_eq!(tracker.error_message(), "Audio decoding failed at sample 30 of 1000");

        let mut tracker = DecodeFailureTracker::default();
        for position in [10, 20, 30] {
            tracker.record_failure(position, 10);
        }
        assert_eq!(tracker.error_message(), "Audio decoding failed at sample 30");
    }

    #[test]
    fn failures_reaching_the_end_are_tolerated_without_counting() {
        let mut tracker = DecodeFailureTracker::new(Some(1000));
        for _ in 0..=DecodeFailureTracker::MAXIMUM_CONSECUTIVE_FAILURES {
            assert!(tracker.record_failure(990, 10));
        }
        assert_eq!(tracker.failed_packet_count(), 0);
        assert!(tracker.notice().is_none());
        assert!(tracker.record_failure(980, 10));
        assert_eq!(tracker.failed_packet_count(), 1);
    }

    #[test]
    fn clean_pass_has_no_notice() {
        let mut tracker = DecodeFailureTracker::default();
        tracker.record_success();
        assert!(tracker.notice().is_none());
        assert_eq!(tracker.failed_packet_count(), 0);
    }

    #[test]
    fn truncation_is_reported_with_the_stated_length() {
        let mut tracker = DecodeFailureTracker::new(Some(1000));
        tracker.record_truncation(400);
        assert_eq!(tracker.truncated_at(), Some(400));
        assert_eq!(
            tracker.notice().as_deref(),
            Some("The audio ended at sample 400 of the 1000 the file states")
        );
        assert!(tracker.record_failure(100, 10));
        assert_eq!(
            tracker.notice().as_deref(),
            Some(
                "1 audio section(s) failed to decode, first at sample 100. \
                 The audio ended at sample 400 of the 1000 the file states"
            )
        );
    }
}

#[cfg(test)]
mod test_audio_file_decoder {
    use std::error::Error as _;
    use std::num::NonZero;
    use std::process::Command;

    use test_fixtures::{file_sha256, pcm_sha256};

    use super::*;
    use crate::golden::{GoldenText, write_diagnostic_report};
    use crate::test_helpers::scrambled_fixture_copy;

    /// The first channel of a decoded file.
    struct DecodedChannel {
        /// Every sample of the channel.
        samples: Vec<f32>,
        /// Description of the damage that the pass found, absent for an intact file.
        notice: Option<String>,
    }

    #[test]
    fn rejects_nonfinite_pcm_in_every_channel_before_publication() {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for channel in 0..2 {
                let mut planes = [vec![0.25; 10], vec![-0.25; 10]];
                planes.get_mut(channel).expect("channel").push(value);
                let error = validate_finite_pcm(&planes).expect_err("nonfinite source");
                assert!(matches!(error, DecodeError::NonFinitePcm));
                assert_eq!(error.analysis_kind(), AnalysisError::Unsupported);
            }
        }
        assert!(validate_finite_pcm(&[vec![0.0, -1.0, 1.0]]).is_ok());
    }

    #[test]
    #[ignore = "writes cross-platform PCM diagnostics; run explicitly with --ignored"]
    fn numerical_diagnostics_decoded_fixtures() {
        let mut text = GoldenText::default();
        let normalization = test_fixtures::normalization_files();
        text.value("normalization.available", !normalization.is_empty());
        let lfs = if normalization.is_empty() {
            None
        } else {
            let output = Command::new("git")
                .args(["lfs", "ls-files", "--json"])
                .current_dir(test_fixtures::fixtures_directory().parent().expect("repository root"))
                .output()
                .expect("reads Git LFS identities");
            assert!(output.status.success(), "Git LFS identity command failed");
            Some(serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("Git LFS identities are JSON"))
        };
        for (collection, paths) in [
            ("fixtures", test_fixtures::fixture_files()),
            ("normalization", normalization),
        ] {
            text.value(&format!("{collection}.count"), paths.len());
            for path in paths {
                let name = path.file_name().expect("fixture name").to_string_lossy();
                let key = format!("{collection}/{name}");
                let source_hash = file_sha256(&path).expect("hashes source fixture");
                text.value(&format!("{key}.source_sha256"), &source_hash);
                if collection == "normalization" {
                    let lfs_name = format!("fixtures/normalization/{name}");
                    let expected = lfs
                        .as_ref()
                        .and_then(|value| value.get("files"))
                        .and_then(serde_json::Value::as_array)
                        .expect("Git LFS file list")
                        .iter()
                        .find(|entry| entry.get("name").and_then(serde_json::Value::as_str) == Some(&lfs_name))
                        .and_then(|entry| entry.get("oid"))
                        .and_then(serde_json::Value::as_str)
                        .expect("normalization fixture has a Git LFS identity");
                    assert_eq!(source_hash, expected, "{key}: source differs from its Git LFS object");
                }
                let mut decoder = match AudioFileDecoder::open(&path) {
                    Ok(decoder) => decoder,
                    Err(error) => {
                        text.value(&format!("{key}.open_error"), error.analysis_kind());
                        continue;
                    }
                };
                let info = decoder.info().clone();
                text.value(&format!("{key}.sample_rate"), info.sample_rate);
                text.value(&format!("{key}.channels"), info.channels);
                text.value(&format!("{key}.expected_frames"), info.expected_frames);
                let mut planes = vec![Vec::new(); info.channels as usize];
                while let Some(chunk) = decoder.next_chunk().expect("decodes fixture for PCM identity") {
                    assert_eq!(chunk.len(), planes.len());
                    for (plane, packet) in planes.iter_mut().zip(chunk) {
                        plane.extend_from_slice(packet);
                    }
                }
                let frames = planes.first().expect("decoded channels").len();
                assert_eq!(frames as u64, decoder.position(), "{key}: decoder position");
                text.value(&format!("{key}.decoded_frames"), frames);
                text.value(&format!("{key}.pcm_sha256"), pcm_sha256(info.sample_rate, &planes));
                text.value(&format!("{key}.notice"), decoder.failures().notice());
            }
        }
        write_diagnostic_report("decoded-fixtures", &text);
    }

    #[test]
    fn decoder_errors_preserve_sources_and_cache_classification() {
        let error = DecodeError::Open(std::io::Error::new(ErrorKind::PermissionDenied, "permission denied"));
        assert_eq!(error.analysis_kind(), AnalysisError::Unreadable);
        assert_eq!(error.to_string(), "File could not be opened for reading");
        assert_eq!(error.source().expect("I/O cause").to_string(), "permission denied");
        assert_eq!(DecodeError::MissingTrack.analysis_kind(), AnalysisError::Unsupported);
        let unsupported = DecodeError::Probe(SymphoniaError::Unsupported("no format"));
        assert_eq!(unsupported.analysis_kind(), AnalysisError::Unsupported);
        let error = DecodeError::PacketLimit {
            position: 30,
            total: Some(1000),
            source: SymphoniaError::DecodeError("bad packet"),
        };
        assert_eq!(error.analysis_kind(), AnalysisError::DecodeFailed);
        assert_eq!(error.to_string(), "Audio decoding failed at sample 30 of 1000");
        assert!(error.source().is_some());
    }

    #[test]
    fn a_read_failure_while_probing_is_unreadable_and_a_short_file_is_unsupported() {
        for kind in [ErrorKind::Other, ErrorKind::PermissionDenied, ErrorKind::TimedOut] {
            let error = DecodeError::Probe(SymphoniaError::IoError(std::io::Error::new(kind, "read failed")));
            assert_eq!(error.analysis_kind(), AnalysisError::Unreadable, "{kind:?}");
            assert!(!error.analysis_kind().is_repeatable());
            assert_eq!(error.to_string(), "Unsupported or unreadable audio file");
        }
        let short = DecodeError::Probe(SymphoniaError::IoError(ErrorKind::UnexpectedEof.into()));
        assert_eq!(short.analysis_kind(), AnalysisError::Unsupported);
        assert!(short.analysis_kind().is_repeatable());

        // A file that really ends before its format is known takes the same path.
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("short.wav");
        std::fs::write(&path, b"RIFF").expect("writes");
        let error = AudioFileDecoder::open(&path).err().expect("short file fails");
        assert_eq!(error.analysis_kind(), AnalysisError::Unsupported, "{error:?}");
    }

    #[test]
    fn opens_every_tone_fixture() {
        for tone in test_fixtures::TONE_FIXTURES {
            let decoder = AudioFileDecoder::open(&tone.path()).expect(tone.file_name);
            assert_eq!(decoder.info().channels, tone.channels, "{}", tone.file_name);
            assert_eq!(decoder.info().sample_rate, tone.sample_rate, "{}", tone.file_name);
        }
    }

    #[test]
    fn broken_file_is_rejected() {
        let error = AudioFileDecoder::open(&test_fixtures::fixture("broken.wav"))
            .err()
            .expect("broken file should fail");
        assert!(error.to_string().contains("Unsupported"), "{error}");
    }

    /// Writes a WAV file with the given 16-bit format fields and one byte pair of audio, and requires its rejection.
    fn assert_wav_format_is_unsupported(format: u16, channels: u16, extension: &[u8]) {
        let mut body = Vec::from(b"WAVEfmt ");
        body.extend_from_slice(&(16 + u32::try_from(extension.len()).expect("small extension")).to_le_bytes());
        body.extend_from_slice(&format.to_le_bytes());
        body.extend_from_slice(&channels.to_le_bytes());
        body.extend_from_slice(&8000_u32.to_le_bytes());
        body.extend_from_slice(&16_000_u32.to_le_bytes());
        body.extend_from_slice(&2_u16.to_le_bytes());
        body.extend_from_slice(&16_u16.to_le_bytes());
        body.extend_from_slice(extension);
        body.extend_from_slice(b"data");
        body.extend_from_slice(&2_u32.to_le_bytes());
        body.extend_from_slice(&[0; 2]);
        let mut file = Vec::from(b"RIFF");
        file.extend_from_slice(&u32::try_from(body.len()).expect("small RIFF body").to_le_bytes());
        file.extend_from_slice(&body);
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("malformed.wav");
        std::fs::write(&path, file).expect("writes the WAV file");

        let error = AudioFileDecoder::open(&path)
            .err()
            .expect("the malformed format is rejected");
        assert_eq!(error.analysis_kind(), AnalysisError::Unsupported);
    }

    /// The channel mask has 32 bits, so no mask can name a position for each of 33 channels.
    /// Repairing the mask for them must fail as unsupported audio instead of overflowing a shift.
    #[test]
    fn a_wav_with_more_channels_than_its_mask_can_hold_is_unsupported() {
        let mut extension = Vec::from(22_u16.to_le_bytes());
        extension.extend_from_slice(&16_u16.to_le_bytes());
        extension.extend_from_slice(&0_u32.to_le_bytes());
        // The GUID of the PCM subformat.
        extension.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
        assert_wav_format_is_unsupported(0xfffe, 33, &extension);
    }

    /// The channel count times the sample width of these files does not fit the 16 bits of the block alignment.
    /// Comparing the two must reject the channel count instead of overflowing the product.
    #[test]
    fn a_wav_whose_frame_width_exceeds_16_bits_is_unsupported() {
        for channels in [u16::MAX / 2 + 1, u16::MAX] {
            assert_wav_format_is_unsupported(1, channels, &[]);
        }
    }

    #[test]
    fn decodes_full_length() {
        let mut decoder =
            AudioFileDecoder::open(&test_fixtures::fixture("sine_stereo_44100_16.wav")).expect("fixture opens");
        let mut frames = 0;
        while let Some(chunk) = decoder.next_chunk().expect("decodes") {
            assert_eq!(chunk.len(), 2);
            frames += chunk.first().map_or(0, Vec::len);
        }
        assert_eq!(frames, 44_100);
        assert_eq!(decoder.position(), 44_100);
        assert!(decoder.failures().notice().is_none());
    }

    #[test]
    fn a_truncated_file_decodes_what_it_has_and_reports_the_truncation() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = test_fixtures::copy_fixture(&directory, "sine_stereo_44100_16.wav", None);
        let length = std::fs::metadata(&path).expect("metadata").len();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(length / 2))
            .expect("truncates the copy");

        let mut decoder = AudioFileDecoder::open(&path).expect("opens");
        while decoder.next_chunk().expect("decodes").is_some() {}

        let position = decoder.position();
        assert!(position > 0 && position < 44_100, "{position}");
        assert_eq!(decoder.failures().truncated_at(), Some(position));
        assert!(
            decoder
                .failures()
                .notice()
                .is_some_and(|notice| notice.contains("of the 44100 the file states")),
            "{:?}",
            decoder.failures().notice()
        );
    }

    #[test]
    fn damaged_packets_end_an_mp3_stream_with_a_truncation_notice() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = scrambled_fixture_copy(&directory, "sine_stereo_44100_320k.mp3", "scrambled.mp3");
        let mut decoder = AudioFileDecoder::open(&path).expect("opens");
        while decoder.next_chunk().expect("decodes").is_some() {}
        let position = decoder.position();
        assert!(position > 0 && position < 44_100, "{position}");
        assert_eq!(
            decoder.failures().notice(),
            Some(format!(
                "The audio ended at sample {position} of the 44100 the file states"
            ))
        );
    }

    #[test]
    fn a_large_damaged_section_of_a_flac_keeps_the_length() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = scrambled_fixture_copy(&directory, FLAC_FIXTURE, "scrambled.flac");
        let DecodedChannel { samples, notice } = decode_all(&path);
        assert_eq!(samples.len(), 44_100);
        assert!(
            notice
                .as_deref()
                .is_some_and(|notice| notice.starts_with("1 audio section(s) failed to decode, first at sample ")),
            "{notice:?}"
        );
    }

    /// FLAC file with 44100 frames, whose blocks hold `FLAC_FRAME_LENGTH` samples.
    const FLAC_FIXTURE: &str = "sine_stereo_44100_16.flac";

    /// Samples in each block of `FLAC_FIXTURE` except the last one.
    const FLAC_FRAME_LENGTH: usize = 1024;

    /// Returns the byte offset of a FLAC frame with a number below 128, which its header stores in one byte.
    fn flac_frame_offset(bytes: &[u8], number: u8) -> usize {
        let header = bytes
            .windows(2)
            .position(|window| window == [0xFF, 0xF8])
            .expect("has a frame");
        let start = &bytes[header..header + 3];
        header
            + bytes[header..]
                .windows(5)
                .position(|window| window[..3] == *start && window[4] == number)
                .expect("has the frame")
    }

    /// Compares samples exactly, and reports only the first difference of the long arrays.
    fn assert_samples_equal(samples: &[f32], expected: &[f32]) {
        assert_eq!(samples.len(), expected.len());
        let difference = samples
            .iter()
            .zip(expected)
            .position(|(sample, expected)| sample.to_bits() != expected.to_bits());
        assert_eq!(difference, None);
    }

    /// Decodes a whole file, and returns the samples of its first channel and the notice of the pass.
    fn decode_all(path: &Path) -> DecodedChannel {
        let mut decoder = AudioFileDecoder::open(path).expect("opens");
        let mut samples = Vec::new();
        while let Some(chunk) = decoder.next_chunk().expect("decodes") {
            samples.extend_from_slice(&chunk[0]);
        }
        DecodedChannel {
            samples,
            notice: decoder.failures().notice(),
        }
    }

    #[test]
    fn a_damaged_flac_frame_becomes_silence_in_its_place() {
        let intact = decode_all(&test_fixtures::fixture(FLAC_FIXTURE)).samples;
        let directory = tempfile::tempdir().expect("temp dir");
        let path = test_fixtures::copy_fixture(&directory, FLAC_FIXTURE, None);
        let mut bytes = std::fs::read(&path).expect("reads the copy");
        let damaged_frame = flac_frame_offset(&bytes, 5);
        bytes[damaged_frame + 100..damaged_frame + 200].fill(0);
        std::fs::write(&path, bytes).expect("writes the damaged copy");

        let DecodedChannel { samples, notice } = decode_all(&path);

        assert_eq!(samples.len(), 44_100);
        let gap = 5 * FLAC_FRAME_LENGTH..6 * FLAC_FRAME_LENGTH;
        assert_samples_equal(&samples[..gap.start], &intact[..gap.start]);
        assert!(samples[gap.clone()].iter().all(|sample| *sample == 0.0));
        assert_samples_equal(&samples[gap.end..], &intact[gap.end..]);
        assert_eq!(
            notice.as_deref(),
            Some("1 audio section(s) failed to decode, first at sample 5120")
        );
    }

    #[test]
    fn a_flac_cut_out_of_a_longer_file_starts_at_its_first_frame() {
        let intact = decode_all(&test_fixtures::fixture(FLAC_FIXTURE)).samples;
        let directory = tempfile::tempdir().expect("temp dir");
        let path = test_fixtures::copy_fixture(&directory, FLAC_FIXTURE, None);
        let mut bytes = std::fs::read(&path).expect("reads the copy");
        bytes.drain(flac_frame_offset(&bytes, 0)..flac_frame_offset(&bytes, 10));
        std::fs::write(&path, bytes).expect("writes the shortened copy");

        let DecodedChannel { samples, notice } = decode_all(&path);

        assert_samples_equal(&samples, &intact[10 * FLAC_FRAME_LENGTH..]);
        assert_eq!(
            notice.as_deref(),
            Some("The audio ended at sample 33860 of the 44100 the file states")
        );
        let mut decoder = AudioFileDecoder::open(&path).expect("opens");
        let position = usize::try_from(decoder.seek(0.5).expect("seeks")).expect("fits");
        assert!(
            position <= 22_050 && 22_050 < position + FLAC_FRAME_LENGTH,
            "{position}"
        );
        let chunk = decoder.next_chunk().expect("decodes").expect("has audio");
        assert_samples_equal(&chunk[0], &samples[position..position + chunk[0].len()]);
    }

    #[test]
    fn a_packet_the_codec_cannot_read_stops_decoding_with_its_position() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = scrambled_fixture_copy(&directory, test_fixtures::AAC_FIXTURE, "scrambled.m4a");
        let mut decoder = AudioFileDecoder::open(&path).expect("opens");
        let error = loop {
            match decoder.next_chunk() {
                Ok(Some(_)) => {}
                Ok(None) => panic!("the damaged stream decoded to its end"),
                Err(error) => break error,
            }
        };
        let message = error.to_string();
        let expected = format!("Audio decoding failed at sample {}", decoder.position());
        assert!(message.starts_with(&expected), "{message}");
        assert!(decoder.position() < 44_100);
    }

    #[test]
    fn aac_priming_and_padding_are_trimmed() {
        let mut decoder = AudioFileDecoder::open(&test_fixtures::fixture(test_fixtures::AAC_FIXTURE)).expect("opens");
        assert_eq!(decoder.info().expected_frames, Some(44_100));
        while decoder.next_chunk().expect("decodes").is_some() {}
        assert_eq!(decoder.position(), 44_100);
    }

    #[test]
    fn mp3_without_frame_count_decodes_every_frame_without_the_synthesis_delay() {
        let mut decoder =
            AudioFileDecoder::open(&test_fixtures::fixture(test_fixtures::NO_XING_MP3_FIXTURE)).expect("opens");
        while decoder.next_chunk().expect("decodes").is_some() {}
        assert_eq!(decoder.position(), test_fixtures::NO_XING_MP3_LENGTH);
    }

    #[test]
    fn seeking_counts_from_the_end_of_the_priming() {
        let mut decoder = AudioFileDecoder::open(&test_fixtures::fixture(test_fixtures::AAC_FIXTURE)).expect("opens");
        let position = decoder.seek(0.5).expect("seeks");
        assert!(position <= 22_050, "{position}");
        let mut frames = position;
        while let Some(chunk) = decoder.next_chunk().expect("decodes") {
            frames += chunk.first().map_or(0, Vec::len) as u64;
        }
        assert_eq!(frames, 44_100);
    }

    #[test]
    fn seek_moves_the_position() {
        let mut decoder =
            AudioFileDecoder::open(&test_fixtures::fixture("sine_stereo_48000_24.flac")).expect("fixture opens");
        let position = decoder.seek(0.5).expect("seeks");
        assert!(position <= 24_000, "{position}");
        assert!(decoder.next_chunk().expect("decodes").is_some());
    }

    #[test]
    fn timestamps_convert_from_the_track_time_base() {
        let mut decoder = AudioFileDecoder::open(&test_fixtures::fixture(test_fixtures::AAC_FIXTURE)).expect("opens");
        assert_eq!(decoder.frames_of(44_100), 44_100);
        decoder.time_base = Some(TimeBase::new(
            NonZero::new(1).expect("nonzero"),
            NonZero::new(1000).expect("nonzero"),
        ));
        assert_eq!(decoder.frames_of(500), 22_050);
        assert_eq!(decoder.frames_of(-5), 0);
    }

    #[test]
    fn format_names_follow_the_cpp_application() {
        assert_eq!(format_display_name("wave", Path::new("a.wav")), "WAV file");
        assert_eq!(format_display_name("aiff", Path::new("a.aif")), "AIFF file");
        assert_eq!(format_display_name("mp3", Path::new("a.mp3")), "MP3 file");
        assert_eq!(format_display_name("isomp4", Path::new("a.m4a")), "M4A file");
    }

    #[test]
    fn alac_reports_the_depth_of_its_magic_cookie() {
        let mut cookie = vec![0, 0, 0x10, 0, 0, 24, 40, 10, 14, 2, 0, 255];
        cookie.extend_from_slice(&[0; 8]);
        cookie.extend_from_slice(&48_000_u32.to_be_bytes());
        let mut parameters = AudioCodecParameters::new();
        parameters
            .for_codec(CODEC_ID_ALAC)
            .with_extra_data(cookie.into_boxed_slice());
        assert_eq!(source_bits_per_sample(&parameters), 24);

        parameters.extra_data = None;
        assert_eq!(source_bits_per_sample(&parameters), DEFAULT_LOSSY_BITS_PER_SAMPLE);
    }

    #[test]
    fn lossy_codecs_report_the_default_depth() {
        for codec in [CODEC_ID_MP3, CODEC_ID_AAC, CODEC_ID_VORBIS] {
            let mut parameters = AudioCodecParameters::new();
            parameters.for_codec(codec).with_bits_per_sample(32);
            assert_eq!(source_bits_per_sample(&parameters), DEFAULT_LOSSY_BITS_PER_SAMPLE);
        }
    }
}
