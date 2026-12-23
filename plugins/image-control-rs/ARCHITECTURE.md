# ImageControl RS architecture

ImageControl RS is a Rust VST3 and CLAP effect with framework-independent DSP and an embedded Iced/wgpu editor.
On macOS, a native AUv2 component built on Apple's AudioUnitSDK calls the same Rust implementation.
It is a separate plugin identity, not a binary-compatible replacement for the C++ ImageControl implementation.
C++ is the feature, close user-experience, and audio reference, not an exact internal implementation blueprint.
Older RS project-state and normalized-automation compatibility are not requirements.
[README.md](README.md) covers capabilities, build commands, installation, and current limitations.

## Workspace and boundaries

The [repository-root Cargo workspace](../../Cargo.toml) and lockfile own the toolchain metadata and shared dependencies.
There is one Rust plugin implementation, divided into three packages of its own.
It builds on three crates that it shares with MS Control RS:
`plugin-shared-dsp`, `plugin-shared-framework`, and `plugin-shared-ui`.
The [shared architecture](../shared-rs/ARCHITECTURE.md) describes them,
including the instance runtime, the host adapters, the native editor bridge,
the crossover filters, the analyzer, and the particle renderer.
This document covers what ImageControl RS adds.

- [`image-control-dsp`](crates/dsp/src/lib.rs) owns the imager,
  its controls and monitoring, the realized band responses,
  particle projection, the position profile, and the analysis worker.
  It depends on neither VST3 nor a graphics or GUI framework.
- [`image-control-plugin-rs`](crates/plugin/src/lib.rs) owns the plugin's [description](crates/plugin/src/plugin.rs),
  the parameter table with its sound schema, the state document, the exported format symbols, and the Iced editor.
- [`image-control-xtask`](crates/xtask/src/main.rs) packages VST3 and CLAP and orchestrates the macOS AU CMake build.
  Packaging does not load the plugin or install it.
- [`au/CMakeLists.txt`](au/CMakeLists.txt) owns the pinned AudioUnitSDK build, the AU component in [`au/src`](au/src),
  and the isolated native contract hosts.
  The component statically links the Rust library and reaches it only through the
  [versioned callback table](../shared-rs/crates/framework/src/au_adapter/mod.rs), with no separately installed-plugin dependency.

The production plugin does not import AudioBatch's application core, playback engine, GUI, or storage.
The `vst3-host` package is development-only infrastructure for native host tests and examples.
There is no nice-plug runtime, GPUI editor, vendored embedding patch, or software spectrogram renderer.

## Ownership and execution

### Parameters and instance

The [instance runtime](../shared-rs/ARCHITECTURE.md#instance-and-admission) owns the parameters, the `SharedState`, the logical geometry,
and the exclusively admitted `Imager` that every host adapter uses.
The 36 parameter ids, defaults, and titles live in [`params.rs`](crates/plugin/src/params.rs),
and the conversions of their kinds in [`parameter.rs`](../shared-rs/crates/framework/src/parameter.rs).
Crossovers use a true logarithmic `f64` mapping, $20 \cdot 1000^{\mathrm{normalized}}$, without a frequency grid.
Stepped controls use useful plain-unit snapping, not JUCE float emulation.
Gain steps are 0.01 dB, Width steps are 0.01, and Recover/Pan steps are one percentage point.
Current-schema recalls preserve accepted off-grid normalized bits until explicitly edited.
Phase and Slope are choices with the names of the C++ plugin.
Hosts can edit and save them, but not automate them, because a Phase change also changes the latency.
Parameter ids remain stable, but older RS normalized-automation compatibility is not promised.
Controller callbacks and host restores never borrow mutable DSP history.

### Background work

Each prepared imager owns the [kernel design worker](../shared-rs/ARCHITECTURE.md#linear-phase-crossover-bank)
of its linear-phase bank.
Each open editor owns one [analysis worker](crates/dsp/src/worker.rs), which the native close joins.
The analysis worker is the sole consumer of the instance's audio queue.
Capture enablement and the exclusive consumer claim are separate controls.

### Editor window

The [native editor lifetime](../shared-rs/ARCHITECTURE.md#native-editor-lifetime) is shared with MS Control RS.
The default editor is 1000 by 764 logical units, bounded by 760 by 600 and 4096 by 4096,
and the [editor scale](../shared-rs/ARCHITECTURE.md#editor-size-and-scale) multiplies them.

Native reentrant removal is exercised on macOS and by the Windows VST3 qualification driver.
Windows CLAP advertises its custom GUI when the editor feature is enabled.
Its native driver exercises ordinary lifecycle and destruction inside an active host parameter callback,
checking synchronous child retirement and independently flushed balanced gestures.
The VST3 `callback-removal` case verifies immediate retirement without nested event dispatch,
while `synchronous-removal` also pumps nested events.
Later repeatability checks can be blocked before input delivery by an obstructing desktop window.
The driver treats that as a failure, not a successful lifecycle result.
DSP and state remain independent of a native editor.

## Audio signal flow

[`Imager`](crates/dsp/src/lib.rs) samples atomic targets at host-block boundaries and processes arbitrary block lengths.
For stereo input, Mid is the channel sum multiplied by one half and Side is the difference multiplied by one half.
[`MultibandImager`](crates/dsp/src/multiband.rs) splits them into four bands in one of two phase modes:

- **Linear phase**, the default, adapts the frames to the 256-sample partitions of the shared
  [linear-phase bank](../shared-rs/ARCHITECTURE.md#linear-phase-crossover-bank).
- **Minimum phase** runs [`minimum_phase.rs`](crates/dsp/src/minimum_phase.rs) on every sample, which splits Mid, Side,
  and the quadrature Side with the shared [Linkwitz-Riley crossovers](../shared-rs/ARCHITECTURE.md#minimum-phase-crossovers)
  at the slope of the Slope parameter.

Both modes give the bands in the same form, so [`mixer.rs`](crates/dsp/src/mixer.rs) mixes them with the same arithmetic.
[`controls.rs`](crates/dsp/src/controls.rs) holds the validated controls and their ramps.

Each band's processing order is source Mid/Side trims, Width and Recover, Solo contribution, then signal-transfer Pan.
Recover contributes the quadrature-rotated Side multiplied by the source Side trim,
Recover amount, and the removed Width amplitude below unity.
Normalized Recover 0–1 maps linearly to 0–200%, or a DSP amplitude multiplier of 0–2, matching C++.
Host automation, numeric input, and normalized saved state use this same domain without migration.
Mid Off mutes source Mid but does not suppress recovered Side.
Side Off suppresses both ordinary and recovered Side.
Pan transfers signal into the receiving channel rather than merely attenuating the opposite channel.
Mono input uses the Mid path and ignores stereo-only controls.

The mixed result passes through the full-band stage, output gain, latency-aligned Delta, and the final Mono fold.
The full-band stage scales the Mid of the band sum by its gain and the Side by its gain times its Width,
as in the C++ imager. Side and Width glide as one product, and neutral settings keep the exact delayed-input shortcut.
Delta uses an ordinary dry reference with the same Solo selection and partition history as the heard signal.
Settled Mono assigns the same computed midpoint to both channels.
Bypass changes neither saved controls, the latency, nor the independent final Mono choice, and it disables Delta.
In linear-phase mode it supplies neutral effective imaging controls through the normal ramps.
In minimum-phase mode it crossfades over 20 ms to the unchanged input, because neutral bands still sum to an allpass.

Gain, Width, Recover, Pan, Solo, full-band, output, Delta, and Mono transitions use 20 ms linear ramps.
Their length is the floor of the double-precision sample-rate/time product, matching the native reference.
In linear-phase mode, output trim and Delta advance while computing the next partition, alongside the band controls.
Each ramp starts at the sample of the host event that changed it, or at its block's first sample without one,
even when that sample lies partway through a partition, so automation timing does not depend on host block sizes.
VST3 and CLAP pass each parameter's last event offset in the block, and the AU passes its scheduled offsets.
The C++ plugin starts its glides at the same samples.
Crossover changes take effect at partition boundaries in linear-phase mode,
and glide over 20 ms with coefficients designed per sample in minimum-phase mode.
Mono remains a final fold on returned samples. Unity compatibility Width never adds a redundant Mid/Side round trip.
Preparation and reset settle current saved targets before the first audible FIR pre-ring.
The audio thread reads the parameters once per host block.
Bus arrangements may arrive before or after setup while inactive, and immediately update the prepared DSP channel mode.
Exact zero-dB Output accepts both the native double-normalized value and its exact float-normalized host representation,
without epsilon snapping nearby nonneutral automation.
The editor projects crossover boundaries through the same ordering helper as audio processing.

### Transparency and latency

In linear-phase mode, settled neutral settings copy the delayed original channel bits instead of cancelling filtered bands.
The raw convolution histories remain warm so processing activation and kernel replacement do not start from silence.
Unused output convolutions can be skipped when neither processing nor correlation needs them.
At 48 kHz the latency is 4352 samples, with a conservative 4096-sample tail beyond compensation.

Minimum-phase mode has neither latency nor a tail.
It always passes the crossovers, so neutral settings give the allpassed sum of the unprocessed bands, bit for bit.
That sum is also the dry reference of Delta, which is exactly silent at neutral settings.
Every filter runs on every sample, so no control needs a warm-up.

Optional monitoring must leave PCM bit-identical in both modes, including during ramps and replacements.

### Phase mode changes

A change of Phase, or of Slope in minimum-phase mode,
goes through the shared [phase switch](../shared-rs/ARCHITECTURE.md#minimum-phase-crossovers),
which fades around the change and clears both paths' histories at it.
The imager reports the latency of the requested mode, and [Latency reports](#latency-reports) describes how hosts learn it.
While minimum phase plays, the idle linear-phase bank adopts finished kernels every 256 frames,
so a later switch starts with the newest crossovers.

### Realized band responses

[`band_response.rs`](crates/dsp/src/band_response.rs) computes the magnitude of each band that the plot draws.
Linear-phase responses are the designed targets smoothed by the main lobe of the kernel window,
and minimum-phase responses follow from the crossover filters.
Only the editor and the tests use it.

## Correlation monitoring

The shared [stereo moments](../shared-rs/ARCHITECTURE.md#ramps-moments-and-denormals)
give the correlation and the measured width of each band.
A fifth meter sums the panned bands in the same pass and applies the full-band stage,
before output gain, Delta, and Mono.

Measurement observes processed bands after trims, Width/Recover, Solo, and Pan,
before global output, Delta, and Mono controls.
It is independent of the spectrogram's Pre/Post tap.
In linear-phase mode the observation pass copies the control ramps and reuses the existing convolved partition,
so live audio ramps advance exactly once.
In minimum-phase mode it observes the same samples as the mix.
Neutral measurement can require convolution without disabling the exact delayed-input output shortcut.

The audio thread publishes independent atomic readings every 256 frames.
Lifecycle generations reject publications from old callbacks.
Measurement is optional and disabled offline, when its row is hidden, and on editor close.
The editor expires stale readings using observed publication progress and a UI-side clock,
with an allowance of at least 250 ms or two prepared maximum host blocks.
There is no audio-thread clock call.
The shared [correlation meter](../shared-rs/ARCHITECTURE.md#meters-and-histories)
owns the transient trend, extrema, and range field.
Numeric smoothing is optional and does not change measurement or audio.

Mid and Side peaks of the final output, after Mono, are measured only while an editor requests them.
The callback raises them into single-writer atomics, and the editor reads and clears them once per frame.
The shared peak meters follow the C++ ballistics on the meter range of the project, by default from -48 to +6 dBFS.

[`stereo_history.rs`](crates/plugin/src/stereo_history.rs) records the correlation and width of every band
and the full band on the UI thread in the shared [history buckets](../shared-rs/ARCHITECTURE.md#meters-and-histories),
so a shorter span reselects retained data.
Unavailable readings leave gaps, hiding every lane clears the history, and nothing is serialized.
The lanes in [`history_lane.rs`](crates/plugin/src/history_lane.rs) plot the readings that Settings chooses over the chosen span, advancing once per native frame.
[`full_band_panel.rs`](crates/plugin/src/full_band_panel.rs) lays out the open 260-pixel panel,
with the full-band sliders, peak meters, correlation meter, and history lane where the height fits them,
and the 36-pixel rail that keeps the chevron and live vertical peak meters while it is closed.
Opening the panel widens only a narrower window, and a host that refuses the resize keeps the rail.

## Analyzer transport and stream identity

[`monitoring.rs`](crates/dsp/src/monitoring.rs) separates sound controls from analysis configuration,
validated display preferences, availability, and lifecycle identities.
The audio queue holds 32768 copyable stereo frames with source-generation tokens.
A full queue drops display audio rather than blocking or changing output.

Pre selects untouched host input.
Post selects final output after gain, Delta, and Mono.
The producer captures its source token before choosing the samples and queues that same token.
Reset, preparation, tap changes, capture transitions, and monitoring invalidation advance generations.
Rate publication marks the source temporarily unstable, and the worker accepts only a stable rate/source snapshot.
No control thread resets FIFO indices or becomes a second consumer.

The worker examines at most one queue capacity per pass in 4096-frame chunks,
checking cancellation and source identity between chunks.
It retains a coherently published `DisplayConfiguration` with the source token.
A retained projection epoch changes for incompatible frequency-scale or palette edits,
including A-to-B-to-A transitions.
The worker and GPU recheck that epoch before accepting completed work, independently of stream generation publication.
Compatible Persistence, Contrast, stereo-position, Solid, and diagnostic edits retain the epoch and existing energy.
They apply at coherent worker boundaries without resetting FFT history, its clock, or the adaptive level reference.
Source discontinuities and incompatible projection changes discard old work and clear the appropriate history.
Completed batches carry generation and availability even when empty, allowing silent GPU clears.
Display overflow retains the newest bounded tail, with at most 65536 particles per publication/upload stage.

Audio preparation accepts actual rates from 1 through 2,822,400 Hz.
Analysis deliberately accepts only 8 through 768 kHz.
An unsupported rate reports analysis unavailable rather than silently exiting its worker or restricting audio.
The same worker recovers when the rate returns to its supported range.

The worker runs the shared [analyzer](../shared-rs/ARCHITECTURE.md#spatial-analysis) with its six-tier layout.
The analysis windows affect visualization response only, not audio latency.

## Particle projection and GPU rendering

[`particles.rs`](crates/dsp/src/particles.rs) projects observations without graphics dependencies.
Points below -90 dBFS, before the tilt, are dropped and do not move the reference, so noise never shows.
Displayed level receives a 3 dB/octave tilt around 1 kHz and maps into a 36 dB range below an adaptive reference.
The reference attacks immediately and releases at 12 dB per audio second, with a -80 dB floor.
Simultaneous tiers share one reference update, retaining each tier's latest peak between deadlines.
Release is independent of tier count, arrival order, input chunking, and UI refresh cadence.

Projection supplies normalized position, bin-spacing-derived spread, linear-light weighted color, size, and emphasis.
Frequency colors or phase-coherence colors share duration weighting and persistence compensation.
The editor selects logarithmic or Mel frequency projection, shared by particles, axes, and crossover interaction.
Content up to 24 dB below the display range becomes haze,
a share that crossfades from the particle cores over the bottom quarter of the range.
The sprite shader mixes its core with a coreless 3.5-pixel Gaussian by that share.
The palette is brightened partially towards an even Rec. 709 luminance, by a gain of up to 1.6,
so the red bass and blue highs keep their hues without looking much fainter.
Validated midpoint/edge level-difference preferences configure the stereo-position curve.

[`spectrogram.rs`](crates/plugin/src/spectrogram.rs) owns the analysis worker and its waiting particles,
and implements the `ParticleSource` trait of the shared [particle renderer](../shared-rs/ARCHITECTURE.md#particle-renderer).
The surrounding Iced controls and plot overlays use the same GPU renderer.

### Position profile

[`position_profile.rs`](crates/dsp/src/position_profile.rs)
averages the analyzed energy over stereo position in 128 bins, with the Persistence setting as its time constant.
Every tier averages its own frames, and the sum of the tiers is published after each worker pass.
Points below -90 dBFS do not count, as in the particle projection.
The profile covers a 36 dB range below its own peak and follows the generation of the stream.
It is off by default, and nothing is averaged while it is off.
[`position_profile.rs`](crates/plugin/src/position_profile.rs) of the plugin draws it in a strip beside the plot,
which fades out when audio stops arriving, and rebuilds its curve only when the shape changes.

## State and editor preferences

[`state.rs`](crates/plugin/src/state.rs) validates and serializes one detached JSON document,
which the [host adapters transport](../shared-rs/ARCHITECTURE.md#sounds-state-and-presets).
It holds these fields, and unknown fields are rejected:

- The version and the normalized sound parameters.
- The analysis tap, Pre or Post.
- [`DisplayPreferences`](crates/dsp/src/monitoring.rs) of the spectrogram, correlation smoothing, history, and frame rate.
- [`LayoutPreferences`](crates/plugin/src/editor_preferences.rs),
  which hold the band links, the shown panels and strips,
  compact bands, the band height, the hidden, stopped, or maximized spectrogram, and the meter range.
- The logical window size and the editor scale.
- The A/B comparison with the origins of its presets.

State and presets share the versions of the sound schema, currently 3.
Version 1 has 25 sound values, version 2 adds the three full-band controls, and version 3 Phase and Slope.
An older document loads with a neutral full band, linear phase, and 24 dB per octave,
also for the sounds of its comparison slots and preset origins.
The 30 sound values include Mono, Phase, and Slope but exclude the Solo, Delta, and Bypass audition settings.
Absent fields use fixed defaults rather than the current instance's choices.
Unsupported versions, malformed fields, invalid values, and impossible stream progress are rejected
before any live value changes.
Save and restore work before initialization, and a rejected restore returns an error.
State saved by clap-wrapper builds of the AU does not load.

State save/restore belongs off the audio thread and does not dispatch to or wait for the GUI.
Publication does not mutate convolution history.
Display preferences, layout preferences, and logical geometry use full immutable `ArcSwap` snapshots,
and their loads, replacement allocation, and retired-owner drops all stay off audio.
The records are individually coherent, not one aggregate transaction across every setting.
Restoring state affects subsequent views without synchronously resizing an open editor.
Unrelated new instances retain the fixed default size.
Live analyzer history, particles, GPU energy, correlation history, and Undo/Redo history are not serialized.
The independent state format does not imply C++ project migration.

Presets use the shared library in `esgrove/ImageControl RS/Presets`, not the C++ XML library.
Prototype presets and host state are not migrated,
including prototype files that happen to carry the same version number.
The theme is not part of a project. Every editor shares it through the shared preference file.

## Editor

[`editor.rs`](crates/plugin/src/editor.rs) holds the Iced program and implements `EditorProgram`.
Its parts are split by topic:

- [`editor_commands.rs`](crates/plugin/src/editor_commands.rs) carries out the messages of the editor,
  and [`editor_rules.rs`](crates/plugin/src/editor_rules.rs) holds the linked trims and the crossover order,
  which uses the same ordering helper as audio processing.
- [`editor_view.rs`](crates/plugin/src/editor_view.rs), [`editor_controls.rs`](crates/plugin/src/editor_controls.rs),
  and [`full_band_panel.rs`](crates/plugin/src/full_band_panel.rs) compose the controls,
  at the positions of [`layout.rs`](crates/plugin/src/layout.rs).
- [`editor_choices.rs`](crates/plugin/src/editor_choices.rs) describes every setting once, for Settings and the menus.
- [`editor_menus.rs`](crates/plugin/src/editor_menus.rs) builds the context menus.
- [`editor_refresh.rs`](crates/plugin/src/editor_refresh.rs) observes external changes at most 60 times per second
  and emits only changed values, active preset or gesture work, and diagnostics.
- The `plot_*.rs` files own the plot's geometry, input, guides, and band responses.

Local history, exact value entry, A/B, presets, themes,
and the keys follow the shared [editor parts](../shared-rs/ARCHITECTURE.md#editor-parts).

### Layout

Whole-pixel header allocation matches the C++ compression order and anchors monitoring and Output to the right.
The comparison/preset toolbar moves into available header space without changing its saved narrow-layout visibility choice.
All frequency ranges share the band-title row only when every measured heading fits, otherwise all use a second row.
Disclosure handles show and hide the toolbar, the correlation meters, the history lanes, the full-band panel,
and the full height of the bands, and the edge of the bands also drags to another height.
Settings and shortcut help appear as modal callouts without reallocating the plot or moving the parameter controls.
The complete background widget tree is excluded from focus operations and pointer, wheel, keyboard, and touch input
while one is open.

### Plot

[`plot_layout.rs`](crates/plugin/src/plot_layout.rs) places the spectrogram, its guides, the pointer mapping,
and the position profile, which takes 48 units at the right.
Maximizing the plot uses a two-unit panel inset with inside-axis labels,
without changing control visibility or window dimensions.
[`plot_overlay.rs`](crates/plugin/src/plot_overlay.rs) draws antialiased vector guides and the under-curve fills.
The curves are the [realized band responses](#realized-band-responses) of the current phase mode, slope, and crossovers.
[`plot_responses.rs`](crates/plugin/src/plot_responses.rs) caches them by those settings,
with tessellation retained for hover choices.
Plot interaction supports individual crossovers, proportional whole-band movement, modifier gain drags and wheel edits,
with linked source trims and fine adjustment.

### Editing

Slider and crossover double-clicks reset their controls.
Compact values open exact value entry through "Edit value" of the context menu, Enter on a focused control,
or a double-click on the value.
Expanded values and Output use text inputs beside the sliders.
Incoming automation never replaces a draft,
and unchanged drafts and typing reverted to its starting text never overwrite newer automation.
All parameters retain balanced host gestures, including linked source-trim gestures and interrupted teardown.
Custom chrome exposes retained Tab focus and keyboard activation, including divider arrow adjustment.
`claims_key` keeps the shortcuts of the editor, the keys of an open menu, and Escape of a callout.
Solo is claimed only while the pointer is over a band.
These input contracts do not establish native accessibility qualification.

### Context menus

The shared [context menus](../shared-rs/ARCHITECTURE.md#context-menus) open on sliders,
buttons, the spectrogram, the correlation meters,
the history lanes, the full-band panel, the peak meters, the toolbar, and the editor's background.
Every row sends the message of the control that it stands for.
The spectrogram's menu starts with the pressed crossover, with its reset and the host's items,
or with the pressed band, with Solo, Link, and its reset.
A state restore closes an open menu.

### Frame-rate diagnostics

The top-right FPS number counts successful spectrum command encoding over a half-second window.
It is neither GPU-completion timing nor physical presentation evidence.

## State and editor preferences

[`state.rs`](crates/plugin/src/state.rs) validates and serializes detached JSON independently of host transport.
[`vst3_adapter/state.rs`](../shared-rs/crates/framework/src/vst3_adapter/state.rs) provides VST3 stream transport,
with a four-byte little-endian payload length preceding at most 16 KiB.
CLAP streams use the same bounded codec.
The AU stores the same bytes under one key of the SDK's class-info dictionary.
Save and restore work before initialization, and a rejected restore returns an error.
State saved by clap-wrapper builds of this AU does not load.
Parameter and project-state persistence is at schema 2, which adds the full-band controls.
Schema-1 documents load with a neutral full band, including the sounds of their comparison slots and preset origins.
Its detached envelope uses `Snapshot` for normalized parameters,
`AnalysisTap` for Pre/Post, and `DisplayPreferences` directly, without duplicate mirrors or migration codecs.
It also stores A/B sounds and preset origins, complete layout preferences, and host-accepted logical window dimensions.
Layout includes Link, toolbar/correlation/history/full-band panel visibility,
compact bands, retained band height, spectrogram hiding,
the independent stop-analysis choice, and maximized plot geometry.
Maximizing uses the two-unit panel inset with inside-axis labels,
without changing control visibility or window dimensions.
Display includes persistence, contrast, palette, Mel/solid modes, stereo-position curve,
correlation numeric smoothing, history span and readings, and frame-rate visibility.
Absent current-schema fields use fixed defaults rather than the current instance's choices.
Unsupported schemas, malformed fields, invalid values, and impossible stream progress are rejected.
The complete detached document, including comparisons and origins, is validated before publishing live values.
Rejected restores leave parameters, preferences, geometry, comparisons, and restore identity unchanged.

State save/restore belongs off the audio thread and does not dispatch to or wait for the GUI.
Publication does not mutate convolution history and is not sample-atomic across concurrent parameter automation.
A restore is atomic per block: a sequence counter marks a block's parameter read that overlapped a restore,
and that block keeps its previous targets, so the next block applies the whole restored state.
Display preferences, layout preferences, and logical geometry use full immutable `ArcSwap` snapshots,
not read-mostly mutexes. Snapshot loads, replacement allocation, and retired-owner drops all stay off audio.
The records are individually coherent, not one aggregate transaction across every setting.
Component-owned geometry survives native view destruction and is captured without waiting for GUI work.
New views use that logical size for host negotiation and attachment, with explicit host dimensions taking precedence.
Rejected resize requests do not change it.
Restoring state affects subsequent views without synchronously resizing an open editor.
Unrelated new instances retain the fixed default size.
Live analyzer history, particles, GPU energy, correlation history, and Undo/Redo history are not serialized.
[`editing.rs`](../shared-rs/crates/framework/src/editing.rs) owns bounded chronological local history
and persistent A/B metadata behind a short non-audio mutex.
Host automation never enters history or takes that mutex.
The compound editing transaction mutex, worker join/condition-variable synchronization,
completed-batch handoff, and preset file locks remain justified off-audio ownership boundaries.
This is not a blanket replacement of mutexes with atomics.
Sound snapshots contain 30 controls, including Mono, Phase, and Slope
but excluding Solo, Delta, and Bypass audition settings.
The schema lists how many each version had, and an older sound gains the defaults of the later controls.
A/B selection, copy, and preset recall are local history commands,
and active-slot capture samples authoritative atomics.
Each preset origin stores identity, name, and the recalled sound baseline, not a filesystem path or accepted revision.
Successful sound restores advance a generation observed by open editors and clear transient history/library bindings.
Pending numeric drafts and gesture participants are cancelled, with generation checks after every reentrant host callback.
A continuing UI operation cannot overwrite a newer recall, including a restore invoked by `beginEdit` or `performEdit`.
The independent state format does not imply C++ project migration.

[`presets.rs`](../shared-rs/crates/framework/src/presets.rs) owns the independent,
bounded RS JSON preset codec and library.
Preset schema 2 stores the current logarithmic parameter mapping with the full-band controls,
and schema-1 presets load with a neutral full band.
Prototype presets and host state are outside this baseline and are not migrated,
including prototype files that happen to carry the same version number.
Rust formats share per-user application-data storage under `esgrove/ImageControl RS/Presets`, not the C++ XML library.
The modal callout supports loading, Save/Save As, rename, delete, refresh, reconnect, and absolute-path import/export.
Operations run off the UI/audio threads, and completion checks reject changed project or slot identities.
A load is also rejected after a local edit of the sound, which a revision of finished edits detects.
Host automation does not count, so automated parameters never block a load,
and a preset saved while they move is selected with the later values as modifications.
Mutations and export revalidate the accepted revision and exact original bytes under a fail-fast process/thread lock.
Writes use temporary files and atomic replacement, with no silent overwrite of stale selections.
Import creates a fresh local identity without recalling sound. Export writes accepted saved bytes, not current edits,
and refuses an existing destination.
Project origins grant no mutation permission.
Reconnect explicitly accepts a current library revision without recalling sound or replacing the project's baseline.
No preset files are read during host state restore.

[`editor.rs`](crates/plugin/src/editor.rs) composes ordinary controls
and observes external changes through [`editor_refresh.rs`](crates/plugin/src/editor_refresh.rs).
Ordinary polling emits application updates only for changed values, active preset/gesture work, or diagnostic windows.
The retained spectrogram drains completed analysis directly on native redraws,
and retained correlation widgets sample publications and advance history without rebuilding the control tree.
The worker wakes from the display cadence with bounded fallback draining when frames pause.
The pinned Iced/baseview integration forwards redraw requests to baseview's native frame source on both platforms.
Polling and resize request native frames rather than presenting through a competing timer.
On macOS, that source is the view-bound display link.
On Windows, the pinned baseview fork waits on `DwmFlush` in a per-window worker
and invalidates the editor child once per desktop composition,
so its `WM_PAINT` handler renders at the display refresh rate on the UI thread.
Baseview stops that worker before it destroys the child.
CI exercises dedicated spectrogram resource, invalidation, resize, and multi-widget contracts without timing samples.
Benchmark executables and Criterion targets may be compiled there, but all performance execution remains local.
Whole-pixel header allocation matches the C++ compression order and anchors monitoring and Output to the right.
The comparison/preset toolbar moves into available header space without changing its saved narrow-layout visibility choice.
All frequency ranges share the band-title row only when every measured heading fits, otherwise all use a second row.
Antialiased vector paths draw response guides, continuous under-curve fills, and control icons.
Response geometry is cached by plot bounds, scale, and crossovers, with tessellation retained for hover choices.
Hover disclosures, a separate controls margin, and compact band values preserve quiet interaction targets.
Settings appears as a modal callout without reallocating the plot or moving the parameter controls.
The complete background widget tree is excluded from focus operations and pointer, wheel, keyboard, and touch input
while it is open.
Ordinary Iced sliders synthesize their own release on window focus loss, clearing native drag capture before return.
Pre/Post and appearance settings are functional without creating host sound-parameter gestures.
Embedded Regular, SemiBold, Bold, and Mono faces provide deterministic typography with explicit Iced line metrics.
Band headings and value fields share consistent insets and alignment, and Solo artwork retains its larger click target.
Expanded values and Output use ordinary Iced text inputs beside sliders.
Compact values open an exact-value overlay through right-click, Enter on a focused control, or value double-click.
Slider and crossover double-clicks reset their controls.
Plot interaction supports individual crossovers, proportional whole-band movement, modifier gain drags and wheel edits,
with linked source trims and fine adjustment.
Shortcut help documents Undo/Redo, bypass/Delta, hover Solo, and navigation.
Custom chrome exposes retained Tab focus and keyboard activation, including divider arrow adjustment.
Keys that a widget captures or that `claims_key` claims as editor shortcuts stay in the editor,
and the window reports every other key as ignored so that baseview passes it to the host.
These input contracts do not establish native accessibility qualification.
Drafts remain local during typing and incoming automation. Enter commits one balanced host gesture, Escape cancels,
and focus loss commits valid text or discards invalid text.
Unchanged drafts and typing reverted to its starting text never overwrite newer automation.
The editor rechecks binding lifetime after reentrant host callbacks before publishing any parameter changes.
Units, muted gain, and centered pan use the registry domains without admitting non-finite parameter values.
All parameters retain balanced host gestures, including linked source-trim gestures and interrupted teardown.
Undo/Redo, A/B selection/copy, and preset commands use the shared non-audio editing service.
Display settings expose analysis hiding/stopping, frame-rate diagnostics, and modal shortcut help.
The top-right FPS number counts successful spectrum command encoding over a half-second window.
It is neither GPU-completion timing nor physical presentation evidence.

## Verification and limits

The test suites exercise the production DSP, plugin adapters, editor, state codec, and GPU resource contracts.
Passing bounded tests do not establish arbitrary host compatibility, physical audio deadlines, or display cadence.

The DSP tests use analytical signals, direct convolution, explicit Hann/derivative DFT expectations,
calibrated stereo cases, exact delayed-neutral bits, and monitoring-on/off PCM comparisons.
They cover independent tier deadlines, low-bass separation, reassignment, coherent level release,
queue overflow, stale generations, unsupported-rate recovery, and bounded shutdown under producer pressure.

Plugin tests exercise actual in-process and packaged VST3 interfaces,
transactional state validation, stable metadata, automation, native UI events, and editor close/reopen.
The separate C++ `ImageControlParity` host loads both packaged plugins with explicit plain-unit mappings,
seeded signals, analytical expectations, and full latency/tail drains.
Its complete matrix renders four sample rates from 44.1 to 192 kHz,
every bus layout, and fixed and irregular host blocks,
and `--quick` a smaller part of it.
It selects its scenarios by the loaded plugins, so it also compares MS Control and MS Control RS.
`--baseline` compares a build with an earlier one, and `--self` with itself. Both must be bit-identical.
Absolute limits are `1e-5` FS peak residual and `1e-6` FS RMS, while exact neutral and null contracts stay exact.
Recover compares the shared 0–200% domain, including the 200% endpoint and automation ramps.
An opt-in Rust integration tier and `parity.sh` require complete counterpart selection
and preserve per-case JSON reports.
Criterion and hyperfine benchmarks are available for local measurement only.
They measure preallocated DSP, packaged processing, and GPU work separately from functional validation.
Neither submission timing nor completed offscreen work establishes physical presentation cadence.

Native GPU tests execute real particle, fade, bloom, generation-clear, and resize passes with independent histories.
They establish resource and pass contracts, not screenshot or pixel-golden equivalence.

`./test.sh --miri` covers the parameter and controller contracts and one bounded DSP case,
not full native FIR or GPU execution.
The admission and adapter contracts are tests of the shared framework crate,
which [its own commands](../shared-rs/README.md) run.
`./rtsan.sh` separates positive detector controls from required-clean packaged callbacks,
including cold automation, reset, concurrent state restore, and two-editor lifecycle with live monitoring.
On macOS, the lifecycle case also clicks the Pre and Post header buttons through AppKit,
except under `CI`, where the desktop session makes fixed-position synthetic clicks unreliable.
The license audit checks the resolved dependency graph with cargo-deny.
Build-tree pluginval and clap-validator checks validate the exact packaged VST3 and CLAP.
Windows package and parity checks do not establish broad native GUI or playback qualification.

CI builds and tests Debug and Release packages on macOS and Windows,
validates VST3 with pinned pluginval strictness 10 and CLAP with pinned clap-validator,
exercises CLAP host scenarios, runs packaged parity, Miri, RealtimeSanitizer, and cargo-deny,
and checks native CLAP and AU editors on macOS.
Strict AU validation also runs on macOS.
CI runs no benchmarks.

Windows keyboard/text/focus coverage, genuine mixed-DPI transitions,
and application GUI/playback qualification remain open.
Other gates include complete AU host qualification, native accessibility, upstream widget-cache cleanup,
device-loss handling, and arbitrary module-unload safety.
The [evaluation](docs/rust-evaluation.md) summarizes the current stack, platform status, and verification scope.

### Saved format contracts

The `fuzzing` feature exports the shared [fuzz contracts](../shared-rs/ARCHITECTURE.md#fuzz-contracts) for this plugin's state and presets.
[`fuzz_contracts.rs`](crates/plugin/tests/fuzz_contracts.rs) runs them on every platform
over the committed documents of each version in [`tests/documents`](crates/plugin/tests/documents),
the malformed seeds of the fuzz corpus, and mutations of both.
The `image_control_documents` target of [`rust/fuzz.sh`](../../rust/fuzz.sh) fuzzes the same contracts with libFuzzer.

### Editor pictures

An ignored test writes PNGs of the editor's main layouts, Settings, shortcut help, and menus in both themes.
It needs a GPU, and `EDITOR_SNAPSHOTS` names a directory outside the repository, with an absolute path:

```shell
EDITOR_SNAPSHOTS=<directory> cargo test -p image-control-plugin-rs --lib editor::snapshots -- --ignored
```

Add a scene to [`editor_snapshots.rs`](crates/plugin/src/editor_snapshots.rs) when a new layout needs a picture.

### Latency reports

The shared [latency reports](../shared-rs/ARCHITECTURE.md#latency-reports) and
[host parameter menus](../shared-rs/ARCHITECTURE.md#host-parameter-menus) apply unchanged.
A preparation returns the linear-phase lengths, which apply while the Phase parameter is Linear.
Minimum phase has neither a latency nor a tail, so a change of Phase makes every format report its latency again.

### Native AU component

The macOS AU is an `ausdk::AUEffectBase` subclass in [`au/src/ImageControlAU.mm`](au/src/ImageControlAU.mm),
built on Apple's [AudioUnitSDK](https://github.com/apple/AudioUnitSDK) 1.4.0.
The SDK owns Audio Unit dispatch, stream formats, and the class-info container.
Parameters, state, processing, and the editor stay in Rust
behind the [callback table](../shared-rs/crates/framework/src/au_adapter/mod.rs).
The table's first words carry a magic number, a version, and its size, and the component checks them before creating an instance.
The AU identity `aufx / Egir / Esgr` is distinct from C++ `aufx / Egic / Esgr`,
and the bundle exports only its factory.

- **Locking:** the component never installs an SDK mutex, so no entry point waits on another.
  Render, reset, and lifecycle calls use the same single-attempt admission as VST3 and CLAP.
  A contended or panicking slice outputs silence,
  and a contended reset or offline switch returns an error instead of waiting.
- **Offline rendering:** `kAudioUnitProperty_OfflineRender` switches the Rust DSP to synchronous kernel design,
  so offline bounces with crossover changes do not depend on the block size.
- **Parameters:** the 36 shared parameters keep their ids and plain-unit ranges.
  `ScheduleParameter` keeps the newest event per parameter in fixed slots instead of the SDK's growing vector,
  and `Render` processes each slice in one Rust call instead of the SDK's per-event slices.
  The host's bypass property sets the latency-preserving Bypass parameter.
- **Buffers:** processing is out of place, because pulled input buffers may belong to the host.
  The SDK refuses a slice above the maximum frame count before the component renders.
- **Editor:** the Cocoa view factory and its container view have build-unique class names,
  because libobjc keeps one class per name in a host process.
  The container reaches its component only through an editor token, which stops resolving when the component is destroyed.
  Editor gestures and values reach the host through `AUEventListenerNotify` and `AUParameterSet` on the main thread.
  A grip resize sets the container's frame, which hosts follow.

[`au/tests/audit_upstream.py`](au/tests/audit_upstream.py) checks the pinned SDK paths that these overrides rely on.
[`au/tests/AUHost.mm`](au/tests/AUHost.mm) loads the exact build-tree component and checks metadata, neutral output,
state before initialization, rejected states, offline determinism, contention, slice limits, scheduled bursts,
and editor lifetime.
`./rtsan.sh --format au` requires clean cold automation, reset, state interaction, and scheduled-burst callbacks.
None of these establishes audio deadline guarantees or complete AU host qualification.
