#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["mutagen==1.47.0"]
# ///
"""
Writes the track information field mapping cases into fixtures/track_info/.

Each case is a copy of a committed tone with tags that one field rule of both applications depends on:
which ID3 frames or Vorbis fields hold the tempo, key, year, and comment,
which tempo text is accepted, and how surrounding whitespace is treated.
The expected display values are written by hand in track_info_expected.tsv, independently of this script.

Run it with uv from the repository root, which installs the pinned mutagen version that writes the tags:

    uv run --script fixtures/track_info.py
"""

import shutil
import sys
from pathlib import Path

from mutagen.flac import FLAC, VCFLACDict
from mutagen.id3 import COMM, ID3, TBPM, TIT2, TXXX

FIXTURES = Path(__file__).resolve().parent
OUTPUT = FIXTURES / "track_info"
MP3_SOURCE = FIXTURES / "sine_stereo_44100_320k.mp3"
FLAC_SOURCE = FIXTURES / "sine_stereo_44100_16.flac"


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


if __name__ == "__main__":
    main()
