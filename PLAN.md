# Plan: fix the code review findings and adopt the testing, fuzzing, and xtask tooling

## Context

The plan has two parts.

**Review findings (tasks 1 to 14).**
The `/code-review` of the whole repository found one P1, six P2 and nine P3 issues.
Most are cases where the C++ and Rust applications give different results for the same file,
which the root `AGENTS.md` parity rules treat as bugs.

**Tooling (tasks 15 to 23).**
Adopt the testing and fuzzing improvements of `axum-example`,
the `cli-tools-xtask` runner the way `rust-uniffi-fullstack-demo` consumes it,
and the other quality tooling of those repositories that fits here.
AudioBatch already fuzzes with resource limits, cross-language corpus replay, a decoder regression test
and CI fuzzing on every push, so this part fills gaps rather than copying the references:

| Area | Missing here |
|---|---|
| Fuzzing | Dictionaries, parallel and long campaigns, a persisted corpus, reporting every failing target, harnesses for private items, more targets that assert invariants |
| Property tests | All of it: `proptest` suites in Rust, RapidCheck checks in the C++ unit suites for shared formats, deep sweeps, shrunk failures kept as unit tests |
| Mutation testing | All of it: `cargo-mutants` configuration, runner script, scheduled CI |
| Test runner | nextest profiles, slow-test termination, JUnit output |
| Dependency policy | An application `deny.toml`; only ImageControl has one |
| Lints | A few cheap restriction lints, and actionlint for the workflows |
| Task runner | A root `xtask.toml` and project crate orchestrating the scripts of all three projects |
| Agent commands | `/audit-docs`, `/address-pr-comments`, and stronger test requirements in `/plan-workflow` |

Order: tasks 1 to 14 come first, P1 before the rest.
Tasks 15 to 17 are independent and can land at any time.
Tasks 18 to 21 follow the fixes, so the new tests do not rediscover the known bugs mid-way.
Task 22 follows tasks 15 to 21, so its task file names the final scripts and modes.
Tasks 24 and 25 close both parts.

Decisions already made:
- Sources below 16 bits are normalized to 16-bit output in both apps.
- A duplicate Markers2 COLOR record: the last one wins.
- C++ reports M4A as "M4A file", and both CLIs write numbers in Rust's serde_json/ryu text ("1e-6").
- Every P3 finding is in scope.
- True peak does not need to match bit for bit between the apps, as long as the difference is inaudible.
- Property tests go into both suites where they add value:
  the shared formats and rules both apps implement (Serato cache bytes and Base64, the `SPEC` codec, BPM parsing,
  normalization peak bounds and machine-readable number text).
  Implementation-internal invariants stay in the suite of the app they belong to.
- Mutation testing is Rust-only.
  A C++ mutation tool such as Mull needs instrumented Clang builds of JUCE and every test target,
  which costs far more than it would find next to the C++ sanitizers, fuzzing and clang-tidy.
- The fuzz dictionaries and runner changes apply to both fuzz scripts, because both harness sets replay the same corpus.
  The weekly fuzz campaign runs the shared C++ harnesses as well as the Rust targets.
- The xtask crate lives in `rust/crates/xtask`, next to the other Rust crates, even though it orchestrates all three projects.
- The root `xtask.toml` orchestrates the existing scripts of `cpp/`, `rust/`, `image-control-plugin/` and `test-plugin/`.
  The scripts stay authoritative and keep working on their own.
  CI keeps its explicit workflow steps, for per-step results, artifacts and `!cancelled()` sequencing,
  and only validates the task file.
- ImageControl keeps its own `image-control-xtask` packaging crate and `deny.toml`.
- Not adopted from the references:
  `expect_used` and `arithmetic_side_effects`, which conflict with the Rust rules and the DSP numeric rules;
  `unsafe_code = "forbid"`, since plugin hosting needs narrow opt-in `unsafe`;
  running CI through xtask; Docker, `test-routes.sh` and MCP tooling;
  and keeping `main` CI runs from cancelling, since the root `AGENTS.md` documents cancelling superseded runs.

The goal is to fix each issue with reproducing tests written first,
using shared expectations wherever both apps produce the result.
Each task ends in a logical, prefixed commit.

## Conventions for every task

- **Tests first.**
  Write the reproducing test, run it against the current code and confirm it fails, then fix it and confirm it passes.
  Shared behavior gets tests in both suites.
  Use shared fixtures and tables under `fixtures/` or contracts in `tests/cli_integration.py`,
  never implementation-specific expected values.
- **Commits.**
  - Follow `.agents/rules/commit-messages.md` and `.agents/commands/commit.md`.
  - Use prefixes `rust:`, `cpp:`, `fixtures:`, `tests:`, `ci:`, `docs:`.
  - Never use `feat:` or `chore:`.
  - Write a short commit body that explains why.
  - Stage with explicit paths, and run `prek` before each commit.
  - Split a task's C++ and Rust changes into separate commits when each stands on its own.
- **Quick checks per task, run from each project's own directory.**
  - C++: `./test.sh --unit`, plus `--integration` when CLI behavior changes. Also `clang-format`, then `./lint.sh --changed`.
  - Rust: `cargo test -p <package>`, `./lint.sh`, `./format.sh`, plus `./test.sh --cli-integration` for CLI changes.
  - Python and shell: `uv run ruff format`, `uv run ruff check --fix`, `uv run ty check`, `shfmt`, `shellcheck -x`.
  - Prose: `slb`.
- **New fixtures.**
  Add them through `fixtures/generate.sh` and follow the scoped regeneration procedure in `fixtures/README.md#regeneration-provenance`.
  Add only the new entries to `fixtures/checksums.sha256` and `fixtures/README.md`.
  Mirror them in the Rust `test-fixtures` crate.
- **Code style.**
  Follow `cpp/AGENTS.md`, `rust/AGENTS.md`, `.agents/rules/code-organization.md` and `.agents/rules/comments.md`.
  Comments describe current behavior, never change history.
- **Scripts and workflows.**
  New options get short and long forms with the shared spellings, help prints before side effects,
  and repository paths come from `REPO_ROOT`.
  Check touched workflows with `actionlint` once task 16 adds it.
- **Findings from the new tooling.**
  A property test, fuzz target or surviving mutant that exposes a real bug is handled like tasks 1 to 14:
  the shrunk case or killing test fails first, then the fix lands, in both apps when the behavior is shared.

## Tasks

### 1. P1. Rust: never strip tags when lofty rejects the source tag
- **Problem:** `read_id3v2` in `rust/crates/core/src/tags.rs:171-182` turns parse errors into `None`.
  `copy_metadata` and `read_source_tag` in `rust/crates/core/src/metadata.rs:76-122` then treat the file as untagged and return `Ok(())`.
  The original is deleted or trashed anyway.
  No lofty parsing mode avoids this.
  `read_id3v2` already reads with the default `ParsingMode::BestAttempt`,
  and lofty 0.26 fails the whole tag in `Strict`, `BestAttempt` and `Relaxed` alike when one frame is undersized,
  such as a compressed frame shorter than its 4-byte data length indicator.
- **Fix:**
  - When lofty rejects the whole tag, salvage it frame by frame.
    Walk the source frames as `read_geob_tag` does for GEOB,
    decode each frame in an isolated ID3 chunk as `decode_geob_frame` does,
    and skip only the frames lofty rejects, so frames TagLib keeps are kept here too.
    Share one frame walker between the GEOB read and the salvage, with the existing size bounds.
  - If the tag header or the frame sizes can't be walked, return a new `MetadataError` variant.
    The existing error path then keeps the original.
  - Use the same salvage for display tags, so the GUI shows title and artist as C++ does.
  - Keep strict decoding wherever `ordered_geob_decode_failure_retains_the_concrete_lofty_source` (`tags.rs` around line 926) depends on it.
- **Tests first:**
  - A core unit test builds an MP3 in a temp directory from a committed fixture.
    Its ID3v2.4 tag holds TIT2, TPE1 and a TXXX frame,
    whose format flags set compression (`0x08`) and whose size is 1 byte.
    The test asserts that the normalized output keeps title and artist.
  - A second test asserts that a tag whose frame sizes overrun the tag fails `copy_metadata`.
  - A third test asserts that the display read of the malformed-frame file returns title and artist.
  - A shared contract in `tests/cli_integration.py`: normalizing that file with `--delete` keeps title and artist in the `.aif`, for both CLIs.
    Build the file in the contract with the same byte layout.
- **Commits:** `rust: keep source tags when lofty rejects a single frame`,
  `tests: cover normalization of a tag with a malformed frame`.

### 2. P2. Rust: skip oversized or undecodable foreign GEOB frames
- **Problem:** `read_ordered_geob` in `tags.rs:418-422` returns an error on any oversized or bad GEOB before it knows the frame's description.
- **Fix:**
  - Decode the description first.
  - Skip non-Serato GEOBs whatever their size or decode result.
  - An oversized Serato GEOB marks only its own kind invalid, matching C++ `readId3Frames` in `cpp/src/serato/SeratoTagReader.cpp:68-100`.
- **Tests first:**
  - Rust: `fixtures/serato_rainbow_stereo_44100_128k.mp3` with a 2 MiB "Other App Blob" GEOB added in a temp copy.
    The test asserts that tags and the 240-slice overview are read.
    Add a second case with an undecodable foreign GEOB.
  - C++: the same two cases in `cpp/tests/SeratoTagReaderTests.cpp`, pinning the shared behavior.
- **Commits:** `rust: ignore unrelated GEOB frames that fail size or decoding checks`, `cpp: pin unrelated GEOB handling in the tag reader tests`.

### 3. P2. True peak: replace the cross-app bit-exact contract with an inaudible bound
- **Change:**
  - Edit root `AGENTS.md` (lines 279 and 323) and any matching text in `cpp/AGENTS.md`, `cpp/ARCHITECTURE.md` and `README.md`.
    Between the apps, true peak must agree within a stated bound.
  - Document the cause beside the test: libebur128's build in C++ against Rust's own meter, plus floating-point contraction.
  - Proposed bound: a relative difference of 1e-6, about 0.00001 dB.
    Measured differences are around 1.2e-7.
  - Keep Rust's bit-exact differential test against the ebur128 crate (`rust/crates/core/src/loudness/differential.rs`) unchanged, as a Rust-internal regression contract.
- **Test:** extend `rust/crates/core/tests/shared_cache.rs`, which already reads rows written by the C++ test executable.
  Assert the bound for the true peak of `serato_rainbow_stereo_44100_16.flac`, `fixtures/metadata/shs_ot_synth_127_mallet_F.flac` and a sine.
  Use the same `AUDIOBATCH_CPP_TESTS` gate the parity workflow already runs.
- **Commits:** `docs: bound cross-implementation true peak differences instead of requiring bit equality`, `rust: check the shared true peak bound against C++ measurements`.

### 4. P2. C++: normalize sources below 16 bits to 16-bit output
- **Fix:** in `cpp/src/normalization/AudioNormalization.cpp`, `resolvePreferredOutputBitDepth` and `resolveWriterBitDepth` (lines 144-182) raise positive depths below 16 to 16 before the writer lookup.
  This matches Rust `output_bit_depth` in `rust/crates/core/src/normalize.rs:299-312`.
  The "already at target" check (`getNormalizationOutputBitDepth`, line 375) then uses 16 bits as well.
  Update the docstrings.
- **Tests first:**
  - Add a committed 8-bit fixture, `sine_stereo_44100_8.wav`, through `fixtures/generate.sh`.
  - Add a C++ case to `cpp/tests/NormalizationTests.cpp` (the output depth table at lines 147-152) asserting 16-bit output.
  - Add a shared contract in `tests/cli_integration.py`: peak normalization of the 8-bit fixture writes 16-bit AIFF at -1.00 dBFS.
  - The Rust test `keeps_supported_depths_and_falls_back_to_24` already pins this behavior.
- **Commits:** `fixtures: add an 8-bit PCM tone`, `cpp: raise sub-16-bit normalization output to 16 bits`, `tests: cover 8-bit normalization output in both CLIs`.

### 5. P2. C++: handle Ctrl-C in `list --rescan`
- **Fix:**
  - In `cpp/src/cli/CliMain.cpp:145`, call `installInterruptHandler()` for `ListPluginsCommand` and pass the result to `cli::runPluginList`.
  - In `cpp/src/cli/PluginListCli.cpp`, the rescan loop (lines 322-372 and 418-427) checks for cancellation between bundles.
  - On cancellation it saves the partial `KnownPlugins.xml`, prints the warning "Interrupted. Plugin scan cancelled.", and returns 130.
  - This matches Rust `run_plugin_list_cancellable` in `rust/crates/cli/src/plugin_list.rs:140-154`.
- **Tests first:**
  - A C++ unit test in `cpp/tests/CliTests.cpp` or `PluginScanTests.cpp`: the scan, with a cancellation check that fires after the first bundle, saves that bundle and reports the cancellation.
  - A shared contract: `list --rescan` interrupted through the existing `interrupt_run` helper in `tests/cli_integration.py` exits with 130.
    It uses a custom scan folder that contains the test plugin, so the result doesn't depend on installed plugins.
- **Commits:** `cpp: cancel plugin rescans cooperatively on Ctrl-C`, `tests: cover interrupted plugin rescans`.

### 6. P2. C++: read track info for every format TagLib reads
- **Fix:** in `cpp/src/serato/SeratoTagReader.cpp:322`, limit the extension check to the Serato kinds.
  `TagKind::trackInfo` is then read for M4A, Ogg and Opus as well, matching Rust `tags.rs:197-215`.
- **Tests first:**
  - Add generated tagged fixtures through `fixtures/generate.sh` with `ffmpeg -metadata`: an AAC `.m4a` and an Ogg Vorbis file carrying genre, album, BPM, date and comment.
  - Add their expected display values to a new shared table, `fixtures/track_info_expected.tsv`, which both suites read, like `camelot_keys.tsv`.
- **Commits:** `fixtures: add tagged M4A and Ogg track info fixtures`, `cpp: read track info from every TagLib format`, `rust: check track info against the shared table`.

### 7. P2. Read key, BPM, year and comment from the same fields in both apps
- **Shared rules:**

  | Field | Rule | App that changes |
  |---|---|---|
  | BPM | `TBPM`, else `TXXX:BPM`, else Vorbis `BPM`. Parse with C++'s strict rules from `SeratoTags.cpp:225-254`, so `"+128"` and `"128\n"` are rejected. | Rust |
  | Key | `TKEY`, else `TXXX:INITIALKEY`, else Vorbis `INITIALKEY` or `KEY`. | Rust for TXXX, C++ for Vorbis `KEY` |
  | Year | `DATE`, then Vorbis `YEAR`. When no year parses, show the trimmed raw text, as C++ `readYear` does. | C++ for `YEAR`, Rust for raw text |
  | Comment | Only `COMM` frames with an empty description, the TagLib `COMMENT` property. `iTunNORM`-style frames are ignored. | Rust |
  | Text fields | Trim surrounding whitespace. | Rust, in `info_panel.rs:745-752` or better at read time in core |

  Rust changes go in `rust/crates/core/src/tags.rs:205-215`, using the concrete `Id3v2Tag` and `VorbisComments` where lofty's generic `ItemKey` map loses the field.
  C++ changes go in `readTrackInfo` in `SeratoTagReader.cpp:236-250`.
- **Tests first:**
  - Generate the cases (a) to (g) from the review, plus the raw date text case, as small tagged copies.
    Write them with mutagen through a uv script or with ffmpeg, recording provenance.
  - Add each expected value to `fixtures/track_info_expected.tsv`, and make both suites iterate the table.
- **Commits:** `fixtures: add track info field mapping cases`, then one `cpp:` and one `rust:` commit for the field rules.

### 8. P3. Rust: fall back past an artwork candidate that won't decode
- **Fix:** `select_artwork` in `rust/crates/core/src/tags.rs:505-522` and `rust/crates/gui/src/artwork.rs:44` return up to four candidates, front cover first.
  The GUI tries them in order, matching C++ `AudioMetadata.cpp:521-541` and `ArtworkLoader.cpp:190-200`.
- **Tests first:** a file with a corrupt front cover plus a valid JPEG of type "Other".
  Both suites assert the JPEG is shown, Rust in core or GUI tests and C++ in `cpp/tests/ArtworkTests.cpp`.
- **Commit:** `rust: try later artwork candidates when the first cannot be decoded`.

### 9. P3. C++: a stop near the end of the preview must not auto-advance
- **Fix:** `PluginPreviewSource::getNextAudioBlock` in `cpp/src/plugins/PluginPreviewSource.cpp:317-320` sets `ended` only when `!stopRequested`.
- **Tests first:**
  - A `cpp/tests/PreviewPlaybackTests.cpp` case: request a stop while fewer than one block's samples remain, render, and assert the source isn't ended.
  - Add the same scenario to the Rust insert tests in `rust/crates/playback/src/output/insert.rs` or the callback transport tests.
    If Rust already passes, keep it as a parity pin.
- **Commit:** `cpp: keep a late user stop from counting as the natural end`.

### 10. P3. Rust: the last Markers2 COLOR record wins
- **Fix:** `track_color` in `rust/crates/serato/src/lib.rs:186-193` returns the last match.
- **Tests:**
  - A serato crate test with two COLOR records.
  - A C++ `SeratoTagsTests.cpp` case pinning the current last-wins behavior.
  - Both build their payloads with the same layout.
- **Commit:** `rust: use the last Markers2 track color record`.

### 11. P3. Rust: canonical Base64 padding in Markers2
- **Fix:**
  - In `rust/crates/serato/src/markers.rs:488-500`, reject `=` unless the cleaned length is a multiple of 4, matching C++ `decodeTagBase64` and Rust's own `native::decode_cleaned_base64`.
  - Unpadded Serato text keeps decoding.
- **Tests:** cases for unpadded, fully padded, and partially padded text in both suites.
  Add the partially padded input to the shared fuzz corpus `cpp/tests/fuzz/corpus/` as a regression seed.
- **Commit:** `rust: require canonical Base64 padding in Markers2`.

### 12. P3. CLI output text
- **Number text:**
  - Replace `juce::JSON` number output in `cpp/src/cli/AudioAnalysisCliOutput.cpp`, where `machineReadableJsonOptions` and `csvFieldText` sit at lines 35-46.
  - The replacement is a helper that writes serde_json/ryu-compatible text: the shortest round-trip digits from `std::to_chars`, ".0" on whole numbers, and ryu's switch points between decimal and exponent form with an exponent like `e-6`, without zero padding or `+`.
  - Use it for JSON and CSV.
  - Since JSON is built through `juce::var`, write the number tokens with this helper and keep the structure.
  - The helper replaces only the number-to-text step.
    Keep the rounding of each field, two decimals for levels, milliseconds for duration and six decimals for the means,
    which Rust applies with `round_to` in `rust/crates/cli/src/output.rs` before serializing.
    Check each C++ field against that list, since `withMaxDecimalPlaces` no longer caps the digits.
- **Format name:** at `cpp/src/analysis/AudioAnalysis.cpp:377`, map MP4/M4A sources to "M4A file", matching Rust `format_display_name` in `rust/crates/core/src/decode.rs`.
  - Check the other format names against Rust's on the same fixtures.
  - `format_name` isn't a measurement, so there's no contract bump.
  - Check the `M4A file` condition in Rust `cache/schema.rs:128-131` for any dependence on the C++ name.
- **Tests first:**
  - C++ `CliTests.cpp` table cases for 1e-6, 1e-5, 0.0001, 1.0, -0.5, 123.45 and 1e16, with expected strings taken from serde_json's documented output.
  - A Rust `output.rs` test pinning the same table.
  - A shared CLI contract: `stereo_split_44100_16.wav` and the M4A fixture produce identical machine-output text from both CLIs.
    `rust/scripts/parity.sh` already diffs both CLIs' output.
- **Commits:** `cpp: write machine-readable numbers like serde_json`, `cpp: report MP4 audio as M4A file`.

### 13. P3. Rust: list the `loudness` alias in the sort error
- **Fix:** `rust/crates/core/src/sorting.rs:36` uses the same name list as C++ `CliOptions.h`: "peak, lufs, loudness, name, path".
- **Test:** add the message to the shared contract in `tests/cli_integration.py` (`test_option_values_and_double_dash`).
- **Commit:** `rust: list every accepted sort mode in the error`.

### 14. P3. CI and tooling
- **`rust.yml`:** in `.github/workflows/rust.yml:19` and `:39`, replace `cpp/cmake/MacSigning.cmake` with `cpp/cmake/Pluginval.cmake`.
  Commit: `ci: trigger Rust CI on the test plugin's pluginval include`.
- **`fixtures/generate.sh`:**
  - Parse `-h/--help`, which prints usage and exits 0 before anything else runs.
  - Reject unknown arguments.
  - Add `plugin_expected.py` to the `git status` provenance line (line 17).
  - Commit: `fixtures: add help to the generator and record every generator script`.
- **mutagen:**
  - Set the `pyproject.toml` dev group to `mutagen==1.47.0`, matching the four pinned scripts, after checking that no script needs a newer version.
  - Run `uv lock` and `uv run ty check`.
  - Commit: `build: pin the dev mutagen to the script version`.

### 15. Tooling: nextest profiles
- **Change:** add `.config/nextest.toml` at the workspace root.
  - `default` profile: `slow-timeout = { period = "30s", terminate-after = 4 }`,
    so a hung test fails by name instead of stalling the run.
    Longer overrides cover `test(integration_tests::)` and the release core tests.
  - `ci` profile: `fail-fast = false`, `failure-output = "immediate-final"`,
    and JUnit output that `rust.yml` uploads with the integration diagnostics.
  - `mutants` profile for task 21: `fail-fast = true` and a shorter slow timeout.
  - `default-miri` profile: a slow timeout that only reports, without `terminate-after`.
    `rust/miri.sh` runs `cargo miri nextest run`, which selects this profile and inherits `default`,
    and Miri multiplies each test's run time past the default termination.
  - Measure the instrumented `./coverage.sh` run, and add an override if a test comes near the termination limit.
  - Test groups only for tests shown to share a resource the code does not isolate,
    found through repeated fully parallel runs.
  - `rust/test.sh` and `rust/coverage.sh` select the `ci` profile through `NEXTEST_PROFILE` when `CI` is set.
  - Add `.config/**` to both path filters of `rust.yml`, the only workflow that runs nextest.
- **Checks:** `./test.sh --unit`, `./test.sh --gui-integration` and `CI=1 ./test.sh --unit` from `rust/`,
  and `./miri.sh` and `./coverage.sh` on macOS.
- **Commit:** `rust: add nextest profiles with slow-test termination`.

### 16. Tooling: lints, workflow lint and Dependabot
- **Lints:** deny `allow_attributes`, `allow_attributes_without_reason`, `dbg_macro` and `todo`
  in `[workspace.lints.clippy]` and in `rust/fuzz/Cargo.toml`.
  - The workspace has no `#[allow]` attributes, and the Rust rules already require `#[expect]` with a reason.
  - The workspace lints also apply to the ImageControl Rust crates, so lint them too.
  - The workspace and the fuzz crate have no `todo!` or `dbg!` uses, so those denials need no code changes.
  - Audit the 14 existing `unreachable!` uses first, five of them in the ImageControl plugin crate.
    Deny `unreachable` only if every remaining use can become a typed error or an `#[expect]` with a reason.
- **actionlint:** a prek hook for `.github/workflows/`,
  and a check in the root `format.sh` that skips with a notice when actionlint is missing, like shfmt and slb.
  Install it locally first with `brew install actionlint`, since the hook and the later workflow checks need it.
  Fix its findings in the existing workflows.
- **Dependabot:** a `cargo` entry for `/rust/fuzz`, which has its own lockfile.
- **Checks:** root `./lint.sh --check`, `image-control-plugin/rust/lint.sh --check`, `actionlint`, `shfmt`, `shellcheck -x`.
- **Commits:** `build: deny lint suppressions without reasons and leftover debug macros`,
  `ci: lint the workflows with actionlint`, `ci: update the fuzz lockfile with Dependabot`.

### 17. Tooling: application dependency audit with cargo-deny
- **Change:** a root `deny.toml` for the application packages.
  - `[graph]` targets `aarch64-apple-darwin` and `x86_64-pc-windows-msvc`, like `about.toml`.
  - `[advisories]`: `yanked = "deny"`, and every ignore carries a reason.
  - `[licenses]`: the `about.toml` accepted list.
    A check keeps both lists identical, so the audit and the shipped notices cannot disagree.
  - `[bans]`: `wildcards = "deny"` with `allow-wildcard-paths = true`, and `multiple-versions = "warn"`.
  - `[sources]`: deny unknown registries and git sources,
    and allow the `iced_baseview` fork and, from task 22, cli-tools.
- **Runner:** a `rust/test.sh` mode like ImageControl's `-l/--licenses`, covering advisories, bans and sources too,
  and a macOS step in `rust.yml` after the lint step.
  Add `deny.toml` to both path filters of `rust.yml`.
- **Checks:** the new mode passes, `shellcheck -x`, `actionlint`.
- **Commit:** `rust: audit application dependencies with cargo-deny`.

### 18. Tooling: property tests in both suites
The Rust suites come first, then the C++ checks for the shared formats and rules.

**Rust.**
- **Setup:** `proptest` with `default-features = false, features = ["std"]` in `[workspace.dependencies]`,
  used as a development dependency.
  - Every suite sets `failure_persistence: None`.
    A shrunk failure becomes a named unit test in the owning module, as fuzz findings become corpus seeds.
  - Suites are root-level `#[cfg(test)]` modules named by area, such as `test_overview_properties`.
  - Default case counts keep each suite within the one-second unit test budget.
    `PROPTEST_CASES=10000` runs the deep sweep.
  - Suites in Miri-covered crates get `#[cfg_attr(miri, ignore = "...")]`, because Miri multiplies each case's cost.
- **Suites,** each checked against the real API before writing it:
  1. `serato-tags`: Overview serialize, deserialize and serialize give the same cache bytes.
     Any bytes passed to the Overview, Markers2, BeatGrid and Autotags parsers return without panicking.
     Base64 decoding accepts every canonical encoding and rejects the non-canonical padding of task 11.
  2. `audiobatch-core` blobs: the `SPEC` spectrogram codec, the overload blob and the waveform cache blob round-trip,
     and truncated or extended encodings are artifact misses.
  3. `audiobatch-core` meter: splitting a short generated signal into arbitrary decode chunks
     gives the same sample and true peak bits and the same loudness within the documented contract as one chunk.
     True peak is never below the sample peak.
     Waveform buckets keep `min <= max` and cover every sample of their range.
  4. `audiobatch-core` normalization and presentation:
     peak-mode gain never makes a quantized output sample exceed the target,
     sorting is a total and stable order for every column,
     and BPM parsing accepts exactly the strict forms of task 7.
- **Checks:** `cargo test -p <package>`, the deep sweep of the touched suites, and `./miri.sh` after suites 1 and 2.
- **Commits:** one per suite, such as `rust: add Serato tag property tests`.

**C++.**
- **Setup:** RapidCheck, fetched by CMake at a pinned commit next to GoogleTest, linked only into `AudioBatchTests`.
  - The suites are `juce::UnitTest` classes that `TestMain.cpp` registers as GoogleTest tests,
    so properties run through `rc::check` inside those suites and report failures with `expect`,
    including RapidCheck's shrunk counterexample and seed.
    The GoogleTest-only `RC_GTEST_PROP` macro would bypass the suite factories in `tests/TestSuites.h`.
  - Default case counts keep each suite inside the one-second unit test budget and the `unit` CTest label.
    `RC_PARAMS="max_success=10000"` runs the deep sweep.
  - A shrunk failure becomes a named example case in the owning suite, as on the Rust side.
  - Build with Apple Clang and libc++ and with MSVC under the existing warnings-as-errors settings,
    including the ASan, TSan and RealtimeSanitizer presets that build `AudioBatchTests`.
    Mark the dependency `SYSTEM` like GoogleTest.
- **Checks,** matching Rust suites 1, 2 and 4 where the behavior is shared:
  1. Serato: the Overview cache representation round-trips with the same bytes as the Rust codec,
     arbitrary bytes passed to the tag parsers return without crashing,
     and `decodeTagBase64` accepts every canonical encoding and rejects non-canonical padding.
  2. Spectrogram: the shared `SPEC` codec round-trips, and truncated or extended blobs are rejected.
  3. Normalization and presentation: peak-mode gain never makes a quantized output sample exceed the target,
     sorting is a total and stable order, and the strict BPM parser of task 7 accepts exactly the canonical forms.
  4. Machine-readable numbers from task 12: for arbitrary finite doubles,
     the helper's text parses back to the same value and follows the serde_json/ryu form rules, with no `+` and no exponent zero padding.
     The fixed table of task 12 stays as the cross-implementation contract.
  The meter's chunk invariance stays a Rust check,
  because the C++ meter is libebur128 driven through JUCE readers with no injectable chunking.
- **Checks:** `./test.sh --unit` from `cpp/`, the `RC_PARAMS` deep sweep of the new suites, and `./sanitize.sh`.
- **Commits:** `cpp: add RapidCheck for property checks`, then one per check group,
  such as `cpp: check Serato tag codecs with properties`.

### 19. Tooling: fuzz dictionaries and runner
- **Dictionaries** for every target:
  Serato tag names, Markers2 entry names and Base64 fragments for `serato_tags`,
  the CLI options for `cli_arguments`,
  container magic and chunk ids for `decode_audio`,
  such as `RIFF`, `WAVE`, `fmt `, `data`, `FORM`, `AIFF`, `COMM`, `SSND`, `fLaC`, `ID3`, `ftyp` and `moov`,
  and the blob magic values for `cache_blobs`.
  - The shared-layout dictionaries live beside the shared corpus in `cpp/tests/fuzz/dictionaries/`,
    and the Rust-only ones in `rust/fuzz/dictionaries/`.
  - A stable test in `rust/fuzz/tests/` requires the CLI dictionary to hold every long option of the clap command,
    which both CLIs share, so it cannot drift.
- **Runner:** `rust/fuzz.sh` and `cpp/fuzz.sh` get the same new options and behavior:
  - `-j/--jobs <count>`: libFuzzer fork mode with `-ignore_crashes=0 -ignore_timeouts=0 -ignore_ooms=0`,
    so fork mode cannot hide findings.
  - `-dict=` is passed automatically when a target has a dictionary.
  - After a failure, continue with the remaining targets,
    print the `ERROR`, `SUMMARY` and `Test unit written to` lines with the replay command,
    and exit nonzero with the list of failed targets.
  - `-C/--corpus <directory>`: a persistent, uncommitted corpus that receives new inputs instead of `scratch/`.
  - `-m/--minimize`: merge the new inputs into that corpus with `-merge=1`. Committed seeds are never modified.
  - Keep the resource limits, ASan quarantine settings and replay semantics,
    and the `--targets` groups of `rust/fuzz.sh`. `cpp/fuzz.sh` has no groups and always runs both harnesses.
- **Checks:** in both projects, `./fuzz.sh --build-only`, `./fuzz.sh --no-build --replay`
  and `./fuzz.sh --no-build --fuzz --seconds 30 --jobs 4 --minimize --corpus <scratch directory>`.
  Also `cargo test --manifest-path fuzz/Cargo.toml` from `rust/`, `shfmt` and `shellcheck -x`.
- **Commits:** `rust: add fuzz dictionaries`, `cpp: use the shared fuzz dictionaries`,
  `rust: fuzz in parallel and report every failing target`, `cpp: fuzz in parallel and report every failing target`.

### 20. Tooling: fuzzing feature, new targets and a weekly campaign
- **`fuzzing` feature:** every crate that owns a fuzzed private item gets `fuzzing = []`
  and `#[cfg(feature = "fuzzing")] #[doc(hidden)] pub mod fuzz_support;`.
  These are `audiobatch-core` for the GEOB read, `audiobatch-plugins` for its private `scan_protocol` module
  and the plugin data files, and `vst3-host` for the `moduleinfo.json` parser.
  - Its entry points reach private items and assert invariants, so those items keep their narrow visibility.
  - The fuzzed readers take paths today, such as `load_from`, `read_module_info` and `read_ordered_geob`.
    Split each into its path wrapper and a parser over bytes or text that the entry point calls,
    without changing behavior, so a target does no file I/O per input.
  - The fuzz crate enables the features, and its existing clippy run lints them.
    Add `audiobatch-plugins` and `vst3-host` to `rust/fuzz/Cargo.toml`
    and to `FUZZ_LOCKED_PACKAGES` in `bump-version.sh`, which pins the application packages of the fuzz lockfile.
    Run `./fuzz.sh --build-only` before writing the targets,
    because the hosting crates join the nightly sanitizer build for the first time.
  - Update the fuzz rule in `rust/AGENTS.md` from "only public library interfaces" to this boundary.
- **New targets,** each with committed seeds, a dictionary where useful, a row in `rust/fuzz/README.md`
  and a place in the `fuzz.sh` target groups, checked against the module's real input boundary first:
  1. `geob_frames`: the ordered GEOB read of task 2 and the frame salvage of task 1, which share the frame walker.
     It never panics, an unrelated GEOB never invalidates a Serato kind,
     and a frame lofty rejects never removes another frame.
  2. `plugin_data`: `plugins.json`, `plugin-chain.json` and chain presets, the hand-editable data files.
     Accepted inputs round-trip, and VST3 and CLAP state never cross formats.
  3. `scan_protocol`: the scan worker messages, which come from a process that loads untrusted plugins.
     Decoding never panics, allocations stay bounded, and accepted messages round-trip.
  4. `module_info`: the VST3 `moduleinfo.json` reader, which reads untrusted bundle files.
  5. `aiff_writer`: short sample blocks and gains through the AIFF writer, decoded back,
     match the quantized values with consistent header and frame counts.
- **Weekly campaign:** `.github/workflows/fuzz.yml`,
  on a weekly schedule and on `workflow_dispatch` with seconds, jobs and Rust target group inputs.
  It runs on macOS with nightly Rust, Homebrew LLVM and the JUCE submodule,
  `concurrency` without cancellation, and `permissions: contents: read, actions: read`.
  1. Restore the last successful `main` run's corpora with `gh run list` and `gh run download`, failing softly.
     The Rust targets and the C++ harnesses keep separate persisted corpora.
  2. Replay the committed corpora of both projects.
  3. Fuzz the Rust parser targets as a required step with `--jobs`, `--corpus` and `--minimize`.
  4. Build the C++ harnesses with `cpp/fuzz.sh --build-only`,
     then fuzz `SeratoTagFuzzer` and `CliArgumentsFuzzer` as a required step with the same options.
     Each harness reads the shared seeds and dictionaries, so both implementations get the same campaign.
  5. Fuzz the Rust decoder as the documented non-blocking diagnostic step, keeping its outcome.
  6. Upload the minimized corpora after a successful run on `main`, and the crashing inputs after a failure.

  Add the workflow to the CI section of the root `AGENTS.md`.
  State there that the scheduled campaign is the exception to cancelling superseded runs,
  because a cancelled campaign loses its corpus.
- **Checks:** those of task 19, `actionlint`, and a `workflow_dispatch` run after the user pushes.
- **Commits:** `rust: expose fuzz entry points behind a fuzzing feature`,
  `build: pin the new fuzz packages when bumping versions`,
  one per target such as `rust: fuzz the plugin data files`,
  and `ci: add a weekly fuzz campaign with a persisted corpus`.

### 21. Tooling: mutation testing
- **Configuration:**
  - `[profile.mutants]` in the root `Cargo.toml`, inheriting `test` with `debug = "none"`.
  - `.cargo/mutants.toml`: `test_tool = "nextest"`, `profile = "mutants"`, `cap_lints = true`, `gitignore = true`,
    and timeouts measured on the slowest selected package.
  - `examine_globs` covers only pure logic: `serato-tags`, and the core codecs, formatting, sorting,
    normalization gain, overloads, waveform and loudness gating.
    The GUI, playback callbacks, unsafe hosting, log setup, `fuzz_support`, benches and examples stay out.
  - Every `exclude_re` entry has a comment explaining why its mutant is equivalent.
- **Runner:** `rust/mutants.sh` with `-p/--package`, `-f/--file`, `-i/--in-diff <ref|file>`, `-s/--shard <k/n>`,
  `-j/--jobs`, `-P/--proptest-cases` (default 16), `-l/--list`, and `--` passthrough.
  - It always passes `--cargo-arg=--locked`, treats exit codes 2 and 3 as results,
    and summarizes the missed and timed-out mutants.
  - cargo-mutants copies the whole repository, JUCE and fixtures included,
    so local runs copy once per job and CI uses `--in-place` on its disposable checkout.
- **CI:** `.github/workflows/mutants.yml`, weekly and on dispatch,
  with macOS shards under `max-parallel: 1` for the one-runner policy, uploading `missed.txt`, `timeout.txt` and `outcomes.json`.
- **Triage:** after the first full run, every non-equivalent missed mutant is a shortcoming.
  Add a test that kills it, confirmed failing against the mutant, grouped into commits by module.
- **Checks:** `./mutants.sh --list`, `./mutants.sh --in-diff main`, `./mutants.sh --package serato-tags`,
  `shfmt`, `shellcheck -x`, `actionlint`.
- **Commits:** `rust: add mutation testing configuration and runner`, `ci: add a weekly mutation testing run`,
  then `rust: test <area> behavior that mutants missed` per area.

### 22. Tooling: xtask runner
- **Crate:** `rust/crates/xtask`, package and binary `audiobatch-xtask`.
  - The `rust/crates/*` member glob picks it up.
    Replace the `rust/crates/*` entry of `default-members` with the explicit application crates,
    so a plain `cargo build` from the root does not build the task runner,
    and keep it out of `APPLICATION_PACKAGE_ARGS` in `rust/common.sh`.
  - Document it in the workspace layout of `rust/AGENTS.md` as repository tooling, not part of the application.
  - `cli-tools-xtask` as a git dependency with an explicit `rev`, because its API still changes.
    Allow the source in `deny.toml`.
  - Compare `cargo tree -d` before and after, and align versions to avoid new duplicate crate versions.
  - `.cargo/config.toml` gets `[alias] xtask = "run --quiet --package audiobatch-xtask --"`.
  - `main.rs` registers project builtins on `Runner::new().with_delegation()`:
    - `normalization-corpus` detects materialized LFS audio in `fixtures/normalization/`
      and exports `AUDIOBATCH_REQUIRE_NORMALIZATION_FIXTURES=1`, or warns that full-corpus coverage was skipped.
    - `cpp-artifacts` puts the platform's C++ CLI and `AudioBatchTests` paths
      into `AUDIOBATCH_CPP_CLI` and `AUDIOBATCH_CPP_TESTS`,
      and skips the cross-implementation tasks with a note when they are missing.
    - `test-plugin` builds the JUCE test VST3 with `test-plugin/build.sh` when it is missing,
      so the real plugin tests cannot skip silently.
  - Unit tests check that the task file parses, that every group resolves through `Runner::resolve_task_ids`,
    and the builtins' path logic on temporary trees.
  - A crate `README.md`, `//!` docs on every file, and the workspace lints.
- **`xtask.toml`** at the root.
  Its tasks call the existing scripts with `command = ["bash", "<project>/<script>", ...]`.
  - `[settings]`: `log_dir = "rust/target/xtask-logs"`, `default_group = "check"`,
    and the `runner` hand-off, so an installed generic `xtask` delegates to the crate.
  - Scopes `cpp`, `rust`, `imagecontrol`, and `audiobatch` including `cpp` and `rust`, the all-checks selectors.
  - Locks: `cargo-target` for every task building `rust/target`, one per C++ build directory,
    `desktop-gui` for the C++ driven GUI tier, and `test-plugin`.
  - Miri, fuzzing, RealtimeSanitizer and the macOS sanitizers carry `platforms = ["macos"]`.
  - Groups:
    - `check`, the default: root `format.sh --check` and `lint.sh --check`, `rust/test.sh --unit`,
      the C++ Debug unit tier and the ImageControl tests, by scope.
    - `test`: every Rust tier, both C++ build types with unit and integration tiers, and ImageControl.
    - `audits`: Miri, fuzz replay and parser fuzzing, RealtimeSanitizer and the C++ sanitizers.
    - `cross`: `shared_cache`, the six `parity.sh` runs and the macOS AAC reconstruction contracts.
    - `coverage`, `fuzz`, `mutants`, `deny`, and `all-checks` with everything `.agents/commands/all-checks.md` lists.
    - `bump` replaces the preset with the root `bump-version.sh`,
      which also bumps CMake, the test plugin and the fuzz lockfile.
    - `update` replaces the preset with `cargo update`, the fuzz lockfile update and `uv lock --upgrade`, then `check`.
      Incompatible upgrades stay with `/update-deps` and `/update-gpui-kit`,
      because of the coordinated `vst3`, Clack and gpui pins.
  - Every task has a `label`, a `priority`, `require_commands` or `skip_if_missing` with an install hint,
    and `notes` naming its artifacts.
- **Integration:**
  - The prek `cargo-fmt` and `cargo-clippy` hooks already cover `rust/`.
    Lint, format and test `audiobatch-xtask` through a tooling package list in the Rust scripts.
  - In `rust.yml`, add `xtask.toml` to the path filters that task 14 also edits, since `rust/**` covers the crate,
    and a step that runs the crate tests and `cargo xtask list`.
  - Document `cargo xtask` in the root `AGENTS.md` and README,
    and name `cargo xtask all-checks` as the runner in `.agents/commands/all-checks.md`,
    whose checklist stays authoritative.
- **Checks:** `cargo test -p audiobatch-xtask`, `cargo xtask list`, `cargo xtask check --dryrun`, `cargo xtask check`
  and `cargo xtask --scope rust test`.
  Run `cargo xtask check` on Windows when a machine is available, otherwise report it unverified.
- **Commits:** `build: add the xtask runner crate`, `build: define the repository tasks in xtask.toml`,
  `ci: validate the xtask task file`, `docs: document the xtask runner`.

### 23. Tooling: agent commands
- `/audit-docs [scope]`: a read-only drift audit of `AGENTS.md`, `ARCHITECTURE.md`, the READMEs
  and `fixtures/README.md` against the scripts, workflows and manifests they describe.
- `/address-pr-comments`: validate each review comment against the code, explain false positives with evidence,
  fix confirmed issues with reproducing tests first, and never publish.
- `/plan-workflow`: require property tests, fuzz targets or mutation checks
  when a task changes a parser, codec, on-disk format or numeric bound,
  and an `/audit-docs` pass before the final verification.
- `/all-checks`: opt-in `coverage`, `fuzz`, `mutants` and `deny` modes, run through xtask.
- Add the `.agents/skills/<name>/SKILL.md` links and the editor views the root `AGENTS.md` describes.
- **Checks:** `slb` on the changed prose.
- **Commits:** `docs: add audit-docs and address-pr-comments agent commands`,
  `docs: require property and fuzz coverage in plans`.

### 24. Guideline pass
- Run `/guidelines-review changes` over everything tasks 1 to 23 changed,
  with the project `AGENTS.md` files, `.agents/rules/code-organization.md` and `.agents/rules/comments.md` as authority.
- Check item order, `//!` docs and docstrings, named constants, script options and help,
  semantic line breaks, and comments that describe current behavior.
- **Commits:** `cpp:`, `rust:`, `build:` or `docs:` cleanup commits, only if it finds anything.

### 25. Final full verification
- Run `.agents/commands/all-checks.md` for scope `all`, through `cargo xtask all-checks` where it covers the checklist:
  - root `./format.sh --check` and `./lint.sh --check`;
  - C++ `./test.sh` (both tiers);
  - Rust `./test.sh --unit`, `--gui-integration`, `--optimized`, `--cli-integration`, `--doc`;
  - `rust/scripts/parity.sh` on `fixtures/` and with `--normalize` on `fixtures/normalization`;
  - the shared-cache test with `AUDIOBATCH_CPP_TESTS` set;
  - the fixture generators' `--check` modes and `shasum -c fixtures/checksums.sha256`;
  - on macOS, `rust/miri.sh`, both fuzz scripts for every target, RealtimeSanitizer and the C++ sanitizers;
  - `PROPTEST_CASES=10000` over the Rust property suites and `RC_PARAMS="max_success=10000"` over the C++ ones;
  - `rust/mutants.sh --in-diff main` and one full shard;
  - the cargo-deny mode, `actionlint` and `prek run --all-files`;
  - `image-control-plugin/build.sh --test` and `image-control-plugin/rust/lint.sh --check`,
    since the workspace lints of task 16 also reach the ImageControl Rust crates.
- After the user pushes, a `workflow_dispatch` run of `fuzz.yml` and `mutants.yml`.
- Fix every finding, then report what remains unverifiable locally, which is Windows/MSVC.

## Verification end to end

- **Task 1:** run `audiobatch-rs -n -D --peak -1` on the malformed-frame MP3 copy, with an isolated `AUDIOBATCH_DATA_ROOT`.
  `ffprobe -show_entries format_tags` should show the title and artist kept.
  Run the same with the C++ CLI.
- **Task 3:** compare `file_analysis.true_peak_left` from both CLIs in separate scratch databases, staying within the documented bound.
- **Tasks 4 and 12:** normalize the 8-bit fixture with both CLIs.
  `ffprobe` should show `pcm_s16be` from both, with identical JSON output text.
- **Task 5:** press Ctrl-C during `audiobatch list --rescan`.
  Expect the warning, exit status 130, and the partial list saved.
- **Tasks 6 and 7:** both suites pass against `fixtures/track_info_expected.tsv`.
- **Task 15:** a temporary test that sleeps past the slow timeout is terminated and named in the report.
  Remove it afterwards.
- **Tasks 19 and 20:** a temporary crashing input placed in a scratch corpus is reported with its replay command,
  and the remaining targets still run.
- **Task 21:** `./mutants.sh --list` lists only mutants inside the examined modules.
- **Task 22:** `cargo xtask all-checks --dryrun` lists every entry of `.agents/commands/all-checks.md`,
  and an installed generic `xtask` hands off to `audiobatch-xtask`.
- Remove scratch outputs afterwards.
  The git-ignored `cpp/cmake-build-mac-dist` left from the review should be rebuilt with `cpp/package-macos.sh --clean` the next time you package.
