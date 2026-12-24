# Test Fixtures

Small committed audio files that the C++ and the Rust test suites both read in place,
so the two applications are tested against the same audio and must measure the same values.
The C++ tests locate them relative to the source tree, and the Rust tests through the `test-fixtures` crate.
Tests that modify a file work on a copy in a temporary folder, so the committed files never change.

The files are committed, so the tests do not depend on ffmpeg.
Regenerate them with:

```shell
./generate.sh
```

Run this command from `fixtures/`.
It needs ffmpeg with the libmp3lame encoder, and uv for the Python scripts.
It regenerates the ordinary tones and special cases, synthetic Overview tags, and plugin expected outputs only.
It does not regenerate the real metadata samples,
metric or spectral expectations, normalization or benchmark collections,
or checksum manifests.
When a fixture changes, review its dependent expectations in both applications as described below.

## Musical Key Expectations

`camelot_keys.tsv` lists original key tag text and its expected Camelot key, separated by a tab.
A `-` expectation means the input cannot be mapped, and `#` starts a comment line.
Both applications read this independent table in their formatting tests.
It covers major and minor keys, enharmonic sharps and flats, Unicode accidentals,
Camelot and Open Key notation, whitespace, and invalid values.
The mapping adds a Camelot equivalent for display without changing the original tag spelling.

## Track Information Expectations

`track_info_expected.tsv` lists the tempo, key, year, genre, album, and comment
that both applications must read from each fixture, with `-` for an absent field.
The values were written by hand from the tags each fixture was given.
`track_info/` holds the cases, tagged copies of the tones in MP3, FLAC, AIFF, WAV, AAC M4A, and Ogg Vorbis.
They cover the TXXX tempo and key frames, a described ID3 comment ahead of the ordinary one,
tempo text that the strict number rule rejects, the KEY and YEAR fallbacks of INITIALKEY and DATE,
a date that does not start with a year, and surrounding whitespace.
Others hold dates that are not timestamps, `GEOB` objects of other applications,
and tags in rare places and forms: AIFF text chunks, a broadcast wave file, an extended ID3v2.3 header,
an APE tag, an ID3v1 tag behind an empty ID3v2 tag, and the plain frame sizes that old versions of iTunes wrote.
The CLI contracts also normalize these and check that the copied tag holds the same text.
`track_info.py` writes the MP3 and FLAC cases with mutagen, and those that mutagen cannot write byte by byte.
`generate.sh` writes the M4A and Ogg files with ffmpeg.

## Source Metric Expectations

`metrics_expected.py` computes the source statistics with NumPy and SciPy, independently of both applications,
into `metrics_expected.json`, which both test suites read.
It covers the PCM16 fixtures and exact float32 synthetic signals:
mono, identical and inverted stereo, different tones, DC, one silent channel, stereo silence, multichannel,
and samples exactly at positive and negative full scale.
PLR and PSR come from its own K-weighting, gating, and true-peak interpolation, and are checked within 0.001 dB.
The metric definitions are in the project READMEs.

Regenerate with `uv run --script fixtures/metrics_expected.py` from the root,
or verify without writing with `--check`.
Both modes require jq in the path to format the expected JSON.

## Input Identities

`checksums.sha256` records the exact bytes and inventory of the ordinary fixtures,
real metadata samples, plugin expected outputs, and track information cases.
Spectral inputs have their own generator byte check and are not included in this manifest.
Check it from this directory with `sha256sum --check checksums.sha256`.
The Rust `test-fixtures` tests also check it, and reject missing expectations or added, removed, or changed audio files.
Downloaded normalization files are checked against their existing Git LFS SHA-256 object IDs by the decoder diagnostic test.
Their hashes are not duplicated in this manifest.

The Rust in-memory signal corpus has a separate, shared manifest at `../crates/core/tests/golden/input/signals.txt`,
independent of the measurement snapshots.
Its 88 cases cover every generated kind and sample rate, the channel-count corpus, and short block boundaries.
The canonical PCM SHA-256 input is `AudioBatch PCM SHA-256 v1` followed by a NUL byte,
then the sample rate and channel count as little-endian `u32`, the frame count as little-endian `u64`,
and every channel's ordered `f32` sample bits in little-endian, channel-major order.
It preserves signed zero and subnormals, rejects nonfinite samples and unequal planes,
and does not depend on decoder packet boundaries.
The initial manifest was captured on Windows.
The historical cross-platform comparison in
[Analysis performance](../docs/performance.md#windows-and-macos-numerical-differences)
reports matching macOS identities for its tested revision and inventory.
That report does not verify later fixture changes, so repeat identity checks on both platforms for a new capture.
These hashes prove input identity, not measurement correctness.

From the repository root, verify inputs and capture diagnostic reports without changing any expectations:

```shell
cargo test -p test-fixtures test_identity --lib -- --show-output
cargo test -p audiobatch-core generated_inputs_have_shared_identities --lib -- --show-output
AUDIOBATCH_DIAGNOSTICS_DIR=target/numerical-diagnostics/debug cargo test -p audiobatch-core numerical_diagnostics_ --lib -- --ignored
AUDIOBATCH_DIAGNOSTICS_DIR=target/numerical-diagnostics/release cargo test --release -p audiobatch-core numerical_diagnostics_ --lib -- --ignored
```

Identity checks list green matches and totals, or red mismatches with only the changed, missing, or unexpected entries.
Ordering, line-ending, and final-newline differences still fail the exact text comparison.
Use `NO_COLOR=1` for plain text, or `CLICOLOR_FORCE=1` to enable colors in captured output.

Diagnostic paths are relative to the repository root, unless an absolute path is supplied.
Reports separate source bytes, stream properties, decoded PCM, coefficient and filter-state bits,
per-frame and block energies, gate membership, pre-log energy, and loudness and history bits.
The decoder report includes whether normalization audio was downloaded and records rejected files and decode notices.
Lossy decoded-PCM hashes are diagnostic evidence, not new platform-specific pass expectations.
Compare matching commits, lockfiles, compiler versions, profiles, and CPU settings before locating the first differing stage.
Repeat with `RUSTFLAGS=""` for the portable CI setting.
This does not disable runtime SIMD dispatch.
The Rust CI build runs core tests in debug and release.
Its Windows job downloads and requires the full normalization collection.
The macOS Rust jobs leave it as LFS pointers, while the separate macOS parity workflow downloads and requires it.
Numerical diagnostic reports are captured manually with the commands above, not uploaded by the current workflows.
Rust decoder diagnostics support AAC and ALAC.
These must not be run through JUCE on Windows.

## Regeneration Provenance

Installing a newer ffmpeg or Python package does not alter committed fixtures used by existing tests.
Regeneration is an intentional change.
Ffmpeg's bitexact flags do not guarantee identical bytes across encoder versions and builds.
`generate.sh` prints the repository revision, modified generator paths, ffmpeg version and build configuration,
and uv version before writing fixtures.
Retain this output and record the resolved Python interpreter and package versions
when regenerating through Python scripts.
Compare byte hashes and decoded PCM before deciding whether differences are metadata-only or changed audio.
Do not regenerate fixtures or accept new input hashes merely to make measurement failures pass.

After reviewing an intentional input change, capture only the affected manifest test from the repository root:

```shell
UPDATE_INPUT_IDENTITIES=1 cargo test -p test-fixtures committed_fixture_bytes_have_shared_identities --lib
UPDATE_INPUT_IDENTITIES=1 cargo test -p audiobatch-core generated_inputs_have_shared_identities --lib
```

Then rerun the verification commands with the capture variable unset, and verify both platforms.
Do not enable capture for the whole helper suite, whose missing and changed manifest tests must fail closed.
`UPDATE_INPUT_IDENTITIES` is separate from `UPDATE_GOLDEN` and never changes measured-output expectations.
The committed-fixture capture rewrites the whole checksum inventory,
so review every changed entry against the intended scope.
Review and regenerate affected `metrics_expected.json` values, plugin outputs, and regression goldens separately,
and update dependent expectations in the C++ tests and Rust `test-fixtures` crate.
Do not accept changed measurements merely because recaptured input hashes now match.

## Spectrogram Expectations

`spectrogram_expected/` holds short mono and stereo PCM16 inputs at 44.1, 48, and 96 kHz,
with silence, calibrated tones, anti-phase stereo, DC, Nyquist, and broadband noise limited at 16 or 18 kHz.
Its `expected.json` records sparse linear-frequency powers and Mel landmarks calculated independently with NumPy.
The C++ spectral tests and Rust `crates/core/tests/spectrogram.rs` read these inputs and expectations directly.
Rust `crates/core/tests/shared_cache.rs` also uses them to check C++/Rust cache interoperability
when `AUDIOBATCH_CPP_TESTS` points to the C++ test executable.
Both applications share `spectrogram_cache` and its `SPEC` codec.
The FFT libraries may produce a one-intensity-step difference in at most one cell per hundred,
and the shared-cache tests measure that bound rather than assuming exact grids.

Regenerate with `uv run --script fixtures/spectrogram_expected.py` from the repository root.
It formats `expected.json` with jq, as `cargo xtask format` does, so it needs jq in the path.
Use `--check` to verify every generated byte without writing files.
The fixtures workflow runs that check so generator changes cannot silently leave stale expectations.

## Tones

Unless the name says otherwise, every tone is one second of a 1 kHz sine with a peak amplitude of 0.5,
which is -6.02 dBFS.
Stereo tones carry the same signal on both channels and measure -6.02 LUFS integrated,
and mono tones are analyzed as dual mono, so they measure the same loudness.

The names give the channels, the sample rate, and the bit depth or the bitrate,
such as `sine_stereo_48000_24.wav` or `sine_mono_44100_128k.mp3`.
The tones cover WAV, AIFF, FLAC, MP3, and AAC in M4A,
at 11.025, 22.05, 24, 44.1, 48, and 96 kHz, with 8, 16, and 24 bit integer and 32 bit float samples.

## Special Cases

| File                                     | What it tests                                                             |
| ---------------------------------------- | ------------------------------------------------------------------------- |
| `sine_stereo_44100_aac.m4a`              | AAC priming and padding that only the MP4 edit list records               |
| `sine_stereo_44100_192k_no_xing.mp3`     | An MP3 without the Xing frame, so no header states its delay or length    |
| `sine_stereo_22050_64k.mp3` and `sine_mono_11025_32k.mp3` | MPEG-2 and MPEG-2.5, whose frames hold 576 samples instead of 1152        |
| `sine_stereo_22050_64k_no_xing.mp3`      | The same without the Xing frame                                           |
| `sine_joint_stereo_44100_192k.mp3`       | Joint stereo MP3 decoding                                                 |
| `tagged_stereo_44100_16.flac`            | Tag reading and the metadata round trip                                   |
| `sine_3ch_44100_16.aif`                  | Three channels, which processing and the preview refuse                   |
| `intersample_stereo_44100_24.wav`        | Sample peak, true peak, and loudness that all differ                      |
| `sine_stereo_44100_8.wav`                | Unsigned 8-bit PCM, which normalization writes as 16-bit output           |
| `click_mono_44100_16.wav` and `click_mono_44100_320k.mp3` | A single click at sample 11025, which shows any shift of the audio start  |
| `serato_rainbow_stereo_44100_*`          | A synthetic rainbow Serato Overview tag in MP3, AIFF, and FLAC            |
| `silence_stereo_44100_16.wav`            | Digital silence, with no peak and no measurable loudness                  |
| `stereo_split_44100_16.wav`              | Different left and right tones, so mid and side both carry audio          |
| `broken.wav`                             | A file with an audio extension that holds no audio                        |

The intersample tone is a quarter sample rate sine whose samples fall 45 degrees from its peaks.
Its samples reach -9.03 dBFS, the waveform between them peaks near -6 dBTP,
and the K-weighting boost at 11 kHz raises its integrated loudness to about -2.7 LUFS.

ffmpeg cannot write Serato tags, so `serato_overview.py` adds the Overview tag the way Serato stores it:
a GEOB frame in an ID3v2 tag for MP3 and AIFF, and a `SERATO_OVERVIEW` comment for FLAC.

## Real Metadata Samples

`metadata/` holds nine short loop samples with original ordinary tags and Serato analysis:
`dmt_drum_127_26A`, `RK6_beat_loop_01_126_c`, and `shs_ot_synth_127_mallet_F`,
each in AIFF, FLAC, and MP3.
These are supplied recordings, not outputs of `generate.sh`.
Keep their bytes unchanged.

`metadata/expected.json` records independent, per-file expectations inspected from the container bytes.
Both implementations check ordinary tags, Analysis versions, Autotags BPM and gain,
cue slots and exact millisecond positions, saved loops, track and marker colours,
BPM lock, dedicated beatgrid anchors, and the Overview raster.
Its FNV-1a checksum covers every raw palette cell, excluding the two-byte header,
and sampled slices also check decoded colours and background fallback.
The sampled `rgb` fields pin the same exact final packed RGB in both implementations,
without a one-component tolerance.
Both normalize components to binary32 and round to the nearest integer, with halfway components rounded upward.
Tests also check those colours after cache decoding and through the waveform gradient or column API.
Source SHA-256 checks prevent the tests or metadata-copy operations from modifying the originals.

Cue positions differ between formats, so no cross-format timing tolerance is used.
All three RK6 files have BPM lock enabled.
The synth AIFF has a locked saved loop named `loop` from **-5 ms to 7555 ms**,
which must remain signed rather than being clamped or interpreted as a large positive timestamp.
The synth FLAC and MP3 also have locked loops, with their own exact positions.
The dmt cues include `Kick`, `Snare`, and `Fill`, and the synth's first cue is named `1`.
Other cue labels are empty.
Labels retain the exact source text, including whitespace and empty strings.
Any timestamp fallback belongs to presentation, not parsed metadata.
ASCII Autotags numbers and final BPM retain binary64 precision.
Beatgrid's stored binary32 values widen exactly for comparisons with the shared numeric expectations,
which must never be narrowed to binary32.
Ordinary BPM and Serato BPM are separate expectations.
The synth's dedicated terminal beatgrid BPM is about 96.81 even though its ordinary BPM is 126.97.
RK6 uses `Abm` in ID3's standard key frame and the enharmonic spelling `G#m` in FLAC's native key field.
The MP3 files have custom text fields named `ANALYSISVERSION` and `BEATGRID`,
but no dedicated Serato Analysis or BeatGrid frames.
Those parsed kinds must remain absent.

The real files exercise compact Autotags numbers and native FLAC zero padding
that the synthetic rainbow fixture does not.
Native wrapper repair must not relax malformed-base64 or partial-raster rejection in the raw parsers.
Parser versions invalidate old cached failures so corrected Overview data can be read again.
Both implementations use Overview parser revision 3, invalidating version-2 outcomes,
including present data selected from a later duplicate and invalid states that valid duplicates can recover.
This read/parser revision gates the SQLite row independently of the unchanged version-2 `SOVR` raster layout.
Both implementations retain byte-compatible raster serialization.

`metadata/inspect_metadata.py` repeats the independent container inspection with Python's standard library,
using ffprobe only for ordinary text tags.
It locates the fixtures relative to its own path.
From the repository root, verify the fixed expectations without rewriting them:

```shell
uv run --script fixtures/metadata/inspect_metadata.py --check
```

Without `--check`, it prints the inspection as JSON.
Use `--output <path>` to save a capture, or `--directory <path>` to inspect another fixture directory.
Review intentional metadata changes before updating the fixed expectations and the checksum manifest.
Normal C++ and Rust tests read committed expectations and do not require Python or ffprobe.

## Plugin Expected Outputs

`plugin_expected/` holds the files the `AudioBatch Test MS` plugin in `../cpp/test-plugin/` must make of the 16-bit tones,
one file per combination of source, gain, width, and latency.
`plugin_expected.py` computes them with numpy, repeating the plugin's arithmetic in float32 operation by operation,
then flooring to 16 bits without dither the way both applications write processed files.
Regenerate them from the repository root with:

```shell
uv run fixtures/plugin_expected.py
```

The C++ tests in `../cpp/audiobatch/tests/PluginPresetTests.cpp` and the Rust `test-fixtures` crate list the same cases.
The fixtures workflow in CI fails when the committed files differ from what the script writes.

## Folder Display

`natural_order.tsv` lists pairs of names in the natural order that both applications sort files, plugins, and presets in.
`folder_display.tsv` holds shared platform-specific expectations for the results table's Folder column.
Both formatting suites check user-home shortening, shared folders, absolute paths, Unicode, and Windows paths.
These are presentation expectations only. Sorting and stored identities retain the complete source paths.

## Limiter Model

`limiter_model.py` fits the empirical model behind the gain-adjusted integrated loudness estimate
that both applications show for custom gains from 0 to +6 dB.
Its observations are integrated loudness measurements of four music files rendered through one saved
FabFilter Pro-L 2 preset with a -0.3 dB ceiling, at six input gains, with no audio or plugin state committed.
The model starts from the hard-clipped loudness at 0 dBFS, applies the ceiling offset,
and subtracts extra attenuation that grows with the hard-clip loudness loss.
Its fitted scale and exponent are the `LIMITER_LOSS_*` constants in `../cpp/audiobatch/src/analysis/AudioAnalysis.cpp`
and `../crates/core/src/gain_loudness.rs`.
Print the coefficients and the leave-one-track-out errors from the repository root with:

```shell
uv run --script fixtures/limiter_model.py
```

To measure another preset or more tracks, run the Rust limiter probe from the repository root
and copy its `source_lufs`, `hard_clip_lufs`, and `limiter_lufs` columns into the script's `TRACKS`:

```shell
cargo run --release -p audiobatch-plugins --example limiter_probe -- <preset folder> <preset name> <audio files>
```

The probe renders temporary copies only, at the gains the script lists.
The fit is preset-specific, and four tracks cannot establish how well it generalizes.

## Normalization Collection

`normalization/` holds a larger collection for comparing the normalized output of both applications.
It has music-like audio in WAV, AIFF, AIFC, FLAC, MP3, and AAC and ALAC in M4A,
at 44.1, 48, and 96 kHz, with 16 and 24 bit integer and 32 bit float samples,
from a fifth of a second to 30 seconds long, with a wide range of tags and edge cases,
such as silence, a gain above the 40 dB limit, float samples above full scale, a non-ASCII file name,
and two sources that share one output name.

The audio is stored with Git LFS, so run `git lfs install` once per clone before pulling it.
`normalization/generate.py` regenerates it with ffmpeg and mutagen:

```shell
uv run fixtures/normalization/generate.py
```

`cargo xtask parity` and the parity workflow compare the levels both CLIs report
and the files they write when normalizing.
The Rust golden tests also read the collection when the LFS files have been downloaded.

## Benchmark Collection

`benchmark/generate.py` generates 60 second inputs for the Rust Criterion benchmarks into `benchmark/output/`.
The output directory is ignored by git.
Run it from the repository root with:

```shell
uv run fixtures/benchmark/generate.py
```

It needs ffmpeg and uv, keeps existing files, and accepts `--force` to regenerate them.
Music-like stereo signals cover 44.1, 48, 88.2, 96, and 192 kHz as WAV and FLAC at 16 and 24 bits.
The 44.1 and 48 kHz sets also include MP3 at 320 kbps and AAC at 256 kbps.
Mono sets at 44.1 and 48 kHz cover dual mono measurement.
White noise covers the FLAC decoding worst case, and a fading signal covers a quiet tail.
The fade is stored as 24 bit PCM, so it reaches digital silence rather than retaining floating-point subnormals.
The in-memory signal tests cover actual subnormal samples.
File benchmarks skip missing inputs with a message, while the in-memory benchmarks always run.

Run the benchmarks with `cargo bench -p audiobatch-core`.
See [Analysis performance](../docs/performance.md) for the measurement procedure and results.
