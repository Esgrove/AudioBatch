# Performance

Rust analysis is 3.8 to 4.7 times faster than C++ on the measured macOS corpus,
and 4.9 to 5.3 times faster on the larger Windows corpus.
Single-worker normalization is 2.7 to 2.9 times faster on macOS and 3.6 to 3.7 times faster on Windows.
VST3 processing is closer, with the result depending on the C++ compiler and plugin chain.

CLI and VST3 times are means with sample standard deviations.
The C++ / Rust ratio divides the C++ mean by the Rust mean.
Ratios above one favor Rust, and ratios below one favor C++.
CLI and VST3 measurements use warm filesystem caches and sequential runs without concurrent builds or tests.
The shared-cache checks below are short development measurements with their own stated limits.
Different hardware, corpora, and platform decoders prevent an isolated operating-system comparison.

## macOS CLI

Measured November 2, 2026, on an Apple M4 Pro with 14 logical CPUs and 48 GiB memory, running macOS 27.2.
Rust 1.99.1 uses native CPU targeting, release LTO, and one code generation unit.
C++ uses Apple clang 21 with `-O3 -DNDEBUG`.

The corpus contains 29 eligible normalization fixtures, excluding three known failure inputs.
Each command has one warmup and three measured runs, alternating C++ and Rust.
Normalization includes initial analysis, rendering, output measurement, metadata, validation, and cache writes.
Input copies and correctness checks are outside timing.
All measured pairs pass the level, normalization-target, sample, and metadata checks.

Times are in seconds.

| Workers | Operation | C++, s | Rust, s | C++ / Rust |
| ---: | :--- | ---: | ---: | ---: |
| 1 | Analysis | 1.375623 ± 0.022020 | 0.366561 ± 0.016009 | 3.753 |
| 1 | Peak normalization, 0 dBFS | 3.197021 ± 0.028894 | 1.116897 ± 0.034210 | 2.862 |
| 1 | Loudness normalization, -14 LUFS | 3.205563 ± 0.030976 | 1.176975 ± 0.019905 | 2.724 |
| 14 | Analysis | 0.279153 ± 0.002610 | 0.059650 ± 0.002875 | 4.680 |
| 14 | Peak normalization, 0 dBFS | 0.551336 ± 0.014720 | 0.308543 ± 0.009541 | 1.787 |
| 14 | Loudness normalization, -14 LUFS | 0.544206 ± 0.001968 | 0.307189 ± 0.003188 | 1.772 |

## Windows CLI

Measured November 1, 2026, on an AMD Ryzen 9 7950X with 16 cores, 32 logical CPUs, and 64 GiB installed memory,
running Windows 11 Pro build 26300.
Rust 1.99.1 uses native CPU targeting, release LTO, and one code generation unit.
C++ uses MSVC 19.51 with Release LTO, `/arch:AVX512`, `/favor:AMD64`, and precise floating-point arithmetic.

The corpus combines normalization fixtures and generated benchmark audio,
with 65 eligible files and ten failures excluded.
Each command has one warmup and five measured runs, alternating C++ and Rust.
The timed work includes the same analysis and normalization stages as the macOS comparison.
All measured pairs pass the level, normalization-target, sample, and metadata checks.
This larger corpus is not directly comparable with the macOS workload.

Times are in seconds.

| Workers | Operation | C++, s | Rust, s | C++ / Rust |
| ---: | :--- | ---: | ---: | ---: |
| 1 | Analysis | 14.392315 ± 0.170281 | 2.917110 ± 0.008495 | 4.934 |
| 1 | Peak normalization, 0 dBFS | 29.317068 ± 0.236124 | 7.983531 ± 0.068688 | 3.672 |
| 1 | Loudness normalization, -14 LUFS | 29.287836 ± 0.157043 | 8.130118 ± 0.244334 | 3.602 |
| 32 | Analysis | 1.699614 ± 0.030330 | 0.319620 ± 0.039085 | 5.318 |
| 32 | Peak normalization, 0 dBFS | 3.355598 ± 0.032431 | 0.882454 ± 0.074843 | 3.803 |
| 32 | Loudness normalization, -14 LUFS | 3.301726 ± 0.023186 | 0.814784 ± 0.028366 | 4.052 |

## Windows VST3

Measured November 1, 2026, on the Windows machine above.
Both C++ builds use Release LTO and native CPU targeting, with nonfused floating-point arithmetic.
MSVC uses `/arch:AVX512` and `/favor:AMD64`, and clang-cl 23.1.4 uses `-march=native` and `-mtune=native`.
Rust uses the same release settings as the CLI.
Both comparisons load the identical MSVC-built AudioBatch Test MS VST3 bundle.

Each case processes 100 seconds of repeated fixture audio in 1024-frame blocks,
with one warmup and 30 measured renders using freshly restored plugin state.
Host mode includes a single host and its input/output transfers.
Chain mode adds production channel adaptation and finite checks.
Latency drain and final block padding are timed, with latency compensation applied before verification.
Loading, decoding, allocation, preparation, state restoration, and sample exports are outside timing.
Every case has zero floating-point residual and zero differing 16-bit PCM samples against independent arithmetic.

Times are in milliseconds.
Each compiler comparison has separate Rust control measurements using the same executable.

| C++ compiler | Mode | Input | Plugins | Latency, frames | C++, ms | Rust, ms | C++ / Rust |
| :--- | :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| MSVC | Host | 44.1 kHz stereo | 1 | 0 | 7.309 +/- 0.217 | 7.353 +/- 0.541 | 0.994 |
| MSVC | Chain | 44.1 kHz stereo | 1 | 0 | 10.290 +/- 0.363 | 9.406 +/- 0.406 | 1.094 |
| MSVC | Chain | 44.1 kHz mono | 1 | 0 | 4.197 +/- 0.363 | 3.610 +/- 0.207 | 1.163 |
| MSVC | Chain | 48 kHz stereo | 4 | 0 | 23.716 +/- 0.486 | 21.464 +/- 0.395 | 1.105 |
| MSVC | Chain | 96 kHz stereo | 8 | 0 | 80.464 +/- 0.903 | 73.582 +/- 0.877 | 1.094 |
| MSVC | Chain | 44.1 kHz stereo | 4 | 1024 | 95.365 +/- 0.891 | 93.144 +/- 0.965 | 1.024 |
| clang-cl | Host | 44.1 kHz stereo | 1 | 0 | 7.291 +/- 0.271 | 7.240 +/- 0.507 | 1.007 |
| clang-cl | Chain | 44.1 kHz stereo | 1 | 0 | 8.732 +/- 0.335 | 9.245 +/- 0.392 | 0.945 |
| clang-cl | Chain | 44.1 kHz mono | 1 | 0 | 3.207 +/- 0.219 | 3.679 +/- 0.319 | 0.872 |
| clang-cl | Chain | 48 kHz stereo | 4 | 0 | 21.741 +/- 0.417 | 21.423 +/- 0.383 | 1.015 |
| clang-cl | Chain | 96 kHz stereo | 8 | 0 | 76.485 +/- 0.667 | 76.541 +/- 0.929 | 0.999 |
| clang-cl | Chain | 44.1 kHz stereo | 4 | 1024 | 93.658 +/- 0.787 | 93.355 +/- 0.865 | 1.003 |

Rust has lower observed chain times than MSVC, while the single-host measurements are close.
Clang-built C++ is faster in the mono and single-plugin stereo chains, with the remaining cases close to parity.
Rust control times vary between comparisons, particularly at 96 kHz.
These measurements exclude file decoding and writing and do not establish an end-to-end processing speedup.

## macOS VST3

Measured November 2, 2026, on the M4 Pro above.
C++ uses Apple clang 21 with the Release preset, and Rust uses the same release settings as the CLI.
Both hosts load the identical AudioBatch Test MS VST3 bundle built by the C++ project.

Each case processes 100 seconds of repeated fixture audio in 1024-frame blocks,
with one warmup and 30 measured renders using freshly restored plugin state.
The modes, timed work, and verification are the same as in the Windows measurements.
Every case has zero floating-point residual and zero differing 16-bit PCM samples against independent arithmetic.

Times are in milliseconds.

| Mode | Input | Plugins | Latency, frames | C++, ms | Rust, ms | C++ / Rust |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| Host | 44.1 kHz stereo | 1 | 0 | 3.016 +/- 0.044 | 2.960 +/- 0.120 | 1.019 |
| Chain | 44.1 kHz stereo | 1 | 0 | 5.381 +/- 0.163 | 5.136 +/- 0.104 | 1.048 |
| Chain | 44.1 kHz mono | 1 | 0 | 2.771 +/- 0.033 | 2.716 +/- 0.113 | 1.020 |
| Chain | 48 kHz stereo | 4 | 0 | 12.452 +/- 0.365 | 11.483 +/- 0.181 | 1.084 |
| Chain | 96 kHz stereo | 8 | 0 | 47.535 +/- 1.528 | 44.063 +/- 1.654 | 1.079 |
| Chain | 44.1 kHz stereo | 4 | 1024 | 35.499 +/- 0.337 | 35.526 +/- 0.529 | 0.999 |

Rust is up to 8 percent faster in the multi-plugin chains and equal when latency dominates.
These measurements exclude file decoding and writing and do not establish an end-to-end processing speedup.

## Rust Component Benchmarks

Complete-meter input is ten seconds of stereo music at 44.1 kHz.
File operations use a generated 60-second stereo WAV and start with a current source analysis record.
Unlike CLI normalization, these normalization cases exclude initial source analysis.
Writer-only cases exclude output metering.
Times are Criterion point estimates with 95 percent confidence intervals, in milliseconds.

### macOS

Measured November 2, 2026, on the M4 Pro.
Sorting uses 5000 records, and natural comparison scans adjacent names.

| Case | Estimate, ms | 95 percent interval, ms |
| :--- | ---: | ---: |
| Complete meter, 44.1 kHz stereo | 5.1375 | 5.0948 to 5.1966 |
| Analyze 60-second WAV | 31.791 | 31.545 to 32.104 |
| Normalize WAV, peak | 77.738 | 77.371 to 78.139 |
| Normalize WAV, loudness | 76.966 | 76.402 to 77.488 |
| Gain and AIFF writer, 16 bit | 1.7758 | 1.7690 to 1.7839 |
| Gain and AIFF writer, 24 bit | 1.9635 | 1.9561 to 1.9731 |
| Gain only | 0.023280 | 0.021833 to 0.024787 |
| Natural comparison | 0.034878 | 0.034615 to 0.035140 |
| Sort by name | 6.0061 | 5.9704 to 6.0499 |
| Sort by path | 8.3098 | 8.2593 to 8.3713 |
| Sort by peak | 0.66162 | 0.65792 to 0.66593 |
| Sort by loudness | 0.65319 | 0.65006 to 0.65686 |

### Windows

Measured November 1, 2026, on the Ryzen 9 7950X.
Sorting uses 5000 records, and natural comparison scans adjacent names.

| Case | Estimate, ms | 95 percent interval, ms |
| :--- | ---: | ---: |
| Complete meter, 44.1 kHz stereo | 5.726110 | 5.719597 to 5.736626 |
| Analyze 60-second WAV | 38.228325 | 38.149994 to 38.321970 |
| Normalize WAV, peak | 75.046413 | 74.205293 to 76.202962 |
| Normalize WAV, loudness | 79.796329 | 74.860976 to 85.034327 |
| Gain and AIFF writer, 16 bit | 2.366786 | 2.359607 to 2.374072 |
| Gain and AIFF writer, 24 bit | 2.527422 | 2.522260 to 2.533753 |
| Natural comparison | 0.054017 | 0.053915 to 0.054123 |
| Sort by name | 6.645268 | 6.619916 to 6.670930 |
| Sort by path | 8.231340 | 8.211426 to 8.251712 |
| Sort by peak | 0.934237 | 0.926785 to 0.942741 |
| Sort by loudness | 0.944384 | 0.940087 to 0.949222 |

### Meter Versus Ebur128

Windows measurements from October 31, 2026, compare the complete Rust meter with the full ebur128 reference.
Each input contains ten seconds of audio.
Times are in milliseconds.

| Input | Rust meter, ms | Ebur128, ms | Ebur128 / Rust |
| :--- | ---: | ---: | ---: |
| 44.1 kHz stereo | 6.1924 | 26.1917 | 4.23 |
| 48 kHz stereo | 6.7305 | 28.1049 | 4.18 |
| 88.2 kHz stereo | 12.1193 | 51.1557 | 4.22 |
| 96 kHz stereo | 19.4939 | 54.5689 | 2.80 |
| 192 kHz stereo | 14.8851 | 88.6395 | 5.95 |
| 44.1 kHz mono | 3.1724 | 12.5640 | 3.96 |

## Processing Cost And Memory

Rust combines fourth-order K weighting, energy-window gating, and SIMD true-peak interpolation.
Normalization applies gain and meters the quantized PCM while writing AIFF, without decoding the output again.
VST3 mono/stereo chains process the signal in place instead of copying through separate host buffers.

- The exact final short-term window uses a three-second energy ring, about 1.15 MB at 48 kHz regardless of channel count.
- Hot stereo true-peak construction and destruction take approximately 72 ns at both 48 and 96 kHz.
- Steady-state processing allocates nothing across 600 complete meter blocks,
  and across 599 fused writer/meter blocks at both 16 and 24 bits after scratch buffers are initialized.
  This excludes decoding, construction, metadata, and unknown-length history growth.
- A 60-second WAV profile attributes 85.6 percent of 729 analysis-worker samples to `BlockMeter::measure_planes`,
  and 8.0 percent to PCM decoding.

## Shared-Cache Development Checks

Measured November 2, 2026, on an Apple M3 Max with 16 logical CPUs and 64 GiB memory, running macOS 27.2.
Rust 1.99.1 uses the optimized bench profile with native CPU targeting, LTO, and one code generation unit.
These short checks are not the isolated CLI or VST3 comparisons above.
Other workspace validation was running, so the timings are observations, not a release regression threshold.

The `misc` benchmark stores 500 source identities with simulated ten-minute stereo histories and bounded previews.
The source files are copies of the one-second WAV fixture, not 500 ten-minute recordings.
The Rust-native case uses Rust provenance.
The C++-provenance case relabels the same compatible measurements through the Rust cache API,
so it isolates the foreign-hit read path rather than measuring C++ analysis or decoder differences.
The optional C++ helper reads the original Rust-produced rows with the real C++ cache implementation.

A direct release-executable run used ten Criterion samples with 0.5 seconds each for warmup and measurement.
Point estimates and 95 percent confidence intervals were:

- Rust-native first result on a new connection, 3.846 ms, interval 3.762 to 3.933 ms.
- C++-provenance first result in Rust on a new connection, 3.732 ms, interval 3.667 to 3.811 ms.
- Rust-native retained batch of 500 rows, 22.442 ms, interval 21.460 to 23.349 ms.
- C++-provenance retained batch in Rust, 21.352 ms, interval 21.158 to 21.579 ms.
- C++-provenance retained batch with an independent Rust gain writer, 24.028 ms, interval 23.734 to 24.341 ms.

First-result timing includes opening SQLite, applying pragmas, validating the schema, checking the source identity,
and loading one measurement with its histories.
It excludes closing the connection, process startup, directory discovery, GUI result delivery, and rendering.
Retained batches use an already-open connection and include allocation, validation, and release of the 500 loaded rows.
An earlier short run observed 17.811 ms for native and 17.468 ms for foreign-provenance batches.
Different background load and benchmark setup prevent interpreting the difference as a measured regression.

The real C++ helper accepted all 10,000 reads across 20 passes, averaging 347.105 ms per 500 rows.
An earlier run averaged 302.071 ms.
This helper is a Debug build and releases one record at a time, unlike the optimized retained Rust batch.
Its result validates warm Rust-to-C++ reuse, it is not a fair cross-build speed comparison.

The independent gain writer completed 5583 edits in 1.475 seconds with a maximum worker write latency of 4.998 ms.
The WAL grew from 4,177,712 to 4,803,952 bytes during this contention stage.
An earlier run observed an 18.002 ms maximum and WAL growth from 4,177,712 to 5,574,392 bytes.
These are sampled worker latencies and file sizes, not upper bounds or GUI input-to-persistence latency.

### Background Filling And Retention

A separate probe clears 16 previews, then fills them serially with the production waveform builder and cache writer.
It uses synthetic constant samples for ten-minute stereo timelines, without source decoding or metadata reads.
An independent foreground loop requests a wakeup two milliseconds after each completed probe,
then measures a cache read and explicit gain write separately on the same connection mutex.
This deliberately exercises contention, but it is not the GUI executor or its asynchronous gain writer.

The worker filled all 16 previews in 98.351 ms.
Across 64 idle and 37 overlapping probes, respectively:

- Synthetic wake delay p95 was 0.533 and 0.564 ms, with maxima of 0.938 and 0.652 ms.
- Measurement-read p95 was 0.127 and 0.325 ms, with maxima of 0.254 and 0.558 ms.
- Gain-write p95 was 0.668 and 0.154 ms, with maxima of 1.012 and 0.161 ms.

The independent timing avoids inferring foreground responsiveness from the worker's completion time.
The short sequential baseline and fill stages have different scheduling and filesystem conditions,
so lower gain latency during filling does not establish a speedup.
No interactive playback, selection, scrolling, cancellation, or GUI responsiveness was verified.
No GUI tests or screenshots were used, and Windows shared-cache performance was unavailable.

The retained 500-row batch contains 18,000,000 bytes of required loudness and overload payloads, plus row overhead.
All loaded rows assert that their waveform is absent, excluding 6,476,000 serialized native-preview bytes.
Each generated background preview also passes a weak-reference release check immediately after persistence.
This verifies the benchmark's measurement-only read and release paths, not total GUI retention under every interaction.
Required histories are still retained for every loaded row, they are not claimed to be lazy or constant-memory.

Process-only `/usr/bin/time -l` reported 64,225,280 bytes maximum resident set size, about 61.3 MiB,
and 57,311,760 bytes peak memory footprint, about 54.7 MiB.
The command ran the already-built Rust benchmark executable without the optional C++ subprocess.
It includes fixture setup, SQLite, Criterion, and all benchmark functions' setup, not only the retained batch.
The earlier 1,137,197,056-byte maximum from timing `cargo bench` included compilation,
and must not be reported as cache or application process memory.

### Shared-Cache Reproduction

Run from the repository root and use the executable path printed by the build, its hash can change.
Build the C++ test helper separately before the interoperability command.
All cache databases and copied inputs are temporary, neither application's user cache is opened.
Avoid overlapping validation jobs when collecting comparable timing results.

```shell
cargo clippy -p audiobatch-core --bench misc -- -D warnings
rustfmt --edition 2024 --check crates/core/benches/misc.rs
cargo bench -p audiobatch-core --bench misc --no-run
bench=./target/release/deps/misc-9423a221e819b0f6
# No Cargo or C++ child process is included in this memory measurement.
env -u AUDIOBATCH_CPP_TESTS /usr/bin/time -l "$bench" --bench cache/shared \
  --sample-size 10 --measurement-time 0.5 --warm-up-time 0.5 --noplot
# Runs the real Rust-to-C++ reader before the Rust benchmarks.
AUDIOBATCH_CPP_TESTS="$PWD/build/app-debug/audiobatch/AudioBatchTests_artefacts/Debug/AudioBatchTests" \
  "$bench" --bench cache/shared --sample-size 10 --measurement-time 0.5 --warm-up-time 0.5 --noplot
```

## Reproducing the Measurements

Keep the source revision, lockfiles, compiler versions, CPU targeting, corpus, and worker counts with each result.
Use Release builds, avoid concurrent builds or validation, and distinguish warm filesystem caches from cold storage.
The commands below run the current tools, they do not reproduce historical numbers on changed code or hardware.

### CLI Comparison

Install hyperfine and uv, and use the platform build prerequisites in the project READMEs.
Initialize the JUCE submodule and build the C++ CLI separately from `cpp/`:

```shell
cmake --preset app-macos-release
cmake --build --preset app-macos-release --target AudioBatchCli
```

On Windows, use `app-windows-release` instead of `app-macos-release` and run shell scripts from Git Bash with `cygpath`.
Download the normalization collection with Git LFS before measuring it.
Optionally generate the larger corpus from the repository root with `uv run fixtures/benchmark/generate.py`,
which requires ffmpeg and uv.
Then run:

```shell
./scripts/cli_benchmark.sh --corpus fixtures/normalization --jobs 14 --runs 3 --warmup 1
```

Use the measured machine's worker count, such as 32 for the historical Windows comparison.
The default `--corpus auto` also includes generated benchmark audio when present.
The runner builds the Rust Release CLI unless `--no-build` is supplied.
`AUDIOBATCH_CPP_CLI` selects a different C++ executable,
and an unrecognized custom build path also requires `AUDIOBATCH_CPP_BUILD_TYPE=Release`.
Fresh temporary input copies and correctness checks are outside timing.
Raw hyperfine JSON, combined statistics, Markdown, CLI logs,
and machine/build metadata remain in a unique `target/cli-benchmark/` run directory.
HOME, CFFIXED_USER_HOME, and XDG configuration directories are isolated only on a best-effort basis.
Native platform APIs may still use real user storage, which the runner never removes.
Do not treat these environment overrides as guaranteed application-storage isolation.

### In-Memory VST3 Comparison

With CMake, Cargo, uv, the C++ toolchain, and the JUCE submodule available, run from the repository root:

```shell
./scripts/vst3_benchmark.sh --iterations 30 --repeat 100
```

This builds the Release C++ test executable and Rust example and uses the same real test-plugin bundle in both hosts.
`--iterations` selects measured renders, and `--repeat` repeats each one-second fixture in memory.
Specify both options explicitly to match the historical workload rather than relying on script defaults.
Use `--no-build` only with existing Release executables and bundle.
`--cpp` and `--bundle` override their paths.
The runner retains reports, comparisons, and planar sample exports in `target/vst3-benchmark/`.
It checks independent float arithmetic and final 16-bit PCM outside timing, failing on missing bundles or differences.

### Playback Callback Comparison

`tests/callback_benchmark.py` compares hardware-free production callback runs from explicit Release executables.
Capture a baseline before changing synchronization,
then run baseline and candidate with the same workload and toolchain.
Commands are JSON argument arrays, not shell expressions.
Use `--native-schema cpp` for the C++ version-one seconds reports
and `--native-schema rust` for Rust latency-mode nanosecond reports.
Both preserve the original raw report.
Rust paced/idle CPU reports remain separate evidence and are not converted into invented zero-duration callbacks.
The runner alternates their order, isolates application storage, and retains raw output, binary hashes, and reports.
Supply compiler flags, CPU targeting, hardening, fixture identities, queue sizes, JUCE revision,
and native plugin identity in the metadata objects.
For paired C++ native-wet runs, `AUDIOBATCH_CALLBACK_BENCHMARK_VST3` selects the same frozen repository build-tree bundle.
Installed plugins are never benchmark inputs.
Use identical baseline/candidate commands first to measure baseline-versus-baseline noise.

Each callback report must include raw durations, thread and process CPU, actual audio work, and an output checksum.
A semantic difference is a failure, not a speed improvement.
Cold callbacks, warmed processing, paced idle, contention, and lifecycle transitions are separate workloads.
Keep plugin preparation, buffer allocation, validation, serialization, and disposal outside callback timing.
Do not run builds, sanitizers, or unrelated validation concurrently with performance measurements.

Comparisons resample paired process runs, not individual autocorrelated callbacks.
Positive confidence bounds identify regressions. Bounds overlapping zero are inconclusive, not proof of equivalence.
There is no universal percentage allowance, and a faster average does not excuse worse tails or transition silence.
Callback wall time is not CPU utilization, and software deadline misses are not physical-device underrun measurements.
RTSan is a separate safety gate, not performance evidence or a guarantee for arbitrary hosted plugins.

The first-party callback-admission comparison on Apple Silicon used frozen mutex baseline executables
and alternating Release candidate runs, with the JUCE revision unchanged.
Reports remain in `build/app-release/callback-evidence/` and `target/callback-evidence/`.
The baseline binaries and initial captures remain in `build/app-callback-baseline/`
and `target/callback-baseline/`.
All paired audio-work, frame-count, silence, and checksum checks matched.
Thirteen C++ latency/paced comparisons were inconclusive, with no detected timing regression.
Three initially flagged Rust workloads were repeated with 32 pairs and were inconclusive on repetition.
For 48 kHz, 64-frame dry callbacks, the candidate-minus-baseline p99 bounds were approximately -104 to +98 ns in C++
and -38 to +24 ns in Rust.
These bounds overlap zero. They do not establish equivalence or prove no performance degradation.
The observed variation was accepted as measurement drift for this change.
This engineering acceptance does not change the statistical outcome or the coverage limits below.
Initial Rust regression reports remain retained evidence even though their larger repeats were inconclusive.
Most matrix manifests lack complete compiler/fixture/plugin metadata, so binary hashes alone are not full provenance.
The frozen C++ `idle` workload covers device-not-ready admission, not ready-but-paused rendering.
Earlier Rust transition reports lack a complete per-transition behavioral oracle,
and the initial native-wet fixture flushed parameters before its first measured audio callback.
Treat these captures as historical, limited evidence. Benchmark validation changes require new labelled captures,
not retroactive claims that the earlier runs covered ready-idle, failed transitions, or fully cold native automation.
The revised harness adds separate ready-idle coverage, rejects contention runs without active measured rendering,
verifies Rust transition output against an independent oracle, and leaves native parameter delivery cold.
Its validation-contract identity prevents comparisons against incompatible legacy transition or pacing captures.
Report extraction scans retained diagnostic streams incrementally and rejects JSON markers larger than 64 MiB.
Native Windows execution and performance remain unverified by the macOS metadata-only cross-checks.

The fades at the start, pause, and stop of playback without a chain cost one gain step per frame in the Rust callback.
Twelve pairs on Windows x86-64 at 48 kHz with 64-frame blocks raised its median from about 0.68 to 0.90 microseconds,
and its p99 from 1.66 to 1.92 microseconds, while the deadline is 1333 microseconds.
Through a fake chain, the median difference was inconclusive, and p99 rose from 2.83 to 2.94 microseconds.
The steady output was identical in both.

### Criterion And Profiling

Generate file inputs first as above, otherwise the file cases skip missing audio.
In-memory cases still run.
Run the component suites or save and compare a named baseline:

```shell
cargo bench -p audiobatch-core
cargo bench -p audiobatch-core --bench analysis -- --save-baseline before
cargo bench -p audiobatch-core --bench analysis -- --baseline before
```

The `analysis`, `decode`, `normalize`, `waveform`, `spectrogram`, and `misc`
targets retain Criterion results under `target/criterion/`.
Use the shared-cache procedure above for its optional C++ helper and process-only memory measurement.
Install samply with `cargo install --locked samply`, then capture from the repository root:

```shell
cargo build --profile profiling --bin audiobatch-rs
samply record --save-only -o target/profile.json.gz -- ./target/profiling/audiobatch-rs --refresh --jobs 1 fixtures/benchmark/output/music_stereo_44100_16.wav
```

The compressed profile is `target/profile.json.gz`.
For C++, point samply at the already-built Release CLI instead.
Sampling is separate from benchmark timing and requires the platform's profiling permissions.

## Accuracy And Validation

The following contracts describe the accuracy checks, not a fresh validation run for every source revision.

- Integrated loudness, maximum short-term loudness, and every history value stay within 0.001 LU of ebur128.
  Integrated and maximum short-term values also match at two displayed decimal places.
- True peak is bit-exact against ebur128, including x86 arithmetic underflow.
  Chunk-size invariance, waveform bytes, sample extrema, and overload history have exact regression checks.
- In-render normalization measurements match an independent decode of the written output.
- Lossless C++/Rust normalization parity is sample-exact in peak mode and allows at most one PCM step in loudness mode.
  Lossy formats use their existing decoder tolerance.

The historical Windows validation reported all 30 C++ suites passing with MSVC
and clang-cl in Debug, Release, and AddressSanitizer builds.
It reported all 920 Rust workspace tests passing in Debug and Release, with three existing skips per run,
and passing clang-tidy, Clippy, and formatting checks.
These counts describe that validation, not the current suite inventory or a result inferred from source inspection.

### Windows And macOS Numerical Differences

The historical Windows x86-64 and macOS arm64 comparison used Rust 1.99.1 and identical source fixtures.
It reported matching identities for all 88 generated inputs and the then-tested 34 committed fixture checksums.
Native floating-point coefficients and eight lossy fixture decodes differed in their last bits.
Within each platform, Debug and Release numerical stages agreed exactly.
These are historical observations, not validation of the current checkout.
The current inventory is defined by `fixtures/checksums.sha256`, including real metadata samples.
Rust now selects `macos-native-aac` goldens on macOS for `fixtures/sine_stereo_44100_aac.m4a`
and `normalization/m4a_stereo_44100_aac_256k_tagged_20s.m4a`.
That decoder-specific snapshot selection means the older lossy-decode comparison cannot establish current AAC equality.

The largest measured absolute differences across the 34 Windows snapshot overrides are:

| Measurement | Maximum difference |
| :--- | ---: |
| Integrated loudness | 0.000000107 LU |
| Maximum short-term loudness | 0.000000104 LU |
| Short-term history above -70 LUFS | 0.00000191 LU |
| Sample peak amplitude | 0.0000000596 |
| Sample peak level | 0.00000164 dB |
| True peak amplitude | 0.0000000596 |
| DC-filter tail history | 0.01215 LU |

Sample peaks differ by at most two representable `f32` steps.
The maximum amplitude difference is half one 24-bit PCM step, or 1/512 of a 16-bit step.
The largest history difference occurs near -143.28 LUFS in the final 192 kHz DC-filter tail.
Displayed loudness values and normalized sample bytes in the golden tests agree.
These results describe the tested corpus, not identical decoding for every lossy input.

## ImageControl Render Measurements

The macOS results were measured on November 11, 2026,
on an Apple M3 Max with a 40-core GPU and 64 GiB memory, running macOS 27.2.1.
Visible-editor captures use the built-in 120 Hz display at a backing scale of two.
These are short Release development observations, not regression thresholds or physical presentation measurements.
The comparisons of the graphics APIs [on Windows](#direct3d-and-opengl-on-windows)
and [on macOS](#opengl-and-metal-on-macos) have their own hardware and date.

### Offscreen Production Renderer

Both implementations render the same deterministic particle workload in 32-frame batches.
The capture covers 1280×720 and 2560×1440 targets at scale one, particles and solid modes,
and 4096 and 16_384 particles per frame.
Three counterbalanced process pairs per case measure 240 frames after 32 warmup frames.
Completed throughput, measured frames divided by mean completed wall time,
ranges from 1658.0 to 2191.8 frames/s for C++ and 1289.7 to 1570.3 for Rust.
At 2560×1440 solid with 16_384 particles, the rates are 1658.0 and 1289.7 frames/s.

The C++ plugin drew with OpenGL in this capture and in the one of the visible editor below.
It reports per-frame GPU time.
Rust's Metal adapter returns zero or non-monotonic timestamp intervals,
so its GPU samples are reported as unsupported, not as zero cost.
The backends, output formats, and target allocations differ,
so these results do not isolate renderer efficiency or establish display deadlines.
The offscreen tier excludes the full editor, analyzer, audio processing, swap, and presentation.

### Visible Production Editor

Each capture observes one build-tree VST3 editor for six seconds after two seconds of warmup.
At the default 1000×764 logical size, C++ observes about 120 frames/s,
and Rust encodes 120.0 frames/s with p50 and p95 frame gaps of 8.33 and 8.42 ms.
The Rust editor follows baseview's native frame source through the pinned Iced/baseview fork:
the view's display link on macOS, and one paint per desktop composition on Windows.
On a 144 Hz Windows display, Rust encodes 143.8 frames/s.
Its p50, p95, and p99 frame gaps are 6.95, 7.24, and 7.37 ms.
The background poll adds no frames between refreshes.

A ten-second 1728×1000 capture records 119.4 encoded frames/s for Rust and 119.6 for C++.
Rust's p95 and p99 gaps are 9.26 and 13.05 ms, and C++ observes 9.99 and 10.32 ms.
During a continuous Persistence and Contrast sweep, both editors stay near 120 frames/s,
and every production preference update is accepted without a source-generation change.
These tails do not establish an every-frame 120 Hz guarantee.
Native visibility observations do not prove unobstructed pixels, GPU completion, or physical scanout.

### Direct3D And OpenGL On Windows

Measured on December 24, 2026, on a GeForce RTX 4090 with driver 621.01, running Windows 11.
Both builds are C++ Release builds of the same sources, which differ only in `PLUGIN_PARTICLE_BACKEND`.
They use the workloads of the offscreen capture above, in the order OpenGL, Direct3D, Direct3D, OpenGL,
with four processes per case and backend.
The times are per frame in microseconds: the mean completed time, and the medians of the GPU and the CPU time.

| Case | OpenGL completed | Direct3D completed | OpenGL GPU | Direct3D GPU | OpenGL CPU | Direct3D CPU |
|---|---:|---:|---:|---:|---:|---:|
| 1280×720 particles, 4096 | 180.2 | 176.9 | 159.7 | 151.6 | 117.8 | 9.8 |
| 1280×720 particles, 16_384 | 394.0 | 387.0 | 369.4 | 347.1 | 155.8 | 31.0 |
| 1280×720 solid, 4096 | 193.3 | 184.5 | 171.5 | 156.4 | 128.8 | 10.0 |
| 1280×720 solid, 16_384 | 410.1 | 399.3 | 380.4 | 353.0 | 164.8 | 31.0 |
| 2560×1440 particles, 4096 | 354.1 | 349.0 | 333.1 | 321.8 | 117.9 | 9.8 |
| 2560×1440 particles, 16_384 | 624.8 | 647.6 | 590.8 | 604.5 | 155.2 | 31.0 |
| 2560×1440 solid, 4096 | 383.2 | 377.6 | 361.7 | 346.8 | 127.0 | 10.0 |
| 2560×1440 solid, 16_384 | 653.8 | 670.8 | 620.8 | 629.0 | 160.9 | 31.2 |

The GPU limits both, so the completed times are close.
Direct3D takes 1 to 5% less in six cases, and 3 to 4% more in the two with 16_384 particles at 2560×1440.
It takes 5 to 13 times less CPU time to submit a frame.
Up to 11 of the 240 OpenGL timer results of a run were not ready when its frames were,
so the reports leave out its per-frame series, and the medians come from the samples that arrived.

`compare_pictures.py` found the pictures of both backends equal within two of 255 steps in all
but 0.01% of the pixels, for 0, 300, and 4096 particles in both modes at scales one and two.

The visible editor was captured once per backend and size on a 3840 pixels wide display at 144 Hz.

| Size | Backend | Frames/s | Editor refresh gap p50, p99 | Frame gap p95, p99 |
|---|---|---:|---:|---:|
| 1000×764 | OpenGL | 141.5 | 4.92, 6.88 ms | 11.88, 12.70 ms |
| 1000×764 | Direct3D | 143.6 | 6.96, 7.17 ms | 7.04, 13.78 ms |
| 1728×1000 | OpenGL | 141.7 | 5.64, 7.02 ms | 12.74, 12.87 ms |
| 1728×1000 | Direct3D | 143.7 | 6.96, 7.18 ms | 7.00, 7.18 ms |

With Direct3D the editor refreshes once per display refresh.
With OpenGL its refreshes come more often than the display's and unevenly.
Frame gaps are when a refresh first saw a new frame, not when the display showed it.
The longest OpenGL gap was 104 ms at both sizes, and the longest one of Direct3D 14 ms.

### OpenGL And Metal On macOS

Measured on December 24, 2026, on an Apple M4 Pro with a 20-core GPU and 48 GiB memory, running macOS 27.3.
Both backends of the C++ plugin ran on this machine in alternating order,
so these results do not compare with the ones of the M3 Max above.
The audio is the `music` signal of the benchmark programs unless noted:
an eight-second loop with drums, a bass, changing chords, a moving lead, and a bar without drums and bass.
Steady tones keep the particles in the same places and hide some of the differences.

Offscreen, each frame completes before the next one starts,
because frames of a larger batch overlap on the GPU, and their times then include waiting for each other.
The particles come from the production analyzer, 851 to 4510 per frame, at scale two.
The values are medians of 240 frames, in the middle one of three runs, and the CPU time is the mean per frame.

| Target | Mode | GPU, OpenGL | GPU, Metal | CPU, OpenGL | CPU, Metal |
| --- | --- | ---: | ---: | ---: | ---: |
| 1280×720 | particles | 0.75 ms | 0.40 ms | 0.35 ms | 0.06 ms |
| 1280×720 | solid | 0.69 ms | 0.44 ms | 0.40 ms | 0.07 ms |
| 2560×1440 | particles | 1.01 ms | 0.58 ms | 0.36 ms | 0.08 ms |
| 2560×1440 | solid | 1.05 ms | 0.74 ms | 0.42 ms | 0.08 ms |

In batches of 32 frames with the fixed particle counts of the November capture,
the completed throughput is 914 to 3389 frames/s with OpenGL and 1198 to 5301 with Metal,
and Metal is faster in all eight cases.

In the visible editor both backends hold the 120 Hz of the display, so energy tells them apart.
The values are medians of the CPU energy that macOS counts for the whole host process,
read with `proc_pid_rusage` over 7.5 seconds, including the audio processing and the analysis.
The first case has four captures per backend, and the others have two.

| Case | OpenGL | Metal |
| --- | ---: | ---: |
| 1000×764, particles | 355 mW | 116 mW |
| 1000×764, solid | 367 mW | 128 mW |
| 1000×764, particles, `moving-noise` signal | 364 mW | 108 mW |
| 1728×1000, particles, maximized | 411 mW | 123 mW |

Do not compare the backends by CPU percentage or cycles.
Metal splits the work into short pieces that macOS runs mostly on the efficiency cores,
while the OpenGL render thread stays on the performance cores.
The editor therefore shows about 63 % of a core with Metal and 46 % with OpenGL,
although Metal executes about a third fewer instructions and uses less energy.

The p99 frame gaps are 10.3 to 10.4 ms with Metal and 13.1 to 16.7 ms with OpenGL,
and the p95 gaps 10.0 to 10.1 and 9.6 to 10.0 ms.
These are the frames of the particles, which do not show whether the controls keep up.
With `JUCE_METAL_RENDERER_STATS=1` in the environment, JUCE prints the frames of the controls every second,
and with the Metal backend they also stay at about 120 frames/s.
The settled memory footprint is about 505 MB at the default size with both backends, including the host.

JUCE's Metal renderer draws the controls in these measurements.
With the particles in Metal and the controls in Core Graphics (`JUCE_COREGRAPHICS_RENDER_WITH_MULTIPLE_PAINT_CALLS`),
the editor takes 593 mW instead of 118 mW at the default size, in four captures of each,
and its memory footprint is about 90 MB smaller.
The energy of the GPU in the visible editor was not measured.

### Render Reproduction

Benchmarks run locally only. Finish all builds before timing,
and use new report paths and new or empty artifact directories for every capture.
Measured entry points reject development, unoptimized, or non-native builds.
Run these macOS commands from the repository root:

```shell
cmake -S cpp -B build/plugins-release -DCPP_PROJECT=plugins -DCMAKE_BUILD_TYPE=Release \
  -DAUDIOBATCH_NATIVE_CPU=ON -DAUDIOBATCH_LTO=ON -DIMAGE_CONTROL_BUILD_TESTS=ON
cmake --build build/plugins-release --config Release --target ImageControlRenderBenchmark ImageControl_VST3
cargo build --release -p image-control-plugin-rs --features render-benchmark \
  --lib --example render_benchmark --example editor_benchmark
cargo xtask bundle image-control --release --no-build --format vst3
cpp="$PWD/build/plugins-release/image-control/ImageControlRenderBenchmark_artefacts/Release/ImageControlRenderBenchmark"
rust="$PWD/target/release/examples/render_benchmark"
evidence="$PWD/target"
uv run --script cpp/image-control/benchmarks/render_benchmark.py \
  --cpp "$cpp" --rust "$rust" --no-build --artifacts "$evidence/render-new" \
  --runs 3 --frames 240 --warmup 32 --size 1280x720 --size 2560x1440 \
  --scale 1 --mode particles --mode solid --particles 4096 --particles 16384
target/release/examples/editor_benchmark \
  --bundle "$PWD/target/bundled/ImageControl RS.vst3" \
  --seconds 6 --warmup 2 --width 1000 --height 764 --case default \
  --report "$evidence/editor-rust-new.json"
uv run --script cpp/image-control/benchmarks/render_compare.py \
  --compare "$evidence/render-baseline" --compare "$evidence/render-new" \
  --artifacts "$evidence/render-comparison-new"
```

On Windows, configure and build from a Visual Studio developer prompt,
and capture `ImageControlRenderBenchmark.exe` with `--cpp`.
The comparisons with OpenGL above need a commit whose CMake files have the `PLUGIN_PARTICLE_BACKEND` option,
which selected the OpenGL backend of the C++ plugins.

Pass only `--cpp` or only `--rust` to capture one implementation.
The visible-editor host also accepts the C++ build-tree bundle through `--bundle`.
Add `--signal music` for audio that changes as music does.
For GPU times that do not overlap, run the C++ benchmark directly with one frame per batch:

```shell
cargo run --release -p image-control-plugin-rs --features render-benchmark --example audio_render_workload -- \
  --signal music --output "$evidence/music.icrb"
"$cpp" --input "$evidence/music.icrb" --report "$evidence/music-new.json" \
  --width 2560 --height 1440 --scale 2 --frames 240 --warmup 32 --batch 1
```

Saved comparisons require matching workloads and report second-over-first ratios.
They do not turn separate captures or different machines into paired experiments.

The Rust plugin also exposes the warmed production renderer through Criterion:

```shell
cargo bench -p image-control-plugin-rs --features render-benchmark --bench spectrogram
cargo bench -p image-control-plugin-rs --features render-benchmark --bench spectrogram -- \
  'completed_gpu_work/1280x720/particles/4096$' --quick
```

Its groups separately measure `particle_packing_cpu`, `submission_cpu`, and `completed_gpu_work`,
with setup and cold warmup outside timing.
Submission excludes batch-boundary waits but includes queue backpressure.
Throughput counts frames, not display refreshes.
