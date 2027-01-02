# Architecture

This document describes how the C++23 and JUCE version of AudioBatch is put together.
It analyzes audio files for sample peak, true peak, EBU R128 loudness, and a waveform,
normalizes them to a peak or loudness target as AIFF, processes them through a chain of VST3 or Audio Unit plugins,
and previews them through the live plugin chain.
[`README.md`](README.md) describes the features, and [`AGENTS.md`](../AGENTS.md) the file layout and the coding rules.

## Domains and targets

Each directory under `src/` holds one domain, and the domains include each other in one direction only.
Every domain includes `utils`, so the chart only draws that edge once.

```mermaid
flowchart TD
    gui["gui: application shell, main screen, preview"]
    cli["cli: argument parsing, console output, plugin listing"]
    plugins["plugins: scanning, chains, offline processing, live rendering"]
    normalization["normalization: gain decision and AIFF output"]
    metadata["metadata: tags and embedded art through TagLib"]
    serato["serato: Serato tags, overview, tag cache"]
    analysis["analysis: peaks, loudness, SQLite cache"]
    utils["utils: shared helpers, threading, files, formats"]

    gui --> plugins
    gui --> normalization
    gui --> serato
    gui --> analysis
    cli --> plugins
    cli --> normalization
    cli --> analysis
    plugins --> normalization
    plugins --> metadata
    plugins --> analysis
    normalization --> metadata
    normalization --> analysis
    metadata --> serato
    serato --> analysis
    analysis --> utils
```

`CMakeLists.txt` decides which files each target builds, independently of the directories.
The executables link static libraries, so shared code compiles once per configuration:

- `AudioBatchJuce` compiles the JUCE modules with the one JUCE configuration of the project.
  JUCE modules otherwise compile again in every target that links them.
  It also provides the generated `JuceHeader.h`, which includes the modules and contains no version,
  so a new commit does not recompile every source.
- `AudioBatchCore` is the shared core: `analysis`, `metadata`, `normalization`, most of `utils`,
  plugin scanning and offline processing, including native presets and run chains,
  and the Serato tag parsing, overview, and tag cache.
- `AudioBatchCliFrontEnd` is `cli` and `utils/ConsoleProgress`, for the CLI, the unit tests, and the fuzzers.
- `AudioBatchTestedGui` is the GUI with the test hooks that `AUDIOBATCH_TESTING` enables, for the test executables.
  The hooks change class declarations, so the shipped GUI compiles its sources separately.
- `AudioBatch` is the GUI app, `AudioBatch.app` or `AudioBatchApp.exe`, made with `juce_add_gui_app`.
  The Windows build target produces `AudioBatch.exe`, which `cargo xtask build` copies as `AudioBatchApp.exe`.
  It adds `gui`, `gui/components`, `PluginPreviewSource`, `SeratoPreviewLoader`, and `SeratoWaveformColouring`,
  and links the core and the embedded fonts.
- `AudioBatchCli` is the console app, made with `juce_add_console_app` with the output name `audiobatch`.
  It adds the entry point `CliMain.cpp` to the CLI front end,
  and relaunches itself as the plugin scan worker for `list --rescan`.
- `AudioBatchTests` links the CLI front end and the tested GUI,
  and covers the GUI files that have no window of their own,
  such as `BackgroundWorkController`, `AudioPreviewPlayer`, and `LiveChain`.

Both apps link SQLite, libebur128, TagLib, and {fmt}.
The CLI runs the analysis through `AnalysisCoordinator::analyzeBlocking`,
and normalizes the analyzed files through `NormalizeCoordinator` on the workers `--jobs` sets,
updating the cache with the results once the run completes.
The `process --preset` subcommand renders through a saved chain with `PluginProcessingCoordinator`.
Its main thread runs the JUCE event loop and performs every plugin lifecycle call,
while a worker thread runs the analysis and processing workflow.
`--jobs` sets the worker pool, defaulting to the logical CPU count.
The run creates `min(files, workers)` chain instances.
The preview is GUI-only.

The CLI's signal handler only sets a lock-free flag on the first interrupt and calls `std::_Exit` on the second.
The workflow polls the flag: blocking analysis cancels and drains its jobs,
and normalization and processing stop starting new files but still reconcile committed outputs.
Interrupted commands return 130.

## GUI structure

`MainWindow` is the top level `DocumentWindow` with the File, Plugins, Options, and Help menus,
whose items and keyboard shortcuts call the same main-view operations.
The Columns submenu reads the table header, and the Output Device submenu lists device and backend pairs.
`UserGuide` writes the embedded page of the user guide to a temporary file and opens it in the browser.
The Folder column formats its text with `AudioAnalysisFormatting` and sorts by the absolute parent path.
It owns `AudioBatchComponent`, the main view, which owns everything else and wires the parts together:

```mermaid
flowchart TD
    MainWindow --> AudioBatchComponent
    AudioBatchComponent --> AnalysisCache
    AudioBatchComponent --> ResultsModel
    AudioBatchComponent --> AudioFileTableModel
    AudioFileTableModel -.-> ResultsModel
    AudioBatchComponent --> FileListRoots
    AudioBatchComponent --> FileActivityTracker
    AudioBatchComponent --> BackgroundWorkController
    BackgroundWorkController --> AnalysisCoordinator
    BackgroundWorkController --> NormalizeCoordinator
    BackgroundWorkController --> PluginProcessingCoordinator
    AudioBatchComponent --> AudioPreviewPlayer
    AudioBatchComponent --> PreviewController
    AudioBatchComponent --> ArtworkLoader
    AudioBatchComponent --> PreviewEnrichmentScheduler
    PreviewController -.-> PreviewEnrichmentScheduler
    PreviewEnrichmentScheduler --> PreviewArtifactDecoder
    PreviewEnrichmentScheduler -.-> SeratoPreviewLoader
    PreviewController -.-> AudioPreviewPlayer
    AudioBatchComponent --> PluginLibrary
    AudioBatchComponent --> LiveChain
    LiveChain -.-> PluginLibrary
    AudioPreviewPlayer -.-> LiveChain
    AudioBatchComponent --> PreviewWorkspace
    AudioBatchComponent --> StatusBar
```

Solid lines own, and dashed lines only refer to the other object.

- `ResultsModel` holds the rows of the results table with an index from path to row.
  `AudioFileTableModel` is the `TableListBoxModel` that paints and sorts those rows,
  and `FileActivityTracker` holds the per-row activity labels, progress, and messages.
- `FileListRoots` holds the folders and the individually added files that the list is built from.
  Every scan reads its inputs from it, so a rescan finds the same files as the scans that built the list.
  Dropped files are added to it, and dropped folders replace it together with the files dropped beside them,
  or are added while Shift is held.
  Removing or converting an individually added file updates it, and Clear All Files empties it with the rows.
  It also remembers the removed files, which every later scan leaves out
  until they are added again or the list is replaced or cleared.
- `BackgroundWorkController` owns the three coordinators and runs one pass at a time.
  Its state is the `BackgroundWork` variant of `IdleWork`, `AnalyzingWork`, `NormalizingWork`, and `ProcessingWork`.
- `PreviewController` holds the `PreviewState` variant of `NoPreview`, `ReleasedPreview`, and `LoadedPreview`.
  It loads the selected file into `AudioPreviewPlayer` and requests artifacts through `PreviewEnrichmentScheduler`.
  The scheduler reuses `SeratoPreviewLoader` parsing and cache helpers on its sole admitted worker.
- `PreviewWorkspace` holds the waveform `ThumbnailComponent`, the metric cards of `AudioInfoPanel`,
  and the playback, gain, normalization, plugin, and settings controls,
  laid out as an expanded section, a wide section whose controls and metrics share half of the width, or a compact row.
  Below its fixed heading and metrics, `AudioInfoPanel` shows a two-row, five-column property grid,
  followed by genre, wrapped album, and wrapped comment tags in one scrollable region.
  Independent vertical dividers resize the controls and information widths within bounded, persisted preferences.
  Key presentation preserves the original tag spelling and appends its Camelot equivalent when recognized.
- `ThumbnailComponent` hosts the Waveform, Spectrogram, side-by-side, and stacked preview modes in one component.
  `PreviewPlotGeometry.h` divides its bounds into panes and axis gutters,
  and maps time to x and back for drawing, cues, and seeking in every pane.
  `ThumbnailComponentSpectrogram.cpp` builds one colourized raster per spectral artifact and draws the frequency axis,
  and `ThumbnailComponentOverloads.cpp` draws the outer-edge overload caps and their optional lines.
  A press latches its pane and moves only a grey target cursor. The release seeks once.
- `LiveChain` holds the plugin slots of the chain, its persistence and presets, and the editor and manager windows.

`AudioBatchComponent` is split into topic files that share `AudioBatchComponentConstants.h`:
`AudioBatchComponent.cpp` for construction, the table, selection, and status,
`AudioBatchComponentActions.cpp` for keys, the context menu, removing, re-analyzing, and trashing,
`AudioBatchComponentLayout.cpp` for the layout and the collapse animation,
`AudioBatchComponentOperations.cpp` for starting passes and applying their results,
`AudioBatchComponentPreview.cpp` for the preview, the waveform, and the custom gain,
and `AudioBatchComponentRoots.cpp` for the listed folders and files, drops, and rescans.

Events reach the main component through a few channels, all of which end on the message thread:

```mermaid
flowchart LR
    jobs["Coordinator jobs on worker threads"]
    batcher["MessageThreadBatcher"]
    async["MessageManager::callAsync with a WeakReference"]
    controller["BackgroundWorkController"]
    component["AudioBatchComponent"]
    player["AudioPreviewPlayer and its AudioDeviceManager"]
    thumbnail["ThumbnailComponent"]
    chain["LiveChain"]
    enrichment["PreviewEnrichmentScheduler worker"]
    table["AudioFileTableModel"]

    jobs -->|"analysis plans, and starts, progress, and results of every pass"| batcher
    jobs -->|"every completion"| async
    batcher --> controller
    async --> controller
    controller -->|"BackgroundWorkListener, current run only"| component
    player -->|"ChangeListener and error callback"| component
    thumbnail -->|"ChangeListener and callbacks"| component
    chain -->|"chain and latency changed callbacks"| component
    enrichment -->|"artifact completion through callAsync with a SafePointer"| component
    table -->|"selection, sort, and context menu callbacks"| component
```

The coordinators publish through `RunCallback`, which copies the callback under a lock and calls it without the lock.
`BackgroundWorkController` posts each event to the message thread,
drops events whose run id is not the current one,
and calls the `BackgroundWorkListener` that `AudioBatchComponent` implements.
Analysis, normalization, and processing each have one `MessageThreadBatcher` for the starts, progress reports,
and results of their files, so a burst of results costs one sort and one table refresh,
and a start never arrives after the result of its file.
The plan of an analysis run goes through the same batcher, so it arrives before the first event of its files.
Every completion delivers what its batcher still holds first.
A normalization or processing result is still passed on after its pass ended, because its file was already written,
unless Clear All Files discarded that run's presentation events.

## Threads

- **The message thread** runs the GUI, starts and cancels passes, and applies results to the table.
  Cache persistence runs on workers.
  The message thread also does every plugin lifecycle step: creating, preparing, releasing, and destroying instances.
- **`BackgroundRunner` pools.** Each coordinator owns one `BackgroundRunner` with its own `juce::ThreadPool`.
  GUI analysis and normalization use one worker per logical core.
  GUI plugin processing defaults to `max(1, physical cores - 1)` from `getPluginProcessingWorkerCount`,
  falling back to half the logical count before reserving one core when the physical count is unavailable.
  CLI processing defaults to the logical CPU count, with `--jobs` overriding it.
  A job captures the current run id when it is queued, and polls `makeCancellationCheck` between blocks.
  `publish` only delivers a callback while the run id is still current.
- **Cancel versus stop.** `cancel` increments the run id, drops the queued jobs,
  and leaves the running ones to stop at their next check, so nothing of that run is published anymore.
  `requestStop` keeps the run current and only marks it as stopped.
  Its jobs stop at their next check, files not yet committed are published as cancelled,
  results of files committed just before still arrive, and so does the completion.
  The Cancel action cancels an analysis, and requests a stop of a normalization or processing pass.
  Clear All Files calls `stopAllWork`, cancelling analysis but requesting a stop of an active file operation.
  That writer keeps its run and terminal callback until every file returns,
  while all queued and later file events of the cleared run are discarded so they cannot repopulate the list.
  On shutdown, `cancelAndWait` waits up to 30 seconds for analysis and normalization jobs,
  and up to 60 seconds for plugin jobs.
  The analysis and normalization destructors then wait without a timeout to keep their state alive for remaining jobs.
  When a plugin job is still running after that,
  the `PluginProcessingCoordinator` destructor ends the process instead of waiting for a hung plugin.
- **`callOnMessageThread`** lets a plugin worker run a step on the message thread and wait for it.
  The wait gives up when the run is cancelled before the call started,
  so `cancelAndWait` on the message thread never deadlocks against a worker that waits for it.
- **The audio device callback** of `AudioPreviewPlayer` renders the preview.
  It makes one atomic admission attempt and outputs silence without advancing when control has closed admission.
  Callback admission and release never enter a native mutex or wait.
  Downstream JUCE buffering/resampling and device dispatch still use native mutexes.
  The isolated RTSan tier distinguishes the prepared renderer, application callback, and full device-manager boundary.
  Expected dependency findings remain explicitly blocked audits, separate from clean callback regression cases.
- **The read-ahead thread** is the `TimeSliceThread` of `AudioPreviewPlayer`,
  which fills the `BufferingAudioSource` from the file, so the audio callback never decodes.
- **Preview enrichment.** `PreviewEnrichmentScheduler` owns one worker and a separate cache connection.
  It loads selected cached artifacts during foreground work, then repairs missing Serato tags
  and native waveforms only after measurement results and restored selection settle.
  Only the selected file also loads, builds, and stores its spectrogram, which makes up most of the size of a cached file.
  An analysis run lets the selected file be decoded meanwhile, while runs that replace files do not.
  Selection takes priority, and cancellation is checked between bounded PCM blocks.
  `PreviewArtifactDecoder` decodes once for every missing audio artifact,
  feeding the `analysis/` `NativeWaveformBuilder` and `SpectrogramBuilder` without a loudness meter.
  The waveform builder serializes JUCE thumbnails directly, without source-backed `AudioThumbnailCache` decoding.
  Coalesced explicit gain edits and committed output persistence share the worker, ahead of optional repair.
  Shutdown cancels artifact publication without joining a worker against UI delivery,
  and waits up to five seconds for the queued gain edits and output rows,
  repeating a gain edit that a locked database refused.
- **Gain-adjusted loudness.** `AudioInfoPanel` owns a separate cancellable `BackgroundRunner` worker.
  It debounces selection and custom-gain changes, measures hard-clipped loudness,
  and derives an empirical integrated limiter estimate rather than rendering a plugin.
  These metric previews are transient, never stored as source measurements or cached artifacts,
  and independent of the scheduler's waveform and spectrogram worker.
- **Other small workers.** `ArtworkLoader` reads and decodes bounded artwork thumbnails with one active
  and one replaceable pending request.
  `AudioBatchComponent` prunes cache rows of deleted files and maintains the cache on another `std::jthread`
  after startup, and reads and changes the cache limits on a pool of one thread.
- **Plugin scanning** runs on the single scan thread of the plugin manager's `PluginListComponent`.
  Each plugin is loaded in a separate worker process, which scans on its own message thread.

Plugin instances belong to the message thread in every case.
The live slots of `LiveChain` own the processors that the preview and the editors share,
and their `processBlock` runs on the audio device thread.
`PluginLibrary` caps the run's chain count at `min(files, workers)`.
`instantiateChains` creates them on the message thread.
`PluginRunChains` leases one chain at a time to a worker, which calls `processBlock` on its own thread.
The destructor of `PluginRunChains` posts the instances back to the message thread when a worker releases them last.

## Analysis

`AnalysisCoordinator::start` plans the run on a worker, so the message thread never waits for the file system.
The cache key is the file path, with composed accents on macOS.
A cached row only counts while source size, modification time, and the coordinated measurement contract still match.
Both applications read and write `file_analysis` in the main AudioBatch `analysis.db`.
On macOS it lives at `~/Library/AudioBatch/analysis.db`, and on Windows at `%APPDATA%\\AudioBatch\\analysis.db`.
Contract version 17 accepts either producer's successful measurements with validated stream geometry,
histories, and source statistics.
The nullable source scalars are plain columns,
and `dc_offsets` and `clip_counts` hold one little-endian `f64` or `u64` per channel.
A source with a NaN or infinite sample fails analysis as unsupported PCM,
so normalization and plugin rendering never see non-finite input.
The loudness-history and `OVLD` overload encodings are shared, but decoder failures remain producer-specific.
Older measurements refill to collect required source statistics without discarding gains or compatible previews.
Unknown or malformed required measurements refill normally.
Same-source UPSERTs preserve the database's latest gain, including explicit clears, and compatible native artifacts.
Gain and artifact writes never change the producer of the measurements.
The GUI shows `Cached (Rust)` for Rust measurements and plain `Cached` for its own, with CLI output unchanged.
Foreign overload histories describe the originating decoder's measured source, not bit-identical local lossy playback.

The optional JUCE waveform remains separate from Rust's `rust_waveform_cache` representation.
Both applications share the `spectrogram_cache` table, keyed by path, algorithm revision, and serialization revision.
Its rows record source identity, stream geometry, and the producing application,
and hold the bounded little-endian `SPEC` codec of `SpectrogramData`, with at most 4096 by 512 intensities.
The payload is one zstd frame of the differences between adjacent mel rows, with a checksum,
which stores the grid losslessly in a little over half of its size.
`AnalysisCacheSpectrogram.cpp` publishes only against matching successful measurement geometry,
and removes incompatible rows only after the measurement commit.
Measurement lookups do not load waveform or spectral blobs, and missing native waveforms, spectrograms,
or corrupt Serato cache payloads are artifact misses rather than measurement misses.
Post-load enrichment uses one active expensive job per app, with selected-file priority,
stable negative Serato outcomes, identity-conditional publication, and foreground-operation cancellation.
Cache reads enforce payload bounds,
and short WAL transactions keep decoding and metadata parsing outside database locks.
Potentially blocking gain and preview persistence runs outside the GUI thread and the audio callback.
Settings, logs, and plugin data remain application-specific.

`AnalysisCacheLimits.cpp` keeps the database within the limits of the `cache_settings` table,
which are 1 GiB for spectrograms and 5 GiB in total by default.
The limits are in the database, so both applications and their CLIs follow the same choice.
Storing a spectrogram or a measurement removes the rows added first once a limit is exceeded.
Spectrograms go before measurements, and files with a custom gain are never removed.
`maintain` removes spectrograms of older serialization revisions, applies the limits,
and rewrites the database when at least 64 MiB and a fifth of the file are unused.

```mermaid
sequenceDiagram
    participant Component as AudioBatchComponent
    participant Controller as BackgroundWorkController
    participant Coordinator as AnalysisCoordinator
    participant Worker as Worker thread
    participant Cache as AnalysisCache
    participant Meter as libebur128
    participant Batcher as MessageThreadBatcher

    Component->>Controller: startAnalysis
    Controller->>Coordinator: start, cancelling the previous run
    Coordinator->>Worker: queue planRun
    Worker->>Worker: collectInputFiles
    Worker->>Cache: getAnalysis for each file
    Worker->>Batcher: post the plan with all files and stale files
    Batcher-->>Controller: deliver the plan
    Controller-->>Component: analysisPlanReceived adds pending rows
    Worker->>Batcher: post each cached record
    Worker->>Worker: queue analyzeStaleFile for each stale file
    loop One block per short-term update
        Worker->>Worker: read a block, track failures and extremes
        Worker->>Meter: add frames, read short-term loudness
    end
    Worker->>Meter: true peak per channel, integrated loudness
    Worker->>Cache: getCustomGain, storeAnalysis
    Worker->>Batcher: post the fresh record
    Batcher-->>Controller: deliver a batch of records
    Controller-->>Component: analysisResultsReceived merges rows
    Worker-->>Controller: completion from the last job
    Controller-->>Component: analysisCompleted reconciles pending rows
```

- `collectInputFiles` leaves out files whose path is not valid Unicode, which Windows allows, and the plan lists them.
  JUCE would otherwise store such a path in the shared cache as bytes that are not valid UTF-8.
  The CLI warns about each one and fails for one that was named itself, and the GUI counts them in the status bar.
  `getNormalizationOutputFile` drops the invalid parts, so every written name is valid UTF-8.
- `analyzeFile` opens the file with `createAudioReader`, which uses a per-thread format manager
  and corrects the length of MP3 files without a Xing header.
- `AudioMeasurement` sets up libebur128 for integrated loudness, short-term loudness, and true peak,
  and measures a mono file as dual mono, so it reads as loud as the same content in stereo.
  It reserves short-term history storage from the declared frame count and fixed update interval.
- It accepts planar chunks from decoding or PCM output writing and measures fixed intervals,
  borrowing complete intervals and buffering only those that cross chunk boundaries.
  Its final reduction supplies the same record fields to all three services.
  Fixed per-channel online moments collect the DC means, unweighted energy, full-scale counts,
  and centered stereo covariance in the same pass, without retaining audio.
  The final reduction derives PLR, PSR, and crest factor from them and the peak and loudness results.
- `measureDecodedAudio` reads blocks of a tenth of a second, which keeps the short-term loudness history at 10 Hz.
  `DecodeFailureTracker` tolerates a failed final block and isolated failed blocks,
  and fails the file after three failed blocks in a row.
  Its notice also covers the `Damage` that the JUCE readers work around,
  such as FLAC frames replaced with silence, or a file that ends before the length it states.
  `reader.lengthInSamples` is always the length that is present.
- Each block also sets per-channel source overload flags in `OverloadHistoryBuilder`:
  a sample over for a decoded sample whose magnitude exceeds 1.0,
  and a true peak over when `ebur128_prev_true_peak` reports more than 1.0 for that block's meter call.
  The history keeps at most 8192 buckets by merging neighbours with a bitwise or,
  and the cache stores it as a versioned blob beside the short-term loudness.
  A missing or malformed blob on a successful row makes the file analyze again.
  `ThumbnailComponent` draws them as compact caps on the outer waveform edges,
  yellow for sample overs and orange for true peak overs, with optional subdued vertical lines.
  They describe the source, so the gain and the plugin preview leave them unchanged.
- The same fixed intervals feed the `analysis/` `NativeWaveformBuilder`,
  so fresh analysis builds the complete waveform in its single decode pass.
  Analysis builds no spectrogram, which `PreviewArtifactDecoder` does for the file open in the preview.
  The spectrogram uses a 4096-point symmetric Hann STFT with a 1024-frame hop, averages channel powers,
  keeps the maximum power within each of 512 mel rows,
  and merges adjacent time columns in place to stay within 4096 columns.
  Both artifacts are optional, so their failures never fail the measurement.
  `AnalysisCoordinator` persists the waveform before publishing the lighter record without it.
  For the selected file, `AnalysisCoordinatorPreview.cpp` publishes a throttled `AnalysisPreview` waveform snapshot,
  keeping only the latest one, rejecting stale runs and selections, and never persisting it.
- The sample peaks keep their sign, and the overall values take the channel with the largest magnitude.
- `storeAnalysis` keeps only failures that would repeat for the same bytes, so the next run retries the others.
- Cached measurements from older runs may lack the waveform or spectrogram.
  `PreviewController` routes selected artifact requests to the shared enrichment admission policy.
  `getWaveformData` and `getSpectrogramData` load cached artifacts on the worker,
  and `PreviewArtifactDecoder` fills only the missing ones.
  Identity-conditional `storeWaveformData` and `storeSpectrogramData` persist only the artifact.
  Selected adoption changes neither transport nor gain, histories, operation messages, or measurement provenance.

## Normalization and processing

Normalization and plugin processing share the start of the pipeline and everything after rendering.
Both write `<name>.aif` next to the source and measure the exact quantized PCM while writing it.
Batch conflict detection prepares destination paths before sorting,
then assigns normalized destination keys through sets, with in-place sources taking priority.
Each in-place backup owns its File value and temporary folder,
so concurrent backup calls do not share mutable path-encoding storage.
The committed file's identity is attached to those measurements for the new table row,
without decoding the output again.
Its native file identity must still match the rendered temporary file after commit,
so a replacement or modification cannot receive measurements of different bytes.

```mermaid
flowchart TD
    record["Analyzed record"]
    changed{"File changed since analysis?"}
    reanalyze["analyzeFile again"]
    outputCheck["checkOutputPath"]
    gain["getNormalizationGain or getInputGain"]
    normalizeRender["renderNormalizedAudio writes and meters quantized AIFF"]
    prepare["PreparedChain::prepare on the message thread"]
    chainRender["renderThroughChain to a 32-bit float WAV"]
    quantize["writeFinalOutput writes and meters 16-bit AIFF"]
    metadata["copyMetadata"]
    validate["validateWrittenAudio"]
    cancelled{"Cancelled?"}
    commit["commitTemporaryOutput"]
    dispose["Trash the replaced files"]
    analyze["Attach committed file identity to output measurements"]
    keep["Source left unchanged"]

    record --> changed
    changed -->|"yes"| reanalyze --> outputCheck
    changed -->|"no"| outputCheck
    outputCheck --> gain
    gain -->|"normalize"| normalizeRender --> metadata
    gain -->|"plugin chain"| prepare --> chainRender --> quantize --> metadata
    metadata --> validate --> cancelled
    cancelled -->|"no"| commit --> dispose --> analyze
    cancelled -->|"yes"| keep
```

**The gain decision.** `getNormalizationGain` returns the gain to the target sample peak,
or in loudness mode the gain to the target loudness, lowered so the true peak stays under the ceiling.
It refuses a silent file and a gain above 40 dB instead of capping it.
For plugin processing, `getInputGain` applies the file's custom gain when it has one,
then the normalization gain when Normalize is on, and unity gain with a notice when normalization refuses the file.
An in-place `.aif` file whose gain is within 1.5 output PCM steps of unity is not rewritten.
Its current analysis is reused after cancellation and file-identity checks,
and a stale source is analyzed only once before making the gain decision.
Foreign measurements are also remeasured natively before target gain, silence or excessive-gain refusal,
true-peak ceiling, and in-place no-op decisions.
An unchanged source keeps its custom gain and gains native measurement provenance even when no rewrite is needed.
Explicit custom-gain and unity plugin paths do not remeasure solely because the origin is foreign.

**Normalization rendering.** `normalizeFile` streams the source in blocks of 32768 samples,
applies the gain, and writes AIFF at the source sample rate.
Reusable integer buffers preserve JUCE's float-writer rounding and full-scale saturation,
while the meter receives the exact samples a JUCE AIFF reader would decode at the output bit depth.
`getNormalizationOutputBitDepth` keeps the source bit depth when the AIFF writer supports it,
uses 16 bits for MP3, and otherwise the deepest supported depth, so 32-bit float becomes 24-bit.

**Plugin rendering.** `processFileWithPlugins` refuses files with more than two channels.

- `PreparedChain::prepare` runs `prepareChain` on the message thread through `callOnMessageThread`,
  because VST3 restricts bus layout, setup, activation, and state to the UI thread.
  For each plugin it sets the main buses to the file's layout with a stereo fallback for mono files,
  switches to offline rendering, restores the saved state, prepares for blocks of 1024 samples, and resets.
  Audio Units get their state after `prepareToPlay` instead of before.
  The destructor of `PreparedChain` releases the chain on the message thread again.
- `renderThroughChain` renders the file length plus the summed latency and the summed tails,
  each tail clamped to 20 seconds, and pads the last block with silence to the full block size.
- `processBlockThroughChain` routes the channels between plugins.
  A mono signal is copied to both inputs of a stereo plugin, a stereo signal is averaged into a mono plugin,
  extra channels such as a sidechain are cleared, and each plugin sees a buffer view of only its own channels.
- After each block, `findFailedProcessCall` fails the file when a VST3 plugin reported a failed process call,
  and non-finite samples fail it too.
- The first latency samples are skipped, so the output lines up with the source,
  and a mono file is written as the average of the chain's two output channels.
- `writeFinalOutput` trims the trailing silence below -96 dB but never makes the output shorter than the source.
  It quantizes to 16 bits by truncation, saturates samples outside the range, and reports clipping in the notice.
  It adds no dither and no gain reduction.
  The same quantized PCM feeds `AudioMeasurement` for the final retained length.
  The float intermediate remains necessary to establish the audible tail before the final output is written.

**Metadata, validation, and commit.** `copyMetadata` copies the tags, the pictures,
and the opaque ID3v2 frames onto the output as ID3v2.4, and drops the Serato overview.
It first appends the names, notes, markers, and instrument settings of an AIFF source as unchanged chunks,
up to the same 16 MiB as the Rust application, and never turns them into tags.
A source that cannot be opened, or tags that cannot be written, fail the file before anything is committed.
A source in a format TagLib does not read is processed without tags.
`validateWrittenAudio` opens the output and checks its channel count, sample rate, and length,
without decoding its audio samples.
After a last cancellation check, `disposeOfCopy` trashes a copy of an `.aif` source that is rewritten in place.
`checkSourceReplaceable` runs first, so a read-only or locked source on Windows fails before its copy is disposed of.
`commitTemporaryOutput` retains an approved existing output under a hidden hard-link backup before vacating its path.
An output that cannot be removed, such as a read-only or locked file on Windows, stays in place without a backup.
For conversions, it claims the output with a hard link that cannot replace a concurrent occupant,
then disposes of the source. In-place writes use JUCE's `replaceFileIn`.
When that fails and the original still holds its path, the rendered audio is discarded and nothing is left beside it.
Rollback removes or restores only entries whose native identities still belong to the transaction.
If recovery cannot restore the output, the rendered audio is retained and its location is reported.
A backup that cannot be disposed of after successful publication is retained with a warning.
These checks narrow stale-file races.
Path-based replacement and disposal are not atomic compare-and-swap operations.
Conversions require a filesystem that supports hard links.
`checkHardLinkSupport` links a hidden probe file in the output folder before any audio is rendered,
so a source on a volume without them, such as an exFAT drive, fails at once and leaves no file behind.
The `disposeFile` option defaults to trash.
CLI normalization and `process` can select permanent deletion with `--delete`, and tests inject deletion.
The outcome is `OperationSucceeded`, `CommittedButUnanalyzed`
when the committed output cannot be opened or no longer matches the rendered file identity,
or `OperationFailed` before a successful commit.
Failures normally keep the source untouched, with recovery paths retaining rendered audio when publication fails.

## Preview

`AudioPreviewPlayer` plays one file through a fixed chain of audio sources:

```mermaid
flowchart LR
    reader["PreviewReaderSource at the file rate"]
    buffering["PreviewBufferingSource"]
    readAhead["Read-ahead TimeSliceThread"]
    resampler["ResamplingAudioSource to the device rate"]
    preview["PluginPreviewSource"]
    callback["Device callback with atomic admission"]
    device["Output device"]
    chain["LiveChain slots"]
    messageThread["Message thread"]

    readAhead -.-> buffering
    reader --> buffering --> resampler --> preview --> callback --> device
    chain -->|"prepared instances"| preview
    messageThread -->|"load, seek, setChain under control admission"| preview
```

- **Renderer admission** is `utils::CallbackAccess`, shared by the player and `LiveChain`.
  Its combined active/closed atomic state admits at most one callback with one non-retrying compare-exchange.
  A callback releases only its active bit, preserving a concurrent control close request.
  Nestable control guards serialize control owners, close admission before waiting for an active callback,
  and reopen only after the outermost mutation finishes.
  Only control code uses the recursive native mutex or waits, with no timeout that could permit unsafe reclamation.
  Device shutdown disconnects callbacks before the coordinator or protected resources are destroyed.
  Position and state remain published in atomics, so waveform and button reads need no guard.
- **Device preparation.** `audioDeviceAboutToStart` only records the new rate and block size.
  `handleAsyncUpdate` then prepares the input and the plugins on the message thread at that rate,
  and `deviceReady` keeps the callback silent until it has.
- **The live chain.** Unattached instances load on the message thread before callback exclusion.
  Stable slot ids are revalidated after native creation, which can pump nested messages.
  Exclusive preparation then configures existing instances in real-time mode at the device rate,
  preferring a stereo layout with a mono fallback.
  Removed slots stay owned until synchronous preview refresh detaches their processor view.
  Editor teardown and detached processor destruction stay outside callback exclusion.
  Independent chain destruction synchronously detaches its borrowing player before destroying any processor.
  The chain always runs in stereo.
  A mono file is copied into a stereo plugin, and its output is averaged back to mono, like the processed file.
  The custom gain of the file is applied in front of the chain with a 5 ms ramp,
  and only while the chain is on and has at least one enabled plugin.
- **Latency pre-roll.** With compensation on, `PluginPreviewSource` runs the chain silently for the chain latency
  after every start and seek, so the audio lines up with the waveform position.
  With compensation off, that part of the output is played,
  and the position waits for the chain latency, so it shows the audible position in both cases.
- **Tail drain.** Rendering continues past the end of the file for the latency and the tails,
  with the position held at the end, and stopping or seeking discards the old tail.
- **Fades.** A start fades in over 64 samples, and a stop fades out over 64 samples.
  A stop during the pre-roll is immediate.
- **Failures.** `updatePlaybackStatus` runs on a 50 ms timer and on every display frame through the waveform.
  It stops playback and reports a read failure, a buffer underrun, a failed VST3 process call, or non-finite output.
  Non-finite audio of the file itself is reported as such before it reaches the chain.
  A total buffering miss stops/reports in C++, while Rust counts an underrun and continues.
  This existing starvation-policy discrepancy is separate from admission exclusion, which never advances either renderer.
- **Device policy.** The output device opens on the first play with output channels only,
  restoring the device saved by the last session.
  `release` stops the source and closes the file but keeps the device open,
  so switching files while playing does not reopen it.
  `updatePlaybackStatus` closes the device once nothing plays and no stop fade is left,
  unless the Audio Settings window holds it while the app is active.
  On Windows, losing the foreground suspends playback and closes the device.
  The player polls the foreground state, and asks again when playback starts,
  so a play command that arrives with the activation of the window is not ignored.
  Windows playback uses ASIO only.
  An unconfigured ASIO host tries other registered outputs when its default driver has no connected device.
  A saved or current selection is retained instead of switching interfaces when it fails to open.
  A failed device open blocks focus-driven retries until the user explicitly reopens settings or starts playback,
  so dismissing the error does not create another device-error dialog.

## Plugin hosting

`addPluginFormats` registers an Audio Unit format that leaves the Audio Units built into macOS out of every scan,
and a VST3 format that splits `VST3_PATH` with the platform path separator.

```mermaid
flowchart TD
    manager["PluginListComponent in the plugin manager"]
    cliRescan["audiobatch list --rescan"]
    directoryScanner["PluginDirectoryScanner"]
    knownList["KnownPluginList"]
    scanner["OutOfProcessPluginScanner"]
    begin["beginPluginScan on the message thread"]
    lock["PluginScanLock across processes"]
    child["PluginScanWorkerProcess"]
    worker["PluginScanWorker in the child process"]
    finish["finishPluginScan"]
    remove["removeMissingPlugins"]
    file["KnownPlugins.xml"]

    manager --> directoryScanner
    cliRescan --> lock
    cliRescan --> directoryScanner
    directoryScanner --> knownList --> scanner
    scanner -->|"first plugin of a scan"| begin --> lock
    scanner -->|"format and file"| child --> worker
    worker -->|"XML descriptions"| scanner
    knownList -->|"scan finished"| finish --> remove --> file
```

- `PluginLibrary` installs `OutOfProcessPluginScanner` as the custom scanner of its `KnownPluginList`.
  The scanner launches the app's own executable with the worker command line,
  which `gui/Main.cpp` and `cli/CliMain.cpp` check for before anything else.
  The worker loads the plugin on its message thread, because copy-protected plugins need it, and replies with XML.
- A worker that crashes makes the scan return false, and `KnownPluginList` blacklists the plugin.
  A worker that already replied for an earlier plugin may die from that plugin's late effects,
  so the current plugin is scanned once more in a new worker, and only the death of that one blacklists it.
  A plugin that takes longer than 180 seconds is skipped without blacklisting, and its worker is dropped.
  Cancelling the scan drops the worker too.
- A reply or a crash also drops the listed plugins of that file that the scan did not report,
  through `removeUnreportedPlugins`, because JUCE only adds and updates plugins.
  A plugin that was skipped, cancelled, or timed out keeps its entries.
- The first plugin of a scan calls `beginPluginScan`, which takes the inter-process `PluginScanLock`
  and reloads the list from `KnownPlugins.xml`, so a GUI scan builds on a CLI rescan.
  When the CLI holds the lock, the GUI abandons the scan without blacklisting anything and tells the user.
  The CLI refuses to rescan while the GUI holds the lock.
- After a scan that ran to its end, `removeMissingPlugins` drops the plugins and blacklist entries of deleted files.
  It only looks inside searched folders that still exist.
  A cancelled scan skips this step, and plugins on a missing drive stay listed.
- `PluginLibrary` saves the list to `KnownPlugins.xml` next to the settings file,
  and moves a list that older versions kept in the settings into that file.

**Chain and presets.** `LiveChain` keeps the chain in the settings under `pluginChain`,
as the XML that `plugin_presets::createChainXml` makes from `SavedChainSlot` values:
the plugin description, the enabled flag, and the plugin state.
`persistChain` captures the state of every prepared slot first, also from slots whose editor is closed.
Presets are the same XML, one file per preset in the `Chain Presets` folder next to the settings file.
Loading a preset replaces the slots, which create their processors lazily,
so a plugin that is not installed shows as unavailable instead of failing the load.
A processing run copies the current state of every enabled slot,
and a plugin without saved state is reset to the state it had right after it was created before every file.

**JUCE fork patches.** JUCE comes from the [Esgrove/JUCE](https://github.com/Esgrove/JUCE) fork,
with project-specific fixes for plugin hosting.
Two hosting extensions are used by the application,
and they live in JUCE because the code they change is private to JUCE's hosting classes:

- *Let a custom plugin scanner abandon a scan.* `PluginListComponent` only stopped a cancelled scan between files,
  so a custom scanner waiting on a hung plugin never learned about it,
  and a scanner that could not run at all made every remaining file count as failed.
  `CustomScanner::abandonScan` and `KnownPluginList::cancelCustomScan` now make `shouldExit` return true,
  and `PluginDirectoryScanner` stops without reporting the unscanned files as failed.
  `OutOfProcessPluginScanner` polls `shouldExit` while it waits for the worker,
  and calls `abandonScan` when the scan lock is taken.
- *Report the result of the last VST3 process call.* `VST3PluginInstance` ignored the result of `process`,
  so a host could not tell when a plugin reported a failure and kept using its output.
  `VST3Client::getLastProcessResult` now returns it, which `findFailedProcessCall` checks after every block,
  both in offline processing and in the preview.

## Differences from the Rust version

The Rust version in [`crates/`](../../crates/README.md) follows the same behaviour
where the two are compared, and the root README lists the user facing differences under
[Formats And Compatibility](../../README.md#formats-and-compatibility).
The deliberate differences are these:

- Only the C++ version hosts Audio Unit plugins.
  The Rust version hosts VST3 and CLAP plugins through its own host crates.
- The JUCE readers and Symphonia accept different rare variants of WAV and AIFF.
  Only the JUCE readers open RF64, AIFC with 24-bit `sowt` audio, and WAV files with a format chunk of 20 bytes,
  a `fact` chunk of 8 bytes, or a RIFF size that ends before the audio.
  They reject 64-bit float WAV, 20-bit AIFF, and the AIFC types `in24`, `in32`, and `fl64`, which Symphonia opens.
- Both GUIs have a results context menu, but only C++ includes the Normalization Format Support dialog.
  The C++ File menu has Add Files and folder choosers, and drops and launch arguments accept individual files too.
- Both versions share measurements and compatible Serato outcomes in the main AudioBatch analysis database.
  Each keeps its own plugin list, chain, presets, settings, and logs,
  because the chain state JUCE saves and its plugin ids are specific to JUCE.
- The Rust version builds its native waveform overview in the analysis pass.
  The C++ version uses the JUCE thumbnail representation.
  Both native waveform artifacts can coexist, and each GUI fills its missing artifacts after initial loading.
- The Rust preview decodes on its own thread into a ring buffer that the `cpal` callback reads,
  where the C++ preview reads through `BufferingAudioSource` and `ResamplingAudioSource`.
