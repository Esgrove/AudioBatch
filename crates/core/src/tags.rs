//! Display tags, Serato data, and independent single-cover artwork reads through lofty.
//!
//! The common fields come from lofty's format-independent tag.
//! Serato stores its data as `GEOB` frames, which only the concrete `ID3v2` tag keeps,
//! so MP3, AIFF, and WAV files are read a second time through their own file types for those frames.
//! FLAC files keep the same data as native `SERATO_*` Vorbis comments,
//! which are unwrapped into the frame payloads.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::FromStr as _;
use std::sync::Arc;

use lofty::ape::ApeTag;
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, FileType, TaggedFile};
use lofty::flac::FlacFile;
use lofty::id3::v2::util::synchsafe::UnsynchronizedStream;
use lofty::id3::v2::{Frame, GeneralEncapsulatedObject, Id3v2Tag, Id3v2Version};
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::{AtomData, AtomIdent, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OpusFile, SpeexFile, VorbisFile};
use lofty::picture::PictureType;
use lofty::prelude::{Accessor, ItemKey, TagExt, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{Tag, TagType};
use serato_tags::native::{decode_native_value, native_field_description};
use serato_tags::{Overview, SeratoData, SeratoTag};

/// Largest encoded embedded picture passed to the thumbnail decoder, 16 MiB.
pub const ARTWORK_MAXIMUM_BYTES: usize = 16 * 1024 * 1024;

/// Most embedded pictures read as artwork candidates, front covers first.
const ARTWORK_MAXIMUM_CANDIDATES: usize = 4;

const ID3_TAG_HEADER_BYTES: usize = 10;
const ID3V2_FRAME_HEADER_BYTES: usize = 6;
const ID3_FRAME_HEADER_BYTES: usize = 10;
const ID3_TAG_MAXIMUM_BYTES: usize = 64 * 1024 * 1024;
const ID3_SYNC_SAFE_HIGH_BIT: u8 = 0x80;
const ID3_SYNC_SAFE_VALUE_MASK: usize = 0x7f;
/// Longest track information text value in bytes, the bound of every bounded tag text in both applications.
const TRACK_TEXT_MAXIMUM_BYTES: usize = 32_768;
/// Most values one track information property may hold before the whole property is ignored.
const TRACK_PROPERTY_MAXIMUM_VALUES: usize = 4096;
/// Frames of `ID3v2.2` and `ID3v2.3` that `ID3v2.4` has no place for.
/// lofty has already folded a valid `TDAT` and `TIME` into `TDRC`, and keeps the others under their old ids.
const OBSOLETE_ID3_FRAMES: [&str; 6] = ["EQUA", "RVAD", "TDAT", "TIME", "TRDA", "TSIZ"];
/// Number of leading digits of a date that make up its year.
const YEAR_DIGITS: usize = 4;
/// Fourcc of the MP4 tempo atom.
const MP4_TEMPO_ATOM: &[u8; 4] = b"tmpo";
/// Track information property names, as `TagLib` names them in its property maps.
const TRACK_PROPERTY_NAMES: [&str; 9] = [
    "BPM",
    "INITIALKEY",
    "KEY",
    "ALBUM",
    "GENRE",
    "DATE",
    "YEAR",
    "COMMENT",
    "DESCRIPTION",
];
const ID3_UNSYNCHRONISATION_FLAG: u8 = 0x80;
const ID3_EXTENDED_HEADER_FLAG: u8 = 0x40;
/// Offset of the major version byte in an ID3 tag header.
const ID3_VERSION_OFFSET: usize = 3;
/// Offset of the flags byte in an ID3 tag header.
const ID3_FLAGS_OFFSET: usize = 5;
/// Offset of the four syncsafe size bytes in an ID3 tag header.
const ID3_SIZE_OFFSET: usize = 6;
/// Major version of `ID3v2.2`, whose frames have three-character ids and three-byte sizes.
const ID3V22: u8 = 2;
/// Major version of `ID3v2.3`, whose frame sizes are plain big-endian integers.
const ID3V23: u8 = 3;
/// Major version of `ID3v2.4`, whose frame sizes are syncsafe.
const ID3V24: u8 = 4;
/// Length of an `ID3v2.2` frame id, which its frame size directly follows.
const ID3V22_FRAME_ID_BYTES: usize = 3;
/// Length of an `ID3v2.3` or `ID3v2.4` frame id, which its frame size directly follows.
const ID3_FRAME_ID_BYTES: usize = 4;
/// Length of the size field of an `ID3v2.3` or `ID3v2.4` frame and of an extended header.
const ID3_SIZE_BYTES: usize = 4;
/// Bits of a syncsafe size byte that hold the value.
const ID3_SYNC_SAFE_BITS: u32 = 7;
/// ID3 text encoding byte of ISO-8859-1.
const ID3_ENCODING_LATIN1: u8 = 0;
/// ID3 text encoding byte of UTF-16 with a byte order mark.
const ID3_ENCODING_UTF16: u8 = 1;
/// ID3 text encoding byte of UTF-16 big endian without a byte order mark.
const ID3_ENCODING_UTF16_BE: u8 = 2;
/// ID3 text encoding byte of UTF-8.
const ID3_ENCODING_UTF8: u8 = 3;
/// The byte order mark of big-endian UTF-16 text.
const UTF16_BIG_ENDIAN_BOM: [u8; 2] = [0xfe, 0xff];
/// Length of the RIFF or FORM header: the container id, its size, and the form type.
const CONTAINER_HEADER_BYTES: usize = 12;
/// Length of a RIFF or IFF chunk id, a container id, and a form type.
const CHUNK_ID_BYTES: usize = 4;
/// Offset of the form type in a RIFF or FORM header.
const CONTAINER_FORM_TYPE_OFFSET: usize = 8;
/// Length of a RIFF or IFF chunk header: the chunk id and its size.
const CHUNK_HEADER_BYTES: usize = 8;
/// `ID3v2.3` frame format flags that change the body layout: compression, encryption, and grouping.
const ID3V23_LAYOUT_FLAGS: u8 = 0xe0;
/// `ID3v2.4` frame format flags that change the body layout:
/// grouping, compression, encryption, unsynchronisation, and the data length indicator.
const ID3V24_LAYOUT_FLAGS: u8 = 0x4f;
/// Offset of the format flags byte in an `ID3v2.3` or `ID3v2.4` frame header.
const ID3_FORMAT_FLAGS_OFFSET: usize = 9;
/// How `GEOB` frames are parsed, rejecting malformed text such as odd-length UTF-16 instead of guessing,
/// so a damaged frame is skipped rather than read with an altered descriptor.
pub(crate) const GEOB_PARSING_MODE: ParsingMode = ParsingMode::Strict;

/// A failure to open or parse the display tags of an audio file.
#[derive(Debug, thiserror::Error)]
#[error("Failed to read tags of {}", path.display())]
pub struct TagsError {
    /// File whose tags could not be read.
    pub path: PathBuf,
    /// Tag reader's concrete parse or I/O failure.
    #[source]
    pub source: lofty::error::FileParseError,
}

/// Tag fields shown in the GUI information panel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileTags {
    /// Track title.
    pub title: Option<String>,
    /// Track artist.
    pub artist: Option<String>,
    /// Album title.
    pub album: Option<String>,
    /// Genre.
    pub genre: Option<String>,
    /// Release year, or the date as written when it does not start with a year.
    pub year: Option<String>,
    /// Positive tempo in beats per minute, from tag text that parses strictly as a number.
    pub bpm: Option<f64>,
    /// Musical key as written in the tags, trimmed.
    pub key: Option<String>,
    /// Comment.
    pub comment: Option<String>,
    /// True when the reader found embedded album art.
    /// A false value from `read_display_tags` does not establish absence because that reader skips pictures.
    pub has_picture: bool,
    /// Serato DJ data, when the file has any.
    pub serato: Option<SeratoData>,
}

/// The frames of an `ID3v2` tag in source order, framed without decoding their contents.
pub(crate) struct RawId3Tag {
    /// Tag header, with the tag-wide unsynchronisation of versions before 2.4 already undone.
    header: [u8; ID3_TAG_HEADER_BYTES],
    /// Tag body.
    body: Vec<u8>,
    /// Byte ranges of the complete frames in `body`, headers included.
    frames: Vec<Range<usize>>,
}

/// A picture chosen as an artwork candidate, located by its tag and position.
struct ArtworkSlot {
    /// Position of the candidate in the returned list.
    order: usize,
    /// Tag that holds the picture.
    tag_type: TagType,
    /// Index of the picture among the pictures of its tag.
    index: usize,
}

/// One value of a standard track information property, in the order the file holds it.
///
/// The names are the property names `TagLib` gives the fields,
/// so the precedence rules apply in the same way to every format in both applications.
struct TrackProperty {
    /// Upper case property name, one of `TRACK_PROPERTY_NAMES`.
    name: &'static str,
    /// Value as written in the tag.
    value: String,
}

/// What reading the Serato Overview tag of a file found, the read results the tag cache keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeratoOverviewState {
    /// The file has a valid overview.
    Present(Arc<Overview>),
    /// The file can hold Serato tags but has no overview.
    Absent,
    /// Serato tags are not read from this file format.
    Unsupported,
    /// The file has an overview that could not be parsed.
    Invalid,
}

impl FileTags {
    /// Returns true when no field is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl RawId3Tag {
    /// Returns the complete frames, headers included, in source order.
    fn frames(&self) -> impl Iterator<Item = &[u8]> {
        self.frames.iter().filter_map(|range| self.body.get(range.clone()))
    }

    /// Returns true when the tag is `ID3v2.2`, whose frames have three-character ids.
    const fn is_v22(&self) -> bool {
        self.header[ID3_VERSION_OFFSET] == ID3V22
    }

    /// Returns the length of a frame id in this tag's version.
    const fn frame_id_length(&self) -> usize {
        if self.is_v22() {
            ID3V22_FRAME_ID_BYTES
        } else {
            ID3_FRAME_ID_BYTES
        }
    }

    /// Returns the length of a frame header in this tag's version.
    const fn frame_header_length(&self) -> usize {
        if self.is_v22() {
            ID3V2_FRAME_HEADER_BYTES
        } else {
            ID3_FRAME_HEADER_BYTES
        }
    }
}

impl SeratoOverviewState {
    /// Returns the overview state of a file from the tags read from it.
    /// A valid duplicate wins over an invalid one.
    #[must_use]
    pub fn from_tags(path: &Path, tags: &FileTags) -> Self {
        if !supports_serato_data(path) {
            return Self::Unsupported;
        }
        match &tags.serato {
            Some(SeratoData {
                overview: Some(overview),
                ..
            }) => Self::Present(Arc::new(overview.clone())),
            Some(serato) if serato.failed_to_parse(SeratoTag::Overview) => Self::Invalid,
            _ => Self::Absent,
        }
    }

    /// Returns the overview when the file has a valid one.
    #[must_use]
    pub const fn overview(&self) -> Option<&Arc<Overview>> {
        match self {
            Self::Present(overview) => Some(overview),
            Self::Absent | Self::Unsupported | Self::Invalid => None,
        }
    }
}

/// Reads the display tags and the Serato data of a file.
///
/// A file without tags returns empty tags.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or parsed.
pub fn read_tags(path: &Path) -> Result<FileTags, TagsError> {
    read_tags_with_pictures(path, true)
}

/// Reads the display fields and Serato cues without audio properties or embedded pictures.
///
/// `has_picture` is always false because pictures are skipped, not because their absence was established.
/// Use the independent artwork reader rather than this flag to decide whether artwork is available.
/// Use `read_tags` when the picture presence flag is required.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or parsed.
pub fn read_display_tags(path: &Path) -> Result<FileTags, TagsError> {
    read_tags_with_pictures(path, false)
}

/// Reads up to `ARTWORK_MAXIMUM_CANDIDATES` encoded embedded pictures, front covers first, then the other pictures.
///
/// The caller decodes them in order, so a front cover that does not decode falls back to the next picture.
/// Lofty reads the tags without audio properties, and the selected pictures are moved out without copying their bytes.
/// Empty pictures and those above `ARTWORK_MAXIMUM_BYTES` are skipped.
/// A file that cannot be read or has no suitable picture returns an empty list, since missing artwork is never an error.
#[must_use]
pub fn read_artwork_candidates(path: &Path) -> Vec<Vec<u8>> {
    let _span = tracing::info_span!("read_artwork", file = %path.display()).entered();
    open_probe(path)
        .and_then(|probe| probe.options(ParseOptions::new().read_properties(false)).read())
        .map_or_default(select_artwork)
}

/// Opens a file for lofty, which does not know the extension of a broadcast wave file.
///
/// # Errors
///
/// Returns an error when the file cannot be opened.
pub(crate) fn open_probe(path: &Path) -> Result<Probe<BufReader<File>>, lofty::error::FileParseError> {
    let probe = Probe::open(path)?;
    Ok(if lowercase_extension(path).as_deref() == Some("bwf") {
        probe.set_file_type(FileType::Wav)
    } else {
        probe
    })
}

/// Returns the first tag of a file that holds anything, which is the only one shown and copied.
///
/// An MP3 file can hold an `ID3v2`, an APE, and an `ID3v1` tag, which are tried in this order.
/// Taggers leave an `ID3v2` tag without frames in front of the others,
/// but one with frames that lofty's format-independent tag does not hold, such as `GEOB`, still counts as filled.
pub(crate) fn filled_tag<'a>(path: &Path, tagged: &'a TaggedFile) -> Option<&'a Tag> {
    let holds_frames = || {
        read_display_id3v2(path)
            .ok()
            .flatten()
            .is_some_and(|tag| !tag.is_empty())
    };
    tagged
        .primary_tag()
        .filter(|tag| !tag.is_empty() || (tag.tag_type() == TagType::Id3v2 && holds_frames()))
        .or_else(|| tagged.tag(TagType::Ape).filter(|tag| !tag.is_empty()))
        .or_else(|| tagged.tags().iter().find(|tag| !tag.is_empty()))
}

/// Reads the APE tag of an MP3 file, without its pictures.
pub(crate) fn read_ape_tag(path: &Path) -> Option<ApeTag> {
    let mut file = File::open(path).ok()?;
    MpegFile::read_from(&mut file, display_parse_options())
        .ok()?
        .ape()
        .cloned()
}

/// Reads the concrete `ID3v2` tag of an MP3, AIFF, or WAV file, with its pictures.
///
/// Other formats, and files without a tag, return none.
/// When lofty rejects the tag, the frames it accepts on their own are kept, as `read_salvaged_id3v2` describes.
/// A tag older than `ID3v2.4` comes without the frames that version dropped, as `without_obsolete_frames` describes.
///
/// # Errors
///
/// Returns an error when the file cannot be opened,
/// or when lofty rejects it and its tag cannot be framed for the salvage either.
pub(crate) fn read_id3v2(path: &Path) -> Result<Option<Id3v2Tag>, lofty::error::FileParseError> {
    let _span = tracing::info_span!("read_id3v2", file = %path.display()).entered();
    read_id3v2_with_pictures(path, true)
}

/// Decodes the frames of a framed tag one at a time, keeping every frame lofty accepts on its own.
pub(crate) fn salvage_frames(raw: &RawId3Tag, pictures: bool) -> Id3v2Tag {
    let options = display_parse_options().read_cover_art(pictures);
    let mut salvaged = Id3v2Tag::new();
    for frame in raw.frames() {
        match decode_isolated_frame(raw.header, frame, options) {
            Ok(Some(tag)) => {
                for decoded in without_obsolete_frames(tag) {
                    salvaged.insert(decoded);
                }
            }
            Ok(None) => {}
            Err(error) => {
                let id = String::from_utf8_lossy(frame.get(..raw.frame_id_length()).unwrap_or_default());
                tracing::warn!("Skipped the {id} frame that lofty rejects: {error}");
            }
        }
    }
    salvaged
}

/// Selects the first valid object of each kind from a source-ordered object list.
pub(crate) fn parse_serato_objects(objects: &[(String, Vec<u8>)]) -> Option<SeratoData> {
    SeratoData::parse(
        objects
            .iter()
            .map(|(description, bytes)| (description.as_str(), bytes.as_slice())),
    )
}

/// Decodes the Serato GEOB objects of a framed tag in source order, as `read_ordered_geob` describes.
pub(crate) fn ordered_geob_objects(raw: &RawId3Tag) -> Result<Vec<(String, Vec<u8>)>, lofty::error::FileParseError> {
    let mut objects = Vec::new();
    for frame in raw.frames() {
        if frame.get(..raw.frame_id_length()) != b"GEOB".get(..raw.frame_id_length()) {
            continue;
        }
        if raw_geob_description(raw, frame).is_some_and(|description| SeratoTag::from_str(&description).is_err()) {
            continue;
        }
        objects.extend(decode_geob_frame(raw.header, frame)?);
    }
    Ok(objects)
}

/// Locates and frames the first ID3 tag of an MP3 stream, or of a WAV or AIFF stream when `mpeg` is false,
/// reading from the start of a source of the given length.
pub(crate) fn read_raw_id3_from(
    file: &mut (impl Read + Seek),
    length: u64,
    mpeg: bool,
) -> Result<Option<RawId3Tag>, lofty::error::FileParseError> {
    if mpeg {
        return walk_id3_tag(file, length);
    }
    let mut header = [0; CONTAINER_HEADER_BYTES];
    file.read_exact(&mut header)?;
    let little_endian = &header[..CHUNK_ID_BYTES] == b"RIFF";
    let form_type = &header[CONTAINER_FORM_TYPE_OFFSET..];
    if !(little_endian && form_type == b"WAVE"
        || &header[..CHUNK_ID_BYTES] == b"FORM" && matches!(form_type, b"AIFF" | b"AIFC"))
    {
        return Err(invalid_id3("Invalid ID3 audio container").into());
    }
    while file
        .stream_position()?
        .checked_add(CHUNK_HEADER_BYTES as u64)
        .is_some_and(|end| end <= length)
    {
        let mut chunk = [0; CHUNK_HEADER_BYTES];
        file.read_exact(&mut chunk)?;
        let size = chunk[CHUNK_ID_BYTES..].try_into().expect("four-byte chunk size");
        let size = u64::from(if little_endian {
            u32::from_le_bytes(size)
        } else {
            u32::from_be_bytes(size)
        });
        let start = file.stream_position()?;
        if chunk[..CHUNK_ID_BYTES].eq_ignore_ascii_case(b"ID3 ") {
            return walk_id3_tag(file, size.min(length - start));
        }
        // A truncated chunk, such as the data of an interrupted recording, ends the file, so no tag follows it.
        let Some(end) = start.checked_add(size).filter(|end| *end <= length) else {
            break;
        };
        file.seek(SeekFrom::Start(end + size % 2))?;
    }
    Ok(None)
}

/// Returns the parsing options for text and Serato data, leaving properties and cover bytes unread.
fn display_parse_options() -> ParseOptions {
    ParseOptions::new().read_properties(false).read_cover_art(false)
}

/// Returns lofty's parsing options for a tag read with or without pictures.
fn parse_options(pictures: bool) -> ParseOptions {
    if pictures {
        ParseOptions::new()
    } else {
        display_parse_options()
    }
}

/// Reads display fields, with picture presence only when `pictures` is set, and Serato data without cover bytes.
///
/// When lofty rejects an `ID3v2` file, the fields come from the frames it accepts on their own.
fn read_tags_with_pictures(path: &Path, pictures: bool) -> Result<FileTags, TagsError> {
    let _span = tracing::info_span!("read_tags", file = %path.display()).entered();
    let mut tags = FileTags::default();
    match open_probe(path).and_then(|probe| probe.options(parse_options(pictures)).read()) {
        Ok(tagged) => {
            if let Some(tag) = filled_tag(path, &tagged) {
                let properties = track_properties(path, tagged.file_type(), tag);
                read_display_fields(tag, &properties, &mut tags);
            }
        }
        Err(source) => match read_salvaged_id3v2(path, pictures) {
            Ok(Some(salvaged)) => {
                tracing::warn!(
                    "Lofty rejected the tags, so only the frames it accepts on their own are shown: {source}"
                );
                let properties = id3_track_properties(&salvaged);
                let tag = Tag::from(salvaged);
                let properties = properties
                    .into_iter()
                    .chain(generic_track_properties(&tag, true))
                    .collect::<Vec<_>>();
                read_display_fields(&tag, &properties, &mut tags);
            }
            Ok(None) | Err(_) => {
                return Err(TagsError {
                    path: path.to_path_buf(),
                    source,
                });
            }
        },
    }
    tags.serato = read_serato_data(path).map_err(|source| TagsError {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(tags)
}

/// Copies the title, artist, and picture presence of a format-independent tag,
/// and the track information fields of its standard properties, into `tags`.
///
/// Each field takes the first usable value of its property, so a malformed value leaves room for a later valid one.
/// INITIALKEY, DATE, and COMMENT win over their KEY, YEAR, and DESCRIPTION fallbacks whatever their order.
/// Vorbis comments may hold the comment as DESCRIPTION, as ffmpeg writes it, which is why that is a fallback.
fn read_display_fields(tag: &Tag, properties: &[TrackProperty], tags: &mut FileTags) {
    tags.title = tag.title().map(Cow::into_owned);
    tags.artist = tag.artist().map(Cow::into_owned);
    tags.has_picture = !tag.pictures().is_empty();
    let text = |name: &str| property_values(properties, name).find_map(track_text);
    tags.bpm = property_values(properties, "BPM").find_map(|value| {
        (value.len() <= TRACK_TEXT_MAXIMUM_BYTES)
            .then(|| serato_tags::parse_tag_number(value).ok())
            .flatten()
            .filter(|bpm| *bpm > 0.0)
    });
    tags.key = text("INITIALKEY").or_else(|| text("KEY"));
    tags.album = text("ALBUM");
    tags.genre = text("GENRE");
    tags.year = text("DATE").or_else(|| text("YEAR")).map(read_year);
    tags.comment = text("COMMENT").or_else(|| text("DESCRIPTION"));
}

/// Returns the values of one track information property in source order,
/// or none when the property holds more than `TRACK_PROPERTY_MAXIMUM_VALUES` values.
fn property_values<'a>(properties: &'a [TrackProperty], name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    let values = properties
        .iter()
        .filter(move |property| property.name == name)
        .map(|property| property.value.as_str());
    (values.clone().count() <= TRACK_PROPERTY_MAXIMUM_VALUES)
        .then_some(values)
        .into_iter()
        .flatten()
}

/// Returns the trimmed text of a bounded tag value, or none when it is empty, too long, or holds a zero character.
fn track_text(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (value.len() <= TRACK_TEXT_MAXIMUM_BYTES && !value.contains('\0') && !trimmed.is_empty())
        .then(|| trimmed.to_owned())
}

/// Returns the year a date starts with, or the whole date when it does not start with four digits.
fn read_year(date: String) -> String {
    match date.get(..YEAR_DIGITS) {
        Some(year) if year.bytes().all(|byte| byte.is_ascii_digit()) => year.to_owned(),
        _ => date,
    }
}

/// Returns the track information properties of a file in source order.
///
/// Lofty's format-independent tag merges KEY into INITIALKEY and drops the `TXXX` tempo and key frames,
/// and it has no tempo and key of an APE tag,
/// so `ID3v2` tags, APE tags, and Vorbis comments are read through their concrete types for those fields.
/// Other formats, and a concrete read that fails, use the format-independent tag.
fn track_properties(path: &Path, file_type: FileType, tag: &Tag) -> Vec<TrackProperty> {
    match tag.tag_type() {
        TagType::Id3v2 => match read_display_id3v2(path) {
            Ok(Some(id3)) => {
                let mut properties = id3_track_properties(&id3);
                properties.extend(generic_track_properties(tag, true));
                properties
            }
            Ok(None) | Err(_) => generic_track_properties(tag, false).collect(),
        },
        TagType::VorbisComments => read_vorbis_comments(path, file_type).map_or_else(
            || generic_track_properties(tag, false).collect(),
            |comments| {
                comments
                    .items()
                    .filter_map(|(key, value)| {
                        Some(TrackProperty {
                            name: track_property_name(key)?,
                            value: value.to_owned(),
                        })
                    })
                    .collect()
            },
        ),
        TagType::Ape => read_ape_tag(path).map_or_else(
            || generic_track_properties(tag, false).collect(),
            |ape| {
                (&ape)
                    .into_iter()
                    .filter_map(|item| Some((track_property_name(item.key())?, item.text_values()?)))
                    .flat_map(|(name, values)| {
                        values.map(move |value| TrackProperty {
                            name,
                            value: value.to_owned(),
                        })
                    })
                    .collect()
            },
        ),
        TagType::Mp4Ilst => {
            let mut properties: Vec<TrackProperty> = generic_track_properties(tag, false).collect();
            properties.extend(read_mp4_integer_tempo(path));
            properties
        }
        _ => generic_track_properties(tag, false).collect(),
    }
}

/// Returns the integer tempo of an MP4 `tmpo` atom as BPM properties.
///
/// Lofty keeps integer atoms out of its format-independent tag, so the tempo is read from the concrete `ilst`.
fn read_mp4_integer_tempo(path: &Path) -> Vec<TrackProperty> {
    let Some(mp4) = File::open(path)
        .ok()
        .and_then(|mut file| Mp4File::read_from(&mut file, display_parse_options()).ok())
    else {
        return Vec::new();
    };
    let Some(atom) = mp4
        .ilst()
        .and_then(|ilst| ilst.get(&AtomIdent::Fourcc(*MP4_TEMPO_ATOM)))
    else {
        return Vec::new();
    };
    atom.data()
        .filter_map(|data| match data {
            AtomData::SignedInteger(value) => Some(value.to_string()),
            AtomData::UnsignedInteger(value) => Some(value.to_string()),
            _ => None,
        })
        .map(|value| TrackProperty { name: "BPM", value })
        .collect()
}

/// Returns the track information properties of the format-independent tag, in item order.
/// With `album_and_genre_only` set, only the album and genre, which the `ID3v2` frames do not supply.
fn generic_track_properties(tag: &Tag, album_and_genre_only: bool) -> impl Iterator<Item = TrackProperty> + '_ {
    tag.items().filter_map(move |item| {
        let name = match item.key() {
            ItemKey::AlbumTitle => "ALBUM",
            ItemKey::Genre => "GENRE",
            _ if album_and_genre_only => return None,
            ItemKey::Bpm | ItemKey::IntegerBpm => "BPM",
            ItemKey::InitialKey => "INITIALKEY",
            ItemKey::RecordingDate => "DATE",
            ItemKey::Year => "YEAR",
            ItemKey::Comment if item.description().is_empty() => "COMMENT",
            ItemKey::Description => "DESCRIPTION",
            _ => return None,
        };
        Some(TrackProperty {
            name,
            value: item.value().text()?.to_owned(),
        })
    })
}

/// Returns the tempo, key, date, and comment properties of the `ID3v2` frames, in frame order.
///
/// `TBPM` and a `TXXX` frame described as BPM are both the tempo, and `TKEY` and one described as INITIALKEY the key.
/// Only a comment without a description is the comment, since described comments hold data such as iTunes gain.
fn id3_track_properties(id3: &Id3v2Tag) -> Vec<TrackProperty> {
    let mut properties = Vec::new();
    let mut push = |name: &'static str, text: &str| {
        properties.extend(text.split('\0').map(|value| TrackProperty {
            name,
            value: value.to_owned(),
        }));
    };
    for frame in id3 {
        match frame {
            Frame::Text(text) => match frame.id_str() {
                "TBPM" => push("BPM", &text.value),
                "TKEY" => push("INITIALKEY", &text.value),
                "TDRC" | "TYER" => push("DATE", &text.value),
                _ => {}
            },
            Frame::Timestamp(timestamp) if frame.id_str() == "TDRC" => push("DATE", &timestamp.timestamp.to_string()),
            Frame::UserText(user_text) => {
                if let Some(name) =
                    track_property_name(&user_text.description).filter(|name| !matches!(*name, "ALBUM" | "GENRE"))
                {
                    push(name, &user_text.content);
                }
            }
            Frame::Comment(comment) if comment.description.is_empty() => push("COMMENT", &comment.content),
            _ => {}
        }
    }
    properties
}

/// Returns the track information property a tag field name stands for, ignoring case as Vorbis comments do.
fn track_property_name(key: &str) -> Option<&'static str> {
    TRACK_PROPERTY_NAMES
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(key))
}

/// Reads the Vorbis comments of a FLAC, Ogg Vorbis, Opus, or Speex file, or none when the read fails.
fn read_vorbis_comments(path: &Path, file_type: FileType) -> Option<VorbisComments> {
    let mut file = File::open(path).ok()?;
    let options = display_parse_options();
    match file_type {
        FileType::Flac => FlacFile::read_from(&mut file, options).ok()?.vorbis_comments().cloned(),
        FileType::Vorbis => Some(
            VorbisFile::read_from(&mut file, options)
                .ok()?
                .vorbis_comments()
                .clone(),
        ),
        FileType::Opus => Some(OpusFile::read_from(&mut file, options).ok()?.vorbis_comments().clone()),
        FileType::Speex => Some(SpeexFile::read_from(&mut file, options).ok()?.vorbis_comments().clone()),
        _ => None,
    }
}

/// Reads a concrete `ID3v2` tag without pictures, without suppressing a second-open or framing failure.
fn read_display_id3v2(path: &Path) -> Result<Option<Id3v2Tag>, lofty::error::FileParseError> {
    read_id3v2_with_pictures(path, false)
}

/// Reads the concrete `ID3v2` tag of an MP3, AIFF, or WAV file, salvaging its frames when lofty rejects the tag.
fn read_id3v2_with_pictures(path: &Path, pictures: bool) -> Result<Option<Id3v2Tag>, lofty::error::FileParseError> {
    let mut file = File::open(path)?;
    let options = parse_options(pictures);
    let parsed = match lowercase_extension(path).as_deref() {
        Some("mp3") => MpegFile::read_from(&mut file, options).map(|mpeg| mpeg.id3v2().cloned()),
        Some("aif" | "aiff" | "aifc") => AiffFile::read_from(&mut file, options).map(|aiff| aiff.id3v2().cloned()),
        Some("wav" | "wave" | "bwf") => WavFile::read_from(&mut file, options).map(|wav| wav.id3v2().cloned()),
        _ => return Ok(None),
    };
    parsed.map(|tag| tag.map(without_obsolete_frames)).or_else(|error| {
        tracing::warn!("Lofty rejected the file, so its ID3 frames are read one at a time: {error}");
        read_salvaged_id3v2(path, pictures)
    })
}

/// Removes the frames that `ID3v2.4` dropped from a tag read from an older version.
///
/// lofty presents every tag as `ID3v2.4` and writes those frames back under ids that version does not define,
/// so a tag copied onto an `ID3v2.4` output would carry them.
/// The output of both applications leaves them out, which `scripts/compare_outputs.py` compares frame by frame.
/// A tag written as `ID3v2.4` keeps a frame with one of those ids, as any other frame the version does not define.
fn without_obsolete_frames(mut tag: Id3v2Tag) -> Id3v2Tag {
    if tag.original_version() != Id3v2Version::V4 {
        tag.retain(|frame| !OBSOLETE_ID3_FRAMES.contains(&frame.id_str()));
    }
    tag
}

/// Reads the `ID3v2` frames of an MP3, AIFF, or WAV file one at a time, skipping the frames lofty rejects.
///
/// Lofty fails a whole tag when one frame is malformed, in every parsing mode,
/// such as a compressed frame shorter than its four-byte data length indicator.
/// Each frame is decoded in its own isolated tag, so a rejected frame removes only itself.
///
/// # Errors
///
/// Returns an error when the file cannot be read, or when the tag header or the frame sizes cannot be walked.
fn read_salvaged_id3v2(path: &Path, pictures: bool) -> Result<Option<Id3v2Tag>, lofty::error::FileParseError> {
    Ok(read_raw_id3(path)?.map(|raw| salvage_frames(&raw, pictures)))
}

/// Reads Serato values independently of generic-tag conversion and preserves physical GEOB duplicate order.
fn read_serato_data(path: &Path) -> Result<Option<SeratoData>, lofty::error::FileParseError> {
    if !supports_serato_data(path) {
        return Ok(None);
    }
    if lowercase_extension(path).as_deref() == Some("flac") {
        return read_flac_serato_data(path);
    }
    let Some(tag) = read_display_id3v2(path)? else {
        return Ok(None);
    };
    let retained = geob_objects(&tag);
    if !retained
        .iter()
        .any(|(description, _)| SeratoTag::from_str(description).is_ok())
    {
        return Ok(None);
    }
    // A single retained GEOB has no ordering ambiguity, including byte-identical repeated copies.
    if (&tag)
        .into_iter()
        .filter(|frame| frame.id_str() == "GEOB")
        .take(2)
        .count()
        < 2
    {
        return Ok(parse_serato_objects(&retained));
    }
    // Lofty's FrameList replaces byte-identical binary frames and moves the surviving copy to the end.
    // Recover source order before first-valid selection, while retaining Lofty's frame decoding.
    let objects = read_ordered_geob(path)?;
    if objects.is_empty() {
        return Err(invalid_id3("Cannot locate the source GEOB frames").into());
    }
    Ok(parse_serato_objects(&objects))
}

/// Returns the descriptions and the data of the GEOB frames that lofty retained, in its order.
fn geob_objects(tag: &Id3v2Tag) -> Vec<(String, Vec<u8>)> {
    tag.into_iter()
        .filter_map(|frame| {
            if frame.id_str() != "GEOB" {
                return None;
            }
            let Frame::Binary(binary) = frame else {
                return None;
            };
            let object = GeneralEncapsulatedObject::parse(&binary.data, GEOB_PARSING_MODE, frame.flags()).ok()?;
            Some((object.descriptor.unwrap_or_default(), object.data))
        })
        .collect()
}

/// Creates an extraction failure, which must not become a stable absent tag result.
fn invalid_id3(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Decodes a checked four-byte syncsafe ID3 size.
fn syncsafe_size(bytes: [u8; 4]) -> io::Result<usize> {
    if bytes.iter().any(|byte| byte & ID3_SYNC_SAFE_HIGH_BIT != 0) {
        return Err(invalid_id3("Invalid syncsafe ID3 size"));
    }
    Ok(bytes
        .into_iter()
        .fold(0, |size, byte| (size << ID3_SYNC_SAFE_BITS) | usize::from(byte)))
}

/// Encodes a size below 256 MiB as four syncsafe bytes.
fn syncsafe_bytes(size: usize) -> [u8; ID3_SIZE_BYTES] {
    [3, 2, 1, 0].map(|group| ((size >> (group * ID3_SYNC_SAFE_BITS)) & ID3_SYNC_SAFE_VALUE_MASK) as u8)
}

/// Reads the GEOB objects of a file in source order, decoding each frame strictly through lofty.
///
/// A GEOB frame whose description can be read without decoding and is not a Serato description is skipped,
/// whatever its size or contents, so unrelated application data never hides or invalidates Serato data.
/// The Serato parsers bound their own payloads, so an oversized Serato frame invalidates only its own kind.
fn read_ordered_geob(path: &Path) -> Result<Vec<(String, Vec<u8>)>, lofty::error::FileParseError> {
    read_raw_id3(path)?.map_or_else(|| Ok(Vec::new()), |raw| ordered_geob_objects(&raw))
}

/// Locates the first ID3 tag of an MP3, AIFF, or WAV file without reading PCM, and frames it.
///
/// A file without a tag returns none, and truncated container chunks are rejected.
fn read_raw_id3(path: &Path) -> Result<Option<RawId3Tag>, lofty::error::FileParseError> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    read_raw_id3_from(&mut file, length, lowercase_extension(path).as_deref() == Some("mp3"))
}

/// Reads bounded ID3 framing in source order, leaving frame decoding and flag handling to lofty.
///
/// Returns none when the bytes at the current position are not an ID3 tag.
fn walk_id3_tag(file: &mut impl Read, available: u64) -> Result<Option<RawId3Tag>, lofty::error::FileParseError> {
    let mut header = [0; ID3_TAG_HEADER_BYTES];
    if available < ID3_TAG_HEADER_BYTES as u64 {
        return Ok(None);
    }
    file.read_exact(&mut header)?;
    if &header[..ID3_VERSION_OFFSET] != b"ID3" {
        return Ok(None);
    }
    let version = header[ID3_VERSION_OFFSET];
    if !matches!(version, ID3V22..=ID3V24) {
        return Err(invalid_id3("Unsupported ID3 version").into());
    }
    let length = syncsafe_size(header[ID3_SIZE_OFFSET..].try_into().expect("four-byte ID3 size"))?;
    // Bounds the temporary tag body, including unrelated frames, before allocating it.
    if length > ID3_TAG_MAXIMUM_BYTES || length as u64 > available - ID3_TAG_HEADER_BYTES as u64 {
        return Err(invalid_id3("Oversized or truncated ID3 tag").into());
    }
    let mut body = vec![0; length];
    file.read_exact(&mut body)?;
    if version < ID3V24 && header[ID3_FLAGS_OFFSET] & ID3_UNSYNCHRONISATION_FLAG != 0 {
        let mut decoded = Vec::with_capacity(body.len());
        UnsynchronizedStream::new(body.as_slice()).read_to_end(&mut decoded)?;
        body = decoded;
        header[ID3_FLAGS_OFFSET] &= !ID3_UNSYNCHRONISATION_FLAG;
    }
    let mut position = 0;
    if version >= ID3V23 && header[ID3_FLAGS_OFFSET] & ID3_EXTENDED_HEADER_FLAG != 0 {
        let size: [u8; ID3_SIZE_BYTES] = body
            .get(..ID3_SIZE_BYTES)
            .ok_or_else(|| invalid_id3("Truncated extended ID3 header"))?
            .try_into()
            .expect("four-byte extended header size");
        position = if version == ID3V24 {
            syncsafe_size(size)?
        } else {
            u32::from_be_bytes(size) as usize + ID3_SIZE_BYTES
        };
        if position > body.len() {
            return Err(invalid_id3("Truncated extended ID3 header").into());
        }
    }
    if version == ID3V24
        && let Some(frames) = body.get_mut(position..)
    {
        repair_plain_frame_sizes(frames);
    }
    let mut frames = Vec::new();
    let frame_header_length = if version == ID3V22 {
        ID3V2_FRAME_HEADER_BYTES
    } else {
        ID3_FRAME_HEADER_BYTES
    };
    while body.get(position).is_some_and(|byte| *byte != 0) {
        let frame_header = body
            .get(position..position + frame_header_length)
            .ok_or_else(|| invalid_id3("Truncated ID3 frame header"))?;
        let end = position + frame_header_length + frame_size(version, frame_header)?;
        if end > body.len() {
            return Err(invalid_id3("Truncated ID3 frame").into());
        }
        frames.push(position..end);
        position = end;
    }
    Ok(Some(RawId3Tag { header, body, frames }))
}

/// Rewrites the plain frame sizes of `ID3v2.4` frames as syncsafe integers.
///
/// Old versions of iTunes wrote `ID3v2.4` tags with the plain frame sizes of `ID3v2.3`, which differ from 128 on.
/// A size counts as plain only when a frame, the padding, or the end of the tag follows it,
/// and nothing of the sort follows the syncsafe size, as the lofty fork decides too.
fn repair_plain_frame_sizes(frames: &mut [u8]) {
    let mut position = 0;
    while let Some(header) = frames
        .get(position..)
        .and_then(<[u8]>::first_chunk::<ID3_FRAME_HEADER_BYTES>)
        && header[0] != 0
    {
        let size = [header[4], header[5], header[6], header[7]];
        let plain = u32::from_be_bytes(size) as usize;
        let start = position + ID3_FRAME_HEADER_BYTES;
        position = match syncsafe_size(size) {
            // Both readings of a size below 128 are equal.
            Ok(syncsafe) if syncsafe == plain || ends_id3_frame(frames, start + syncsafe) => start + syncsafe,
            _ if ends_id3_frame(frames, start.saturating_add(plain)) => {
                if let Some(field) = frames
                    .get_mut(position + ID3_FRAME_ID_BYTES..)
                    .and_then(<[u8]>::first_chunk_mut)
                {
                    *field = syncsafe_bytes(plain);
                }
                start + plain
            }
            _ => return,
        };
    }
}

/// Returns true when a frame can end at the position: another frame, only padding, or nothing follows it.
fn ends_id3_frame(frames: &[u8], position: usize) -> bool {
    frames
        .get(position..)
        .is_some_and(|rest| match rest.first_chunk::<ID3_FRAME_ID_BYTES>() {
            Some(id) if id[0] != 0 => id.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit()),
            _ => rest.iter().all(|byte| *byte == 0),
        })
}

/// Reads the description of a GEOB frame without decoding its object,
/// or returns none when format flags change the body layout or the fields are malformed.
fn raw_geob_description(raw: &RawId3Tag, frame: &[u8]) -> Option<String> {
    let layout_flags = match raw.header[ID3_VERSION_OFFSET] {
        ID3V23 => ID3V23_LAYOUT_FLAGS,
        ID3V24 => ID3V24_LAYOUT_FLAGS,
        _ => 0,
    };
    if layout_flags != 0 && frame.get(ID3_FORMAT_FLAGS_OFFSET)? & layout_flags != 0 {
        return None;
    }
    let (&encoding, fields) = frame.get(raw.frame_header_length()..)?.split_first()?;
    let mime_end = fields.iter().position(|byte| *byte == 0)?;
    let wide = matches!(encoding, ID3_ENCODING_UTF16 | ID3_ENCODING_UTF16_BE);
    let after_file_name = skip_terminated(fields.get(mime_end + 1..)?, wide)?;
    let description = after_file_name.get(..terminator_position(after_file_name, wide)?)?;
    match encoding {
        ID3_ENCODING_LATIN1 => Some(description.iter().copied().map(char::from).collect()),
        ID3_ENCODING_UTF8 => String::from_utf8(description.to_vec()).ok(),
        ID3_ENCODING_UTF16 | ID3_ENCODING_UTF16_BE => {
            let big_endian = encoding == ID3_ENCODING_UTF16_BE || description.starts_with(&UTF16_BIG_ENDIAN_BOM);
            let text = if encoding == ID3_ENCODING_UTF16 {
                description.get(UTF16_BIG_ENDIAN_BOM.len()..)?
            } else {
                description
            };
            let units: Vec<u16> = text
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&unit| {
                    if big_endian {
                        u16::from_be_bytes(unit)
                    } else {
                        u16::from_le_bytes(unit)
                    }
                })
                .collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

/// Returns the bytes after the first terminated text field, two zero bytes at an even offset for UTF-16.
fn skip_terminated(bytes: &[u8], wide: bool) -> Option<&[u8]> {
    bytes.get(terminator_position(bytes, wide)? + if wide { 2 } else { 1 }..)
}

/// Returns the position of the terminator of a text field, two zero bytes at an even offset for UTF-16.
fn terminator_position(bytes: &[u8], wide: bool) -> Option<usize> {
    if wide {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .position(|unit| *unit == [0, 0])
            .map(|units| units * 2)
    } else {
        bytes.iter().position(|byte| *byte == 0)
    }
}

/// Returns the body size of a frame from its header, whose length the tag version sets.
fn frame_size(version: u8, frame_header: &[u8]) -> io::Result<usize> {
    if version == ID3V22 {
        let size = frame_header
            .get(ID3V22_FRAME_ID_BYTES..ID3V2_FRAME_HEADER_BYTES)
            .ok_or_else(|| invalid_id3("Truncated ID3 frame header"))?;
        return Ok(size.iter().fold(0, |size, byte| (size << 8) | usize::from(*byte)));
    }
    let size: [u8; ID3_SIZE_BYTES] = frame_header
        .get(ID3_FRAME_ID_BYTES..ID3_FRAME_ID_BYTES + ID3_SIZE_BYTES)
        .and_then(|size| size.try_into().ok())
        .ok_or_else(|| invalid_id3("Truncated ID3 frame header"))?;
    if version == ID3V23 {
        Ok(u32::from_be_bytes(size) as usize)
    } else {
        syncsafe_size(size)
    }
}

/// Decodes one source GEOB frame in an isolated ID3 chunk so lofty's deduplication cannot change source order.
fn decode_geob_frame(
    header: [u8; ID3_TAG_HEADER_BYTES],
    frame: &[u8],
) -> Result<Vec<(String, Vec<u8>)>, lofty::error::FileParseError> {
    let tag = decode_isolated_frame(header, frame, display_parse_options())?;
    Ok(tag
        .iter()
        .flat_map(IntoIterator::into_iter)
        .filter_map(|frame| {
            let Frame::Binary(binary) = frame else {
                return None;
            };
            let object = GeneralEncapsulatedObject::parse(&binary.data, GEOB_PARSING_MODE, frame.flags()).ok()?;
            Some((object.descriptor.unwrap_or_default(), object.data))
        })
        .collect())
}

/// Decodes one source frame on its own, wrapped in an isolated ID3 chunk of a minimal WAV file,
/// so lofty's verdict on it does not depend on any other frame.
fn decode_isolated_frame(
    mut header: [u8; ID3_TAG_HEADER_BYTES],
    frame: &[u8],
    options: ParseOptions,
) -> Result<Option<Id3v2Tag>, lofty::error::FileParseError> {
    header[ID3_FLAGS_OFFSET] &= ID3_UNSYNCHRONISATION_FLAG;
    let length = u32::try_from(frame.len()).map_err(|_| invalid_id3("Oversized GEOB frame"))?;
    header[ID3_SIZE_OFFSET..].copy_from_slice(&syncsafe_bytes(frame.len()));
    let chunk_length = ID3_TAG_HEADER_BYTES as u32 + length;
    let mut bytes = b"RIFF".to_vec();
    // The RIFF size covers the form type, the chunk header, and the chunk with its pad byte.
    let form_length = (CHUNK_ID_BYTES + CHUNK_HEADER_BYTES) as u32 + chunk_length + chunk_length % 2;
    bytes.extend_from_slice(&form_length.to_le_bytes());
    bytes.extend_from_slice(b"WAVEID3 ");
    bytes.extend_from_slice(&chunk_length.to_le_bytes());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(frame);
    if !chunk_length.is_multiple_of(2) {
        bytes.push(0);
    }
    let wav = WavFile::read_from(&mut Cursor::new(bytes), options)?;
    Ok(wav.id3v2().cloned())
}

/// Returns true for the formats Serato data is read from:
/// the `ID3v2` tag of MP3, AIFF, and WAV files, and the Vorbis comments of FLAC files.
fn supports_serato_data(path: &Path) -> bool {
    lowercase_extension(path).is_some_and(|extension| {
        matches!(
            extension.as_str(),
            "mp3" | "aif" | "aiff" | "aifc" | "wav" | "wave" | "bwf" | "flac"
        )
    })
}

/// Parses the Serato data among the native `SERATO_*` Vorbis comments of a FLAC file.
/// A value that is not a valid wrapper is passed on empty, so its tag reads as invalid rather than absent.
fn read_flac_serato_data(path: &Path) -> Result<Option<SeratoData>, lofty::error::FileParseError> {
    let mut file = File::open(path)?;
    let flac = FlacFile::read_from(&mut file, display_parse_options())?;
    let Some(comments) = flac.vorbis_comments() else {
        return Ok(None);
    };
    let objects: Vec<(&'static str, Vec<u8>)> = comments
        .items()
        .filter_map(|(key, value)| {
            let description = native_field_description(key)?;
            Some((description, decode_native_value(value, description).unwrap_or_default()))
        })
        .collect();
    Ok(SeratoData::parse(
        objects
            .iter()
            .map(|(description, data)| (*description, data.as_slice())),
    ))
}

/// Moves out the suitable pictures, front covers before the others and the primary tag first within each group,
/// up to `ARTWORK_MAXIMUM_CANDIDATES`.
fn select_artwork(mut tagged: TaggedFile) -> Vec<Vec<u8>> {
    let primary = tagged.primary_tag().map(lofty::tag::Tag::tag_type);
    let pictures = || {
        primary
            .and_then(|tag_type| tagged.tag(tag_type))
            .into_iter()
            .chain(tagged.tags().iter().filter(|tag| Some(tag.tag_type()) != primary))
            .flat_map(|tag| {
                tag.pictures()
                    .iter()
                    .enumerate()
                    .map(move |(index, picture)| (tag.tag_type(), index, picture))
            })
            .filter(|(_, _, picture)| !picture.data().is_empty() && picture.data().len() <= ARTWORK_MAXIMUM_BYTES)
    };
    let mut selected: Vec<ArtworkSlot> = pictures()
        .filter(|(_, _, picture)| picture.pic_type() == PictureType::CoverFront)
        .chain(pictures().filter(|(_, _, picture)| picture.pic_type() != PictureType::CoverFront))
        .take(ARTWORK_MAXIMUM_CANDIDATES)
        .enumerate()
        .map(|(order, (tag_type, index, _))| ArtworkSlot { order, tag_type, index })
        .collect();
    let mut candidates = vec![Vec::new(); selected.len()];
    // Removing a picture shifts the later ones of its tag, so the pictures are moved out from the highest index down.
    selected.sort_by_key(|slot| std::cmp::Reverse(slot.index));
    for slot in selected {
        if let (Some(tag), Some(candidate)) = (tagged.tag_mut(slot.tag_type), candidates.get_mut(slot.order)) {
            *candidate = tag.remove_picture(slot.index).into_data();
        }
    }
    candidates
}

/// Returns the lowercase extension of a path.
fn lowercase_extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

#[cfg(test)]
mod test_read_tags {
    use super::*;

    #[test]
    fn read_failure_keeps_the_path_and_parse_source() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("missing.wav");
        let error = read_tags(&path).expect_err("missing file");
        assert_eq!(error.path, path);
        assert_eq!(error.to_string(), format!("Failed to read tags of {}", path.display()));
        assert!(std::error::Error::source(&error).is_some());
    }

    #[test]
    fn reads_tags_from_tagged_flac() {
        let tags = read_tags(&test_fixtures::fixture("tagged_stereo_44100_16.flac")).expect("reads");
        assert_eq!(tags.title.as_deref(), Some("Test Tone"));
        assert_eq!(tags.artist.as_deref(), Some("AudioBatch"));
        assert_eq!(tags.album.as_deref(), Some("Fixtures"));
        assert_eq!(tags.comment.as_deref(), Some("Custom comment"));
        assert_eq!(tags.serato, None);
    }

    #[test]
    fn untagged_file_has_empty_tags() {
        let tags = read_tags(&test_fixtures::fixture("sine_stereo_44100_16.wav")).expect("reads");
        assert!(tags.is_empty(), "{tags:?}");
    }

    #[test]
    fn mp3_without_serato_frames_has_no_serato_data() {
        let tags = read_tags(&test_fixtures::fixture("sine_stereo_44100_320k.mp3")).expect("reads");
        assert_eq!(tags.serato, None);
    }

    #[test]
    fn broken_file_is_an_error() {
        assert!(read_tags(&test_fixtures::fixture("broken.wav")).is_err());
    }

    #[test]
    fn track_info_of_every_format_matches_the_shared_independent_table() {
        let table =
            std::fs::read_to_string(test_fixtures::fixture("track_info_expected.tsv")).expect("reads the table");
        let mut cases = 0;
        for line in table.lines().filter(|line| !line.starts_with('#') && !line.is_empty()) {
            let fields: Vec<&str> = line.split('\t').collect();
            let [file, bpm, key, year, genre, album, comment] = fields[..] else {
                panic!("track info row has seven fields: {line:?}");
            };
            let tags = read_display_tags(&test_fixtures::fixture(file)).expect("reads the tags");
            let shown = |value: Option<&str>| value.unwrap_or("-").to_owned();
            let shown_bpm = tags.bpm.map_or_else(|| "-".to_owned(), |bpm| format!("{bpm:.2}"));
            assert_eq!(shown_bpm, bpm, "{file} BPM");
            assert_eq!(shown(tags.key.as_deref()), key, "{file} key");
            assert_eq!(shown(tags.year.as_deref()), year, "{file} year");
            assert_eq!(shown(tags.genre.as_deref()), genre, "{file} genre");
            assert_eq!(shown(tags.album.as_deref()), album, "{file} album");
            assert_eq!(shown(tags.comment.as_deref()), comment, "{file} comment");
            cases += 1;
        }
        assert!(cases >= 28, "the shared table covers every field rule and layout");
    }
}

#[cfg(test)]
mod test_artwork {
    use lofty::config::WriteOptions;
    use lofty::file::FileType;
    use lofty::picture::{MimeType, Picture};
    use lofty::tag::{Tag, TagType};

    use super::*;

    /// Returns a picture of a type with placeholder data, which artwork selection never decodes.
    fn picture(pic_type: PictureType, data: Vec<u8>) -> Picture {
        Picture::unchecked(data)
            .pic_type(pic_type)
            .mime_type(MimeType::Png)
            .build()
    }

    #[test]
    fn artwork_and_display_options_skip_audio_properties() {
        assert_eq!(
            display_parse_options(),
            ParseOptions::new().read_properties(false).read_cover_art(false)
        );
        let tagged = Probe::open(test_fixtures::fixture("tagged_stereo_44100_16.flac"))
            .expect("opens fixture")
            .options(ParseOptions::new().read_properties(false))
            .read()
            .expect("reads tags");
        assert!(tagged.properties().duration().is_zero());
        assert!(tagged.primary_tag().is_some());
    }

    #[test]
    fn display_reads_skip_pictures_without_changing_full_tag_contract() {
        let directory = tempfile::tempdir().expect("temp dir");
        for (name, tag_type) in [
            ("tagged_stereo_44100_16.flac", TagType::VorbisComments),
            ("sine_stereo_44100_320k.mp3", TagType::Id3v2),
            ("sine_stereo_44100_16.wav", TagType::Id3v2),
            ("serato_rainbow_stereo_44100_16.aif", TagType::Id3v2),
            ("sine_stereo_44100_aac.m4a", TagType::Mp4Ilst),
        ] {
            let path = test_fixtures::copy_fixture(&directory, name, None);
            let mut tag = Tag::new(tag_type);
            tag.set_title("Artwork test title".to_string());
            tag.push_picture(picture(PictureType::CoverFront, vec![1, 2, 3]));
            tag.save_to_path(&path, WriteOptions::default()).expect("writes tags");
            let full = read_tags(&path).expect("reads full tags");
            let display = read_display_tags(&path).expect("reads display tags");
            assert!(full.has_picture, "{name}");
            assert!(
                !display.has_picture,
                "display reader deliberately skips pictures in {name}"
            );
            assert_eq!(display.title.as_deref(), Some("Artwork test title"));
            assert_eq!(display.serato, full.serato);
            assert_eq!(read_artwork_candidates(&path), vec![vec![1, 2, 3]]);
            if tag_type == TagType::Id3v2 {
                let copy_tag = read_id3v2(&path).expect("reads metadata-copy tag").expect("has a tag");
                assert!(copy_tag.into_iter().any(|frame| frame.id_str() == "APIC"), "{name}");
                let display_tag = read_display_id3v2(&path).expect("reads display tag").expect("ID3 tag");
                assert!(!display_tag.into_iter().any(|frame| frame.id_str() == "APIC"), "{name}");
            }
        }
    }

    #[test]
    fn display_reader_keeps_serato_data_without_cover_parsing() {
        for name in test_fixtures::SERATO_OVERVIEW_FIXTURES {
            let path = test_fixtures::fixture(name);
            let full = read_tags(&path).expect("reads full tags");
            let display = read_display_tags(&path).expect("reads display tags");
            assert!(display.serato.is_some(), "{name}");
            assert_eq!(display.serato, full.serato, "{name}");
        }
    }

    /// Builds a tagged FLAC in memory to test picture selection independently of container restrictions.
    fn flac_with_pictures(pictures: impl IntoIterator<Item = Picture>) -> TaggedFile {
        let mut tag = Tag::new(TagType::VorbisComments);
        for picture in pictures {
            tag.push_picture(picture);
        }
        TaggedFile::new(FileType::Flac, lofty::properties::FileProperties::default(), vec![tag])
    }

    #[test]
    fn front_covers_come_first_and_the_count_is_bounded() {
        let mut pictures: Vec<_> = (0..10_u8)
            .map(|index| picture(PictureType::CoverBack, vec![index]))
            .collect();
        pictures.push(picture(PictureType::CoverFront, vec![20]));
        pictures.push(picture(PictureType::CoverFront, vec![21]));
        assert_eq!(
            select_artwork(flac_with_pictures(pictures)),
            vec![vec![20], vec![21], vec![0], vec![1]]
        );
    }

    #[test]
    fn missing_front_cover_keeps_the_other_pictures_in_order() {
        let pictures = [
            picture(PictureType::Artist, vec![4]),
            picture(PictureType::CoverBack, vec![5]),
        ];
        assert_eq!(select_artwork(flac_with_pictures(pictures)), vec![vec![4], vec![5]]);
        assert_eq!(select_artwork(flac_with_pictures([])), [] as [std::vec::Vec<u8>; 0]);
    }

    #[test]
    fn empty_and_oversized_pictures_are_skipped() {
        let pictures = [
            picture(PictureType::CoverFront, Vec::new()),
            picture(PictureType::CoverFront, vec![0; ARTWORK_MAXIMUM_BYTES + 1]),
            picture(PictureType::CoverBack, vec![5]),
        ];
        assert_eq!(select_artwork(flac_with_pictures(pictures)), vec![vec![5]]);
    }

    #[test]
    fn front_cover_in_a_secondary_tag_beats_primary_tag_fallback() {
        let mut primary = Tag::new(TagType::VorbisComments);
        primary.push_picture(picture(PictureType::CoverBack, vec![1]));
        let mut secondary = Tag::new(TagType::Id3v2);
        secondary.push_picture(picture(PictureType::CoverFront, vec![2]));
        let tagged = TaggedFile::new(
            FileType::Flac,
            lofty::properties::FileProperties::default(),
            vec![secondary, primary],
        );
        assert_eq!(select_artwork(tagged), vec![vec![2], vec![1]]);
    }

    #[test]
    fn primary_tag_front_cover_wins_over_secondary_tag_front_cover() {
        let mut primary = Tag::new(TagType::VorbisComments);
        primary.push_picture(picture(PictureType::CoverFront, vec![1]));
        let mut secondary = Tag::new(TagType::Id3v2);
        secondary.push_picture(picture(PictureType::CoverFront, vec![2]));
        let tagged = TaggedFile::new(
            FileType::Flac,
            lofty::properties::FileProperties::default(),
            vec![secondary, primary],
        );
        assert_eq!(select_artwork(tagged), vec![vec![1], vec![2]]);
    }

    #[test]
    fn reads_the_pictures_of_a_flac_file_front_cover_first() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("artwork.flac");
        std::fs::copy(test_fixtures::fixture("sine_stereo_44100_16.flac"), &path).expect("copies the fixture");
        assert_eq!(read_artwork_candidates(&path), [] as [std::vec::Vec<u8>; 0]);

        let mut tag = Tag::new(TagType::VorbisComments);
        tag.push_picture(picture(PictureType::CoverBack, vec![7, 7]));
        tag.push_picture(picture(PictureType::CoverFront, vec![9, 9, 9]));
        tag.save_to_path(&path, WriteOptions::default())
            .expect("writes the pictures");
        assert_eq!(read_artwork_candidates(&path), vec![vec![9, 9, 9], vec![7, 7]]);
    }

    #[test]
    fn missing_or_broken_files_have_no_artwork() {
        for name in ["missing.flac", "broken.wav"] {
            assert!(
                read_artwork_candidates(&test_fixtures::fixture(name)).is_empty(),
                "{name}"
            );
        }
    }
}

#[cfg(test)]
mod test_serato_overview_state {
    use super::*;

    use std::error::Error as _;

    use base64::Engine as _;
    use lofty::config::WriteOptions;
    use lofty::ogg::tag::VorbisComments;
    use lofty::prelude::TagExt;
    use serato_tags::colouring::{OverviewColour, column_colours};
    use tempfile::TempDir;

    /// Returns tags whose Serato data comes from the given GEOB frames.
    fn tags_with_frames(frames: &[(&str, &[u8])]) -> FileTags {
        FileTags {
            serato: SeratoData::parse(frames.iter().copied()),
            ..FileTags::default()
        }
    }

    /// Encodes independent ID3v2.3/v2.4 framing without a library's duplicate normalization.
    fn raw_id3(payloads: &[&[u8]], version: u8) -> Vec<u8> {
        let mut frames = Vec::new();
        for payload in payloads {
            let mut body = b"\0application/octet-stream\0\0Serato Overview\0".to_vec();
            body.extend_from_slice(payload);
            frames.extend_from_slice(b"GEOB");
            let length = u32::try_from(body.len()).expect("small test frame");
            frames.extend_from_slice(&if version == 3 {
                length.to_be_bytes()
            } else {
                syncsafe(length)
            });
            frames.extend_from_slice(&[0, 0]);
            frames.extend_from_slice(&body);
        }
        let mut tag = vec![b'I', b'D', b'3', version, 0, 0];
        tag.extend_from_slice(&syncsafe(u32::try_from(frames.len()).expect("small test tag")));
        tag.extend_from_slice(&frames);
        tag
    }

    /// Encodes a test size without relying on production ID3 parsing.
    fn syncsafe(length: u32) -> [u8; 4] {
        [
            ((length >> 21) & 127) as u8,
            ((length >> 14) & 127) as u8,
            ((length >> 7) & 127) as u8,
            (length & 127) as u8,
        ]
    }

    /// Places raw frames in a copied container, retaining committed audio bytes unchanged.
    fn write_raw_id3(path: &Path, payloads: &[&[u8]], version: u8) {
        let source = std::fs::read(path).expect("reads fixture copy");
        let tag = raw_id3(payloads, version);
        let output = if path.extension().is_some_and(|extension| extension == "mp3") {
            let skip = if source.starts_with(b"ID3") {
                10 + source[6..10]
                    .iter()
                    .fold(0, |length, byte| (length << 7) | usize::from(*byte))
            } else {
                0
            };
            [tag, source[skip..].to_vec()].concat()
        } else {
            let little_endian = source.starts_with(b"RIFF");
            let mut output = source;
            output.extend_from_slice(b"ID3 ");
            let length = u32::try_from(tag.len()).expect("small test tag");
            output.extend_from_slice(&if little_endian {
                length.to_le_bytes()
            } else {
                length.to_be_bytes()
            });
            output.extend_from_slice(&tag);
            if !tag.len().is_multiple_of(2) {
                output.push(0);
            }
            let length = u32::try_from(output.len() - 8).expect("small fixture");
            output[4..8].copy_from_slice(&if little_endian {
                length.to_le_bytes()
            } else {
                length.to_be_bytes()
            });
            output
        };
        std::fs::write(path, &output).expect("writes raw ID3 fixture");
    }

    /// Constructs the same native wrapper as the independently specified C++ extraction tests.
    fn native_overview(payload: &[u8]) -> String {
        let mut bytes = b"application/octet-stream\0\0Serato Overview\0".to_vec();
        bytes.extend_from_slice(payload);
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    /// Preserves physical first-valid GEOB order across supported containers despite library frame deduplication.
    #[test]
    fn physical_geob_duplicates_keep_first_valid_in_every_container() {
        let directory = TempDir::new().expect("temp dir");
        let first = [1, 5, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37];
        let mut second = first;
        second[2] = 180;
        let invalid = [1, 5, 0];
        for name in [
            "sine_stereo_44100_320k.mp3",
            "sine_stereo_44100_16.aif",
            "sine_stereo_44100_16.wav",
        ] {
            for version in [3, 4] {
                for payloads in [
                    vec![first.as_slice(), &second, &first],
                    vec![invalid.as_slice(), &first, &second, &first],
                    vec![first.as_slice(), &invalid, &second],
                ] {
                    let path = test_fixtures::copy_fixture(&directory, name, None);
                    write_raw_id3(&path, &payloads, version);
                    let tags = read_display_tags(&path).expect("reads raw duplicate tags");
                    let state = SeratoOverviewState::from_tags(&path, &tags);
                    assert_eq!(
                        state.overview().expect("first valid overview").slices(),
                        &[[37; 16]],
                        "{name} v{version}"
                    );
                }
            }
        }
    }

    /// Selects the first valid native duplicate and rejects malformed trailing base64 padding.
    #[test]
    fn native_duplicates_keep_first_valid_and_reject_padding_after_padding() {
        let directory = TempDir::new().expect("temp dir");
        let path = test_fixtures::copy_fixture(&directory, "sine_stereo_44100_16.flac", None);
        let first = [1, 5, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37];
        let mut second = first;
        second[2] = 180;
        let first_encoded = native_overview(&first);
        let second_encoded = native_overview(&second);
        for values in [
            vec![first_encoded.as_str(), &second_encoded, &first_encoded],
            vec!["!invalid!", &first_encoded, &second_encoded, &first_encoded],
            vec![first_encoded.as_str(), "!invalid!", &second_encoded],
        ] {
            let mut comments = VorbisComments::default();
            for value in values {
                comments.push("SERATO_OVERVIEW".to_string(), value.to_string());
            }
            comments
                .save_to_path(&path, WriteOptions::default())
                .expect("writes duplicates");
            let tags = read_display_tags(&path).expect("reads");
            let state = SeratoOverviewState::from_tags(&path, &tags);
            assert_eq!(state.overview().expect("first valid overview").slices(), &[[37; 16]]);
        }
        for (payload, expected) in [
            ([first.as_slice(), &[0]].concat(), true),
            ([first.as_slice(), &[1]].concat(), false),
            ([first.as_slice(), &[0, 0]].concat(), false),
        ] {
            let mut comments = VorbisComments::default();
            comments.insert("SERATO_OVERVIEW".to_string(), native_overview(&payload));
            comments
                .save_to_path(&path, WriteOptions::default())
                .expect("writes padding");
            let tags = read_display_tags(&path).expect("reads padding");
            assert_eq!(
                SeratoOverviewState::from_tags(&path, &tags).overview().is_some(),
                expected
            );
        }
        let mut comments = VorbisComments::default();
        comments.insert(
            "SERATO_OVERVIEW".to_string(),
            native_overview(&[first.as_slice(), &[0]].concat()) + "A",
        );
        comments
            .save_to_path(&path, WriteOptions::default())
            .expect("writes invalid padding");
        let tags = read_display_tags(&path).expect("reads invalid padding");
        assert_eq!(
            SeratoOverviewState::from_tags(&path, &tags),
            SeratoOverviewState::Invalid
        );
    }

    /// Retains Lofty's concrete frame failure through ordered extraction instead of replacing it with a text-only error.
    #[test]
    fn ordered_geob_decode_failure_retains_the_concrete_lofty_source() {
        let directory = TempDir::new().expect("temporary directory");
        let path = directory.path().join("malformed.mp3");
        let mut tag = b"ID3\x04\0\0\0\0\0\x0bGEOB\0\0\0\x01\0\x08".to_vec();
        // A compressed frame must contain a four-byte length indicator, but this one has only one byte.
        tag.push(0);
        std::fs::write(&path, tag).expect("writes malformed compressed frame");
        let error = read_ordered_geob(&path).expect_err("Lofty rejects an undersized compressed frame");
        let mut cause = error.source();
        let mut retains_frame_error = false;
        while let Some(source) = cause {
            if source.is::<lofty::id3::v2::error::FrameParseError>() {
                retains_frame_error = true;
                break;
            }
            cause = source.source();
        }
        assert!(
            retains_frame_error,
            "ordered extraction must retain the concrete Lofty frame error"
        );
    }

    /// Keeps missing or unreadable source data as errors rather than caching a stable absent outcome.
    #[test]
    fn extraction_read_failures_never_return_absent() {
        let directory = TempDir::new().expect("temp dir");
        for name in ["missing.mp3", "missing.aif", "missing.wav", "missing.flac"] {
            assert!(read_serato_data(&directory.path().join(name)).is_err(), "{name}");
        }
        assert!(read_serato_data(&test_fixtures::fixture("broken.wav")).is_err());
    }

    #[test]
    fn formats_without_serato_data_are_unsupported() {
        let tags = tags_with_frames(&[(
            "Serato Overview",
            &[1, 5, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2],
        )]);
        assert_eq!(
            SeratoOverviewState::from_tags(Path::new("song.m4a"), &tags),
            SeratoOverviewState::Unsupported
        );
        assert_eq!(
            SeratoOverviewState::from_tags(Path::new("song"), &FileTags::default()),
            SeratoOverviewState::Unsupported
        );
    }

    #[test]
    fn valid_overview_is_present() {
        let tags = tags_with_frames(&[(
            "Serato Overview",
            &[1, 5, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2],
        )]);
        let state = SeratoOverviewState::from_tags(Path::new("song.MP3"), &tags);
        assert_eq!(state.overview().map(|overview| overview.slices().len()), Some(1));
    }

    #[test]
    fn rainbow_fixtures_have_six_colour_bands_in_every_container() {
        let band_count = test_fixtures::SERATO_OVERVIEW_BANDS.len();
        let expected: Vec<Option<u32>> = test_fixtures::SERATO_OVERVIEW_BANDS.into_iter().map(Some).collect();
        for name in test_fixtures::SERATO_OVERVIEW_FIXTURES {
            let path = test_fixtures::fixture(name);
            let tags = read_tags(&path).expect("reads");
            let state = SeratoOverviewState::from_tags(&path, &tags);
            let overview = state
                .overview()
                .unwrap_or_else(|| panic!("{name} has no overview: {state:?}"));
            assert_eq!(overview.slices().len(), test_fixtures::SERATO_OVERVIEW_SLICES, "{name}");
            let colours: Vec<Option<u32>> = column_colours(overview, 0.0, 1.0, band_count)
                .into_iter()
                .map(|colour| colour.map(OverviewColour::to_rgb_u32))
                .collect();
            assert_eq!(colours, expected, "{name}");
        }
    }

    #[test]
    fn malformed_flac_comment_is_invalid() {
        let directory = TempDir::new().expect("temp dir");
        let path = test_fixtures::copy_fixture(&directory, "sine_stereo_44100_16.flac", None);
        let mut comments = VorbisComments::default();
        comments.insert("SERATO_OVERVIEW".to_string(), "!invalid!".to_string());
        comments
            .save_to_path(&path, WriteOptions::default())
            .expect("writes the comment");
        let tags = read_tags(&path).expect("reads");
        assert_eq!(
            SeratoOverviewState::from_tags(&path, &tags),
            SeratoOverviewState::Invalid
        );
    }

    #[test]
    fn valid_duplicate_wins_over_an_invalid_one() {
        let tags = tags_with_frames(&[
            ("Serato Overview", &[1, 5, 0]),
            (
                "Serato Overview",
                &[1, 5, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2],
            ),
        ]);
        let state = SeratoOverviewState::from_tags(Path::new("song.flac"), &tags);
        assert_eq!(state.overview().map(|overview| overview.slices().len()), Some(1));
    }

    #[test]
    fn missing_and_broken_overviews_are_absent_and_invalid() {
        let path = Path::new("song.aiff");
        assert_eq!(
            SeratoOverviewState::from_tags(path, &FileTags::default()),
            SeratoOverviewState::Absent
        );
        let other_tag = tags_with_frames(&[("Serato Analysis", &[2, 1])]);
        assert_eq!(
            SeratoOverviewState::from_tags(path, &other_tag),
            SeratoOverviewState::Absent
        );
        let broken = tags_with_frames(&[("Serato Overview", &[1, 5, 0])]);
        assert_eq!(
            SeratoOverviewState::from_tags(path, &broken),
            SeratoOverviewState::Invalid
        );
        assert_eq!(SeratoOverviewState::Invalid.overview(), None);
    }
}

#[cfg(test)]
mod test_tag_salvage {
    use super::*;

    use crate::test_helpers::{id3_with_title_inside_comment, id3_with_undersized_compressed_frame, mp3_with_raw_id3};

    #[test]
    fn display_tags_keep_the_frames_lofty_accepts() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = mp3_with_raw_id3(
            &directory,
            "sine_stereo_44100_320k.mp3",
            "malformed.mp3",
            &id3_with_undersized_compressed_frame(),
        );
        for tags in [
            read_display_tags(&path).expect("reads display tags"),
            read_tags(&path).expect("reads full tags"),
        ] {
            assert_eq!(tags.title.as_deref(), Some("Salvaged Title"));
            assert_eq!(tags.artist.as_deref(), Some("Salvaged Artist"));
        }
    }

    #[test]
    fn metadata_read_salvages_the_accepted_frames() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = mp3_with_raw_id3(
            &directory,
            "sine_stereo_44100_320k.mp3",
            "malformed.mp3",
            &id3_with_undersized_compressed_frame(),
        );
        let tag = read_id3v2(&path).expect("walks the tag").expect("has a tag");
        assert_eq!(tag.title().as_deref(), Some("Salvaged Title"));
        assert!(!tag.into_iter().any(|frame| frame.id_str() == "TXXX"));
    }

    #[test]
    fn a_frame_inside_a_comment_never_replaces_the_title() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = mp3_with_raw_id3(
            &directory,
            "sine_stereo_44100_320k.mp3",
            "hidden_frame.mp3",
            &id3_with_title_inside_comment(),
        );
        for tags in [
            read_display_tags(&path).expect("reads display tags"),
            read_tags(&path).expect("reads full tags"),
        ] {
            assert_eq!(tags.title.as_deref(), Some("Real Title"));
            assert_eq!(tags.artist.as_deref(), Some("Real Artist"));
            assert_eq!(tags.comment.as_deref(), Some("c"));
        }
        let tag = read_id3v2(&path).expect("reads the tag").expect("has a tag");
        assert_eq!(tag.len(), 3);
        let raw = read_raw_id3(&path).expect("walks the tag").expect("has a tag");
        assert_eq!(salvage_frames(&raw, true).title().as_deref(), Some("Real Title"));
    }
}

#[cfg(test)]
mod test_foreign_geob {
    use std::borrow::Cow;

    use lofty::TextEncoding;
    use lofty::config::WriteOptions;
    use lofty::id3::v2::{BinaryFrame, FrameId};

    use super::*;

    /// Size of the unrelated application blob, larger than any Serato payload.
    const FOREIGN_BLOB_BYTES: usize = 2 * 1024 * 1024;

    /// Copies the rainbow Serato MP3 and adds a GEOB frame with the given raw body after its own frames.
    fn rainbow_with_geob(directory: &tempfile::TempDir, body: Vec<u8>) -> PathBuf {
        let path = test_fixtures::copy_fixture(directory, "serato_rainbow_stereo_44100_128k.mp3", None);
        let mut tag = read_id3v2(&path).expect("reads the fixture").expect("has a tag");
        tag.insert(Frame::Binary(BinaryFrame::new(
            FrameId::Valid(Cow::Borrowed("GEOB")),
            body,
        )));
        tag.save_to_path(&path, WriteOptions::default())
            .expect("writes the tag");
        path
    }

    /// Asserts that the title and the complete rainbow overview are read.
    fn assert_rainbow_tags(path: &Path) {
        let tags = read_tags(path).expect("reads the tags");
        let state = SeratoOverviewState::from_tags(path, &tags);
        let overview = state.overview().expect("the overview is present");
        assert_eq!(overview.slices().len(), test_fixtures::SERATO_OVERVIEW_SLICES);
    }

    #[test]
    fn an_oversized_foreign_geob_does_not_hide_the_serato_tags() {
        let directory = tempfile::tempdir().expect("temp dir");
        let object = GeneralEncapsulatedObject::new(
            TextEncoding::Latin1,
            Some("application/octet-stream".to_string()),
            None,
            Some("Other App Blob".to_string()),
            vec![7; FOREIGN_BLOB_BYTES],
        );
        let body = object.as_bytes(WriteOptions::default()).expect("encodes the object");
        assert_rainbow_tags(&rainbow_with_geob(&directory, body));
    }

    #[test]
    fn an_undecodable_foreign_geob_does_not_hide_the_serato_tags() {
        let directory = tempfile::tempdir().expect("temp dir");
        // A UTF-16 description of an odd byte length, which strict GEOB parsing rejects.
        let mut body = b"\x01application/octet-stream\0\xff\xfe\0\0\xff\xfeO\0t\0h\0e\0r\0x\0\0".to_vec();
        body.extend_from_slice(&[9; 64]);
        assert_rainbow_tags(&rainbow_with_geob(&directory, body));
    }

    #[test]
    fn an_oversized_serato_geob_invalidates_only_its_own_kind() {
        let directory = tempfile::tempdir().expect("temp dir");
        let object = GeneralEncapsulatedObject::new(
            TextEncoding::Latin1,
            Some("application/octet-stream".to_string()),
            None,
            Some("Serato Markers2".to_string()),
            vec![1; serato_tags::MAXIMUM_PAYLOAD_BYTES + 1],
        );
        let body = object.as_bytes(WriteOptions::default()).expect("encodes the object");
        let path = rainbow_with_geob(&directory, body);
        assert_rainbow_tags(&path);
        let serato = read_tags(&path).expect("reads").serato.expect("has Serato data");
        assert!(serato.failed_to_parse(SeratoTag::Markers));
    }
}
