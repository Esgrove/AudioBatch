//! Copies the descriptive chunks of an AIFF source onto processed AIFF output.
//!
//! An AIFF file names its audio, describes its markers and loops, and carries notes in chunks of its own,
//! separately from an `ID3v2` tag.
//! Processing keeps the frame positions of the source, so the chunks stay valid and are copied byte for byte.
//! They go after the sample data, in the order of the source.
//! Chunks of applications, such as `APPL`, describe data only their application understands and are left out.

use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};

/// Chunks that are copied: the name, author, copyright, annotations, markers, comments, and instrument settings.
const DESCRIPTIVE_CHUNKS: [[u8; 4]; 7] = [*b"NAME", *b"AUTH", *b"(c) ", *b"ANNO", *b"MARK", *b"COMT", *b"INST"];

/// Most bytes that are copied, shared with the C++ application, so a damaged source cannot fill the memory.
const MAXIMUM_COPIED_BYTES: u64 = 16 * 1024 * 1024;

/// Size of the id and the length field in front of every chunk body.
const CHUNK_HEADER_BYTES: u64 = 8;

/// Size of the `FORM` header and its form type, which the first chunk follows.
const FORM_HEADER_BYTES: u64 = 12;

/// Reads the descriptive chunks of an AIFF or AIFF-C file with their headers and padding, ready to be appended.
///
/// The result is empty for another file format, and a chunk that runs past the end of the file is left out.
///
/// # Errors
///
/// Returns an error when the source cannot be read.
pub fn read_descriptive_chunks<R: Read + Seek>(source: &mut R) -> io::Result<Vec<u8>> {
    let mut copied = Vec::new();
    let length = source.seek(SeekFrom::End(0))?;
    let Some(form_end) = read_form_end(source, length)? else {
        return Ok(copied);
    };
    let end = form_end.min(length);
    let mut position = FORM_HEADER_BYTES;
    while position + CHUNK_HEADER_BYTES <= end {
        source.seek(SeekFrom::Start(position))?;
        let mut identifier = [0; 4];
        let mut size = [0; 4];
        source.read_exact(&mut identifier)?;
        source.read_exact(&mut size)?;
        let body_bytes = u64::from(u32::from_be_bytes(size));
        let body_end = position + CHUNK_HEADER_BYTES + body_bytes;
        if body_end > end {
            break;
        }
        let padding = body_bytes % 2;
        if DESCRIPTIVE_CHUNKS.contains(&identifier) {
            if copied.len() as u64 + CHUNK_HEADER_BYTES + body_bytes + padding > MAXIMUM_COPIED_BYTES {
                tracing::warn!(
                    chunk = %identifier.escape_ascii(),
                    body_bytes,
                    "Skipping an AIFF chunk that is too large to copy"
                );
            } else {
                copied.extend_from_slice(&identifier);
                copied.extend_from_slice(&size);
                source.by_ref().take(body_bytes).read_to_end(&mut copied)?;
                if padding == 1 {
                    copied.push(0);
                }
            }
        }
        position = body_end + padding;
    }
    Ok(copied)
}

/// Appends chunks to a finished AIFF file and adds their size to its `FORM` header.
///
/// # Errors
///
/// Returns an error when the output is not an AIFF file, would outgrow the 32-bit sizes of the format,
/// or cannot be read or written.
pub fn append_chunks<W: Read + Write + Seek>(output: &mut W, chunks: &[u8]) -> io::Result<()> {
    let length = output.seek(SeekFrom::End(0))?;
    if read_form_end(output, length)? != Some(length) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "The output is not a complete AIFF file",
        ));
    }
    let form_bytes = u32::try_from(length + chunks.len() as u64 - CHUNK_HEADER_BYTES)
        .map_err(|_| io::Error::new(ErrorKind::FileTooLarge, "The chunks do not fit into an AIFF file"))?;
    output.seek(SeekFrom::Start(length))?;
    output.write_all(chunks)?;
    output.seek(SeekFrom::Start(4))?;
    output.write_all(&form_bytes.to_be_bytes())?;
    output.flush()
}

/// Returns the position where the `FORM` chunk of an AIFF or AIFF-C file ends, or `None` for another format.
fn read_form_end<R: Read + Seek>(source: &mut R, length: u64) -> io::Result<Option<u64>> {
    if length < FORM_HEADER_BYTES {
        return Ok(None);
    }
    let mut identifier = [0; 4];
    let mut size = [0; 4];
    let mut form_type = [0; 4];
    source.seek(SeekFrom::Start(0))?;
    source.read_exact(&mut identifier)?;
    source.read_exact(&mut size)?;
    source.read_exact(&mut form_type)?;
    let is_aiff = identifier == *b"FORM" && matches!(&form_type, b"AIFF" | b"AIFC");
    Ok(is_aiff.then(|| CHUNK_HEADER_BYTES + u64::from(u32::from_be_bytes(size))))
}

#[cfg(test)]
mod test_aiff_chunks {
    use std::io::Cursor;

    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    /// One chunk with its header and padding.
    fn chunk(identifier: [u8; 4], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(body.len()).expect("a short body");
        let mut bytes = [identifier.as_slice(), &size.to_be_bytes(), body].concat();
        if body.len() % 2 == 1 {
            bytes.push(0);
        }
        bytes
    }

    /// A file of the form type with the chunks, whose `FORM` size covers the whole file.
    fn form(form_type: [u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
        chunk(*b"FORM", &[form_type.as_slice(), &chunks.concat()].concat())
    }

    /// The descriptive chunks of a file in memory.
    fn read(bytes: &[u8]) -> Vec<u8> {
        read_descriptive_chunks(&mut Cursor::new(bytes)).expect("reads from memory")
    }

    #[test]
    fn descriptive_chunks_keep_their_order_and_bytes() {
        let name = chunk(*b"NAME", b"Odd");
        let markers = chunk(*b"MARK", &[0, 0]);
        let first = chunk(*b"ANNO", b"First");
        let empty = chunk(*b"ANNO", b"");
        let chunks = [
            chunk(*b"COMM", &[0; 18]),
            name.clone(),
            chunk(*b"APPL", b"stoc"),
            markers.clone(),
            chunk(*b"SSND", &[0; 9]),
            first.clone(),
            empty.clone(),
        ];
        let expected = [name, markers, first, empty].concat();
        assert_eq!(read(&form(*b"AIFF", &chunks)), expected);
        assert_eq!(read(&form(*b"AIFC", &chunks)), expected);
        assert_eq!(read(&form(*b"8SVX", &chunks)), b"");
        assert_eq!(read(b"RIFF"), b"");
    }

    #[test]
    fn a_chunk_past_the_end_is_left_out() {
        let name = chunk(*b"NAME", b"Name");
        let mut bytes = form(*b"AIFF", &[name.clone(), chunk(*b"ANNO", b"Note")]);
        let complete = bytes.clone();
        bytes.pop();
        assert_eq!(read(&bytes), name, "a body cut by the end of the file");
        let mut bytes = complete;
        bytes.extend(chunk(*b"AUTH", b"Not in the form"));
        assert_eq!(read(&bytes), [name, chunk(*b"ANNO", b"Note")].concat());
    }

    #[test]
    fn chunks_past_the_size_limit_are_skipped() {
        let large = vec![7; usize::try_from(MAXIMUM_COPIED_BYTES - 2 * CHUNK_HEADER_BYTES - 4).expect("fits")];
        let name = chunk(*b"NAME", b"Name");
        let fitting = chunk(*b"ANNO", &large);
        let exact = [name.clone(), fitting].concat();
        assert_eq!(exact.len() as u64, MAXIMUM_COPIED_BYTES);
        let too_many = form(*b"AIFF", &[exact.clone(), chunk(*b"AUTH", b"")]);
        assert_eq!(read(&too_many), exact);
        let author = chunk(*b"AUTH", b"Me");
        let too_large = form(
            *b"AIFF",
            &[
                name.clone(),
                chunk(*b"ANNO", &[large, vec![0]].concat()),
                author.clone(),
            ],
        );
        assert_eq!(
            read(&too_large),
            [name, author].concat(),
            "a later chunk that fits is copied"
        );
    }

    #[test]
    fn appending_requires_a_complete_aiff_file() {
        let name = chunk(*b"NAME", b"Name");
        for mut bytes in [b"RIFF".to_vec(), form(*b"WAVE", &[]), form(*b"AIFF", &[vec![0]])] {
            let before = bytes.clone();
            assert!(append_chunks(&mut Cursor::new(&mut bytes), &name).is_err());
            assert_eq!(bytes, before);
        }
    }

    proptest! {
        #[test]
        fn appended_chunks_read_back_unchanged(
            contents in vec((0..DESCRIPTIVE_CHUNKS.len(), vec(any::<u8>(), 0..20)), 0..8),
        ) {
            let chunks: Vec<Vec<u8>> = contents
                .iter()
                .filter_map(|(index, body)| Some(chunk(*DESCRIPTIVE_CHUNKS.get(*index)?, body)))
                .collect();
            let audio = [chunk(*b"COMM", &[0; 18]), chunk(*b"SSND", &[0; 11])];
            let mut output = Cursor::new(form(*b"AIFF", &audio));
            append_chunks(&mut output, &chunks.concat()).expect("appends");
            let output = output.into_inner();
            prop_assert_eq!(&output, &form(*b"AIFF", &[audio.concat(), chunks.concat()]));
            prop_assert_eq!(read(&output), chunks.concat());
        }

        #[test]
        fn arbitrary_files_are_read_within_their_length(body in vec(any::<u8>(), 0..64)) {
            let bytes = form(*b"AIFF", &[body]);
            prop_assert!(read(&bytes).len() <= bytes.len());
        }
    }
}
