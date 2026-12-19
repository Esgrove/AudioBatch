# ImageControl: stereo history and full-band inspector

Scope: the C++ ImageControl plugin in `image-control-plugin/` only, as the user requested.
The Rust ImageControl experiment, both AudioBatch applications, and the application parity rules are out of scope.
`tests/PluginParity.cpp` scenarios keep the new parameters at their neutral defaults,
so cross-implementation workloads stay unchanged.
Platforms are macOS and Windows.

## Decisions

- **History graph: option A.**
  A collapsible History section between the correlation meters and the band controls,
  with one lane per band aligned under its meter.
  Each lane plots correlation in yellow on −1 to +1 and measured width in blue on 0 to 2,
  scrolling with the newest reading at the right edge.
- **Side panel: option 3.**
  A collapsible right-side Full band inspector with Mid and Side sliders,
  each with a horizontal peak meter and a peak readout,
  a Width slider, a full-band correlation meter,
  and a full-band history graph when the panel has enough height.
  Collapsed, it becomes a narrow rail with a chevron and two small live Mid and Side meters.
- **Signal chain: after the band sum.**
  Full-band Mid, Side, and Width form a master Mid/Side stage on the summed, panned band output,
  before output gain and Delta.
  Width 0 therefore collapses the whole output, band pans included. There is no full-band Recover.
- **Panel space comes from the content.**
  Opening the panel keeps the window size and narrows the spectrogram and band area.
  The only exception: a window narrower than the minimum width plus the panel width widens to that minimum.
- **Output gain stays in the header.**
- **History span is a Settings choice** of 5, 10, 30, or 60 seconds, saved with the editor state, defaulting to 10.

## Definitions

- **Measured width** is the Side to Mid RMS ratio, $\sqrt{\sigma_S^2 / \sigma_M^2}$,
  derived from the moments `BandCorrelation` already accumulates:
  $\sigma_M^2 = (\sigma_L^2 + \sigma_R^2 + 2c)/4$ and $\sigma_S^2 = (\sigma_L^2 + \sigma_R^2 - 2c)/4$.
  The Width parameter multiplies this ratio, so 0 is mono, 1 is Side as loud as Mid, and 2 is twice as loud.
  The reading is unavailable (NaN) when both powers are below the existing minimum,
  and over range when only Mid is below it.
  Displays clamp to 2 with an over-range marker.
  A one-sided band has width 1 while its correlation stays unavailable, and the docs say so.
- **Measurement points.**
  Per-band and full-band correlation and width are measured before Delta and Mono,
  like the existing band correlation, and full-band after the master stage.
  Mid and Side peaks are measured on the final output after output gain, Delta, and Mono,
  because they report the level that leaves the plugin.
- **Peak transport.**
  The audio thread is the single writer of a per-channel "peak since last read" atomic: load, max, store.
  The message thread reads it with `exchange(0)`.
  A race can report one peak in two consecutive frames but never loses one.
- **Peak ballistics** run on the message thread from elapsed seconds:
  instant attack, a 1 s hold, a 12 dB/s release, and a −48 to +6 dBFS scale.
  The numeric peak hold resets on click and highlights above 0 dBFS.

## Tasks

Each task is one or more `image-control:` commits with a concise body, staged with explicit paths.
After every commit: `clang-format -i --style=file` on the changed C++ files, `prek` on the staged files,
and the targeted checks the task lists, run from `image-control-plugin/`.
Each commit updates `README.md`, `ARCHITECTURE.md`, and `AGENTS.md` where its behavior is documented,
concisely, with semantic line breaks, describing current behavior.
Every new function gets a `///` docstring with its threading and real-time constraints.
New files follow `.agents/rules/code-organization.md` and `.agents/rules/comments.md`,
and go into `IMAGE_CONTROL_SOURCES` or `IMAGE_CONTROL_TEST_SOURCES`.

### 1. Split the editor layout out of `ImageControlEditor.cpp`

`ImageControlEditor.cpp` already has 1021 lines, and both features add layout code.
Move `resized`, `compactHeight`, `layoutHeader`, `layoutBandControlsDisclosure`,
and their layout constants into `src/ImageControlEditorLayout.cpp`, without behavior changes.

- Commit: `image-control: move the editor layout into its own file`.
- Check: `./build.sh --test --debug`. The existing layout tests must pass unchanged.

### 2. Add RapidCheck to the unit tests

The sound-state codec changes in task 4, and the plan workflow requires property tests for codec changes.
Fetch RapidCheck in `CMakeLists.txt` at the same pin as `../cpp/CMakeLists.txt`, for `ImageControlTests` only.
List it under Dependencies in `image-control-plugin/AGENTS.md`.

- Commit: `image-control: add RapidCheck to the unit tests`.
- Check: `./build.sh --test --debug` on Windows. CI confirms macOS.

### 3. Measure per-band stereo width

Extend `BandCorrelation` to publish a width reading for each band from the same moments, in the same partition,
and add it to `BandCorrelationSnapshot` and the processor accessors.
No new accumulation or filter work.

- Tests first in `CorrelationTests.cpp`, using analytic signals from `TestSignals.h`:
  identical channels give width 0,
  opposite-polarity channels give over range,
  equal-power uncorrelated noise gives about 1 within a statistical bound,
  a one-sided band gives width 1 while correlation stays NaN,
  silence gives NaN,
  and a Width parameter of 0.5 on decorrelated input halves the reading.
  Also cover lifecycle invalidation and expiry, matching the correlation contract.
- Commit: `image-control: measure per-band stereo width`.
- Check: `ctest --test-dir cmake-build-debug -R Correlation`.

### 4. Add full-band Mid, Side, and Width

**Parameters.**
Append `full_mid`, `full_side`, and `full_width` after the Recover parameters,
named "Full Band: Mid", "Full Band: Side", and "Full Band: Width", with version hint 8.
Mid and Side reuse the band gain range and formatting, defaulting to 0 dB.
Width reuses the band Width range, step, and formatting, defaulting to 1.
Add `FULL_BAND_PARAMETER_VERSION` and update the "currently 8" note in `AGENTS.md` to 9.

**Processing.**
Add full-band targets to `ProcessingControlValues` and the cached conversions in `updateProcessingTargets`.
Bypass supplies neutral values.
In `MultibandImager::mixPartition`, apply 20 ms smoothed master gains after the band sum,
before output gain and Delta:

- On the centred path, scale the summed Mid and Side before the single reconstruction, at no extra cost.
- On the panned path, derive Mid and Side from the summed left and right, scale them, and reconstruct.
- Mono input applies only the Mid gain.
- `isNeutral` requires the master smoothers settled at unity,
  so the exact-neutral shortcut stays bit-exact and the stage is skipped when settled at unity.
- Delta includes the master stage. Latency and tail are unchanged.

**Sound state.**
`processingStateFromXml` accepts only complete sound sets,
so existing presets, A/B slots, and provenance baselines would be rejected once the parameters exist.
Bump `SOUND_STATE_VERSION` to 2 for the full set.
Accept version 1 exactly as today, filling the three new parameters with their neutral defaults.
Reject everything else as before.
Check whether `COMPARISON_STATE_VERSION`
and `PRESET_PROVENANCE_STATE_VERSION` need anything beyond accepting version-1 sound children.
A/B, presets, undo, and the modified indicator include the new parameters,
and older plugin builds reject version-2 preset files, which the README notes.

**Tests first:**

- `HostContractsTests.cpp`: host indices of the appended parameters, unchanged indices for all existing ones,
  `FiniteParameter` rejection of non-finite values and text, and defaults when restoring older host state.
- `ImagerTests.cpp` and `ProcessorTests.cpp`, with analytic expectations:
  output Mid and Side scale exactly by the master gains on the centred path,
  the panned path matches its explicit Mid/Side formula,
  Width 0 gives identical channels,
  bypass ignores the controls,
  Delta at neutral band settings outputs exactly the master stage's change,
  mono input ignores Side and Width,
  and automation in real-time and non-realtime rendering, with click-free ramps.
- The existing bit-exact neutral tests pass without any added tolerance.
- `ProcessingStateTests.cpp` with RapidCheck:
  version-2 round trip of random legal snapshots,
  version-1 to version-2 migration equal to the version-1 values plus neutral defaults,
  and rejection of missing, duplicated, unknown, non-finite, or out-of-range entries in both versions.
- `PresetWorkflowTests.cpp` and `ComparisonTests.cpp`: a version-1 preset and comparison state load neutral,
  A/B and presets recall the new parameters,
  and one recall forms one undo step.

- Commits:
  `image-control: add full-band Mid, Side, and Width parameters`, for parameters, DSP, and tests,
  and `image-control: migrate version-one sound states to full-band defaults`, landed together or in that order,
  so no commit rejects existing presets.
- Checks: `./build.sh --test --debug` and `./build.sh --test`.
  Then `./build.sh --validate` with pinned pluginval, because the parameter count changes.
  Compare `ImageControlBenchmark --quick` in Release against a matched baseline build of the previous commit,
  and record the result if `docs/performance.md` tracks this workload.

### 5. Meter full-band correlation, width, and Mid/Side peaks

Add a fifth moment set for the post-master-stage sum to `BandCorrelation`, or a small `FullBandMeter` in `src/dsp/`
if that keeps `BandCorrelation` focused.
Add the peak accumulators on the final output.
Metering runs only while a consumer is visible:
the correlation row, the History section, or the open or collapsed panel,
through the existing enable flag and generation counters.

- Tests first: full-band readings equal those of the summed signal computed independently in the test.
  Peaks equal the analytic maximum of $|M|$ and $|S|$ after Mono, and are not lost across concurrent reads.
  Readings stay NaN while disabled and after lifecycle changes.
- Add a `RealtimeTests.cpp` scenario with metering and a non-neutral master stage active.
- Commit: `image-control: meter full-band correlation, width, and peaks`.
- Checks: `ctest -R "Correlation|Processor"`.
  On macOS, CI runs `./sanitize.sh --thread` and `./sanitize.sh --realtime` for the new atomics.
  They cannot run locally on Windows.

### 6. Add the stereo history model

`src/ui/StereoHistory.*` holds a message-thread ring for each series (four bands and full band).
Each series stores correlation and width minima, maxima, and last values in fixed-duration buckets,
sized for the 60 s maximum at display resolution.
It is driven by elapsed seconds, never frame counts.
Unavailable readings leave gaps.
It clears on hidden editors, lifecycle generation changes, and gaps longer than the span,
as `BandCorrelationMeter` history does.
It is never serialized.

- Tests in a new `StereoHistoryTests.cpp`:
  bucket aggregation, expiry at the span boundary, gap handling,
  span changes reselecting retained data without a reset, clearing rules,
  and a bounded memory footprint.
- Commit: `image-control: add the stereo history model`.

### 7. Show per-band history lanes

- `src/ui/StereoHistoryLane.*` paints one series with JUCE graphics:
  readouts in its header,
  correlation and width traces,
  the over-range marker,
  min and max envelopes when one pixel column spans several buckets,
  and an accessible read-only value.
- Add `DisplayDisclosure historyDisclosure {"History", ...}`
  with a persisted `showStereoHistory` editor property, defaulting to false so existing projects look the same.
  Add a matching Settings toggle.
  Add a `historySeconds` property with a Settings choice, covered by the appearance reset.
- Layout: a `STEREO_HISTORY_HEIGHT` row between the correlation row and the band controls disclosure,
  aligned to the strip columns,
  included in `compactHeight`, the band-section clamp, and the hidden-spectrogram fixed height,
  preserving the saved expanded height rules.
- Tests in `ImageControlEditorTests.cpp` and `ControlLayoutTests.cpp`:
  column alignment, show and hide with and without compact controls and a hidden spectrogram,
  saved height preservation, persisted properties, older states defaulting to hidden,
  keyboard disclosure, and accessibility values. No pixel assertions.
- Commit: `image-control: show per-band width and correlation history`.
- Check: `ctest -R "Editor|Layout|History"`.

### 8. Add the full-band inspector panel

- `src/ui/FullBandPanel.*` contains:
  Mid and Side `ControlSlider` rows through `HistorySliderAttachment`,
  so edits create undo entries and stay out of host automation history,
  a `PeakMeter` under each of them,
  a Width slider,
  a `BandCorrelationMeter` for the full band,
  and a full-band `StereoHistoryLane` shown only when the remaining height fits its minimum.
- A collapsed rail with a chevron and mini Mid and Side meters.
  It stays visible whenever the panel is closed, so the panel can always be reopened.
- A persisted `showFullBandPanel` property, defaulting to false, with a Settings toggle.
- Layout: `FULL_BAND_PANEL_WIDTH` or the rail width comes off the right of the content area,
  below the header and the optional processing toolbar, down to the bottom.
  Opening the panel raises the minimum resize width by the panel width,
  and widens the window only when it is narrower than that.
  The preset toolbar placement, band heading layout, and the spectrogram's plot geometry all follow the narrower content area.
- Tests:
  panel and rail bounds at minimum and default sizes, with every other section shown or hidden,
  minimum width handling,
  slider attachment to the new parameters with undo and redo,
  peak ballistics from injected elapsed time,
  the history lane appearing only above its height threshold,
  persisted properties,
  and accessibility names and values.
- Commits: `image-control: add the full-band inspector panel`,
  and `image-control: show full-band history in the inspector` if separating it keeps each commit reviewable.
- Check: `ctest -R "Editor|Layout|FullBand"`, then `./build.sh --validate`.

### 9. Fuzz the sound state codec

Preset import and host restore parse untrusted XML through `processingStateFromXml`,
and task 4 changes that parser.
ImageControl has no fuzz harness yet.
Add a libFuzzer target for sound, comparison, and provenance XML,
built only through a macOS `sanitize.sh --fuzz` preset,
with a small committed seed corpus of version-1 and version-2 states.
Wire it into `image-control.yml` next to the other macOS sanitizers.
This is new infrastructure. If it grows beyond a small harness, propose it as its own follow-up instead.

- Commit: `image-control: fuzz the sound state codec`.

Status: committed from Windows as `7e9e480e`.
The harness compiles with MSVC `/W4 /WX`, its nine seeds replay through it without an abort,
and `./lint.sh --check`, the formatters, shellcheck, and slb pass there.
The libFuzzer build itself is unverified, because it needs macOS.

Verify it on macOS with Homebrew LLVM and Ninja, from `image-control-plugin/`:

```shell
./sanitize.sh --fuzz
./lint.sh --check
actionlint ../.github/workflows/image-control.yml
```

Done means the `SoundStateFuzzer.Corpus` CTest replay passes
and the 60-second fuzz run ends with "Every fuzz run passed."
If the build fails, check the global `-fsanitize=fuzzer-no-link` in `cmake/Verification.cmake` first,
since sanitizer builds treat warnings in owned targets, including JUCE modules, as errors.
If a run fails at startup or exit, check the static `FuzzContext` in `tests/fuzz/SoundStateFuzzer.cpp`,
which keeps a JUCE initialiser and an `ImageControlProcessor` alive until the process exits.
Fix failures in a follow-up `image-control:` commit with explicit-path staging.

### 10. Documentation audit

Run `/audit-docs imagecontrol` over `image-control-plugin/README.md`, `ARCHITECTURE.md`, and `AGENTS.md`,
and fix the drift it finds.
Cover at least the signal flow, the correlation and width section, the editor sections and properties,
the state versions, the parameter list, and the keyboard and Settings tables.

- Commit: `docs: describe ImageControl history and full-band controls`, if anything remains after the per-task updates.

### 11. Final verification

Run `/all-checks imagecontrol`, following `.agents/commands/all-checks.md`:
formatting, `./lint.sh --check` with clang-tidy, Debug and Release builds and tests,
`./build.sh --validate`, and the guideline pass over the changed files.
Fix every finding, warning, and failure before finishing.
On Windows this cannot run the Audio Unit validation, sanitizers, coverage, or the macOS fuzz target.
Report those as covered only by CI on macOS, not as verified locally.
