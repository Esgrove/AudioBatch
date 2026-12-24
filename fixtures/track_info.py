#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["mutagen>=1.48.1"]
# ///
"""
Writes the track information field mapping cases into fixtures/track_info/.

Each case is a copy of a committed tone with tags that one field rule of both applications depends on:
which ID3 frames or Vorbis fields hold the tempo, key, year, and comment,
which tempo text is accepted, how surrounding whitespace is treated,
which text counts as a date, and which unusual but valid places hold the tags.
The unusual tags are written byte by byte, because mutagen would write them in the ordinary way.
The expected display values are written by hand in track_info_expected.tsv, independently of this script.

Run it with uv from the repository root, which installs the pinned mutagen version that writes the tags:

    uv run --script fixtures/track_info.py
"""

import shutil
import struct
import sys
from pathlib import Path

from mutagen.flac import FLAC, VCFLACDict
from mutagen.id3 import COMM, ID3, TBPM, TIT2, TXXX

FIXTURES = Path(__file__).resolve().parent
OUTPUT = FIXTURES / "track_info"
MP3_SOURCE = FIXTURES / "sine_stereo_44100_320k.mp3"
FLAC_SOURCE = FIXTURES / "sine_stereo_44100_16.flac"
# The smallest MP3 tone, for the cases with tags written byte by byte.
SMALL_MP3_SOURCE = FIXTURES / "sine_mono_11025_32k.mp3"
# The AIFF and WAV cases hold a tenth of a second of a 1 kHz square wave at half of full scale.
SAMPLE_RATE = 8000
SAMPLES = ([16_384] * 4 + [-16_384] * 4) * 100
# The version of ID3v2 whose frame sizes are plain integers.
ID3V23 = 3


def mp3_case(name: str, frames: list) -> None:
    """Copy the MP3 tone and give it an ID3v2.4 tag holding only the given frames."""
    path = OUTPUT / name
    shutil.copyfile(MP3_SOURCE, path)
    tag = ID3()
    for frame in frames:
        tag.add(frame)
    tag.save(path, v2_version=4)


def flac_case(name: str, fields: list[tuple[str, str]]) -> None:
    """Copy the FLAC tone and give it Vorbis comments holding only the given fields, in order."""
    path = OUTPUT / name
    shutil.copyfile(FLAC_SOURCE, path)
    audio = FLAC(path)
    audio.clear()
    tags = audio.tags
    if not isinstance(tags, VCFLACDict):
        sys.exit(f"{FLAC_SOURCE.name} has no Vorbis comments")
    for key, value in fields:
        tags.append((key, value))
    audio.save()


def syncsafe(size: int) -> bytes:
    """Return a size as the four bytes of seven bits each that ID3 tag headers use."""
    return bytes((size >> shift) & 0x7F for shift in (21, 14, 7, 0))


def text_frame(identifier: str, text: str) -> tuple[str, bytes]:
    """Return the id and the body of an ID3 frame with Latin-1 text."""
    return identifier, b"\0" + text.encode("latin-1")


def object_frame(description: str, data: bytes) -> tuple[str, bytes]:
    """Return the id and the body of a GEOB frame."""
    return "GEOB", b"\0application/octet-stream\0\0" + description.encode("latin-1") + b"\0" + data


def id3_tag(
    frames: list[tuple[str, bytes]],
    version: int = 4,
    *,
    plain_sizes: bool = False,
    extended_header: bytes = b"",
    padding: int = 0,
) -> bytes:
    """
    Return an ID3v2.3 or ID3v2.4 tag holding the given frames in order.

    The frame sizes are syncsafe in ID3v2.4, unless plain sizes are asked for.
    """
    body = extended_header
    for identifier, contents in frames:
        plain = version == ID3V23 or plain_sizes
        size = struct.pack(">I", len(contents)) if plain else syncsafe(len(contents))
        body += identifier.encode("ascii") + size + b"\0\0" + contents
    body += bytes(padding)
    flags = 0x40 if extended_header else 0
    return b"ID3" + bytes([version, 0, flags]) + syncsafe(len(body)) + body


def ape_tag(fields: list[tuple[str, str]]) -> bytes:
    """Return an APEv2 tag with a header, holding the given text fields in order."""
    items = b"".join(
        struct.pack("<II", len(value.encode()), 0) + key.encode("ascii") + b"\0" + value.encode()
        for key, value in fields
    )

    def descriptor(flags: int) -> bytes:
        return b"APETAGEX" + struct.pack("<IIII", 2000, len(items) + 32, len(fields), flags) + bytes(8)

    return descriptor(0xA0000000) + items + descriptor(0x80000000)


def id3v1_tag(album: str, year: str, comment: str, genre: int) -> bytes:
    """Return an ID3v1 tag without a title and an artist."""
    fields = ((album, 30), (year, 4), (comment, 30))
    return (
        b"TAG"
        + bytes(60)
        + b"".join(text.encode("latin-1").ljust(size, b"\0") for text, size in fields)
        + bytes([genre])
    )


def raw_mp3_case(name: str, head: bytes, tail: bytes = b"") -> None:
    """Write the frames of the small MP3 tone between the given tags."""
    audio = SMALL_MP3_SOURCE.read_bytes()
    if audio.startswith(b"ID3"):
        size = sum((byte & 0x7F) << shift for byte, shift in zip(audio[6:10], (21, 14, 7, 0), strict=True))
        audio = audio[10 + size :]
    (OUTPUT / name).write_bytes(head + audio + tail)


def chunk(identifier: bytes, contents: bytes, order: str) -> bytes:
    """Return a RIFF or IFF chunk with its padding, for the byte order of the container."""
    return identifier + struct.pack(f"{order}I", len(contents)) + contents + bytes(len(contents) % 2)


def aiff_case(name: str, chunks: list[tuple[bytes, bytes]]) -> None:
    """Write a short AIFF file with the given chunks after its audio."""
    # The sample rate is an 80-bit float: the exponent of the highest bit, then a 64-bit mantissa.
    exponent = SAMPLE_RATE.bit_length() - 1
    rate = struct.pack(">HQ", 16_383 + exponent, SAMPLE_RATE << (63 - exponent))
    common = struct.pack(">hIh", 1, len(SAMPLES), 16) + rate
    parts = [(b"COMM", common), (b"SSND", bytes(8) + struct.pack(f">{len(SAMPLES)}h", *SAMPLES)), *chunks]
    body = b"AIFF" + b"".join(chunk(identifier, contents, ">") for identifier, contents in parts)
    (OUTPUT / name).write_bytes(chunk(b"FORM", body, ">"))


def wav_case(name: str, chunks: list[tuple[bytes, bytes]]) -> None:
    """Write a short WAV file with the given chunks after its audio."""
    layout = struct.pack("<HHIIHH", 1, 1, SAMPLE_RATE, 2 * SAMPLE_RATE, 2, 16)
    parts = [(b"fmt ", layout), (b"data", struct.pack(f"<{len(SAMPLES)}h", *SAMPLES)), *chunks]
    body = b"WAVE" + b"".join(chunk(identifier, contents, "<") for identifier, contents in parts)
    (OUTPUT / name).write_bytes(chunk(b"RIFF", body, "<"))


def write_unusual_dates() -> None:
    """Write dates that are no timestamps, in ID3v2.4 and ID3v2.3."""
    for name, date in (
        ("date_with_day_first.mp3", "2021-25-12"),
        ("date_range.mp3", "1999-2001"),
        ("date_with_slashes.mp3", "2021/05/03"),
        ("date_with_month_name.mp3", "May 2021"),
    ):
        raw_mp3_case(name, id3_tag([text_frame("TDRC", date)]))
    raw_mp3_case("date_with_spaces_id3v23.mp3", id3_tag([text_frame("TYER", "2021 05 03")], version=ID3V23))
    # TDAT holds the day before the month, so this one gives month 25.
    raw_mp3_case(
        "date_with_swapped_tdat_id3v23.mp3",
        id3_tag([text_frame("TYER", "2021"), text_frame("TDAT", "1225")], version=ID3V23),
    )


def write_foreign_objects() -> None:
    """Write tags with several GEOB frames of other applications beside the track information."""
    fields = [text_frame("TBPM", "123"), text_frame("TKEY", "Dm"), text_frame("TALB", "Object Album")]
    objects = [object_frame(f"Other application {number}", bytes([number] * 8)) for number in range(3)]
    raw_mp3_case("two_foreign_objects.mp3", id3_tag([*objects[:2], *fields]))
    raw_mp3_case("three_foreign_objects.mp3", id3_tag([*fields, *objects]))
    aiff_case("two_foreign_objects.aif", [(b"ID3 ", id3_tag([*fields, *objects[:2]]))])
    aiff_case("three_foreign_objects.aif", [(b"ID3 ", id3_tag([*objects, *fields]))])


def write_rare_layouts() -> None:
    """Write tags in places and forms that only few applications use."""
    fields = [text_frame("TBPM", "123"), text_frame("TKEY", "Dm"), text_frame("TALB", "Rare Album")]
    # The text chunks of AIFF, without an ID3 tag.
    aiff_case(
        "aiff_text_chunks.aif",
        [(b"NAME", b"Chunk title"), (b"AUTH", b"Chunk artist"), (b"ANNO", b"Annotation"), (b"ANNO", b"Second")],
    )
    # Text chunks should be ASCII, but older applications wrote Latin-1, some with zeros at the end.
    aiff_case(
        "aiff_latin1_chunks.aif", [(b"NAME", "Café".encode("latin-1")), (b"ANNO", "Ångström\0\0".encode("latin-1"))]
    )
    # An ID3 tag of a broadcast wave file, whose extension few libraries know.
    wav_case("broadcast_wave.bwf", [(b"id3 ", id3_tag(fields))])
    # The extended header of ID3v2.3 does not count its own size field, unlike the one of ID3v2.4.
    extended = struct.pack(">IHI", 6, 0, 16)
    raw_mp3_case("extended_header_id3v23.mp3", id3_tag(fields, version=ID3V23, extended_header=extended, padding=16))
    # An APEv2 tag at the end of an MP3 file.
    ape = [("Album", "Ape Album"), ("BPM", "124"), ("KEY", "Em"), ("Year", "2018"), ("Comment", "Ape comment")]
    raw_mp3_case("ape_tag.mp3", b"", ape_tag(ape))
    # An ID3v1 tag behind an ID3v2 tag that holds only padding.
    raw_mp3_case("id3v1_behind_padding.mp3", id3_tag([], padding=64), id3v1_tag("Old Album", "1998", "Old comment", 18))
    # The plain frame sizes that old versions of iTunes wrote into ID3v2.4 tags, which differ from 128 bytes on.
    title = text_frame("TIT2", "Long title " * 30)
    raw_mp3_case("plain_frame_sizes.mp3", id3_tag([title, *fields], plain_sizes=True, padding=32))


def main() -> None:
    """Write every case, replacing earlier copies."""
    OUTPUT.mkdir(exist_ok=True)
    # The tempo and key only in TXXX frames, which some taggers write instead of TBPM and TKEY.
    mp3_case(
        "txxx_bpm_and_key.mp3",
        [
            TIT2(encoding=3, text="TXXX fields"),
            TXXX(encoding=3, desc="BPM", text="128"),
            TXXX(encoding=3, desc="INITIALKEY", text="Am"),
        ],
    )
    # A tempo with a plus sign, which the strict number rule rejects.
    mp3_case("bpm_with_plus_sign.mp3", [TBPM(encoding=3, text="+128")])
    # An iTunes normalization comment with a description before the ordinary comment without one.
    mp3_case(
        "described_comment_first.mp3",
        [
            COMM(encoding=3, lang="eng", desc="iTunNORM", text=" 00000A3F 00000A3F"),
            COMM(encoding=3, lang="eng", desc="", text="Ordinary comment"),
        ],
    )
    # A tempo followed by a line break, which the strict number rule rejects.
    flac_case("bpm_with_line_break.flac", [("BPM", "128\n")])
    # The key in KEY and the year in YEAR, without INITIALKEY or DATE.
    flac_case("vorbis_key_and_year.flac", [("KEY", "F#m"), ("YEAR", "2019")])
    # INITIALKEY and DATE win over KEY and YEAR whatever their order.
    flac_case(
        "vorbis_preferred_fields.flac",
        [("KEY", "F#m"), ("INITIALKEY", "Gm"), ("YEAR", "2019"), ("DATE", "2021-03-04")],
    )
    # A date that does not start with a year, shown as written.
    flac_case("date_without_year.flac", [("DATE", "  Spring 2020 ")])
    # Text fields with surrounding whitespace, shown trimmed.
    flac_case(
        "padded_text.flac",
        [("ALBUM", "  Padded Album "), ("GENRE", "\tHouse "), ("COMMENT", " Spaced comment  "), ("BPM", " 126.5\t")],
    )
    write_unusual_dates()
    write_foreign_objects()
    write_rare_layouts()


if __name__ == "__main__":
    main()
