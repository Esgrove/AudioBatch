# Architecture

This document describes how the Rust version of AudioBatch is put together, for a developer new to the code.
AudioBatch analyzes audio files for sample peak, true peak, and EBU R128 loudness, and draws a waveform overview.
It normalizes files to a peak or loudness target as AIFF,
processes them through mixed VST3 and CLAP effect chains, and previews them through the live plugins.
`README.md` describes what the tools do, and `AGENTS.md` lists the rules for changing them.

## Crates

Solid arrows are normal dependencies, dotted arrows are test-only dependencies,
and arrows labelled "build" are build-script dependencies.

```mermaid
flowchart LR
    cli["cli: audiobatch-rs"]
    gui["gui: AudioBatchRs"]
    plugins["plugins"]
    playback["playback"]
    hostcore["plugin-host-core"]
    vst3host["vst3-host"]
    claphost["clap-host"]
    core["core"]
    serato["serato-tags: cli-tools-serato (git)"]
    testplugin["test-plugin"]
    testclap["test-clap-plugin"]
    fixtures["test-fixtures"]
    buildinfo["build-info"]

    cli --> core & plugins & vst3host
    cli -->|build| buildinfo
    gui -->|build| buildinfo
    gui --> core & playback & plugins & vst3host
    plugins --> core & vst3host & claphost
    vst3host & claphost --> hostcore
    testplugin --> vst3host
    playback --> core
    core --> serato

    cli -.-> testplugin & fixtures
    plugins -.-> testplugin & testclap & fixtures
    vst3host -.-> testplugin
    core -.-> fixtures
    playback -.-> fixtures
```

- `core` decodes, analyzes, caches, and normalizes files, and sets up the log file of both binaries.
- `serato-tags` is the `cli-tools-serato` crate from the `main` branch of cli-tools.
  It parses the Serato `GEOB` tags from raw frame bytes, and computes the colours of the Overview tag.
- `playback` is the preview engine: a decode thread, a ring buffer, and the `cpal` output callback.
- `plugin-host-core` owns the shared UI-thread token, dispatch, UI-bound lifetimes, event pump, and native windows.
  It depends on neither plugin SDK nor the application's GUI framework.
- `vst3-host` wraps the raw `vst3` bindings in a safe interface,
  and its `editor` feature attaches VST3 views to the shared native windows.
- `clap-host` wraps `clack-host` and `clack-extensions` for CLAP discovery, lifecycle, processing, state, and editors.
- `plugins` builds scanning, the saved chain and presets, offline processing, and the preview chain in safe code.
  Its `HostInstance`, `HostProcessor`, and `HostState` enums dispatch between the format hosts.
- `cli` and `gui` are the front ends, and only `gui` depends on gpui-kit.
- `test-plugin` serves fake VST3 plugins, and `test-clap-plugin` supplies the deterministic CLAP gain/width/delay effect.
  Both are development fixtures, not installed dependencies.
  `test-fixtures` locates the shared fixtures in `../fixtures` and the JUCE test plugin.

`core` and `playback` have no GUI dependency, so the GUI framework can be replaced without touching them.
They have no plugin code either.
The preview engine knows plugins only through the `PreviewInsert` trait,
which the GUI implements with `ChainInsert`, a wrapper of the `PreviewChain` from `plugins`.
The workspace lints deny unsafe code, and a module that needs it opts in with `#![expect(unsafe_code, reason = "...")]`.
Hosting boundaries are in `plugin-host-core`, `vst3-host`, `clap-host`, and the dev test plugins,
plus the Windows file drag in `crates/gui/src/file_drag/windows.rs`
and the Core Audio AAC bridge in `crates/core/src/decode/native_aac.rs`.

Two checks look past the tests for memory errors and untrusted input.
`cargo xtask rust-miri` runs the shared host lifecycle, VST3 and in-process CLAP host contracts, both dev test plugins,
the Serato parsers, callback admission and retirement, and the core cache blob readers under Miri.
It checks unsafe pointer and ownership boundaries without native plugin loading or editor windows.
The native Core Audio AAC bridge also needs separate native validation.
The `fuzz` directory is a separate workspace of cargo-fuzz targets,
which feed libFuzzer input to the Serato tag parsers, the CLI argument parser, the cache blob readers, and the decoder.
They reach these only through the public interfaces that the CLI and the cache already use.

## Threads

```mermaid
flowchart LR
    ui["UI thread: gpui foreground executor"]
    background["gpui background executor"]
    pools["rayon pools: analysis, normalize, plugin-processing"]
    decode["preview-decode thread"]
    callback["cpal audio callback"]
    worker["scan worker process"]
    listener["single-instance thread"]

    pools -->|events over crossbeam| ui
    pools -->|UiDispatcher call| ui
    ui -->|Command channel| decode
    decode -->|rtrb frames| callback
    ui -->|insert queue| callback
    callback -->|retire queue| ui
    background -->|JSON requests on stdin| worker
    worker -->|replies on stdout| background
    listener -->|paths of later launches| ui
```

**The UI thread.**
Both format hosts share `plugin-host-core`'s UI thread for module loading, instance setup, state, and editor lifecycle.
VST3 permits only `process` and `setProcessing` elsewhere.
CLAP processing and reset use an exclusive audio lease.
Start and stop run in an audio-thread scope during UI preparation and teardown, with no lease held.
Main-thread callbacks and timers are serviced from the event loop, never by waking it from the audio callback.
`UiThread` is a token that proves the current thread is that thread.
`UiThread::register_current` creates it, and it is neither `Send` nor `Sync`,
so a method that takes `&UiThread` can only be called there.
The GUI registers its main thread in `start_plugin_jobs` before the main window opens,
and tests start a dedicated `plugin-ui` thread with `UiThread::spawn_dedicated`.

**`UiDispatcher` and `UiJobs`.**
`ui_channel` in `crates/plugin-host-core/src/thread.rs` connects the two.
The format hosts re-export these same types, rather than registering separate UI threads.
`UiDispatcher::post` queues a job, and `UiDispatcher::call` waits for its result.
While it waits, `call` polls the caller's cancellation check and abandons a job that has not started,
so the UI thread can cancel a run and wait for its workers without a deadlock.
The GUI runs the jobs from a foreground task, one by one as `UiJobs::recv` returns them.
The CLI's `process --preset` subcommand registers its main thread as the UI thread
and alternates `UiJobs::drain_pending`, plugin callback service, and `pump_platform_events`,
while a scoped worker runs the workflow.
It creates `min(files, workers)` reusable chains and renders with the GUI's `ProcessingCoordinator`.
The UI queue is dropped only after the worker has finished, so plugin teardown always runs on the main thread.
`UiBound` holds a value that any thread may own but only the UI thread may reach or drop,
which is how a processing worker owns its plugin instances.

**The worker pools.**
`AnalysisCoordinator`, `NormalizeCoordinator`, and `ProcessingCoordinator` each own a rayon pool.
The GUI gives analysis and normalization one worker per CPU,
and processing one less than the physical cores, from `default_worker_count`.
`start` returns a run id and a crossbeam `Receiver` of the run's events.
A new run or `cancel` bumps the current run id, and jobs of an older run stop early and publish nothing more.
The exception is a file whose output was already committed, which is still reported, because its source was replaced.
Each job catches a panic, so a decoder or plugin that panics fails only its file.

**Playback and other threads.**
`Player::with_config` starts the `preview-decode` thread, which runs `run_decode_thread` in `crates/playback/src/engine.rs`.
`cpal` calls the output callback on a thread of the audio host, see [Preview](#preview).
A `single-instance` thread listens for later launches of the GUI.

**The scan worker.**
`scan_plugins` never loads plugin code itself.
It starts the running executable again with `WORKER_FLAG`,
and both `main` functions check that flag first and call `run_scan_worker`.
The worker makes its main thread the UI thread and pumps the platform event loop while it waits,
because copy-protected plugins post licensing work to the main run loop.
One worker serves a whole scan, and it is started again after a crash or a timeout.

**Logging.**
`log_file::install` in `crates/core/src/log_file.rs` installs a `tracing` subscriber that writes the log file,
prints to stderr up to a chosen level, and forwards the records of crates that use the `log` facade.
`analyze_file`, `normalize_file`, and `process_file` each enter a span with the file path,
so a message from a worker thread names its file.
Tag reads and metadata copies also enter file spans.
Each decoder retains its file span and enters it while opening, decoding, and seeking,
so preview warnings keep their file context even without an analysis span.
Log file lines include the source module, including third-party crates.
Levels are right-aligned as ` [INFO]:`, ` [WARN]:`, and `[ERROR]:`, so message columns line up.
Warnings and errors also include the source file and line when available,
even when a framework error has an empty module target.
The formatter shortens compile-time source locations to their crate and source-relative path,
without absolute build-machine directories, while retaining full audio file paths in the operation spans.
The CLI logs what it already printed with the `FILE_ONLY_TARGET` target, so it is not printed twice.
The GUI logs opened input paths, discovered file counts, and analysis duration and result counts at the info level,
without requiring `AUDIOBATCH_GUI_DEBUG`.
Nothing logs from the audio callback.

## Errors and reporting

The library crates use domain-specific error types derived with `thiserror`.
Their variants distinguish failures without parsing messages and retain concrete underlying causes,
such as I/O, decoder, database, or plugin host errors.
Existing standard error types remain in use where they already describe the operation.
The analysis classification in `AnalysisError` still determines which failed records the cache can retain.
Format-tagged processing and dispatcher errors stay lightweight,
and error handling does not allocate or log inside the audio callback.

The CLI and GUI use `anyhow` to combine library failures with application context.
They render messages at their reporting boundaries, while `tracing` writes the logs.
Analysis records, operation outcomes, recovery warnings, and scan worker replies retain their text fields,
so errors become strings when those records or protocol messages are constructed.
Typed errors preserve their sources until that boundary.
User-facing messages and the serialized formats do not depend on the internal error representation.

## GUI structure

Native menus and shortcuts dispatch GPUI actions to the `AppView` handlers.
The Folder column formats its text with `core::format` and sorts by the absolute parent path.
`columns_revision` in the saved settings hides newly added default-hidden columns once,
so a later choice to show them is kept.

The Quit action and the close request of the main window go through `app/quit.rs`.
It cancels the running files and tells GPUI to quit once their workers have stopped,
because GPUI itself waits only 200 ms, too short for a worker to remove its unfinished output.
The wait ends after 30 seconds, or after 60 seconds for a plugin processing run, so a plugin that hangs cannot block it.
The close request keeps the native window, so on Windows GPUI owns the native resource teardown,
and application shutdown does not destroy the same window twice.
Auxiliary windows use GPUI's normal close path.
Any framework teardown errors remain visible in the log.

`AppView` in `crates/gui/src/app/` is the root view of the main window.
`mod.rs` holds its state, and each other module adds one concern in an `impl AppView` block:
`startup.rs` opens the cache, the coordinators, the player, and the plugin host,
`analysis.rs`, `normalize.rs`, and `process.rs` the runs, `selection.rs` the selection, `gain.rs` the per-file gain,
`actions.rs` the menu and transport actions, with the user guide that `../user_guide.rs` opens in the browser,
`plugins.rs` the chain and its windows, `preview.rs` the live preview,
`preferences.rs` the settings, `tags.rs` the tags of the selected file, `artwork.rs` its album artwork,
`cue_start.rs` the deferred play or seek intent that waits for matching cue metadata and source duration,
and `render.rs` the layout.
`enrichment.rs` admits post-load artifact work, and `gain_writer.rs` coalesces explicit gain persistence.
`gain_loudness.rs` owns the debounced, cancellable selected-file prediction worker,
sharing decoder admission with enrichment and rejecting stale source, selection, or gain results.
A due prediction goes before the next file that enrichment has queued.
`panel_widths.rs` owns responsive panel widths and their persisted scales.

```mermaid
flowchart TB
    appview["AppView"]
    table["TableState#lt;ResultsDelegate#gt;"]
    waveform["WaveformView"]
    sliders["SliderState entities"]
    controls["controls column, render_controls"]
    info["info panel, render_info_panel"]
    compact["compact preview row"]
    settings["SettingsWindow with SettingsView"]
    chain["Plugin Chain window, ChainView"]
    manager["Plugin Manager window, ManagerView"]
    host["PluginHost with LiveChain"]
    player["Player"]
    coordinators["analysis, normalize, and processing coordinators"]
    drains["foreground drain tasks"]
    ticks["player poll and plugin tick tasks"]
    launches["single-instance listener"]

    appview --> table & waveform & sliders & host & player
    appview -->|renders| controls & info
    appview -->|renders when collapsed| compact
    appview -->|opens| settings & chain & manager
    settings -.->|SettingsEvent| appview
    chain -.->|ChainEvent| appview
    manager -.->|ManagerEvent| appview
    coordinators -->|crossbeam channels| drains
    drains -->|batches of events| appview
    ticks --> player & host
    launches -->|paths| appview
```

`AppView` owns three kinds of gpui entities:
the results table, a `TableState<ResultsDelegate>` that renders only the visible rows,
the `WaveformView`, and the four `SliderState` sliders.
The controls column and the information panel are not entities.
`render_controls` and `render_info_panel` draw them from the view's state on every render,
and the controls send a `ControlsEvent` back through a listener.
Below the fixed heading and metric cards, the information panel shows a two-row, five-column property grid,
followed by genre, wrapped album, and wrapped comment tags in one scrollable region.
Independent vertical dividers resize the controls and information widths within bounded, persisted preferences.
Key presentation preserves the original tag spelling and appends its Camelot equivalent when recognized.
`app/panel_widths.rs` selects compact or wide baseline widths and applies the persisted panel scales.
Its `resolve_widths` fits both panels into the available space while reserving waveform room,
without writing temporarily constrained widths back to preferences.
The preview collapses into one row through the chevron, the Options menu, or the `TogglePreviewSection` shortcut.
`render_compact_preview` then shows the chevron, Play and Process, the four metrics, and the waveform,
and the `ResizableState` keeps the divider where it was for when the preview expands again.
The expanded preview starts at the height that fits its controls, from `fit_height` in `controls.rs`,
after startup geometry settles, including deferred platform maximization.
The initial split is committed once and is not refitted on later window resizing or artwork arrival.
The divider state survives selection changes and collapse/expand.

`WaveformView` in `crates/gui/src/waveform.rs` shows the Waveform, Spectrogram, side-by-side, or stacked preview mode,
chosen from its context menu, the Options menu, or Audio Settings through one preference setter.
`waveform/geometry.rs` divides the bounds into panes and axis gutters and projects time in each pane,
`waveform/render.rs` paints the panes, cues, and cursors through one canvas,
`waveform/axes.rs` the dBFS and LUFS labels, `waveform/loudness.rs` the loudness graph,
`waveform/overloads.rs` the overload caps, and `waveform/spectrogram.rs` the frequency axis and the raster.
The raster is one bounded `RenderImage` built when a spectral artifact is adopted, never while painting,
and a replaced image is released through `drop_image` after the current update.
A press latches its pane and viewport and moves only a grey target cursor, leaving the player untouched.
The release seeks once, starting a stopped preview there.
`playback_status.rs` formats the elapsed and total source time in the status bar.

The information panel shows the embedded album artwork of the selected file beside its name,
unless the Show Album Artwork option is off.
`app/artwork.rs` reads it on a background task, separate from the tag read,
so a slow picture never delays the cue points or the Serato colours.
`read_artwork_candidates` in `crates/core/src/tags.rs` uses Lofty without audio properties,
then retains up to four pictures of up to 16 MiB each, front covers first, then the other pictures.
`crates/gui/src/artwork.rs` tries them in order and checks each header before decoding,
skipping anything that is not a PNG or a JPEG of at most 4096 pixels on either side,
so a corrupt front cover falls back to the next picture.
The first picture that decodes becomes a BGRA thumbnail of at most 96 pixels, drawn at 48.
A result is shown only while its generation and file identity still match the selection.
Only one artwork read runs at a time, with the latest pending identity replacing intermediate requests.
Generation and identity checks run before parsing, before decoding, and at foreground adoption.
Completed no-art identities are remembered until selection, source identity, or a forced refresh changes them.

The Audio Settings, Plugin Chain, and Plugin Manager windows are gpui windows,
held in `SettingsWindow` and `PluginWindow`.
Each shows a snapshot of the state `AppView` owns and sends what the user does back as an event,
and `AppView` applies it and shows the window a new snapshot.
Plugin-provided editors use the native windows of `plugin-host-core`, through their format adapters.
See [Plugin hosting](#plugin-hosting).

Work that waits runs as `cx.spawn` tasks on the foreground executor, which is the main thread.
Each run gets a drain task that owns the run's crossbeam receiver.
Every 50 milliseconds it takes the waiting events with `try_recv`,
and applies the batch in one update of the view, filtered by run id,
so a large run updates the table at a steady rate instead of once per event.
It ends when the channel disconnects after the run's last job, or when the view is gone.
The player poll task reads `Player::poll_events` and calls `close_idle_stream` every 100 milliseconds.
The plugin tick task prepares instances again after a rate change or a restart request,
keeps the preview chain in step, saves the settings of closed editors, and shows the scan progress.
Blocking reads, such as the tags of the selected file and plugin scans, run on the gpui background executor.

Only one app runs at a time.
`single_instance::claim` finds a running app through a port file in the data directory and a loopback socket,
and hands it the paths when it answers with its greeting.
The port file is readable only by the user and holds a random token that a launch must send before its paths,
and a lock file makes launches that start at the same time decide one after the other.
Otherwise this launch becomes the running app,
and `listen_for_launches` opens the paths of later launches as if they were dropped onto the window.

Dragging result rows out of the window gives other applications copies of the files.
A row drag carries `DraggedFiles`, its own type rather than `ExternalPaths`, so the window's drop handler ignores it.
It resolves the dragged files from the table when the drag leaves the window:
the selection when the pressed row is selected, otherwise only that row,
filtered by `drag_out_paths` in `audiobatch-core` to existing files without duplicates.
On macOS gpui's `external_drag_payload` starts an `NSDraggingSession` that offers only the Copy operation.
The Windows backend does not support starting an external file drag through gpui,
so there a `cfg(windows)` `on_drag_move` listener on the results frame stops the gpui drag
and runs an OLE `DoDragDrop` of a `CF_HDROP` list with `DROPEFFECT_COPY`, in `crates/gui/src/file_drag/windows.rs`.
Delete that listener and module once gpui implements `start_external_drag` on Windows.

## Analysis

`analyze_file` decodes a file once, and every decoded block feeds all the measurements.
`signal_metrics.rs` collects fixed per-channel online means, centered moments, unweighted energy,
and full-scale counts in the same `BlockMeter` pass,
and its final reduction derives PLR, PSR, and crest factor from them and the peak and loudness results.

```mermaid
sequenceDiagram
    participant Front as GUI or CLI
    participant Coordinator as AnalysisCoordinator
    participant Planner as Pool job plan_run
    participant Job as Pool job per stale file
    participant Cache as AnalysisCache
    participant Decoder as AudioFileDecoder

    Front->>Coordinator: start with AnalysisOptions
    Coordinator->>Planner: spawn
    Planner->>Planner: collect_input_files
    Planner->>Cache: get_analysis for each file
    Planner-->>Front: Planned, then Finished for cached rows
    Planner->>Job: spawn one job per stale file
    Job-->>Front: Started
    Job->>Decoder: open and probe
    loop every packet
        Job->>Decoder: next_chunk
        Job->>Job: BlockMeter push, loudness, extremes, waveform
        Job-->>Front: Progress
    end
    Job->>Cache: store_analysis
    Job-->>Front: Finished
    Job-->>Front: Completed, from the last job
```

**File names.**
Windows allows half of a surrogate pair in a name, which UTF-8 cannot hold.
`collect_input_files` leaves such files out and `Planned` lists them, because their text form names no single file.
The CLI warns about each one and fails for one that was named itself, and the GUI counts them in the status bar.
`normalization_output_path` drops the invalid parts, so every written name is valid UTF-8.

**Decoding.**
`AudioFileDecoder` in `crates/core/src/decode.rs` probes the file with symphonia
and returns planar `f32` chunks of the default audio track from `next_chunk`.
It trims encoder delay and padding the way the decoders of the C++ application do,
so both applications align their decoded audio with the source timeline.
Lossy decoder samples can still differ between applications and platforms.
Symphonia trims MP3 files with a LAME header itself,
and for other MP3 files the decoder leaves out the 529 samples of synthesis delay.
`decode/gapless.rs` reads the MP4 edit list or `iTunSMPB` atom, which symphonia parses but never applies.
On macOS, `decode/native_aac.rs` decodes single-track mono or stereo AAC-LC MP4 streams with Core Audio.
AAC perceptual noise substitution fills spectral bands with generated noise,
and Symphonia's generator cannot reproduce Core Audio's bands,
so sharing the decoder of the C++ application is the only way to match its output.
Its callbacks read a clone of the already open file handle, never a reopened path.
All other streams and platforms use Symphonia.
`DecodeFailureTracker` turns an isolated failed packet into silence and a notice,
while three counted failures in a row fail the pass.
FLAC packets are placed by the position in their frame headers, counted from the first frame of the file,
so frames that are missing or damaged become silence and the audio after them keeps its place.
Early EOF is different, the decoder can measure the available audio successfully
and attach a truncation notice when it ends well short of the stated length.

**Measurements.**
`BlockMeter` regroups the chunks into blocks of a tenth of a second, one per short-term loudness point.
Complete aligned blocks borrow decoder planes, while incomplete or silence-padded blocks reuse sample buffers.
Plane references and per-channel extrema use fixed arrays for the meter's maximum 64 channels.
Each block feeds the custom loudness meter, true peak, sample extremes, waveform, and source overload history.
`MeterError` only reports an unsupported stream at construction,
with 1 through 64 channels and sample rates from 16 through 2822400 Hz accepted.
Once constructed, pushing blocks and finishing the measurements are infallible.

`loudness/k_weighting.rs` derives the shelving and high-pass coefficients for the sample rate,
and combines them into a fourth order filter with `f64` state in fixed storage for 64 channels.
Its coefficient formulas and recurrence are derived from ebur128.
The shared upstream notice is in [`crates/core/licenses/ebur128.txt`](core/licenses/ebur128.txt).
It uses ebur128's default channel map, including its four- and five-channel layouts,
with LFE and unused channels excluded from loudness.
A mono file has twice its filtered energy, so it reads the same loudness as the same content in stereo.
Ebur128 is only a development dependency used by differential tests and component benchmarks.

`loudness/gating.rs` keeps channel-weighted energies for 100 ms blocks in a fixed ring of 30 entries.
Complete short-term updates sum those 30 energies directly, rather than subtracting from a running sum,
so repeated window wraps cannot accumulate subtraction drift.
Integrated loudness uses 400 ms windows at 100 ms steps, with absolute and relative gates.
Only energies admitted by the absolute gate are appended to its integrated-history `Vec`,
whose capacity is reserved from the expected decoded length when it is known.
Short-term windows retain the three-second denominator and implicit leading silence for short streams.
A final partial block does not create an incomplete integrated gating window.

A shared three-second ring of channel-weighted per-frame energies retains exact final partial-window boundaries.
The final partial query combines the outgoing block's unexpired suffix with complete block energies and new energy.
Complete queries sum only the 30 block energies.
The frame-energy ring uses about 1.15 MB at 48 kHz, independent of channel count.

`loudness/true_peak.rs` measures true peak on every architecture with `fearless_simd`.
Below 96 kHz its four interpolation phases occupy separate `f32x4` lanes,
and from 96 kHz to below 192 kHz the two phases are duplicated into those lanes.
At 192 kHz and above `BlockMeter` reuses the signed sample extremes instead of scanning samples again.
The coefficients, tap order, separate multiply and add, and undrained history match ebur128.
The two native coefficient banks and their x86 underflow bounds initialize once during meter construction.
Meters share this immutable data, while each meter retains its own channel histories and peaks.
Ordered comparisons ignore NaNs without relying on backend-specific SIMD maximum semantics.
Hardware dispatch detects NEON on Apple Silicon or AVX2 on x86 once per process.
This is a production meter CPU requirement, even when an empty `RUSTFLAGS` disables native-CPU tuning.
The scalar fallback is a differential-test path, not an older-CPU compatibility mode.
AVX-512 capable AMD CPUs also use the AVX2 backend, with no SSE compatibility paths.
Tests compare the selected hardware backend and a forced scalar fallback with the reference.
The safe SIMD kernel leaves the caller's floating point environment unchanged.
On x86, subnormal-sensitive histories emulate ebur128's arithmetic flush to zero with binary64 intermediates
and binary32 rounding after each multiply and add.
Ordinary histories retain the binary32 SIMD path,
with a conservative coefficient-derived bound ensuring that no arithmetic result can become subnormal.
Subnormal decoded sample peaks remain intact.
Tests require exact reference agreement for underflowing products, subnormal inputs, and history transitions.
Native correctness and timing results cover macOS on Apple Silicon and Windows on x86-64.
The dated results and platform-specific validation limits are in [Analysis performance](../docs/performance.md).

The loudness contract allows at most 0.001 LU difference from the reference for integrated loudness,
maximum short-term loudness, and each short-term history value.
Displayed integrated and maximum short-term loudness must also agree at two decimal places.
True peak is bit-exact against the reference, including x86 arithmetic underflow.
Goldens capture regression snapshots, checked alongside differential and parity tests.
The benchmark commands, profiling breakdown, and validation limits are in [Analysis performance](../docs/performance.md).

`WaveformBuilder` merges neighbouring buckets whenever their count passes 8192,
and `WaveformOverview` keeps them quantized to 8 bits with coarser levels for drawing.
It reuses extrema when a block fits in the remaining bucket and both bounds preserve the actual sample range.
Bucket crossings and zero-bound extrema require rescanning to retain exact ranges.
The finest bucket size is at least 64 frames.
The Serato Overview tag only colours the waveform, while its shape comes from the decoded audio.
Its fixed RGB cube components are decoded at compile time.
Waveform painting transforms projected peak tuples into display extents in the same buffer for each channel.

`overload.rs` records independent sample-over and true-peak-over bits for each actual source channel.
Sample flags come from block-local decoded extrema, while true peak uses the last nonempty push's maxima,
including interpolation history without resetting the cumulative peaks or flushing an EOF tail.
Exactly full scale is not an overload.
Adjacent flag buckets merge with bitwise OR when their count would exceed 8192,
and future blocks accumulate at the increased stride.
The history retains rate, decoded length, channel count, and a validated power-of-two block stride.
A present all-clear history is distinct from missing analysis.
These source measurements remain independent of preview gain and plugins.
The waveform attaches history only when the record, waveform timing, and on-disk identity agree.
Sample overs use compact yellow caps and true-peak overs orange caps, only on the outer waveform edges,
with optional subdued vertical lines that Options and Audio Settings toggle independently of each kind.
Projection merges flags per screen column so isolated subpixel warnings stay visible,
and extends true peak coverage conservatively across interpolation boundaries without shifting sample regions.

`spectrogram.rs` builds the source spectrogram when a file is opened in the preview, and analysis never builds one.
Centered 4096-point symmetric Hann windows advance by 1024 frames through a `realfft` plan owned by each builder.
The plan is single precision, because double precision makes the analysis of a whole file about 10 percent slower
and corrects only single intensity steps in a few quiet cells.
Each column averages independent channel powers, calibrated so a full-scale interior sinusoid reads 0 dB,
and keeps the maximum power of the FFT cells overlapping each of 512 equal HTK mel intervals up to source Nyquist.
Quantization to bytes on a fixed -120 to 24 dB scale is monotone, so keeping byte maxima is exact.
At 4096 columns, adjacent columns merge in place, doubling the stride without skipping source regions.
Only mono and stereo sources receive this optional artifact.
Unsupported channel counts, nonfinite samples, or a float FFT overflow disable only the artifact.
Cached bands end at source Nyquist, while the GUI axis extends to at least 20 kHz,
leaving the region above a lower Nyquist empty.
`SpectrogramData` validates its canonical geometry and owns the little-endian `SPEC` codec,
whose 72-byte header pins every profile field before the payload is allocated.
The payload is one zstd frame of the differences between adjacent mel rows, with a checksum,
which stores the grid losslessly in a little over half of its size.
The C++ application uses `juce::dsp::FFT`, also in single precision,
so grids may differ by one intensity step in at most one cell per hundred.
`crates/core/tests/shared_cache.rs` measures that bound against the C++ test executable when `AUDIOBATCH_CPP_TESTS` is set.
For the selected file, the coordinator publishes a throttled, latest-only waveform snapshot,
rejecting stale runs, selections, and source identities, and never persisting it.

**The shared cache.**
`AnalysisCache` in `crates/core/src/cache.rs` reads and writes the same `file_analysis` table as the C++ application.
The database is `~/Library/AudioBatch/analysis.db` on macOS and `%APPDATA%/AudioBatch/analysis.db` on Windows.
Settings, logs, and plugin data keep their separate application paths.
`StoragePaths` in `crates/core/src/storage.rs` captures them at startup.
An absolute `AUDIOBATCH_DATA_ROOT` overrides them with shared `AudioBatch/analysis.db`
and Rust-private `AudioBatch-rs/`, including its `logs/` subdirectory.
An invalid explicit override never falls back to production storage.
In-process tests inject `StoragePaths` instead of changing process-wide environment variables.
Shared measurement contract version 17 accepts either producer's successful levels, required histories,
and source statistics.
The nullable source scalars are plain columns,
and `dc_offsets` and `clip_counts` hold one little-endian `f64` or `u64` per channel.
A source with a NaN or infinite sample fails analysis as unsupported PCM,
so normalization and plugin rendering never see non-finite input.
The short-term history and `OVLD` overload encoding are shared, while native waveform formats are separate.
Both implementations must coordinate contract invalidation after measurement-affecting changes.
Older rows refill through additive migration, keeping their gains and compatible previews,
and the old standalone Rust database is untouched.

A row remains usable while source size, modification time, and accepted contract match.
Reads validate types, geometry, counts, and payload bounds before constructing owned histories or previews.
Failures that repeat for the same bytes are retained only for the originating decoder.
Same-source measurement writes preserve the latest persisted gain, including explicit clears, and compatible previews.
Captured-identity artifact writes do not republish old whole records or change measurement provenance.
WAL, short transactions, and prepared statements reduce contention, but SQLite still serializes writers.
Potentially blocking persistence belongs on background paths, never the audio callback.

Rust waveforms are stored in `rust_waveform_cache`, leaving JUCE waveform columns available to the C++ application.
Both applications share `spectrogram_cache` through `cache/spectrogram.rs`,
keyed by path and the algorithm and serialization revisions, with source identity, geometry, and producer per row.
Spectral writes require matching successful measurement geometry and a still-current source,
and incompatible rows are removed only after the measurement commit.
A missing native waveform, spectrogram, or corrupt optional preview is not a measurement-cache miss.
Measurement reads do not hydrate every waveform or spectrogram, and selected artifacts are loaded asynchronously.
After initial loading, one active enrichment job fills missing native waveforms and Serato outcomes.
Only the selected file also loads, builds, and stores its spectrogram, which makes up most of the size of a cached file.
An analysis run lets the selected file be decoded meanwhile, while runs that replace files do not.
The job decodes once for every missing audio artifact,
prioritizes selection, and yields to foreground file operations.
`prune_missing_files` removes rows of every cache table whose source file no longer exists.
Valid absent, unsupported, and invalid Serato source-tag outcomes complete that work without repeated retries.
The parser-result revision is independent of the shared `SOVR` raster encoding revision.

`cache/limits.rs` keeps the database within the limits of the `cache_settings` table,
which are 1 GiB for spectrograms and 5 GiB in total by default.
The limits are in the database, so both applications and their CLIs follow the same choice.
Storing a spectrogram or a measurement removes the rows added first once a limit is exceeded.
Spectrograms go before measurements, and files with a custom gain are never removed.
`maintain` runs on a background thread at the start of the GUI and after a limit changes.
It removes spectrograms of older serialization revisions, applies the limits,
and rewrites the database when at least 64 MiB and a fifth of the file are unused.

The GUI shows `Cached (C++)` for foreign measurements and `Cached` for its own, without changing CLI status output.
The origin describes the decoder and meter that supplied measurements, including overload flags.
Foreign lossy measurements do not promise bit-identical local playback PCM.
Gain or preview edits never change that origin.

## Normalization and processing

Normalization in `crates/core/src/normalize.rs` and processing in `crates/plugins/src/processing.rs` both write `<name>.aif`.
They write it next to the source and commit it after validation.
Normalization measures its quantized output while rendering, while processing analyzes the committed result.
Both require a finished analysis and reanalyze a source that changed on disk.
Foreign measurements are also remeasured natively before normalization gain, refusal, ceiling, and no-op decisions.
Explicit custom gain and unity plugin processing do not need native measurement solely because the origin is foreign.
Native remeasurement of an unchanged source preserves its custom gain and establishes native measurement provenance.
Lossless sources normalize to identical samples in peak mode and within one PCM step in loudness mode,
which `scripts/compare_outputs.py` checks independently of the level comparison.

**Gain estimates.**
Options > Show custom gain estimates and Audio Settings toggle parenthesized predictions beside source levels.
Peak predictions add custom gain, while `crates/core/src/gain_loudness.rs` remeasures loudness
after gain and hard clipping.
The integrated estimate adds an empirical limiter model, rather than simply adding gain to source LUFS.
These approximate results remain transient presentation state, never source statistics or cached measurements,
and do not measure the live plugin chain or predict arbitrary downstream limiters.

**The gain.**
In peak mode, `normalization_gain` brings the sample peak to the target.
In loudness mode it brings the integrated loudness to the target, limited by the -0.3 dBTP true peak ceiling.
A silent file, or one that would need more than 40 dB, is refused rather than capped.
Processing applies the file's custom gain before the first plugin,
or else the normalization gain when the Normalize option is on.
A file the normalization refuses is processed at unity gain, with a notice that says why.

**Normalization** streams decoded chunks into an `AiffWriter` without dither,
keeping the source bit depth when AIFF supports it.
The writer fuses one `f32` gain multiplication per sample with PCM quantization,
without a scaled-audio copy or a per-chunk `Vec` of plane references.
Its quantizer also returns the exact decoded `f32` value of each written 16- or 24-bit sample.
Reusable planar buffers feed those values into `BlockMeter`,
so peaks, loudness, waveform, and overload history describe the written PCM, not the unquantized render.
The finished file's header and frame count are still validated before commit,
but normalization does not fully decode the output again to build its analysis record.
An in-place file already at its target returns the current analysis record without rewriting or decoding it again,
after checking cancellation and validating that the source identity still matches.

**Processing** accepts mono and stereo sources.
The worker's `ProcessingChain` asks the UI thread to prepare every plugin for the file:
restore its saved settings, configure the main buses for the file's channels,
set up offline processing in blocks of `PROCESSING_BLOCK_FRAMES`, and activate it.
`ChainSignal` passes every block through the chain's `HostProcessor`s, preserving mixed-format slot order.
VST3 mono/stereo main buses borrow signal buffers in place, without per-stage audio transfers.
CLAP uses preallocated disjoint port buffers, so plugins need not advertise in-place support.
Wider VST3 main buses use the owned-buffer adapter.
It copies a mono signal to both channels of a stereo input and folds a stereo signal to the average for a mono input,
so the order of the plugins never drops a channel.
After the source, `render_blocks` renders the plugins' latencies and tails, each tail at most 20 seconds,
and drops the first latency frames, so the output lines up with the source.
The `f32` render goes to an anonymous temporary file.
Trailing audio below -96 dBFS is trimmed, but the output is never shorter than the source.
`write_final_output` floors the samples to 16 bits without dither or gain changes,
and reports samples beyond full scale, which saturate.
Both test suites check processing against the expected outputs of the JUCE test plugin.

**Committing.**
`AiffWriter` in `crates/core/src/aiff.rs` writes 16 or 24-bit PCM and patches the header sizes in `finish`.
Normalization raises source depths below 16 bits to 16-bit output.
It converts floats the way JUCE does, so both applications write the same sample values.
Both operations render into a hidden temporary file from `create_temporary_output` in the destination folder,
copy the tags and Serato data onto it with `copy_metadata`, and check it with `validate_written_audio`.
`copy_metadata` first appends the names, notes, markers, and instrument settings of an AIFF source as unchanged chunks,
up to the same 16 MiB as the C++ application, and never turns them into tags.
`commit_temporary_output_expected` in `crates/core/src/output_file.rs` validates the source identity captured
before rendering,
including its native file identifier, and syncs the rendered data before touching an approved destination.
For a converted source, an existing approved output is hard-linked to an exclusively claimed hidden backup,
then removed, and the rendered file is published with a hard link that cannot replace a concurrent occupant.
The converted source is disposed of only while its identity still matches.
An output that cannot be removed, such as a read-only or locked file on Windows, stays in place without a backup.
Rollback removes only the transaction's owned output and restores a backup only into an empty entry.
When external changes or rollback failures prevent restoration, backups and completed audio are retained for recovery.
The backup is disposed of last after a successful commit.
An `.aif` source rewritten in place has a copy of it disposed of first,
through the `FileDisposer`, which moves files to the system trash by default.
`prepare_in_place_rewrite` checks first that the source can be replaced,
so a read-only or locked source on Windows fails before its copy is disposed of.
Its temporary output is then persisted over the validated source.
When that fails and the original still holds its path, the rendered audio is discarded and nothing is left beside it.
Identity checks narrow external-edit races but are not an atomic compare-and-swap of a directory entry.
Conversions require a filesystem that supports hard links.
`create_rendering_output` links a hidden probe file in the output folder before any audio is rendered,
so a source on a volume without them, such as an exFAT drive, fails at once and leaves no file behind.
Cancellation is checked once more before the original is touched.

**Runs.**
`NormalizeCoordinator` and `ProcessingCoordinator` run one pool job per file.
`find_batch_output_conflicts` fails all but one of the sources that would write the same output,
and `update_cache` removes a converted source from the cache and stores the analysis of its output.
A processing run gets `min(files, workers)` reusable `ProcessingChain` instances,
created on the UI thread before the run starts.
Each job leases a free chain and restores the file's setup,
so a chain is only ever used by one worker at a time.

**Processor dispatch.**
`HostInstance::processor` returns a `HostProcessor::Vst3` or `HostProcessor::Clap`.
Both keep prepared audio resources behind an allocation-free processing interface used offline and in live preview.
The VST3 `ProcessorHandle` owns a buffer for every channel of every bus,
sized for the largest block, together with the parameter change objects and the process context.
The caller fills the main inputs, calls `process`, and reads the main outputs.
Alternatively, `process_in_place` borrows mono/stereo main channels for one call.
The main input and output share channel pointers, and output-only channels are cleared before processing.
The owned bus descriptions are restored on every exit, including plugin failure.
Auxiliary inputs get silence, and edits from the controller are delivered at the start of each block.
Neither processing path allocates or locks, so the same handle runs offline and in the audio callback.
A guard keeps two handles of one instance from processing at once, which VST3 forbids.

## Preview

```mermaid
flowchart LR
    file["audio file"]
    decoder["AudioFileDecoder"]
    pipeline["FramePipeline with rubato"]
    ring["rtrb ring buffer of Frame"]
    renderer["OutputRenderer in the cpal callback"]
    insertrenderer["InsertRenderer"]
    insert["PreviewInsert: ChainInsert with PreviewChain"]
    device["output device"]
    player["Player on the UI thread"]
    shared["SharedState atomics"]

    file --> decoder --> pipeline --> ring --> renderer --> device
    renderer --> insertrenderer
    insertrenderer --> insert
    insert --> insertrenderer
    player -->|Command channel| pipeline
    player -->|insert queue| insertrenderer
    insertrenderer -->|retire queue| player
    player --- shared
    renderer --- shared
```

`Player` in `crates/playback/src/lib.rs` stays on the thread that created it, the UI thread in the GUI,
because the cpal stream is not `Send` on every platform.
Windows uses CPAL's ASIO host, and macOS uses its default host.
ASIO device metadata is cached on the player thread before streaming,
because enumerating another driver while a stream is open can interrupt discovery.
The ASIO driver owns the callback thread and its scheduling, which CPAL's `realtime` feature does not change.
On the decode thread, `FramePipeline` decodes the file, copies mono to both channels,
resamples with `rubato` when the file rate differs from the device rate,
and tags every stereo `Frame` with the playback generation and its source position.
The ring buffer holds half a second of output.
Every load and seek starts a new generation, and the callback drops the frames of older ones,
so a seek takes effect at once, and the playhead is the position of the last played frame.
Playback fades in over 64 frames after a start or a seek, and fades out when paused or stopped, so neither clicks.
Without an insert, a stop fades out the frames that were buffered before the playhead moved to the start.
A seek to the end of the file stops playback there, and the next play starts over.
A failed open, seek, or decode stops playback and reports the error, never a natural end.
The decode thread keeps the path of the file, so the next play or seek opens it again.
The preview refuses files with more than two channels.
The output stream opens on play, and `close_idle_stream` closes it 300 milliseconds after playback stops,
so other applications can use the device.
Another output configuration needs a new player.
It takes over the file at the `ResumePoint` of the previous one, and plays on when that one was playing.

**Inserts.**
`PreviewInsert` is an effect on the stereo output inside the callback.
`Player::set_insert` sends a boxed insert over a lock-free `rtrb` queue, and the callback swaps it in at its next block.
The insert it replaces goes back over the retire queue,
and the UI thread drops it after `take_retired_inserts` on its next plugin tick.
The callback swaps only while the retire queue has room, so it never drops an insert itself.
`InsertRenderer` in `crates/playback/src/output/insert.rs` applies the file's custom gain only in front of the insert.
It resets the insert after a stop, seek, or insert change,
at the position of the first decoded frame, because the playhead of a loading file is not known before that,
and pre-rolls its latency in silence when latency compensation is on.
Pausing preserves buffered input and plugin state, so resuming does not skip unheard frames or repeat the pre-roll.
At the end of the file it feeds silence for the latency and the tail while the playhead waits.
Output that is not finite stops playback.

**`PreviewChain`** is built on the UI thread from the live instances of `LiveChain`,
which `prepare_for_preview` prepared for stereo realtime processing at the output rate.
A plugin that refuses stereo is prepared for mono, and `ChainSignal` folds the signal into it.
For a mono file, `InsertRenderer` folds the output back to mono, so the preview sounds like the processed file.
A plugin whose `process` call fails is recorded in the chain's `PreviewFailure`, and the chain goes silent.
The UI thread then formats the message and turns the preview off, because formatting allocates.
Before instances are prepared again, `detach_plugin_preview` removes the chain and waits for the callback to let go.
`Player::suspend_insert` keeps the output silent and the playhead still from then on until the next `set_insert`,
so replacing the chain never lets the unprocessed file through.

**Realtime rules.**
The callback, every `PreviewInsert`, and `PreviewChain` must not allocate, lock, block, or wait for I/O.
Their blocks are allocated up front, and state crosses threads through atomics and the `rtrb` queues.
Renderer access uses a single atomic callback admission attempt
and a release operation that preserves control exclusion.
Only control operations take the private serialization mutex or wait for an earlier callback to finish.
Rejected callbacks clear the complete device output without consuming audio or advancing transport.
Stream identities are checked after admission, before accessing the renderer,
so delayed callbacks cannot consume a replacement stream's input or stop it through an obsolete error notification.
The owning thread closes access and retires renderer resources before native stream disposal,
and retains shared capture storage until both backend closures acknowledge destruction.
Final owner teardown may wait for backend disposal, but no callback waits or signals a waiter.

Stream errors go unformatted through a bounded channel and are formatted on the UI thread.
Successful error delivery and borrowed ignored notifications have clean checked boundaries.
An incoming CPAL error can own its message.
Ignored, full-channel, or disconnected-channel errors may free that storage inside the error callback,
which remains an explicit `BLOCKED` diagnostic rather than a realtime-safe transport claim.
Bounded storage cannot retain unlimited owned errors without eventual disposal, allocation, waiting, or data loss.
Native backend error construction and callback serialization are separate dependency boundaries.

The applications retain a pre-existing source-starvation policy difference:
C++ stops and reports a total buffered-source miss, while Rust counts an underrun and waits for more decoded frames.
Callback admission exclusion, intentional transition silence,
source starvation, EOF, and native device xruns remain distinct observations.
Removing renderer mutex operations does not reconcile these policies.

The opt-in `cargo xtask rust-rtsan` tier uses native nightly sanitizer annotations
and a matching startup-linked Clang runtime.
It checks prepared renderer/insert processing separately from the full typed callback, including guard destruction.
Detector controls prove Rust/native allocation, deallocation, and mutex interception before clean results are trusted.
CLAP preview checks use the deterministic in-process test effect for cold automation, reset, and retirement.
Native VST3 preview tests load only build-tree bundles and keep plugin lifecycle work on the UI thread.
Owned stream-error disposal and native-plugin findings are recorded as `BLOCKED` audits with constrained diagnostics,
rather than suppressions.
Cold-thread processing, automation, reset, and insert/tail retirement remain explicit test cases.
The runtime and executable linkage are recorded under `target/rtsan/artifacts/`.
These checks do not establish scheduling deadlines, safe arbitrary third-party plugins, or absence of spinning.

## Plugin hosting

**Format and persistence.**
`PluginFormat` distinguishes `VST3` and `CLAP`, defaulting to VST3 when a legacy description omits `format`.
`PluginId::Vst3(ClassId)` and `PluginId::Clap(String)` occupy separate namespaces.
Description JSON retains `class_id` as the original string, with `format` selecting its interpretation.
A hexadecimal-looking CLAP id is still an opaque, case-sensitive CLAP string.
Standalone `PluginId` serialization prefixes CLAP ids with `clap:`, but description strings do not add that prefix.
`HostState::Vst3` carries component and controller streams, and `HostState::Clap` carries one opaque state stream.
Chain and preset slots encode it as base64 `clap_state`, separate from `component_state` and `controller_state`.
An absent `clap_state` is empty, so VST3-only JSON remains readable.

### VST3

**Lifecycle.**
`Module::load` loads a bundle and gets its plugin factory, through `CFBundle` on macOS.
Modules stay loaded for the life of the process, because unloading some plugins mid-session crashes them.
`factory.rs` lists the classes as `ClassInfo`, identified by `ClassId`.
`PluginInstance::create` initializes the component, finds or creates its edit controller,
connects the two, and copies the component state into the controller.
`configure_main_buses`, `setup` with a `ProcessMode`, and `activate` prepare it,
and `processor` returns a `ProcessorHandle`.
While a handle exists, calls that change the setup are refused.
State moves in and out as a `PluginState` with the component and controller blobs.
Dropping the last reference tears the plugin down on the UI thread, posting the teardown there if needed.

**Host objects.**
`host_objects/` implements the COM objects the host gives to plugins.
`HostApplication` is the context plugins are initialized with, and creates messages and attribute lists.
`MemoryStream` carries state, `ComponentHandler` queues the controller's edits and collects restart requests
except for a latency reported during activation, which is read right after it,
and `ParameterChanges` delivers values to `process`.
`EditQueue` holds the edits in between.
When its ring of 1024 edits is full, because nothing processes while playback is stopped,
later edits wait in an overflow that keeps the newest value of each parameter, so no parameter loses its last value.
Idle servicing delivers the waiting edits of an active plugin once no processor handle is left.
None of them lock in the calls a plugin makes from its processing thread,
and an edit made there allocates only when more parameters than the ring holds wait in the overflow.

**Editors.**
`EditorWindow` in `vst3-host` attaches its view to a `plugin-host-core::NativeWindow`,
an `NSWindow` on macOS or a Win32 window on Windows,
because gpui draws its Windows content on top of child windows, which would hide the plugin's window.
`PlugFrame` receives the editor's resize requests.
Closing the window only hides it, so the next tick destroys it and `LiveChain` captures the settings.
`PluginInstance::live_state` captures them while the preview keeps processing,
once the processor has received every queued edit, so closing an editor does not interrupt the audio.
A plugin that refuses its state keeps its earlier settings and is named in the status bar,
while the chain is saved with the settings of the others.

**Unsafe code.**
Each module of `vst3-host` that needs unsafe code opts in with `#![expect(unsafe_code, reason = "...")]`,
and every unsafe block has a `// SAFETY:` comment, which the `undocumented_unsafe_blocks` lint enforces.
VST3 COM pointers never leave `vst3-host`, CLAP ABI ownership stays in `clap-host`,
and native window ownership stays in `plugin-host-core`, so `plugins` and the front ends stay safe.
The GUI's Windows file drag holds its own OLE objects and depends on nothing in `vst3-host`.
The separate unsafe Core Audio bridge owns native AAC callbacks and handles,
in `crates/core/src/decode/native_aac.rs`.
It is not exercised by it.
The `vst3` crate is pinned to `=0.3.0`, whose bindings come from VST SDK 3.8.0, the SDK that JUCE bundles.

### CLAP

`Module` loads a `.clap` entry through Clack and copies owned factory descriptors, preserving their original ids.
Entries stay loaded for the process lifetime.
The instance interface keeps main-thread lifecycle and opaque state separate from exclusive audio processing.
Audio port configuration negotiates mono or stereo main buses, and the render extension selects offline processing.
The host delivers parameter values in CLAP's plain units, not VST3's normalized units.
Latency and tail reports feed the same chain compensation, bounded tail rendering, and preview pre-roll as VST3.
A latency reported during activation is read right after it, and the tail again after every processed block,
so neither report activates the plugin another time.
Host requests defer restart and main-thread work instead of allocating or blocking in the audio callback.

With the `editor` feature, the CLAP GUI extension embeds a Cocoa or Win32 child in the shared native window.
The window exists before the plugin reports its size, so the plugin first learns the display scale of that window.
Plugins that reject embedding can use their own floating editor, without host-managed position restoration.
The GUI and timer extensions are serviced on the registered UI thread.
Paused preview inserts retire their exclusive audio leases before pending plugin audio requests are serviced.
Accepted host parameter edits carry completion sequences, so live state never acknowledges an undelivered edit.
There is no generic parameter editor for plugins without a supported native GUI.
`clack-host`, `clack-plugin`, and `clack-extensions` have coordinated exact `=0.2.0` workspace pins,
shared with the deterministic test effect and ImageControl's Clack adapter.

The workspace patches Clack 0.2.0 to the `esgrove` branch of the `Esgrove/clack` fork.
The published `clack-host` passes output events and streams to plugins through shared references,
and `clack-common` derives whole events from a reference to their header.
Both are undefined behaviour under strict Stacked Borrows, which `cargo xtask rust-miri` checks with the CLAP contracts.
The fork also fixes channel lists of multi-port host buffers that could be invalidated or left dangling.
Drop the patch once a Clack release contains these fixes.
The Miri runner keeps the failing contracts enabled, without relaxed borrow checking or dependency patches.
Native tests and clean exercised RealtimeSanitizer cases do not qualify this Miri boundary.

### Scanning

`scan_plugins` in `crates/plugins/src/scanner.rs` runs while its caller holds the cross-process `ScanLock`.
Default roots combine the platform's VST3 and CLAP folders with `VST3_PATH` and `CLAP_PATH`.
CLAP roots are `~/Library/Audio/Plug-Ins/CLAP` and `/Library/Audio/Plug-Ins/CLAP` on macOS,
and `%LOCALAPPDATA%/Programs/Common/CLAP` and `%COMMONPROGRAMFILES%/CLAP` on Windows.
Custom roots replace the combined defaults.
The scan skips blacklisted bundles and the ones whose newest time has not changed.
That is the time of the bundle, its module, or its `moduleinfo.json`,
since an update inside a bundle folder leaves the time of the folder as it was.
It describes VST3 bundles from `moduleinfo.json` without loading when it is available.
Other VST3 bundles and all `.clap` entries go to the same worker as format-tagged JSON lines on stdin,
and replies come back on stdout behind a marker, because plugins print to stdout too.
A crash blacklists the bundle, and one that takes longer than `SCAN_TIMEOUT` is skipped.
A worker that dies after it answered an earlier request may have been brought down by that earlier plugin,
so the bundle it was scanning gets a new worker, and only a crash of that one blacklists it.
The result goes to `plugins.json`, which the CLI and the GUI share.

## Differences from the C++ version

The C++ application in `../cpp` is an equal implementation of AudioBatch, and neither is a reference for the other.
The Rust version differs from it on purpose in these points:

- It hosts VST3 and CLAP plugins on macOS and Windows, with mixed-format chains in the GUI and CLI.
  CLAP hosting is Rust-only because the bundled JUCE has no CLAP host.
  Audio Unit hosting remains C++-only on macOS.
- It shares measurements and compatible Serato outcomes with the C++ application in `AudioBatch/analysis.db`.
  Logs, settings, plugin list, chain, and presets remain in its own `AudioBatch-rs` folders,
  with plugin data as JSON, because the chain state and plugin ids that JUCE saves are specific to JUCE.
- It decodes audio with Symphonia rather than JUCE, except for AAC-LC MP4 on macOS, which uses Core Audio.
  Lossy PCM can differ, so parity checks use a separate -72 dBFS sample-difference tolerance for lossy sources,
  not the exact peak-mode or one-step loudness-mode contract for lossless sources.
- Symphonia and the JUCE readers accept different rare variants of WAV and AIFF.
  Only Symphonia opens 64-bit float WAV, 20-bit AIFF, and the AIFC types `in24`, `in32`, and `fl64`.
  It rejects RF64, AIFC with 24-bit `sowt` audio, and WAV files with a format chunk of 20 bytes,
  a `fact` chunk of 8 bytes, or a RIFF size that ends before the audio, which the JUCE readers open.
- The GUI is built on gpui-kit, and plugin-provided editors open in shared native windows from `plugin-host-core`.
- The CLI generates its shell completions with clap, which adds elvish.

The root [compatibility overview](../README.md#formats-and-compatibility) summarizes user-facing differences.
