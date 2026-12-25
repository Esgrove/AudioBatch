//! Copies tags, album art, Serato data, and AIFF chunks from a source file onto processed AIFF output.
//!
//! A source with its own `ID3v2` tag, such as an MP3, AIFF, or WAV file, has that tag copied frame by frame,
//! so custom frames and Serato `GEOB` frames survive unchanged.
//! A tag older than `ID3v2.4` is copied without the frames that version dropped, such as `RVAD` and `TSIZ`.
//! Other sources go through lofty's format-independent tag.
//! The Vorbis comments of FLAC and Ogg files are read directly, so the vendor string is not copied as a tag.
//! Vorbis comment fields and iTunes fields of MP4 files without an `ID3v2` mapping become `TXXX` frames,
//! and native Serato fields of FLAC and Ogg files are also written as the `GEOB` frames Serato reads from AIFF files.
//! The names, notes, and markers of an AIFF file outside its `ID3v2` tag are copied as chunks, never as tags.
//! The Serato overview is dropped, because it pictures the audio before processing.
//! The tag is written as `ID3v2.4`.

use std::borrow::Cow;
use std::fs::File;
use std::path::{Path, PathBuf};

use lofty::TextEncoding;
use lofty::ape::ApeTag;
use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::AudioFile;
use lofty::flac::FlacFile;
use lofty::id3::v2::{BinaryFrame, ExtendedTextFrame, Frame, FrameId, GeneralEncapsulatedObject, Id3v2Tag};
use lofty::mp4::{AtomData, AtomIdent, Ilst, Mp4File};
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OggPictureStorage, OpusFile, VorbisFile};
use lofty::picture::PictureType;
use lofty::prelude::{ItemKey, TagExt};
use lofty::probe::Probe;
use lofty::tag::{ItemValue, Tag, TagItem, TagType};
use serato_tags::SeratoTag;
use serato_tags::native::{GEOB_MIME_TYPE, decode_native_value, native_field_description};

use crate::aiff_chunks::{append_chunks, read_descriptive_chunks};
use crate::tags::{GEOB_PARSING_MODE, filled_tag, open_probe, read_ape_tag, read_id3v2};

/// Native field name Serato uses for the overview in Vorbis comments.
const OVERVIEW_FIELD: &str = "SERATO_OVERVIEW";

/// Vorbis comment field for the encoding software.
const ENCODER_FIELD: &str = "ENCODER";

/// Namespace of the custom MP4 fields that iTunes and most taggers write.
const ITUNES_NAMESPACE: &str = "com.apple.iTunes";

/// APE field for the tempo.
const APE_TEMPO_FIELD: &str = "BPM";

/// Fields for the musical key in APE tags and Vorbis comments, in the order of preference.
const KEY_FIELDS: [&str; 2] = ["INITIALKEY", "KEY"];

/// Separator between the values of a multi-valued `ID3v2.4` text frame.
const MULTI_VALUE_SEPARATOR: &str = "\0";

/// Description of the `USLT` frame `TagLib` writes for the lyrics of a non-`ID3v2` source.
const LYRICS_DESCRIPTION: &str = "LYRICS";

/// A failure to read or write copied metadata onto an output file.
#[derive(Debug, thiserror::Error)]
pub enum MetadataError {
    /// Source file could not be opened to inspect its metadata.
    #[error("Could not open {} to copy its metadata", source_path.display())]
    OpenSource {
        /// Source file whose metadata could not be read.
        source_path: PathBuf,
        /// Filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// The source tag was rejected and its frames could not be walked one at a time either.
    #[error("Could not read the tags of {} to copy them", source_path.display())]
    ReadSource {
        /// Source file whose tag could not be read.
        source_path: PathBuf,
        /// Tag reader's concrete parse or framing failure.
        #[source]
        source: lofty::error::FileParseError,
    },
    /// The descriptive chunks of an AIFF source could not be read.
    #[error("Could not read the AIFF chunks of {} to copy them", source_path.display())]
    ReadChunks {
        /// Source file whose chunks could not be read.
        source_path: PathBuf,
        /// Filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// The descriptive chunks of an AIFF source could not be written onto the output file.
    #[error("Failed to write the AIFF chunks to {}", destination.display())]
    WriteChunks {
        /// Output file whose chunks could not be written.
        destination: PathBuf,
        /// Filesystem failure, or an output that cannot hold the chunks.
        #[source]
        source: std::io::Error,
    },
    /// Copied metadata could not be written onto the output file.
    #[error("Failed to write metadata to {}", destination.display())]
    Write {
        /// Output file whose metadata could not be written.
        destination: PathBuf,
        /// Tag writer's concrete encoding or I/O failure.
        #[source]
        source: lofty::error::FileEncodingError,
    },
}

/// Copies the tags, embedded pictures, Serato data, and descriptive AIFF chunks of the source onto the destination,
/// leaving out the Serato overview.
///
/// A readable source without metadata is not an error, because some inputs have none that lofty can read.
///
/// # Errors
///
/// Returns an error when the source file cannot be opened or when copied metadata cannot be written,
/// so the caller keeps the original and its tags.
pub fn copy_metadata(source: &Path, destination: &Path) -> Result<(), MetadataError> {
    let _span = tracing::info_span!("copy_metadata", source = %source.display(), destination = %destination.display())
        .entered();
    copy_aiff_chunks(source, destination)?;
    let Some(mut tag) = read_source_tag(source)? else {
        return Ok(());
    };
    tag.retain(|frame| !is_serato_overview(frame));
    if tag.is_empty() {
        return Ok(());
    }
    keep_urls_single_byte(&mut tag);
    tag.save_to_path(destination, WriteOptions::default())
        .map_err(|source| MetadataError::Write {
            destination: destination.to_path_buf(),
            source,
        })
}

/// Copies the descriptive chunks of an AIFF source onto the destination, before a tag is written after them.
///
/// # Errors
///
/// Returns an error when the source cannot be opened or read, or when its chunks cannot be written.
fn copy_aiff_chunks(source: &Path, destination: &Path) -> Result<(), MetadataError> {
    let mut file = File::open(source).map_err(|error| MetadataError::OpenSource {
        source_path: source.to_path_buf(),
        source: error,
    })?;
    let chunks = read_descriptive_chunks(&mut file).map_err(|error| MetadataError::ReadChunks {
        source_path: source.to_path_buf(),
        source: error,
    })?;
    if chunks.is_empty() {
        return Ok(());
    }
    File::options()
        .read(true)
        .write(true)
        .open(destination)
        .and_then(|mut output| append_chunks(&mut output, &chunks))
        .map_err(|error| MetadataError::WriteChunks {
            destination: destination.to_path_buf(),
            source: error,
        })
}

/// Reads the metadata of the source as an `ID3v2` tag, or `None` when it has none that lofty can read.
///
/// An `ID3v2` tag lofty rejects keeps the frames lofty accepts on their own.
///
/// # Errors
///
/// Returns an error when the `ID3v2` tag can be neither parsed nor walked frame by frame,
/// so the caller keeps the original rather than writing untagged output.
fn read_source_tag(source: &Path) -> Result<Option<Id3v2Tag>, MetadataError> {
    let id3v2 = read_id3v2(source).map_err(|error| MetadataError::ReadSource {
        source_path: source.to_path_buf(),
        source: error,
    })?;
    if let Some(tag) = id3v2.filter(|tag| !tag.is_empty()) {
        return Ok(Some(tag));
    }
    if let Some(mut comments) = read_vorbis_comments(source) {
        // lofty reads both key fields as the musical key, which is INITIALKEY when a file has both.
        let [preferred_key, other_key] = KEY_FIELDS;
        let other_keys: Vec<String> = if comments.get(preferred_key).is_some() {
            comments.remove(other_key).collect()
        } else {
            Vec::new()
        };
        let mut generic = Tag::from(comments.clone());
        // lofty fills the encoder from the vendor string, which is not a comment and TagLib does not copy.
        if comments.get(ENCODER_FIELD).is_none() {
            generic.remove_key(ItemKey::EncoderSoftware);
        }
        map_unsupported_items(&mut generic);
        let mut converted = Id3v2Tag::from(generic);
        add_vorbis_fields(&mut converted, &comments);
        if !other_keys.is_empty() {
            converted.insert(user_text_frame(
                other_key.to_owned(),
                other_keys.join(MULTI_VALUE_SEPARATOR),
            ));
        }
        return Ok(Some(converted));
    }
    let Ok(tagged) = open_probe(source).and_then(Probe::read) else {
        return Ok(None);
    };
    let Some(generic) = filled_tag(source, &tagged) else {
        return Ok(None);
    };
    // The text chunks of an AIFF file are copied as chunks.
    if generic.tag_type() == TagType::AiffText {
        return Ok(None);
    }
    let mut generic = generic.clone();
    let atoms = (generic.tag_type() == TagType::Mp4Ilst)
        .then(|| read_mp4_atoms(source))
        .flatten();
    if let Some(atoms) = &atoms {
        add_mp4_details(atoms, &mut generic);
    }
    let ape = (generic.tag_type() == TagType::Ape)
        .then(|| read_ape_tag(source))
        .flatten();
    if let Some(ape) = &ape {
        add_ape_details(ape, &mut generic);
    }
    // lofty writes no `ID3v2` frame for the year of an `ID3v1` tag.
    if generic.tag_type() == TagType::Id3v1
        && let Some(year) = generic.get_string(ItemKey::Year).map(str::to_owned)
    {
        generic.insert_unchecked(TagItem::new(ItemKey::RecordingDate, ItemValue::Text(year)));
    }
    map_unsupported_items(&mut generic);
    let mut converted = Id3v2Tag::from(generic);
    if let Some(atoms) = &atoms {
        add_mp4_fields(&mut converted, atoms);
    }
    if let Some(ape) = &ape {
        add_ape_fields(&mut converted, ape);
    }
    Ok(Some(converted))
}

/// Switches `WXXX` frames with a UTF-16 description to UTF-8.
/// The URL of a `WXXX` frame is always Latin-1, but lofty writes it in the encoding of the description,
/// so a UTF-16 description would turn the URL into UTF-16 that every reader misreads.
/// An ASCII URL is the same in UTF-8 and Latin-1.
fn keep_urls_single_byte(tag: &mut Id3v2Tag) {
    tag.retain_mut(|frame| {
        if let Frame::UserUrl(url) = frame
            && matches!(url.encoding, TextEncoding::UTF16 | TextEncoding::UTF16BE)
        {
            url.encoding = TextEncoding::UTF8;
        }
        true
    });
}

/// Moves the items lofty cannot write to `ID3v2` onto the keys `TagLib` writes them to:
/// a decimal BPM to `TBPM`, and lyrics to a `USLT` frame described as "LYRICS", as `TagLib` describes it.
/// The items are inserted without lofty's mapping check, which refuses keys the source format has no field for.
fn map_unsupported_items(tag: &mut Tag) {
    if tag.get_string(ItemKey::IntegerBpm).is_none()
        && let Some(bpm) = tag.get_string(ItemKey::Bpm).map(str::to_string)
    {
        tag.insert_unchecked(TagItem::new(ItemKey::IntegerBpm, ItemValue::Text(bpm)));
    }
    tag.remove_key(ItemKey::Bpm);
    if tag.get_string(ItemKey::UnsyncLyrics).is_none()
        && let Some(lyrics) = tag.get_string(ItemKey::Lyrics).map(str::to_string)
    {
        let mut item = TagItem::new(ItemKey::UnsyncLyrics, ItemValue::Text(lyrics));
        item.set_description(LYRICS_DESCRIPTION.to_string());
        tag.insert_unchecked(item);
    }
    tag.remove_key(ItemKey::Lyrics);
}

/// Reads the metadata atoms of an MP4 file, which hold more than lofty's generic view of them.
fn read_mp4_atoms(source: &Path) -> Option<Ilst> {
    let mut file = File::open(source).ok()?;
    let mp4 = Mp4File::read_from(&mut file, ParseOptions::new()).ok()?;
    mp4.ilst().cloned()
}

/// Adds what lofty's generic view of an MP4 tag leaves out:
/// the integer `tmpo` BPM, and the front cover type of the pictures, which the `covr` atom does not state.
fn add_mp4_details(atoms: &Ilst, tag: &mut Tag) {
    let bpm = atoms.get(&AtomIdent::Fourcc(*b"tmpo")).and_then(|atom| {
        atom.data().find_map(|data| match data {
            AtomData::SignedInteger(value) => Some(i64::from(*value)),
            AtomData::UnsignedInteger(value) => Some(i64::from(*value)),
            _ => None,
        })
    });
    if let Some(bpm) = bpm.filter(|&bpm| bpm > 0) {
        tag.insert(TagItem::new(ItemKey::IntegerBpm, ItemValue::Text(bpm.to_string())));
    }
    for index in 0..tag.pictures().len() {
        if let Some(picture) = tag
            .pictures()
            .get(index)
            .filter(|picture| picture.pic_type() == PictureType::Other)
        {
            let mut front_cover = picture.clone();
            front_cover.set_pic_type(PictureType::CoverFront);
            tag.set_picture(index, front_cover);
        }
    }
}

/// Adds the custom iTunes text fields that the generic conversion drops as `TXXX` frames named in uppercase.
/// Fields of other namespaces and binary fields are left out.
fn add_mp4_fields(tag: &mut Id3v2Tag, atoms: &Ilst) {
    for atom in atoms {
        let AtomIdent::Freeform { mean, name } = atom.ident() else {
            continue;
        };
        let mapped = ItemKey::from_key(TagType::Mp4Ilst, &format!("----:{mean}:{name}")).is_some_and(converts_to_id3v2);
        if mean != ITUNES_NAMESPACE || mapped {
            continue;
        }
        let values: Vec<&str> = atom
            .data()
            .filter_map(|data| match data {
                AtomData::UTF8(text) | AtomData::UTF16(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        if !values.is_empty() {
            tag.insert(user_text_frame(name.to_uppercase(), values.join(MULTI_VALUE_SEPARATOR)));
        }
    }
}

/// Adds the tempo and the musical key, which lofty's generic view of an APE tag leaves out.
fn add_ape_details(ape: &ApeTag, tag: &mut Tag) {
    for (item_key, field) in [
        (ItemKey::Bpm, Some(APE_TEMPO_FIELD)),
        (ItemKey::InitialKey, ape_key_field(ape)),
    ] {
        if let Some(text) = field
            .and_then(|field| ape.get(field))
            .and_then(|item| item.value().text())
        {
            tag.insert_unchecked(TagItem::new(item_key, ItemValue::Text(text.to_owned())));
        }
    }
}

/// Returns the name of the field that holds the musical key of an APE tag.
fn ape_key_field(ape: &ApeTag) -> Option<&'static str> {
    KEY_FIELDS.into_iter().find(|field| ape.get(field).is_some())
}

/// Adds the text fields of an APE tag that the generic conversion drops as `TXXX` frames named in uppercase.
/// Binary fields are left out.
fn add_ape_fields(tag: &mut Id3v2Tag, ape: &ApeTag) {
    let key_field = ape_key_field(ape);
    for item in ape {
        let name = item.key().to_uppercase();
        let mapped = ItemKey::from_key(TagType::Ape, item.key()).is_some_and(converts_to_id3v2)
            || name == APE_TEMPO_FIELD
            || Some(name.as_str()) == key_field;
        if !mapped && let ItemValue::Text(text) = item.value() {
            tag.insert(user_text_frame(name, text.clone()));
        }
    }
}

/// Returns true when the generic conversion writes the item to an `ID3v2` frame,
/// directly or after `map_unsupported_items` moves it.
fn converts_to_id3v2(item_key: ItemKey) -> bool {
    matches!(item_key, ItemKey::Bpm | ItemKey::Lyrics) || item_key.map_key(TagType::Id3v2).is_some()
}

/// Reads the Vorbis comments of a FLAC, Ogg Vorbis, or Opus file, with the FLAC pictures added to them.
fn read_vorbis_comments(path: &Path) -> Option<VorbisComments> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let mut file = File::open(path).ok()?;
    let options = ParseOptions::new();
    match extension.as_str() {
        "flac" => {
            let flac = FlacFile::read_from(&mut file, options).ok()?;
            let mut comments = flac.vorbis_comments().cloned().unwrap_or_default();
            for (picture, information) in flac.pictures() {
                if let Err(error) = comments.insert_picture(picture.clone(), Some(*information)) {
                    tracing::warn!(path = %path.display(), %error, "Skipping unreadable FLAC picture");
                }
            }
            Some(comments)
        }
        "ogg" | "oga" => Some(
            VorbisFile::read_from(&mut file, options)
                .ok()?
                .vorbis_comments()
                .clone(),
        ),
        "opus" => Some(OpusFile::read_from(&mut file, options).ok()?.vorbis_comments().clone()),
        _ => None,
    }
}

/// Adds the Vorbis comment fields that the generic conversion drops as `TXXX` frames,
/// and the native Serato fields as `GEOB` frames.
fn add_vorbis_fields(tag: &mut Id3v2Tag, comments: &VorbisComments) {
    let mut unmapped: Vec<(String, String)> = Vec::new();
    for (key, value) in comments.items() {
        if let Some(description) = native_field_description(key)
            && let Some(payload) = decode_native_value(value, description)
        {
            tag.insert(serato_frame(description, payload));
        }
        let mapped = ItemKey::from_key(TagType::VorbisComments, key).is_some_and(converts_to_id3v2);
        if mapped {
            continue;
        }
        let key = key.to_ascii_uppercase();
        if let Some((_, values)) = unmapped.iter_mut().find(|(existing, _)| *existing == key) {
            values.push_str(MULTI_VALUE_SEPARATOR);
            values.push_str(value);
        } else {
            unmapped.push((key, value.to_string()));
        }
    }
    for (description, content) in unmapped {
        tag.insert(user_text_frame(description, content));
    }
}

/// Builds a UTF-8 `TXXX` frame with the given description and content.
fn user_text_frame(description: String, content: String) -> Frame<'static> {
    Frame::UserText(ExtendedTextFrame::new(
        TextEncoding::UTF8,
        Cow::Owned(description),
        Cow::Owned(content),
    ))
}

/// Builds a Serato `GEOB` frame with the given description and payload.
fn serato_frame(description: &str, payload: Vec<u8>) -> Frame<'static> {
    let object = GeneralEncapsulatedObject::new(
        TextEncoding::Latin1,
        Some(GEOB_MIME_TYPE.to_string()),
        None,
        Some(description.to_string()),
        payload,
    );
    let bytes = object.as_bytes(WriteOptions::default()).unwrap_or_default();
    Frame::Binary(BinaryFrame::new(FrameId::Valid(Cow::Borrowed("GEOB")), bytes))
}

/// Returns true for the frames that hold the Serato overview, as a `GEOB` frame or a native field copy.
fn is_serato_overview(frame: &Frame<'_>) -> bool {
    match frame {
        Frame::Binary(binary) if frame.id_str() == "GEOB" => {
            GeneralEncapsulatedObject::parse(&binary.data, GEOB_PARSING_MODE, frame.flags())
                .is_ok_and(|object| object.descriptor.as_deref() == Some(SeratoTag::Overview.description()))
        }
        Frame::UserText(text) => text.description.eq_ignore_ascii_case(OVERVIEW_FIELD),
        _ => false,
    }
}

#[cfg(test)]
mod test_copy_metadata {
    use std::fs;

    use base64::Engine as _;
    use lofty::id3::v2::ExtendedUrlFrame;
    use lofty::iff::aiff::AiffFile;
    use lofty::mp4::{Atom, DataType, Ilst};
    use lofty::picture::{MimeType, Picture, PictureInformation, PictureType};
    use lofty::prelude::{Accessor, TaggedFileExt};
    use proptest::prelude::*;

    use super::*;
    use crate::aiff::AiffWriter;
    use crate::test_helpers::{
        RawId3Frame, id3_latin1_text_body, id3_text_body, mp3_with_raw_id3, proptest_config, raw_id3v23_tag,
        raw_id3v24_tag,
    };

    /// Frames of `ID3v2.3` that `ID3v2.4` has no place for, with a body each.
    const OBSOLETE_FRAMES: [(&[u8; 4], &[u8]); 6] = [
        (b"EQUA", &[16, 0x80, 0x64, 0, 3]),
        (b"RVAD", &[3, 16, 0, 1, 0, 1, 0, 2, 0, 2]),
        (b"TDAT", b"\x001503"),
        (b"TIME", b"\x001245"),
        (b"TRDA", b"\x0015th March"),
        (b"TSIZ", b"\x001234"),
    ];

    /// Writes a short silent AIFF file to receive metadata.
    fn write_destination(path: &Path) {
        let file = fs::File::create(path).expect("creates destination");
        let mut writer = AiffWriter::new(file, 1, 44_100, 16).expect("starts writer");
        writer.write_planar(&[&[0.0_f32; 16]]).expect("writes");
        writer.finish().expect("finishes");
    }

    /// Reads the `ID3v2` tag of an AIFF file.
    fn read_aiff_tag(path: &Path) -> Option<Id3v2Tag> {
        let mut file = fs::File::open(path).expect("opens");
        AiffFile::read_from(&mut file, ParseOptions::new())
            .expect("parses")
            .id3v2()
            .cloned()
    }

    /// Returns the descriptions of the `GEOB` frames of a tag.
    fn geob_descriptions(tag: &Id3v2Tag) -> Vec<String> {
        tag.into_iter()
            .filter_map(|frame| match frame {
                Frame::Binary(binary) if frame.id_str() == "GEOB" => {
                    GeneralEncapsulatedObject::parse(&binary.data, GEOB_PARSING_MODE, frame.flags()).ok()
                }
                _ => None,
            })
            .filter_map(|object| object.descriptor)
            .collect()
    }

    /// Encodes a payload as a native Serato Vorbis comment value.
    fn native_value(description: &str, payload: &[u8]) -> String {
        let mut bytes = Vec::new();
        for field in [GEOB_MIME_TYPE, "", description] {
            bytes.extend_from_slice(field.as_bytes());
            bytes.push(0);
        }
        bytes.extend_from_slice(payload);
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn copies_flac_tags_and_serato_fields() {
        let directory = tempfile::tempdir().expect("creates directory");
        let source = directory.path().join("song.flac");
        fs::copy(test_fixtures::fixture("tagged_stereo_44100_16.flac"), &source).expect("copies fixture");
        let tagged = lofty::read_from_path(&source).expect("reads fixture tags");
        let mut comments = VorbisComments::from(tagged.primary_tag().expect("has comments").clone());
        comments.push("SERATO_ANALYSIS".to_string(), native_value("Serato Analysis", &[2, 1]));
        comments.push("SERATO_OVERVIEW".to_string(), native_value("Serato Overview", &[1, 5]));
        comments.push("MY_FIELD".to_string(), "custom".to_string());
        let picture = Picture::unchecked(vec![1, 2, 3])
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build();
        comments
            .insert_picture(picture, Some(PictureInformation::default()))
            .expect("adds picture");
        comments.save_to_path(&source, WriteOptions::default()).expect("saves");
        let destination = directory.path().join("song.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(tag.title().as_deref(), Some("Test Tone"));
        assert_eq!(tag.artist().as_deref(), Some("AudioBatch"));
        assert_eq!(tag.get_user_text("MY_FIELD"), Some("custom"));
        assert_eq!(tag.get_user_text("SERATO_OVERVIEW"), None);
        assert!(tag.get_user_text("SERATO_ANALYSIS").is_some());
        assert_eq!(geob_descriptions(&tag), vec!["Serato Analysis".to_string()]);
        assert_eq!(tag.into_iter().filter(|frame| frame.id_str() == "APIC").count(), 1);
    }

    #[test]
    fn copies_id3_frames_without_the_overview() {
        let directory = tempfile::tempdir().expect("creates directory");
        let source = directory.path().join("song.aif");
        write_destination(&source);
        let mut source_tag = Id3v2Tag::new();
        source_tag.set_title("Original".to_string());
        source_tag.insert(serato_frame("Serato Markers2", vec![1, 1, 0]));
        source_tag.insert(serato_frame("Serato Overview", vec![1, 5]));
        source_tag
            .save_to_path(&source, WriteOptions::default())
            .expect("saves source tag");
        let destination = directory.path().join("out.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(tag.title().as_deref(), Some("Original"));
        assert_eq!(geob_descriptions(&tag), vec!["Serato Markers2".to_string()]);
    }

    /// Returns the frame ids of a tag in sorted order.
    fn frame_ids(tag: &Id3v2Tag) -> Vec<String> {
        let mut ids: Vec<String> = tag.into_iter().map(|frame| frame.id_str().to_owned()).collect();
        ids.sort();
        ids
    }

    #[test]
    fn frames_that_id3v24_dropped_are_not_copied_from_an_older_tag() {
        let directory = tempfile::tempdir().expect("creates directory");
        let title = id3_latin1_text_body("Dated");
        let year = id3_latin1_text_body("2001");
        let mut frames = vec![
            RawId3Frame {
                id: b"TIT2",
                format_flags: 0,
                body: &title,
            },
            RawId3Frame {
                id: b"TYER",
                format_flags: 0,
                body: &year,
            },
        ];
        frames.extend(OBSOLETE_FRAMES.iter().map(|(id, body)| RawId3Frame {
            id,
            format_flags: 0,
            body,
        }));
        let source = mp3_with_raw_id3(
            &directory,
            "sine_mono_11025_32k.mp3",
            "legacy.mp3",
            &raw_id3v23_tag(&frames),
        );
        let destination = directory.path().join("copy.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(frame_ids(&tag), ["TDRC", "TIT2"]);
        assert_eq!(recording_date(&tag).as_deref(), Some("2001-03-15T12:45"));
    }

    #[test]
    fn a_date_that_cannot_join_the_year_is_dropped_with_its_frame() {
        let directory = tempfile::tempdir().expect("creates directory");
        let title = id3_latin1_text_body("Undated");
        let source = mp3_with_raw_id3(
            &directory,
            "sine_mono_11025_32k.mp3",
            "legacy.mp3",
            &raw_id3v23_tag(&[
                RawId3Frame {
                    id: b"TIT2",
                    format_flags: 0,
                    body: &title,
                },
                RawId3Frame {
                    id: b"TDAT",
                    format_flags: 0,
                    body: b"\x001503",
                },
                RawId3Frame {
                    id: b"TIME",
                    format_flags: 0,
                    body: b"\x001245",
                },
            ]),
        );
        let destination = directory.path().join("copy.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(frame_ids(&tag), ["TIT2"]);
    }

    #[test]
    fn an_id3v24_source_keeps_frames_with_the_dropped_ids() {
        let directory = tempfile::tempdir().expect("creates directory");
        let title = id3_text_body("Current");
        let size = id3_text_body("1234");
        let source = mp3_with_raw_id3(
            &directory,
            "sine_mono_11025_32k.mp3",
            "current.mp3",
            &raw_id3v24_tag(&[
                RawId3Frame {
                    id: b"TIT2",
                    format_flags: 0,
                    body: &title,
                },
                RawId3Frame {
                    id: b"TSIZ",
                    format_flags: 0,
                    body: &size,
                },
            ]),
        );
        let destination = directory.path().join("copy.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(frame_ids(&tag), ["TIT2", "TSIZ"]);
    }

    #[test]
    fn untagged_source_leaves_the_destination_untagged() {
        let directory = tempfile::tempdir().expect("creates directory");
        let destination = directory.path().join("out.aif");
        write_destination(&destination);

        copy_metadata(&test_fixtures::fixture("sine_stereo_44100_16.wav"), &destination).expect("copies");

        assert!(read_aiff_tag(&destination).is_none_or(|tag| tag.is_empty()));
    }

    #[test]
    fn vorbis_bpm_and_lyrics_become_their_id3_frames() {
        let directory = tempfile::tempdir().expect("creates directory");
        let source = directory.path().join("song.flac");
        fs::copy(test_fixtures::fixture("tagged_stereo_44100_16.flac"), &source).expect("copies fixture");
        let tagged = lofty::read_from_path(&source).expect("reads fixture tags");
        let mut comments = VorbisComments::from(tagged.primary_tag().expect("has comments").clone());
        comments.push("BPM".to_string(), "128".to_string());
        comments.push("LYRICS".to_string(), "Words".to_string());
        comments.save_to_path(&source, WriteOptions::default()).expect("saves");
        let destination = directory.path().join("song.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(tag.get_text(&FrameId::Valid(Cow::Borrowed("TBPM"))), Some("128"));
        let lyrics: Vec<(String, String)> = tag
            .unsync_text()
            .map(|frame| (frame.description.to_string(), frame.content.to_string()))
            .collect();
        assert_eq!(lyrics, vec![(LYRICS_DESCRIPTION.to_string(), "Words".to_string())]);
        assert_eq!(tag.get_user_text("BPM"), None);
        assert_eq!(tag.get_user_text("LYRICS"), None);
    }

    #[test]
    fn custom_mp4_fields_become_text_frames() {
        let directory = tempfile::tempdir().expect("creates directory");
        let source = directory.path().join("song.m4a");
        fs::copy(test_fixtures::fixture(test_fixtures::AAC_FIXTURE), &source).expect("copies fixture");
        let text = |value: &str| AtomData::UTF8(value.to_string());
        let field = |mean: &'static str, name: &'static str| AtomIdent::Freeform {
            mean: Cow::Borrowed(mean),
            name: Cow::Borrowed(name),
        };
        let binary = AtomData::Unknown {
            code: DataType::Reserved,
            data: vec![1, 2, 3],
        };
        let mut ilst = Ilst::new();
        let crates = vec![text("Warm Up"), text("Peak")];
        ilst.insert(Atom::from_collection(field("com.apple.iTunes", "Crate Names"), crates).expect("has values"));
        ilst.insert(Atom::new(
            field("com.apple.iTunes", "MusicBrainz Album Status"),
            text("Official"),
        ));
        ilst.insert(Atom::new(field("com.apple.iTunes", "MOOD"), text("Energetic")));
        ilst.insert(Atom::new(field("com.apple.iTunes", "Encoding Params"), binary));
        ilst.insert(Atom::new(field("org.example", "Private"), text("Not an iTunes field")));
        ilst.save_to_path(&source, WriteOptions::default()).expect("saves");
        let destination = directory.path().join("song.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(tag.get_user_text("CRATE NAMES"), Some("Warm Up\0Peak"));
        assert_eq!(tag.get_user_text("MUSICBRAINZ ALBUM STATUS"), Some("Official"));
        assert_eq!(tag.get_text(&FrameId::Valid(Cow::Borrowed("TMOO"))), Some("Energetic"));
        assert_eq!(
            tag.len(),
            3,
            "a mapped field is not repeated, and other fields are left out"
        );
    }

    #[test]
    fn mp4_tempo_and_cover_are_copied() {
        let directory = tempfile::tempdir().expect("creates directory");
        let source = directory.path().join("song.m4a");
        fs::copy(test_fixtures::fixture(test_fixtures::AAC_FIXTURE), &source).expect("copies fixture");
        let mut ilst = Ilst::new();
        ilst.set_title("Tone".to_string());
        ilst.insert(Atom::new(AtomIdent::Fourcc(*b"tmpo"), AtomData::SignedInteger(128)));
        ilst.insert_picture(Picture::unchecked(vec![1, 2, 3]).mime_type(MimeType::Png).build());
        ilst.save_to_path(&source, WriteOptions::default()).expect("saves");
        let destination = directory.path().join("song.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        assert_eq!(tag.title().as_deref(), Some("Tone"));
        assert_eq!(tag.get_text(&FrameId::Valid(Cow::Borrowed("TBPM"))), Some("128"));
        let picture_types: Vec<PictureType> = tag
            .into_iter()
            .filter_map(|frame| match frame {
                Frame::Picture(picture) => Some(picture.picture.pic_type()),
                _ => None,
            })
            .collect();
        assert_eq!(picture_types, vec![PictureType::CoverFront]);
    }

    #[test]
    fn url_with_a_utf16_description_stays_readable() {
        let directory = tempfile::tempdir().expect("creates directory");
        let destination = directory.path().join("out.aif");
        write_destination(&destination);
        let mut tag = Id3v2Tag::new();
        tag.insert(Frame::UserUrl(ExtendedUrlFrame::new(
            TextEncoding::UTF16,
            Cow::Borrowed("homepage"),
            Cow::Borrowed("https://example.com"),
        )));

        keep_urls_single_byte(&mut tag);
        tag.save_to_path(&destination, WriteOptions::default()).expect("saves");

        let tag = read_aiff_tag(&destination).expect("has a tag");
        let urls: Vec<(String, String)> = tag
            .into_iter()
            .filter_map(|frame| match frame {
                Frame::UserUrl(url) => Some((url.description.to_string(), url.content.to_string())),
                _ => None,
            })
            .collect();
        assert_eq!(urls, vec![("homepage".to_string(), "https://example.com".to_string())]);
    }

    #[test]
    fn flac_vendor_string_is_not_copied() {
        let directory = tempfile::tempdir().expect("creates directory");
        let destination = directory.path().join("out.aif");
        write_destination(&destination);

        copy_metadata(&test_fixtures::fixture("sine_stereo_48000_24.flac"), &destination).expect("copies");

        assert!(read_aiff_tag(&destination).is_none_or(|tag| tag.is_empty()));
    }

    #[test]
    fn missing_source_fails_instead_of_writing_untagged_output() {
        let directory = tempfile::tempdir().expect("creates directory");
        let missing = directory.path().join("missing.flac");
        let destination = directory.path().join("out.aif");
        write_destination(&destination);

        let error = copy_metadata(&missing, &destination).expect_err("missing source fails");
        assert!(matches!(error, MetadataError::OpenSource { .. }));
    }

    /// Returns the text of the recording date frame of a tag.
    fn recording_date(tag: &Id3v2Tag) -> Option<String> {
        tag.into_iter()
            .find(|frame| frame.id_str() == "TDRC")
            .and_then(|frame| match frame {
                Frame::Text(text) => Some(text.value.to_string()),
                Frame::Timestamp(date) => Some(date.timestamp.to_string()),
                _ => None,
            })
    }

    proptest! {
        #![proptest_config(proptest_config())]

        #[test]
        fn any_date_text_survives_the_copy(date in "[0-9]{4}(-[0-9]{2}){0,2}|[ -~äΩ]{1,24}") {
            let directory = tempfile::tempdir().expect("creates directory");
            let tag = raw_id3v24_tag(&[RawId3Frame {
                id: b"TDRC",
                format_flags: 0,
                body: &id3_text_body(&date),
            }]);
            let source = mp3_with_raw_id3(&directory, "sine_mono_11025_32k.mp3", "dated.mp3", &tag);
            let destination = directory.path().join("copy.aif");
            write_destination(&destination);

            copy_metadata(&source, &destination).expect("copies");

            let copied = read_aiff_tag(&destination).and_then(|tag| recording_date(&tag));
            prop_assert_eq!(copied, Some(date));
        }

        #[test]
        fn no_dropped_frame_survives_any_older_tag(
            selected in proptest::collection::vec(any::<bool>(), OBSOLETE_FRAMES.len()),
            with_year in any::<bool>(),
        ) {
            let directory = tempfile::tempdir().expect("creates directory");
            let title = id3_latin1_text_body("Kept");
            let year = id3_latin1_text_body("1999");
            let mut frames = vec![RawId3Frame { id: b"TIT2", format_flags: 0, body: &title }];
            if with_year {
                frames.push(RawId3Frame { id: b"TYER", format_flags: 0, body: &year });
            }
            frames.extend(
                OBSOLETE_FRAMES
                    .iter()
                    .zip(&selected)
                    .filter(|(_, selected)| **selected)
                    .map(|((id, body), _)| RawId3Frame { id, format_flags: 0, body }),
            );
            let source = mp3_with_raw_id3(
                &directory,
                "sine_mono_11025_32k.mp3",
                "legacy.mp3",
                &raw_id3v23_tag(&frames),
            );
            let destination = directory.path().join("copy.aif");
            write_destination(&destination);

            copy_metadata(&source, &destination).expect("copies");

            let tag = read_aiff_tag(&destination).expect("has a tag");
            let expected: &[&str] = if with_year { &["TDRC", "TIT2"] } else { &["TIT2"] };
            prop_assert_eq!(frame_ids(&tag), expected);
        }
    }
}

#[cfg(test)]
mod test_copy_malformed_tags {
    use std::fs;

    use lofty::iff::aiff::AiffFile;
    use lofty::prelude::Accessor;

    use super::*;
    use crate::aiff::AiffWriter;
    use crate::test_helpers::{
        ID3_COMPRESSION_FLAG, RawId3Frame, id3_text_body, id3_with_undersized_compressed_frame, mp3_with_raw_id3,
        raw_id3v24_tag,
    };

    /// Offset of the size field of the second frame, after the tag header, the one-byte first frame, and the id.
    const ID3_SECOND_FRAME_SIZE_OFFSET: usize = 25;

    /// Writes a short silent AIFF file to receive metadata.
    fn write_destination(path: &Path) {
        let file = fs::File::create(path).expect("creates destination");
        let mut writer = AiffWriter::new(file, 1, 44_100, 16).expect("starts writer");
        writer.write_planar(&[&[0.0_f32; 16]]).expect("writes");
        writer.finish().expect("finishes");
    }

    #[test]
    fn a_frame_lofty_rejects_does_not_drop_the_other_frames() {
        let directory = tempfile::tempdir().expect("creates directory");
        let source = mp3_with_raw_id3(
            &directory,
            "sine_stereo_44100_320k.mp3",
            "malformed.mp3",
            &id3_with_undersized_compressed_frame(),
        );
        let destination = directory.path().join("out.aif");
        write_destination(&destination);

        copy_metadata(&source, &destination).expect("copies the readable frames");

        let mut file = fs::File::open(&destination).expect("opens");
        let tag = AiffFile::read_from(&mut file, ParseOptions::new())
            .expect("parses")
            .id3v2()
            .cloned()
            .expect("output has a tag");
        assert_eq!(tag.title().as_deref(), Some("Salvaged Title"));
        assert_eq!(tag.artist().as_deref(), Some("Salvaged Artist"));
    }

    #[test]
    fn frame_sizes_that_overrun_the_tag_fail_instead_of_dropping_the_tags() {
        let directory = tempfile::tempdir().expect("creates directory");
        let title = id3_text_body("Title");
        let mut tag = raw_id3v24_tag(&[
            RawId3Frame {
                id: b"TXXX",
                format_flags: ID3_COMPRESSION_FLAG,
                body: &[0],
            },
            RawId3Frame {
                id: b"TIT2",
                format_flags: 0,
                body: &title,
            },
        ]);
        // Lofty rejects the compressed frame, and the title frame claims more bytes than the tag holds,
        // so the frame walker cannot salvage the tag either.
        tag[ID3_SECOND_FRAME_SIZE_OFFSET..ID3_SECOND_FRAME_SIZE_OFFSET + 4].copy_from_slice(&[0, 0, 1, 0]);
        let source = mp3_with_raw_id3(&directory, "sine_stereo_44100_320k.mp3", "overrun.mp3", &tag);
        let destination = directory.path().join("out.aif");
        write_destination(&destination);

        let error = copy_metadata(&source, &destination).expect_err("an unwalkable tag keeps the original");
        assert!(matches!(error, MetadataError::ReadSource { .. }), "{error:?}");
    }
}
