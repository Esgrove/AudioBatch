#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# Regenerates the audio fixtures used by the tests and the CI smoke test.
# Unless a special case says otherwise, tones are one second 1 kHz sines with a peak amplitude of 0.5, or -6.02 dBFS.
# Stereo tones carry the same signal on both channels and measure -6.02 LUFS integrated.
# Mono tones are analyzed as dual mono and therefore measure the same loudness.
# The files are committed so the tests do not depend on ffmpeg.
# Requires ffmpeg with the libmp3lame encoder, and uv to run the Python script that writes the Serato tag.

# Records the generator identity and tool versions before changing any fixture.
record_generation_provenance() {
    printf 'Fixture generator revision: '
    git rev-parse HEAD
    git status --short -- generate.sh serato_overview.py plugin_expected.py track_info.py
    ffmpeg -version
    uv --version
}

# Renders the tone with the given sample rate and channel count, followed by the output options and file name.
# Stereo tones evaluate the expression once per channel,
# because letting ffmpeg upmix a mono source attenuates each channel by 3 dB.
tone() {
    local sample_rate="$1"
    local channels="$2"
    shift 2
    local expression="$TONE"
    if [ "$channels" -eq 2 ]; then
        expression="${TONE}|${TONE}"
    fi
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "aevalsrc=${expression}:s=${sample_rate}:d=1" \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact "$@"
}

# Generates the ordinary formats, gapless edges, metadata, and intersample fixture in order.
generate_tone_fixtures() {
    tone 44100 2 -c:a pcm_s16le sine_stereo_44100_16.wav
    tone 48000 2 -c:a pcm_s24le sine_stereo_48000_24.wav
    tone 44100 1 -c:a pcm_s16le sine_mono_44100_16.wav
    tone 48000 1 -c:a pcm_s24le sine_mono_48000_24.wav
    tone 44100 2 -c:a pcm_f32le sine_stereo_44100_32f.wav
    tone 44100 2 -c:a pcm_u8 sine_stereo_44100_8.wav
    tone 96000 2 -c:a pcm_s16le sine_stereo_96000_16.wav
    tone 24000 1 -c:a pcm_s16le sine_mono_24000_16.wav
    tone 24000 1 -c:a pcm_s16be sine_mono_24000_16.aif
    tone 44100 2 -c:a pcm_s16be sine_stereo_44100_16.aif
    tone 48000 1 -c:a pcm_s24be sine_mono_48000_24.aif
    tone 44100 2 -c:a flac -sample_fmt s16 sine_stereo_44100_16.flac
    tone 48000 2 -c:a flac -sample_fmt s32 -bits_per_raw_sample 24 sine_stereo_48000_24.flac
    tone 44100 2 -c:a libmp3lame -b:a 320k sine_stereo_44100_320k.mp3
    tone 44100 2 -c:a libmp3lame -b:a 192k -joint_stereo 1 sine_joint_stereo_44100_192k.mp3
    tone 44100 1 -c:a libmp3lame -b:a 128k sine_mono_44100_128k.mp3

    # Gapless edge cases: an AAC tone whose priming and padding only the MP4 edit list records,
    # and an MP3 tone without the Xing frame, so no header states its delay or its length.
    tone 44100 2 -c:a aac -b:a 128k sine_stereo_44100_aac.m4a
    tone 44100 2 -write_xing 0 -c:a libmp3lame -b:a 192k sine_stereo_44100_192k_no_xing.mp3

    # MP3 tones below 32 kHz, whose MPEG-2 and MPEG-2.5 frames hold 576 samples instead of 1152.
    tone 22050 2 -c:a libmp3lame -b:a 64k sine_stereo_22050_64k.mp3
    tone 22050 2 -write_xing 0 -c:a libmp3lame -b:a 64k sine_stereo_22050_64k_no_xing.mp3
    tone 11025 1 -c:a libmp3lame -b:a 32k sine_mono_11025_32k.mp3

    # Tagged copy for metadata round-trip tests.
    tone 44100 2 -c:a flac -sample_fmt s16 \
        -metadata title="Test Tone" -metadata artist="AudioBatch" -metadata album="Fixtures" \
        -metadata comment="Custom comment" tagged_stereo_44100_16.flac

    # A short three channel tone, which processing refuses instead of dropping a channel.
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "aevalsrc=${TONE}|${TONE}|${TONE}:s=44100:d=0.25" \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact -c:a pcm_s16be sine_3ch_44100_16.aif

    # A quarter sample rate sine whose samples fall 45 degrees away from its peaks,
    # so the sample peak, the true peak, and the loudness all measure differently.
    # The samples reach 0.354, which is -9.03 dBFS, the waveform between them peaks near -6 dBTP,
    # and the K-weighting boost at 11 kHz raises the integrated loudness above both, to about -2.7 LUFS.
    INTERSAMPLE="0.5*sin(2*PI*11025*t+PI/4)"
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "aevalsrc=${INTERSAMPLE}|${INTERSAMPLE}:s=44100:d=1" \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact -c:a pcm_s24le intersample_stereo_44100_24.wav
}

# A single click at sample 11025 of half a second of silence,
# which shows whether decoding or processing moves the start of the audio.
# The MP3 encoder records its delay and padding in a Lavf tag, which Core Audio does not read.
click() {
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "aevalsrc=if(eq(n\,11025)\,0.9\,0):s=44100:d=0.5" \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact "$@"
}

# Two seconds of the tone swelling twice from a fifth of its level to full level,
# tagged with a synthetic rainbow Serato Overview by serato_overview.py, for the coloured waveform.
# The script writes the tag the way Serato stores it in each format, which ffmpeg cannot do:
# a GEOB frame in an ID3v2 tag for MP3 and AIFF, and a SERATO_OVERVIEW comment for FLAC.
# ffmpeg writes no ID3v2 tag of its own, so the script can add one.
serato_swell() {
    local output="${*: -1}"
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "aevalsrc=${SWELL}|${SWELL}:s=44100:d=2" \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact "$@"
    uv run --quiet --script serato_overview.py "$output"
}

# Generates the rainbow Serato Overview fixture in each Serato container format.
generate_serato_fixtures() {
    serato_swell -id3v2_version 0 -c:a libmp3lame -b:a 128k serato_rainbow_stereo_44100_128k.mp3
    serato_swell -c:a pcm_s16be serato_rainbow_stereo_44100_16.aif
    serato_swell -c:a flac -sample_fmt s16 serato_rainbow_stereo_44100_16.flac
}

# Generates the remaining processing inputs and their independent plugin expectations.
generate_processing_fixtures() {
    # Digital silence, which has no peak and no measurable loudness.
    ffmpeg -hide_banner -loglevel error -y -f lavfi -i "anullsrc=r=44100:cl=stereo:d=1" \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact -c:a pcm_s16le silence_stereo_44100_16.wav

    # A 1 kHz tone at half scale on the left and a 440 Hz tone at quarter scale on the right,
    # so the mid and the side of the signal both carry audio for the plugin processing tests.
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "aevalsrc=0.5*sin(2*PI*1000*t)|0.25*sin(2*PI*440*t):s=44100:d=1" \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact -c:a pcm_s16le stereo_split_44100_16.wav

    # The outputs the AudioBatch Test MS plugin in cpp/test-plugin/ must produce from the 16-bit tones,
    # computed outside any plugin host.
    uv run --quiet --script plugin_expected.py

    # Copies of the tones whose tags exercise the track information field rules.
    uv run --quiet --script track_info.py
    # Tagged AAC and Ogg Vorbis tones among them, for the formats that hold no Serato tags.
    # ffmpeg writes the Ogg comment as DESCRIPTION, which is the fallback of COMMENT.
    tone 44100 2 -c:a aac -b:a 128k \
        -metadata genre="Techno" -metadata album="M4A Album" -metadata date="2021" \
        -metadata comment="M4A comment" -metadata tmpo="124" track_info/tagged_aac.m4a
    tone 44100 2 -c:a vorbis -strict experimental \
        -metadata GENRE="Ambient" -metadata ALBUM="Ogg Album" -metadata DATE="2022-05-01" \
        -metadata COMMENT="Ogg comment" -metadata BPM="125" -metadata INITIALKEY="Gm" track_info/tagged_vorbis.ogg

    # A file with an audio extension that does not contain audio.
    printf 'not audio\n' > broken.wav
}

# Prints the usage of the generator.
usage() {
    cat << EOF
Usage: $(basename "$0") [OPTIONS]

Regenerate the committed audio fixtures with ffmpeg,
the Serato Overview tags and track information cases with uv, and the plugin expected outputs.

Options:
  -h, --help  Print this help and exit
EOF
}

# Parses the arguments, prints the help, or rejects an unknown argument, before any fixture changes.
parse_arguments() {
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                usage
                exit 0
                ;;
            *)
                echo "Unknown argument: $1" >&2
                usage >&2
                exit 1
                ;;
        esac
    done
}

# Records the provenance and regenerates every fixture group in order.
generate_fixtures() {
    cd "$DIR"
    record_generation_provenance
    TONE="0.5*sin(2*PI*1000*t)"
    generate_tone_fixtures
    click -c:a pcm_s16le click_mono_44100_16.wav
    click -c:a libmp3lame -b:a 320k click_mono_44100_320k.mp3
    SWELL="${TONE}*(0.6-0.4*cos(2*PI*t))"
    generate_serato_fixtures
    generate_processing_fixtures
    ls -l "$DIR"
}

parse_arguments "$@"
generate_fixtures
