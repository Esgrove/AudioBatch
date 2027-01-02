# AGENTS.md

AudioBatch is a JUCE-based C++23 application for analyzing and batch processing audio files.
This file governs the application in `cpp/audiobatch/`, its scripts and the shared CMake modules in `cpp/`,
and the test plugin in `cpp/test-plugin/`.
Paths below that start with `src/` or `tests/`, `CMakeLists.txt`, and `ARCHITECTURE.md` are in `cpp/audiobatch/`.
Build directories and the finished executables are in `build/` at the repository root.
Other paths are relative to `cpp/`. Run the commands below from there.
The plugins next to the application follow [`plugin-shared/AGENTS.md`](plugin-shared/AGENTS.md).
The Rust application lives in `../crates`, and the root `AGENTS.md` describes the repository layout.

It builds two deliverables from a shared core:

- GUI target: `AudioBatch` producing `AudioBatch.app` on macOS and `AudioBatch.exe` on Windows,
  which `cargo xtask build` copies to `build/bin/` as `AudioBatchApp.exe`. This is the primary deliverable.
- CLI target: `AudioBatchCli` producing `audiobatch`.

The GUI is the primary interface and the main focus of development.
The CLI is a thin console front end over the same analysis and normalization core,
so changes to shared services must keep both targets working.

## What It Does

- Analyze audio files for decoded sample peak, true peak, and integrated loudness (EBU R128).
- Cache analysis results in SQLite so unchanged files are not re-read on later runs.
- Show sortable peak, true peak, and loudness data in a GUI results table with per-file status.
- Normalize selected files to a target sample peak or integrated loudness from the GUI or the CLI.
- Convert normalized output to AIFF while preserving source metadata,
  including embedded album art and custom tags, written back as ID3v2.4.
- Batch process files through a chain of VST3 or Audio Unit plugins from the GUI or the CLI's `process` subcommand.

Analysis assumes mono or stereo sources, including MP3 joint stereo.
Multichannel files are not a target.

## Source Layout

The application code lives in `src/`, in one subdirectory per domain.
Headers sit next to their sources, and there is no separate `include/` directory,
because the project is an application with no public headers.
Directories describe what the code does, not which target links it.
The source lists in `CMakeLists.txt` decide which target builds each file.

- `src/analysis/` holds audio analysis and its result cache.
    - `AudioAnalysis.*` perform audio analysis as free functions.
      `AudioAnalysisTypes.h` holds the record and outcome types shared by the services,
      and the `LinearGain` and `Decibels` gain units that service boundaries take instead of a bare `float`.
      `AudioAnalysisFormatting.*` implement the display formatting, including shared Folder-column home shortening,
      and `BitDepthDetection.*` detects the source bit depth from the audio file,
      with a fixed default of 16 for MP3 and AAC files and the ALAC depth read through TagLib.
      `DecodeFailureTracker.h` holds the shared rules for read failures while decoding a file block by block.
      `AudioMeasurement.*` groups decoded or rendered PCM into fixed libebur128 measurement intervals
      and supplies peaks, loudness, source statistics, and overload histories without decoding rendered output again.
      Source statistics use bounded channel moments for PLR, PSR, unweighted crest factor, signed DC means,
      full-scale sample counts, and centered stereo correlation, separate from preview gain predictions.
      `OverloadHistory.*` build, validate, project, and serialize the bounded per-channel source overload flags.
      `NativeWaveformBuilder.*` builds the optional native waveform from the PCM intervals of the analysis.
      `SpectrogramBuilder.*` builds the mel spectrogram, only for the file that is open in the preview.
      `SpectrogramData.*` holds the bounded spectral grid, its validation, the mel conversions,
      and the little-endian `SPEC` codec shared with the Rust application.
      Its payload is a zstd frame of the differences between adjacent mel rows,
      so compare decoded grids, because the compressed bytes depend on the zstd release.
    - `AnalysisCache.*` manage the SQLite result cache shared with the Rust application.
      Its implementation is split into `AnalysisCache.cpp` (measurement and custom gain persistence),
      `AnalysisCacheColumns.*` (the loudness history and source-statistics column codecs),
      `AnalysisCachePaths.*` (the spelling of the paths in the cache tables),
      `AnalysisCacheSchema.cpp` (database lifecycle and schema),
      `AnalysisCacheWaveform.cpp` (native waveform persistence and validation),
      `AnalysisCacheLimits.*` (the size limits in `cache_settings` and the maintenance of the database),
      and `AnalysisCacheSpectrogram.cpp` (the shared `spectrogram_cache` table),
      which share the column and parameter constants in `AnalysisCacheSql.h`.
      `CacheLimits.h` holds the limits with their defaults, choices, and labels.
      Keep them and the eviction order equal to `crates/core/src/cache/limits.rs`.
      `NativeWaveformData.*` holds bounded native thumbnail validation and identity-sensitive waveform keys,
      independently of database persistence.
      Measurement contract version 17 is coordinated across both implementations.
      Successful foreign measurements are reusable for reporting, while decoder failures are producer-specific.
      Rust waveforms live in `rust_waveform_cache`, separate from the optional JUCE waveform columns.
      Both applications share `spectrogram_cache`, keyed by path and its algorithm and serialization revisions.
      A missing waveform, spectrogram, or Serato payload must not invalidate successful measurements.
      Preserve current persisted gains, including explicit clears, and compatible previews during measurement refills.
      Gain and preview writes never change measurement provenance.
      Foreign measurements require native remeasurement before normalization gain, refusal, ceiling, or no-op decisions.
      Explicit custom-gain and unity plugin processing do not depend on foreign measurement values.
    - `Sqlite.*` holds the self-closing database and statement handles in the `sqlite` namespace,
      with the execute, prepare, step, bind and column helpers that check results and log errors.
      `SqliteTransaction.*` holds `sqlite::Transaction`, which rolls back unless committed.
    - `AnalysisCoordinator.*` orchestrates background analysis.
      `AnalysisCoordinatorPreview.cpp` publishes throttled, latest-only waveform snapshots of the selected file.
      They are `AnalysisPreview` values from `AnalysisPreview.h`, and are never persisted.
- `src/normalization/` holds `AudioNormalization.*` for normalization and AIFF conversion,
  `NormalizationFormatSupport.cpp`, which reports which formats this build can normalize,
  and `NormalizeCoordinator.*`, which orchestrates background normalization.
- `src/serato/` holds the Serato tag parsing (`SeratoTags.*`, `SeratoTagReader.*`, `SeratoTagTypes.h`,
  and the fixed-width field readers in `SeratoBytes.h`),
  the cache block codec for the parsed tags (`SeratoTagBlocks.cpp`),
  which shares its field cursor with the parsers in `SeratoTagFields.h`,
  the overview waveform (`SeratoOverview.*`, `SeratoWaveformColouring.*`),
  the tag results kept in the analysis cache database (`SeratoTagCache.*`),
  and the preview parsing and cache helpers in `SeratoPreviewLoader.*`, reused by the GUI enrichment scheduler.
- `src/metadata/` holds `AudioMetadata.*`, which reads and writes tags and embedded art through TagLib.
  It rewrites Serato values as ID3 frames and drops the overview from processed copies, so it depends on `serato/`.
- `src/plugins/` holds VST3 / Audio Unit plugin hosting.
    - `PluginScanner.*` holds plugin format registration, known-list persistence, and the shared scan lock.
      `PluginScanWorker.*` implements the child process, and `OutOfProcessPluginScanner.*` its main-process scanner.
      `addPluginFormats` registers the plugin formats, and leaves the Audio Units built into macOS out of every scan.
      Each executable relaunches itself as its scan worker:
      `gui/Main.cpp` and `cli/CliMain.cpp` detect the worker command line before doing anything else.
      The CLI links `juce_audio_processors` for this, which also pulls in the JUCE GUI modules.
    - `PluginLibrary.*` owns the plugin format manager and the known-plugins list for the GUI.
      It scans from the plugin manager on one background thread and creates the plugin instances of a processing run.
    - `PluginChainPreparation.*`, `PluginProcessing.*`, and `PluginProcessingCoordinator.*`
      implement batch processing through a plugin chain.
      `PluginRunChains.*` owns the run's plugin instances and leases idle chains to workers.
    - `PluginChainPresets.*` turn a chain into XML and back, for the chain in the settings and for the presets.
      Each preset is one `.xml` file in the `Chain Presets` folder next to the settings file,
      named after the preset, with the plugins, their order, their enabled flags, and their state.
    - `PluginPreviewSource.*` is the audio source that plays the preview through the live chain,
      with the latency pre-roll, the tail drain, the fades, and the mono fold.
- `src/utils/` holds the shared helpers, split by area, all in the `utils` namespace unless noted:
    - `Log.*` holds the leveled logging functions.
    - `AppInfo.*` holds startup flag and path argument queries, the version line, the About text, system information,
      and the settings file options.
    - `FileUtils.*` holds the file system helpers, such as moving files to the trash and extension checks.
      It also chooses the default folder for file browsing,
      and holds `FileIdentity`, which checks path, size, modification time,
      native file identifiers, and high resolution timestamps to reject ordinary replacements.
      Code that only reads a file uses `describes`, which ignores a changed POSIX status time,
      and output transactions use the stricter `matches` before replacing or disposing of a source.
    - `GuiUtils.*` holds reusable window activation, foreground permission transfer,
      read-only label styling, and failure-summary dialogs.
      Its `enumFromId` turns the integer ids of JUCE menu items, commands, and table columns into scoped enums.
      Native Windows request types and APIs stay private to its implementation.
    - `AudioFormatUtils.*` holds the per-thread format manager, the AIFF writer lookup, peak math,
      and the conversion of a path to a TagLib file name.
      It also quantizes normalized PCM with JUCE-compatible rounding
      and reconstructs its exact decoded samples for measurement while writing.
      `registerAudioFormats` puts JUCE's MP3 reader ahead of Core Audio,
      because Core Audio keeps the encoder delay of MP3 files tagged by FFmpeg encoders,
      which would move the audio later than the Serato cue points of the file.
    - `AiffChunks.*` reads the notes that an AIFF source keeps outside its tag,
      and copies them with its names and markers onto processed output.
    - `TagReadStream.*` is the read-only stream through which TagLib reads the tags of every source,
      and corrects the size of an extended ID3v2.3 header, which TagLib misreads.
    - `NaturalOrder.*` compares names in the natural order that both applications sort their lists in.
    - `ThreadUtils.*` holds the `CancellationCheck` callback the services poll
      and the cancellable blocking call from a worker to the message thread.
    - `CallbackAccess.h` holds `CallbackAccess` and its guard,
      which give the audio callback exclusive access with one atomic admission attempt and no native mutex or wakeup.
      Control threads close admission before waiting for an in-flight callback, so continuous audio cannot starve them.
    - `MessageThreadBatcher.*` holds `AsyncCallback` and `MessageThreadBatcher`,
      which hand work from worker threads to the message thread in coalesced batches.
    - `BackgroundRunner.*` holds `RunCallback` and `BackgroundRunner`, which the three coordinators share.
      The runner owns the thread pool and the current run id, and publishes a callback only while its run is current.
    - `StringFormat.h` holds `utils::format` and the fmt formatters for JUCE types.
    - `ConsolePrint.*` holds the styled console output helpers in the `console` namespace.
      `ConsoleProgress.*` draws the CLI progress line, and only the CLI builds it.
    - `version.h.in` is the template for the build version constants.
      CMake generates `utils/version.h` from it in the build directory.
      Put new generic helpers in the matching file instead of a file-local helper function,
      so they are not duplicated across services.
- `src/cli/` holds the CLI front end.
    - `CliMain.cpp` is the CLI entry point.
      Its first Ctrl-C sets a lock-free cancellation flag. A second exits immediately with status 130.
      Analysis drains its workers, while normalization requests a stop and retains committed output results.
    - `AudioAnalysisCli.{h,cpp}` declare the CLI commands and the `cli` functions that run the analysis workflow.
      `AudioAnalysisCliParse.cpp` parses and validates the arguments into the `CliCommand` variant:
      `AnalyzeCommand`, `ProcessCommand`, `ListPluginsCommand`, `CompletionCommand`, or `HelpCommand`.
      Subcommands are only recognised as the first argument.
      It also builds the usage texts,
      and `AudioAnalysisCliOutput.*` prints the results as a table, CSV, or JSON.
    - `CliOptions.h` holds the options, the subcommands, and the names each enum option accepts as constant tables.
      The parser, the usage texts, and the shell completions all read them,
      so add or change an option there instead of in any one of them.
    - `ShellCompletion.{h,cpp}` generate the zsh, bash, fish, and PowerShell completion scripts from those tables,
      and install them to the same per-user directories as the Rust CLI.
      `../scripts/completions.sh` installs them for the shells of the platform,
      and `cargo xtask install` runs it after installing the CLI.
    - `PluginListCli.{h,cpp}` implement the CLI plugin listing and rescan.
    - `PluginProcessCli.{h,cpp}` load native saved chain presets for `process --preset`,
      dispatch all plugin lifecycle work to the main JUCE event loop,
      and reuse the processing coordinator, output reconciliation, and persistence of the shared services.
- `src/gui/` holds the GUI application shell and its main screen.
    - `Main.cpp` is the GUI application entry point, and `MainWindow.*` is its top-level window and menu bar.
      Folders and files given as arguments, or forwarded from a second launch, open as if dropped onto the window.
      `GuiLayout.h` holds shared UI dimensions and compile-time layout calculations,
      grouped by the window, workspace, status bar, table, inspector, plugin editor, waveform, and theme.
      `Theme.*` holds the dark and light palettes of colour roles, the active theme, and the saved theme preference,
      and `ThemeAppearance.mm` applies the preference to the native windows on macOS.
      Components read their colours from `activePalette()`, and what they draw over the spectrogram from `plotPalette()`.
      A component that stores colours applies them again in `lookAndFeelChanged()`.
      The Rust palettes in `crates/gui/src/theme.rs` have the same values for the roles both share,
      so change both together.
      `GuiControlIds.h` holds the component ids and accessibility titles of the controls shared with the Rust application.
    - `AudioBatchComponent.*` is the main GUI component.
      Its implementation is split by topic into `AudioBatchComponent.cpp` (construction, table, selection, status),
      `AudioBatchComponentActions.cpp`, `AudioBatchComponentLayout.cpp`, `AudioBatchComponentOperations.cpp`,
      `AudioBatchComponentPreview.cpp`, and `AudioBatchComponentRoots.cpp`,
      which share main-view filters, ranges, and menu ids
      in `AudioBatchComponentConstants.h` and UI geometry in `GuiLayout.h`.
      Put new member functions in the file of their topic.
      `AudioBatchComponentState.h` holds the preview preferences, the album artwork state,
      and the progress state of the analysis run and of the normalization and plugin processing passes.
    - `BackgroundWorkController.*` owns the analysis, normalization, and plugin processing coordinators
      and runs one pass at a time.
      It moves their callbacks to the message thread and reports the results to the main component,
      which implements its `BackgroundWorkListener`.
    - `AudioPreviewPlayer.*` owns the audio device, transport, and read-ahead thread of the file preview.
    - `LiveChain.*` holds the user's plugin chain, its settings persistence, and its editor and plugin manager windows.
      It also saves, loads, and deletes the chain presets, and remembers which preset the chain came from
      until the chain changes.
      Its implementation is split into `LiveChain.cpp` (the slots, editing, and persistence),
      `LiveChainWindows.cpp` (the menu and the editor, chain editor, and plugin manager windows),
      `LiveChainPresets.cpp` (saving, loading, and deleting presets), and `LiveChainPreview.cpp`.
      `LiveSlot.*` owns each slot's processor and editor and preserves their teardown order.
      `LiveChainPreview.cpp` prepares the processors shared by preview and editing.
      The chain editor rows refer to their slot by `PluginSlotId` instead of by position.
    - `PreviewController.*` loads and releases the previewed file and requests artifacts from the GUI-owned scheduler.
      Its state is a variant of no preview, a released preview that keeps its file, and a loaded preview.
    - `PreviewEnrichmentScheduler.*` admits one optional-artifact worker after foreground results settle,
      prioritizes selection, and persists explicit gain edits and committed outputs outside the message thread.
      `PreviewArtifactDecoder.*` decodes bounded PCM blocks once for every missing waveform and spectrogram,
      without a loudness meter or a second pool.
    - `ArtworkLoader.*` reads the album artwork of the selected file on its own worker,
      checks the image header before decoding a bounded thumbnail, and drops results of replaced or changed files.
    - `FileListRoots.*` holds the folders and the individually added files that every scan reads,
      and the removed files that stay out of the list.
    - `ResultsModel.*` holds the rows of the results table with an index from path to row,
      and merges, removes, and sorts them.
      `AudioFileTableModel.*` shows those rows in the sortable table, and `ResultsSorting.*` compares and sorts records.
      `SecondarySortTableHeader.*` implements the table header's secondary-sort interaction.
    - `UserGuide.*` opens the embedded user guide in the browser.
    - `FileActivity.*` holds the per-file activity types and labels shared by the tracker and table.
      `FileActivityTracker.*` holds their active progress and operation messages.
- `src/gui/components/` holds the reusable UI pieces the main component is built from:
  `AudioInfoPanel.*`, `AudioSettingsComponent.*`, `NormalizationTargetControl.*`, `CustomLookAndFeel.*`,
  `ThumbnailComponent.*`, `IntervalStepSlider.h`, and the plugin chain editor in `PluginChainEditor.*`.
  `ThumbnailComponent` hosts the four preview modes.
  `ThumbnailComponentSpectrogram.cpp` holds its spectrogram raster and frequency axis,
  and `ThumbnailComponentOverloads.cpp` its overload caps.
  `PreviewPlotGeometry.h` holds the pane layout, axis gutters, and time projections they share.
  `PluginChainSlotRow.*` implements each independently identified row of the chain editor.
  `StatusBar.*` is the bottom bar with the root folders, the status text, the playback clock,
  the preview audio output device, and the overall progress line along its top edge.
  `PreviewWorkspace.*` holds the waveform, the metrics, and the controls below the results table,
  and lays them out as an expanded section, a wide section, or a compact row.
  `AudioInfoPanel` owns a separate cancellable worker for gain-adjusted loudness previews.
  These transient hard-clip measurements and empirical limiter estimates are not cached or actual plugin renders.
  This worker is distinct from the scheduler's optional waveform and spectrogram worker.

The domains include each other in one direction only.
`analysis/` uses only `utils/`, `serato/` adds `analysis/`, `metadata/` adds `serato/`,
and `normalization/` adds `metadata/`.
`plugins/` builds on those and on `normalization/`, and `cli/` and `gui/` use any domain below them.
[`ARCHITECTURE.md`](audiobatch/ARCHITECTURE.md) charts these dependencies and explains how the parts work together.

Put a new file in the directory of its domain, and add a directory only for a new domain with several files.
Include project headers by their path relative to `src/`, for example `#include "analysis/AudioAnalysis.h"`,
also from within the same directory, and never with `../`.

The source lists are defined in `CMakeLists.txt`.
`AUDIOBATCH_CORE_SOURCES`, `AUDIOBATCH_CLI_SOURCES`, and `AUDIOBATCH_GUI_SOURCES` build static libraries
that the executables link, and each executable adds its own entry point.
Link `AudioBatchCore` or `AudioBatchJuce`, never `juce::` modules,
and add JUCE options only to `AUDIOBATCH_JUCE_DEFINITIONS`.
Classes would otherwise get different layouts in the library and in its users, so the configuration fails instead.
Do not use `AUDIOBATCH_TESTING` outside the GUI sources, because the core is the same library in the shipped programs.
The shared core is everything in `analysis/`, `metadata/`, `normalization/`,
and `utils/` except `ConsoleProgress`,
plus plugin scanning, presets, chain preparation, processing, and run chains,
and the Serato tag, tag cache, and overview files.
Only `PluginPreviewSource.*` stays in the GUI source list.
Add new shared files to the core list.
List sources as relative `src/...` paths,
because the strict warning set is applied by matching that pattern.

Tests:

- `tests/` holds the `AudioBatchTests` executable, which links the CLI front end and the GUI with its test hooks,
  and covers the GUI sources that need no window of their own,
  such as `BackgroundWorkController`, `AudioPreviewPlayer`, `LiveChain`, and `ResultsModel`.
  Suites are `juce::UnitTest` classes, one per file, created through the factories in `tests/TestSuites.h`.
  `TestMain.cpp` registers each suite as a GoogleTest test, so CTest discovers and filters them by name,
  and each suite has a five minute time limit.
  The same executable has helper modes for benchmarks and subprocess tests:
  `--benchmark-spectrogram`, `--callback-benchmark` for `../tests/callback_benchmark.py`,
  and `--vst3-benchmark` for `../scripts/vst3_benchmark.sh`.
  A plugin scan starts it as its scan worker, like the applications.
  With `AUDIOBATCH_TEST_SCRIPTED_SCAN_WORKER` set, that worker loads no plugin and exits at a set request,
  for the tests of which plugin a scan blames when its worker dies.
- `AudioBatchIntegrationTests`, built from `tests/IntegrationMain.cpp`, holds the driven GUI integration workflows,
  which run the real main view with copied fixtures and temporary storage.
  `tests/MessagePump.*` dispatches native messages for them and for the unit suites that wait for queued callbacks,
  because JUCE's own function needs an option that would also change its dialogs.
- `AudioBatchRealtimeTests`, built from `tests/RealtimeTests.cpp` only in the `app-macos-rtsan` preset,
  holds the RealtimeSanitizer preview callback scenarios that `cargo xtask cpp-rtsan` runs.
- `../fixtures/` at the repository root holds small committed audio files, shared with the Rust application:
  one second 1 kHz tones at -6.02 dBFS in WAV, AIFF, FLAC, and MP3, mono and stereo,
  at several sample rates and bit depths, plus a tagged FLAC file, digital silence, a short three channel AIFF,
  a single click at a known sample in WAV and MP3 for checking that the start of the audio stays in place,
  a quarter sample rate tone whose sample peak, true peak, and loudness all differ,
  MP3, AIFF, and FLAC files with a synthetic rainbow Serato Overview of six colour bands in each Serato container,
  an AAC tone whose priming and padding only the MP4 edit list records,
  an MP3 tone without the Xing frame, so no header states its delay or its length,
  a stereo file with different tones on its two channels, so both its mid and its side signal carry audio,
  and a broken file.
  `../fixtures/generate.sh` regenerates them with ffmpeg,
  and `../fixtures/serato_overview.py` writes the Serato tag, which ffmpeg cannot.
  `../fixtures/README.md` lists every fixture, including the real recordings in `../fixtures/metadata/`,
  the display tables, and the independent spectrogram and source-metric expectations.
- `../cpp/test-plugin/` holds `AudioBatch Test MS`, a JUCE VST3 effect with a gain, a mid/side width,
  and a latency parameter, described in `../cpp/test-plugin/README.md`,
  which the C++ and the Rust tests both load.
  With `BUILD_TESTING`, `CMakeLists.txt` adds it as a subdirectory
  and passes the bundle path to the tests as `AUDIOBATCH_TEST_VST3_PATH`.
  `../fixtures/plugin_expected.py` computes what the plugin must output with numpy, independently of both hosts,
  into `../fixtures/plugin_expected/`.
  `PluginPresetTests.cpp` saves the plugin's settings in a preset, loads it into a new chain, processes a fixture,
  and requires the output to cancel against the expected file with `nullTestFiles` from `TestHelpers.h`.
  Keep the processing in the plugin, the script, and the expected file lists of both test suites in step.
  `../fixtures/normalization/` holds a larger Git LFS collection that the C++ tests do not read.
  `cargo xtask parity --normalize` normalizes it with both CLIs and compares the output files.
  The icons and fonts live in `../assets/` at the repository root for the same reason.
  Tests that modify files work on copies in a temporary directory.
- `tests/fuzz/` holds the libFuzzer harnesses for the Serato tag parsers and the CLI argument parser,
  one executable per file, with a committed seed corpus per harness in `tests/fuzz/corpus/`
  and a libFuzzer dictionary per harness in `tests/fuzz/dictionaries/`, both shared with the Rust targets.
  Only the `app-macos-fuzz` preset builds them, because they need the libFuzzer runtime of Homebrew LLVM,
  and `cargo xtask fuzz --scope cpp` builds and runs them.

## Dependencies

- JUCE, from the [Esgrove/JUCE](https://github.com/Esgrove/JUCE) fork, as a submodule under `JUCE/`.
- SQLite 3, resolved via CMake (system package if present, otherwise the fetched amalgamation).
- libebur128, fetched via CMake, for loudness and true peak analysis.
  `cmake/PatchLibebur128.cmake` turns the gates that `ebur128_init` writes into globals into constants,
  so meters can be created on several threads at once.
- TagLib, fetched via CMake, for cross-format metadata handling.
- zlib, resolved via CMake (installed package if present, otherwise fetched at a pinned commit),
  for the compressed ID3v2 frames that TagLib reads.
- {fmt}, fetched via CMake, for string formatting (see `src/utils/StringFormat.h`).
- zstd, fetched via CMake as a pinned release archive, for the spectrograms in the shared cache.
  Only its library sources are compiled, as the `AudioBatchZstd` target.
- GoogleTest, fetched via CMake at a pinned commit for the test executables.
- RapidCheck, fetched via CMake at a pinned commit and linked only into `AudioBatchTests`.
  `tests/PropertyTests.cpp` runs its properties through `rc::check` inside a `juce::UnitTest` suite,
  and `RC_PARAMS="max_success=10000"` runs the deep sweep.

## Working Rules

- Prefer modern C++23 coding standards and idioms.
  Use references and smart pointers instead of raw pointers, as described in Ownership and Pointers.
- Prefer C++20/23 concepts and `requires` clauses to constrain templates when they clarify meaningful type requirements.
  Reuse standard concepts where suitable, and prefer them over SFINAE or `std::enable_if`.
  Keep templates unconstrained when a constraint would add complexity without expressing a useful contract.
- Fix JUCE bugs in the fork instead of working around them in project code.
  Commit the fix on the fork's `master` in `JUCE/`, in JUCE's own code style.
  Keep each patch small and upstreamable, so rebasing the fork onto a new JUCE release stays easy.
  The AudioBatch commit that relies on the fix updates the submodule in the same commit,
  and adds a test that pins the fixed behaviour.
  Push the fork's `master` before the AudioBatch commit that refers to it, since CI checks out the submodule by hash.
- Do not edit the other third-party code, such as the fetched dependencies.
- Prefer fixing warnings and build issues in project code or project configuration before considering third-party changes.
- Follow the domain directories under `src/` described in Source Layout and the current naming used in `CMakeLists.txt`.
- Keep reusable helpers in the matching shared utility files rather than application or component class files.
  Keep UI sizing constants in `gui/GuiLayout.h`.
  Component-specific presentation algorithms and private rendering details remain with their owning component.
- Changes to shared services must keep both the GUI and CLI targets building and behaving correctly.

### macOS And Windows Portability

- Every Windows executable links `cmake/LongPaths.manifest`, so paths can be longer than 260 characters.
  Do not add fixed `MAX_PATH` buffers.
- Keep every shared source and test compatible with Apple Clang and libc++ on macOS and MSVC and its STL on Windows.
  A macOS build or clang-tidy pass does not establish Windows compatibility.
  Consider both Debug and Release, since checked iterators and optimizer diagnostics differ between them.
- Do not shadow class members, including inherited members, with parameters, local variables, or range-for bindings.
  Check base classes when choosing names, including private members that MSVC can diagnose even when Clang does not.
  In `juce::UnitTest` subclasses, use descriptive names such as `presetName`, `fileName`, or `testName` instead of `name`,
  which hides `juce::UnitTest::name` and triggers MSVC C4458 with warnings as errors.
  Rename the shadowing declaration instead of suppressing C4456, C4457, or C4458 or weakening warning policies.
- Treat standard-library iterators as iterators, never as implementation-specific raw pointers.
  For example, `std::ranges::find` on `std::array` can return a raw pointer with libc++,
  but a checked iterator object with the MSVC STL, particularly in Debug builds.
  Do not declare its result with `auto*` or `const auto*`, even when macOS clang-tidy suggests that qualification.
  Prefer a predicate such as `std::ranges::contains` when only membership matters.
  When a position is needed, use `std::ranges::distance` or the container's iterator type without pointer qualification.
- Review lint autofixes for assumptions about iterator representation, pointer constness, and platform APIs.
  Resolve a platform-specific warning with portable code instead of breaking the other platform,
  weakening iterator checking, or adding conditional compilation solely for a declaration's spelling.
- Verify compiler or STL-sensitive changes with Windows MSVC Debug and Release builds when available.
  If only macOS validation is possible, state that limit rather than claiming both platforms were verified.

## Code Style

- Prefer direct brace initialization for data members and namespace-scope constants,
  such as `int blockSize {512};` and `constexpr int FILE_SIZE {0};`,
  instead of copy initialization with `=`.
  Apply this to classes and structs, including those defined in source files.
  Do not extend this preference to local variables, loop initializers, or constructor initializer lists.
  Only add an empty `{}` initializer when value initialization is needed.
  Do not add redundant empty initializers to default-constructed class objects or members initialized by a constructor.
  Keep another initialization form when braces would change type deduction or constructor overload selection.
  Examples include container size constructors and copies of `juce::Array`.
- Name shared constants in `SCREAMING_SNAKE_CASE`:
  `constexpr` and `const` values at namespace scope, including file-local ones in anonymous namespaces,
  and static class constants.
  Constants inside a function, including `constexpr` locals, are local variables and use camelCase.
- Prefer named constants over unexplained numeric literals when values represent domain concepts, protocol fields,
  policy limits, or reused values. Keep self-evident arithmetic and conventional values inline.
- Use apostrophe digit separators in C++ decimal numeric literals with more than four digits in the integer part.
  Group digits in threes from the right, for example `48'000`, `100'000`, and `48'000.0`.
  Leave literals with four or fewer integer digits unchanged, for example `1024`.
- Every source and header file must begin with a file-level comment section
  that explains on a high level what the file contains and implements.
  Use a `///` comment block at the very top of the file,
  before `#pragma once` and the includes.
  A few sentences is enough: name the main classes or functions
  and describe their role in the application.
  In a `.cpp` file, focus on what the implementation covers
  instead of repeating the header text verbatim.
- Every function must have a docstring (`///` doc comment).
  Focus on what the function does and why, and document non-obvious behaviour,
  side effects, threading constraints, and ownership rules.
  Do not simply restate the signature in prose.
  Document a function on its definition in the `.cpp` file when the header has a matching `.cpp`.
  Do not repeat the docstring on the declaration in the header.
  Header-only code, inline functions, and templates are documented where they are defined.
  Types, enums, aliases, constants, and data members keep their docs in the header.
  Document either every enumerator in an enum or none of them.
  Prefer no individual docstrings for self-explanatory values, putting needed context in the enum's top-level docstring.
- Prefer full names instead of abbreviations in identifiers,
  for example `directories` instead of `dirs` and `description` instead of `desc`.
  Established domain terms and API names (`midi`, `xml`, `id`, `dB`) are fine,
  and so are `min` and `max`, which are common and unambiguous.
- Avoid single character variable names.
  They are only allowed in for loops when it makes sense
  and it is clear what the variable is, for example a plain loop index.
- Prefer `utils::format` (fmt-based, in `src/utils/StringFormat.h`)
  over chained `juce::String` concatenation when building display and log text.
  Format strings must be literals so fmt's compile-time checking applies.
  Keep `.quoted()` calls on arguments instead of putting quote characters in the format string,
  and keep `juce::newLine` outside format strings in text that leaves the process,
  because it is `\r\n` on Windows.
- Write console output with `fmt::print` or the `console::` helpers in `src/utils/ConsolePrint.h`.
  `std::format` and `std::print` are also fine.
  Prefer these over `std::cout` / `std::cerr`,
  unless the iostream version is clearly more readable and performant with much less code.
  Use `console::printError` and `console::printWarn` for user-facing error and warning messages.
  Avoid `fmt::println`, because it triggers MSVC warning C4702 inside fmt with warnings as errors.
- Use `juce::approximatelyEqual` for equality comparisons of `float` and `double` values instead of direct `==` or `!=`.
  For inequality, use `!juce::approximatelyEqual(firstValue, secondValue)`.
  Direct floating-point equality comparisons trigger `-Wfloat-equal`, which is treated as an error.
  Keep ordinary `<`, `<=`, `>`, and `>=` comparisons for ordering and range checks.
- The logging helpers accept fmt format strings and arguments directly:
  `utils::logError("Analysis failed for {}: {}", path.quoted(), message)`.
  Do not wrap the message in a `utils::format` call first.

## Ownership and Pointers

Express ownership in the type, so a reader never has to work out who deletes an object.
Prefer, in this order, a value or a reference, then a smart pointer, and a raw pointer only as a documented exception.

- Hold sole ownership in `std::unique_ptr` and create objects with `std::make_unique`.
  Use `std::shared_ptr` with `std::make_shared` only for a lifetime that is genuinely shared,
  such as run state that queued jobs keep alive after a newer run replaces it.
  Use `juce::ReferenceCountedObjectPtr` for JUCE reference-counted types such as `juce::DynamicObject`.
- Do not write `delete`.
  Use `new` only where a JUCE or TagLib API takes ownership of a raw pointer,
  and pass the expression straight into that call or return it from the override that hands it to JUCE.
  When the object needs setting up before the transfer, hold it in a `std::unique_ptr` and pass `.release()` to the API.
  Never wrap a released pointer in a new smart pointer.
- Wrap C library handles such as `sqlite3` and `ebur128_state` in a `std::unique_ptr` with a custom deleter
  or in a small RAII type, as `analysis/Sqlite.h` does.
- Pass an object that must exist as `T&` or `const T&` instead of a pointer.
  Pass contiguous elements as a `std::span` instead of a pointer and a count.
  Return a value or a `std::optional` instead of a nullable pointer, and a `std::unique_ptr` from a factory.
- Pass a smart pointer to a function only when the function takes part in the ownership.
  Take a `std::unique_ptr` by value to take the object over, and a `std::shared_ptr` by value to share it.
  A function that only uses the object takes a reference.
- Keep a pointer back to an object that may be destroyed first in a `juce::WeakReference`.
  Capture a component in an asynchronous callback as a `juce::Component::SafePointer` and check it before use.
- Give a class with a reference data member deleted copy and move operations,
  which `cppcoreguidelines-avoid-const-or-ref-data-members` in `.clang-tidy` requires.
- Keep owning containers as `std::vector<std::unique_ptr<T>>`,
  and use `juce::OwnedArray` only where a JUCE API expects one, as the plugin scanner does.
- Use `utils::OptionalRef<T>` for non-owning observers, parameters, and lookup results that may be absent.
  Include `utils/OptionalRef.h`. It aliases `std::optional<std::reference_wrapper<T>>`.
  Use `T&` for required dependencies and `std::reference_wrapper<T>` for non-null references in assignable containers.
  Neither wrapper extends the pointee's lifetime. Document who owns it and how long it stays valid.
- Keep raw pointers at JUCE, C, TagLib, and platform API boundaries,
  including ownership transfers, channel pointer arrays, plugin chain views, and `juce::AudioSource*`.
  Documented exceptions also include reseated local observers, movable slots' nullable registration listeners,
  null-terminated literal tables, and scoped test lookup helpers checked before use.
  Document on each retained pointer declaration who owns the object, whether it can be null,
  and how long it stays valid.

## Code Organization

The detailed rules are in `../.agents/rules/code-organization.md` at the repository root.
`../.claude/rules` is a symlink to `../.agents/rules`, so Claude Code reads the same files.

- Follow the C++ Core Guidelines NL.16 foundation: relevant types and aliases, special members, functions, then data.
  Put dependent namespace declarations after the types they need, rather than mechanically sorting unrelated types.
- Within a class or struct, put `public` before `protected` before `private`.
  Put constructors, the destructor, and copy/move operations first, then static methods.
  Separate the regular constructor group, destructor, and copy/move group with blank lines.
  Keep declarations within the constructor and copy/move groups contiguous.
  Static methods lead protected/private method declarations too.
- Keep ordinary methods separate from overrides, grouping overrides by their interface when useful.
  Within coherent blocks, group by return type and alphabetize names, keeping overloads together.
  Prefer project/library objects, then standard-library objects, then basic scalar returns, with `void` last.
  Scalar aliases such as `juce::int64` and `std::int64_t` belong with basic types.
- Put member functions before data members in each access section, with static data first within the data block.
  Group fields by type and alphabetize within groups where practical.
  Prefer project/library objects, then standard-library objects, then basic scalar fields.
- Split sections with more than six methods or fields into coherent groups.
  Smaller sections may stay compact.
  Put blank lines between groups, not between function declarations within a group.
- Correctness, lifetime dependencies, and observable contracts take priority over cosmetic sorting.
  Match constructor initializer lists to declaration order, and review aggregate callers and layout when moving fields.
  Do not add manual teardown or worker lifecycle machinery solely to achieve sorting.
  Explain non-obvious dependency-sensitive order with a short comment.
- Do not define structs, classes or enums inside classes.
  Declare them at namespace level before the class, or in the anonymous namespace of the `.cpp` that alone uses them.
- Put file-local helper functions and variables in the anonymous namespace too, instead of declaring them `static`.
  Give a `.cpp` file a single anonymous namespace, right after the project namespace opens.
- Make enums `enum class`, and convert integer ids from JUCE back with `utils::enumFromId`.
- All project code lives in `namespace audiobatch`, with the helper namespaces
  such as `utils` and `console` nested inside it.
  Wrap whole headers and sources, so definitions of classes need no qualification.
  Only `main`, the JUCE application macro, and code that must be in the `juce` namespace stay outside.
- Do not write a class that only has static member functions.
  Use free functions in a namespace instead, and keep classes for types with state or an invariant.
- Follow Core Guidelines C.4 and C.5: prefer nonmember helpers when direct representation access is unnecessary,
  and keep them in the namespace of the type they support.
  Related free helpers may share the type's header.
  Use a focused topic file when it improves cohesion or removes unnecessary dependencies,
  rather than converting helpers into static members for file organization.
- Prefer a dedicated file for a substantial reusable class when that improves cohesion and dependencies.
  Small related types and implementation-local helpers may remain together.
  Do not mechanically require one type per file.
- Keep headers self-contained and avoid cyclic dependencies or reliance on accidental transitive includes.
- Do not use `using namespace`. Wrap definitions in the matching namespace block or qualify names.
- Do not use namespace aliases. Qualify references with the original namespace path.
- Split files that reach about 1000 lines into focused parts by topic, but avoid very small files.
  Fold tiny files into the file of the closest topic.
- Use `constexpr` and `consteval` whenever possible.
- Include order is handled by clang-format, so do not sort includes by hand.

## Build And Verification

- `cargo xtask build --scope cpp` builds Release, or Debug with `--debug`,
  and copies the built applications to `../build/bin/`.
  Prefer `cargo xtask test --scope cpp` for Debug validation without copying, or the CMake debug presets
  so terminal builds reuse the same build directory as the editor or IDE.
- Install uv before configuring with `BUILD_TESTING=ON`, including unit-only and sanitizer builds.
  CMake requires it for the registered shared CLI integration suite even when that tier will not run.
- On macOS, use `cmake --preset app-macos-debug` then `cmake --build --preset app-macos-debug`.
- On Windows, prefer `cmake --preset app-windows-debug` then `cmake --build --preset app-windows-debug`.
- The `app-macos-release`, `app-windows-release`, `app-windows-vs-*`, and `app-windows-clang-*`
  presets select the other configurations.
  Each preset uses its own `build/app-*` directory.
- To run the tests under AddressSanitizer and UndefinedBehaviorSanitizer, run `cargo xtask cpp-asan`.
  It configures the `app-macos-asan` preset in `build/app-asan`, builds `AudioBatchTests`, and runs `ctest -L unit`.
  The sanitizer tasks run only unit suites, not the CLI or driven GUI integration tier.
  `cargo xtask cpp-tsan` does the same under ThreadSanitizer with the `app-macos-tsan` preset in `build/app-tsan`.
  On Windows, `cpp-asan` uses the MSVC AddressSanitizer with the `app-windows-asan` preset in `build/app-asan`.
  `cargo xtask cpp-clang-asan` uses LLVM AddressSanitizer with the `app-windows-clang-asan` preset.
  All sanitizer presets use RelWithDebInfo for optimization with debug symbols.
  Sanitizer targets, including the test plugin and its JUCE modules, treat warnings as errors.
  The Windows LLVM preset uses the dynamic release CRT because LLVM AddressSanitizer rejects the Debug CRT.
  The `AUDIOBATCH_SANITIZE` CMake option takes a comma separated list such as `address,undefined`.
- `cargo xtask cpp-rtsan` checks the hardware-free preview callbacks with Homebrew LLVM RealtimeSanitizer on macOS,
  using the `app-macos-rtsan` preset in `build/app-rtsan`.
  It builds `AudioBatchRealtimeTests` and runs each scenario in its own process through `../tests/realtime_sanitizer.py`.
  Detector controls and clean first-party callback cases must pass with no finding.
  Known locks in JUCE buffering, resampling, device dispatch, and native plugin hosting are explicit `BLOCKED` audits,
  not suppressions and not clean results.
  Per-case logs are in `build/app-rtsan/realtime-artifacts/`.
  The checks detect exercised unsafe calls, not audio deadlines or arbitrary plugin safety.
  Run it after changing preview callback code.
  Lint its sources with `cargo xtask lint-cpp-realtime`,
  because the ordinary compilation database omits them.
- To measure code coverage on macOS, run `cargo xtask coverage --scope cpp`.
  It configures and builds the `app-macos-coverage` preset in `build/app-coverage`,
  which sets the `AUDIOBATCH_COVERAGE` CMake option for Clang source based coverage,
  builds the unit, GUI integration, and CLI targets, runs all CTest tiers,
  and merges their profiles for a per-file summary of `src/` with `llvm-cov`.
  `--lcov` also writes an LCOV report, and `--open` writes and opens the HTML report.
  The reports are in `build/app-coverage/coverage`.
- Every build enables standard library hardening,
  `_LIBCPP_HARDENING_MODE` on macOS and `_MSVC_STL_HARDENING` on Windows,
  so out of range access through the standard containers traps instead of reading past the end.
- To fuzz, run `cargo xtask fuzz --scope cpp`, which builds the `app-macos-fuzz` preset, replays the committed corpus,
  and fuzzes each harness for 60 seconds.
  `--build-only` only builds, `--no-build` reuses the built harnesses, `--replay` only replays the corpus,
  `--fuzz` only fuzzes, and `--seconds <count>` sets the fuzzing time per harness.
  `--jobs <count>` fuzzes in libFuzzer fork mode, `--corpus <directory>` keeps new inputs in a persistent corpus,
  and `--minimize` merges only the new inputs that add coverage into it.
  The harnesses run at the same time when there are cores left.
  A failing harness does not stop the other, and the run exits nonzero with the failed harnesses.
  New inputs go to `build/app-fuzz/fuzz-corpus/` and crashing inputs to `build/app-fuzz/fuzz-artifacts/`,
  and the committed corpus is never modified.
  An input that found a new crash belongs in its corpus once the bug is fixed.
  CI runs `--build-only`, then `--no-build --replay`, then `--no-build --fuzz --seconds 60`,
  and uploads any crashing input as an artifact.
- The default Windows presets use Ninja, which exports `compile_commands.json` and lets ccache store the objects.
  Run them from a developer prompt, or use `cargo xtask`, which loads the Visual Studio environment itself.
- `cmake/CompilerCache.cmake` configures ccache for the application, the plugins, and the test plugin.
  They share the normal user cache, across build directories and worktrees.
  Raise its size with `ccache --max-size 10G`, because the default of 5 GB is small for all configurations.
  Set `CCACHE_DISABLE=1` when debug information must name the sources of the current worktree.
- Both `AudioBatch` and `AudioBatchCli` build with warnings as errors, so all warnings must be resolved.
- On top of the JUCE recommended warning flags,
  `audiobatch_set_source_warnings` in `CMakeLists.txt` adds a stricter warning
  set to the project's own `.cpp` files under `src/` and `tests/` only.
  JUCE module sources do not get it,
  and the JUCE headers are included as system headers so their warnings are not reported.
  Several of those flags are Clang-specific, so GCC is not a supported compiler.

## Testing

- Keep unit tests lightweight and focused, targeting under one second per case.
  Put executable CLI contracts and driven production-view workflows in the separately labelled integration tier.
  Integration tests may take longer, but must have bounded waits and process timeouts.
  Use isolated application storage and copied fixtures,
  with no system trash, physical audio devices, or installed plugins.
  Do not add screenshot comparisons, pixel assertions, or desktop automation outside the test process.
  GUI integration tests prove application composition and event delivery, not packaged-app or native OS behavior.
- `tests/GuiDriver.*` drives GUI workflows.
  It places the real view in a transparent, frontmost desktop window,
  finds controls by the component ids shared with the Rust application in `../tests/gui_controls.json`
  and `src/gui/GuiControlIds.h`, and reads their native accessibility role, title, value, and state.
  Its clicks, drags, double clicks, wheel notches, key presses, and file drops go through the window peer,
  so they pass through JUCE's hit testing, focus, and modal routing.
  Each pointer action fails when the target is hidden, disabled, covered, or not under the routed pointer.
  Drive workflows through it, and call view handlers directly only for observation or for setup that has no control.
  Popup menus open in separate windows that macOS closes while the test process is in the background,
  so tests check a menu through its builder and the handler its items reach, not through the menu window.
  `StorageIsolation`, `CancelAndClearRejectStaleCallbacks`, `RescanAfterDeletingPreviewedFileClearsPreview`,
  and `UndecodablePreviewFileReportsOnce` deliberately run without a window,
  and `RowMenuEnablesOperationsOnlyWhenEverySelectedRowIsReady` builds a main window that it never shows.
  The driven cases share the desktop pointer and focus, so CTest runs the integration tier serially.
  `cargo xtask test --scope cpp --tier gui --visible [delay-ms]` shows the window on screen and pauses
  after each action, logging it as `[gui] click`,
  so a developer can watch a workflow.
  It sets `AUDIOBATCH_GUI_TESTS_VISIBLE=1` and optionally `AUDIOBATCH_GUI_TESTS_STEP_DELAY_MS`,
  whose default and cap are named constants in `tests/GuiDriver.h`.
  It is off by default and meant for local runs. Do not touch the mouse or keyboard while it runs.
  Use named constants for shared control ids and titles, never repeated string literals.
  Write each shared workflow with the same name and steps as its Rust counterpart,
  and document a remaining difference between the applications beside both tests.
- `cargo xtask test --scope cpp` configures, builds, and runs the unit suites in Debug without copying the applications,
  and `--release` selects Release.
  `--tier cli` runs the CLI contracts, and `--tier gui` the driven GUI integration tests.
  Every tier builds the targets it needs, including the test plugin.
  CTest runs the unit suites in parallel, each in its own process, so they must not share files or other global state.
- Alternatively, build the debug preset and run `ctest --test-dir ../build/app-debug --output-on-failure`,
  or `ctest --test-dir ../build/app-debug --build-config Debug --output-on-failure` on Windows.
  Run the `AudioBatchTests` executable directly for the full test log.
  CTest's `-R` filters suite names, and the executable accepts GoogleTest's `--gtest_filter`.
  Build all test targets first, including the unit target's plugin dependency, then use `ctest -L integration`.
  Use `ctest -L unit` for only the unit suites.
  The CLI contracts require uv and the shared `../tests/cli_integration.py` suite.
  Only test targets define `AUDIOBATCH_TESTING`, the equivalent of Rust's `cfg(test)` for test-only setup and access.
  Their normal main-view constructor defaults to owned unique scratch storage, source deletion, and no audio hardware.
  Production targets retain native defaults, and the CLI suite supplies its storage override automatically.
- Add tests for new behaviour in the shared core and the CLI parsing.
  Prefer the committed fixtures over generating audio in a test.
  Use shared, independently computed expectations and cross-implementation checks where possible.
  Do not treat either implementation's output as an oracle or widen tolerances to hide divergence.
- Successful normalization and plugin processing dispose of replaced originals through `disposeFile`.
  The GUI defaults to trash, while the CLI also offers `--delete` for both operations.
  In-place `.aif` replacement disposes of a backup copy, not the live source before publication.
  Tests set `disposeFile` to a function that deletes the file instead,
  as `testNormalizationOptions` does for normalization and `makeOptions` for plugin processing,
  and `utils::commitTemporaryOutput` takes the same kind of function.
- `tests/.clang-tidy` disables `readability-magic-numbers`, since tests compare against literal expected values.

## Formatting

- After changing any C++ source or header file, run `clang-format -i --style=file` on each changed file before finishing.
- After changing code or prose, run `slb --fix` on the changed files to reflow their comments, docstrings, and Markdown.
  It lists the violations it cannot fix, which need fixing by hand.
- For repo-wide or multi-file formatting, use `cargo xtask format`.
  `cargo xtask format --check` only verifies formatting without changing files.
- C++ formatting is configured by `.clang-format`.
- It also formats `CMakeLists.txt` with cmake-format, configured by `.cmake-format.yaml`,
  and the shell scripts with shfmt when it is installed.
  cmake-format runs through `uvx` when it is not installed.
  The fallback uses Python 3.14 because cmakelang's token scanner is incompatible with Python 3.15.
  After changing `CMakeLists.txt`, run `cargo xtask format-cmake` or cmake-format on it.
- The scope selects the formatters, not directories.
  Each formatter covers all of its files in the repository.
- `../.pre-commit-config.yaml` at the repository root runs clang-format, cmake-format, rsorder, cargo fmt, ruff,
  shfmt, shellcheck, `slb --fix`, and basic file checks through [prek](https://prek.j178.dev).
- CI runs `cargo xtask format --check`, which includes this directory, in `../.github/workflows/format.yml`.

## Linting

- After any C++ code change, run `cargo xtask lint --scope cpp` to check the project with `clang-tidy`.
  Fix any issues it reports before finishing.
  It uses the Ninja Debug workspace, configures it when needed,
  and builds the required headers without compiling the applications.
  Test-enabled configuration requires uv.
- Linting the whole project takes a while,
  so `cargo xtask lint --scope cpp --changed` lints only the sources changed since the last commit,
  including untracked ones, and `--staged` only the staged ones.
  A changed header also lints the source file of the same name next to it.
- It exits with code 1 when clang-tidy reports any warning, and `--fix` applies the offered fixes.
- `cargo xtask lint-cpp-fuzz` lints the fuzz harnesses in `tests/fuzz/`,
  after building them in the `app-macos-fuzz` workspace and replaying their corpus.
  CI runs it on macOS with the latest Homebrew LLVM, so the build must stay free of clang-tidy warnings.
- The RealtimeSanitizer probes in `tests/RealtimeTests.cpp` exist only in the `build/app-rtsan` database.
  Run `cargo xtask cpp-rtsan lint-cpp-realtime`, which builds that workspace first.
- If `clang-tidy` reports a check that is genuinely a poor fit for the project,
  disable it explicitly in `.clang-tidy` and add a short comment explaining why.
  Do not silence individual warnings with inline comments.

## Prose Style (Comments, Docstrings, Markdown)

Use [semantic line breaks](https://sembr.org/) for all prose written in this repository:
code comments, docstrings, commit messages, and Markdown files.

- Target a soft line length of about 120 characters.
  If a sentence (or short run of sentences) fits within that, leave it on one line.
  Only break a line when it would otherwise exceed the limit, or when a break aids readability.
- When you do break, break at semantic boundaries:
  after a sentence, or at a logical clause boundary.
  Do not hard-wrap mid-clause at an arbitrary column.
- Prefer simple sentences separated by periods and commas.
  Avoid semicolons and em dashes.
  Split a long sentence into shorter ones on separate lines
  rather than joining clauses with `;` or `—`.
- Never use trailing comments on the same line as code.
  Place the comment on its own line above the code it describes.

Example (Markdown):

```
All human beings are born free and equal in dignity and rights.
They are endowed with reason and conscience
and should act towards one another in a spirit of brotherhood.
```

Example (C++ doc comment):

```cpp
/// Processes a single file through the supplied plugin instance.
/// The plugin must already be prepared with the appropriate sample rate and block size.
/// The function resets the plugin internally before processing,
/// and releases its resources afterwards.
```

## Notes

- `CMakeLists.txt` in `cpp/` is the entry point of every C++ project.
  Its `CPP_PROJECT` variable selects the application, the plugins, or the test plugin for a build directory,
  because their global compiler flags differ.
- `CLAUDE.md` is a symlink to this file, so both point at the same guidance. Only edit `AGENTS.md` directly.
