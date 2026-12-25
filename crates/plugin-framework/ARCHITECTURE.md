# Shared crates architecture

Three library crates hold the code that the Rust audio plugins share.
[ImageControl RS](../image-control/ARCHITECTURE.md) and MS Control RS, in `crates/ms-control/`, build on them.
The shared code is written once for both plugins,
and everything that differs comes from the plugin through static descriptions and traits.

## Crates and boundaries

- [`plugin-shared-dsp`](../plugin-dsp/src/lib.rs) processes and analyzes audio.
  It knows no plugin parameters, state, plugin format, or GUI framework.
- [`plugin-shared-framework`](src/lib.rs) holds parameters, saved sounds, A/B and local history,
  presets, the plugin instance, and the VST3, CLAP, and Audio Unit adapters.
  It depends on no GUI framework and on no particular processor.
  From the signal processing crate it uses only the denormal guard.
- [`plugin-shared-ui`](../plugin-ui/src/lib.rs) embeds an Iced program in the host's window
  and holds the controls, menus, meters, themes, and the particle renderer.
  It builds on the framework crate, and nothing in it runs on the audio thread.

The framework crate selects its parts through features:

- `clap` and `au` add the CLAP adapter and the callback table of the native Audio Unit component.
  The VST3 adapter is always present.
- `editor` adds the native editor views, still without a GUI framework.
- `fuzzing` adds the [contracts of the saved formats](#fuzz-contracts).
- `test-support` adds host bindings without a native window for the editor tests of the plugins.

The crates never import AudioBatch's application core, playback engine, GUI, or storage.

## How a plugin plugs in

A plugin consists of a parameter table, a processor, a state document, and an editor program.
It connects them to the shared code in four places:

1. A static [`SoundSchema`](src/schema.rs) lists the [`ParameterSpec`](src/parameter.rs) of every parameter,
   where the position is the stable id.
   It also names the audition parameters that never enter a sound, the number of sound values of each version,
   and the identity of the preset library.
2. A marker type implements [`PluginDescription`](src/description.rs).
   It gives the [`PluginIdentity`](src/description.rs), the bus layouts, the editor sizes,
   and the bypass parameter.
   Its functions create the instance's parts, prepare and run the processor, and save and restore the state document.
3. The same type implements [`EditorProgram`](../plugin-ui/src/bridge/mod.rs)
   and names `plugin_shared_ui::Editor<Self>` as its editor.
   `create_program` receives a `ProgramContext` with the parameters, the shared monitoring, the geometry,
   the host binding, and the list of work to run when the window closes.
4. The library exports the format symbols: the VST3 factory of `vst3_adapter`, and the `export_clap!`
   and `export_audio_unit!` macros.

[`plugin.rs`](../image-control/src/plugin.rs) of ImageControl RS is a complete example,
and [`test_plugin.rs`](src/test_plugin.rs) a small one that the adapter tests use.

Ids, names, class ids, and the sound lengths of released versions are persistence contracts.
A new parameter is appended, and a new sound version appends its length to the schema.
[`NormalizedValues`](src/values.rs) holds at most 64 parameters without allocating.

## Ownership and execution

### Instance and admission

[`Instance`](src/runtime.rs) owns the parameters, the plugin's shared monitoring state,
the editor geometry, the exclusively admitted processor, and the reported latency and tail.
Every host adapter works on one instance and shares its preparation and block core.
Stopped preparation publishes the saved targets and allocates processing state before callbacks begin.
[`ParameterStore`](src/store.rs) keeps every parameter in its own atomic,
and the audio owner publishes the values to the processor at the start of a block.

[`AudioState`](src/audio.rs) owns `AtomicRefCell<SyncWrapper<Processor>>`.
The external crates' safe APIs admit exclusive access through one CAS in `try_borrow_mut`,
without a custom `UnsafeCell` or `unsafe Sync` implementation.
An overlapping lifecycle or processing call is rejected rather than waiting.
A rejected processing block writes silence and reports it through VST3 silence flags or the CLAP constant mask,
so hosts never play stale or unwritten buffers.
The block core and the VST3 state callbacks contain Rust panics instead of unwinding into the host.
A panicking block outputs silence and poisons the instance, which outputs silence until the next successful preparation.
The borrow guard releases admission on normal returns and Rust unwinding, with no heap work or final-owner destruction.
The block core and kernel design hold a [`DenormalGuard`](../plugin-dsp/src/denormal.rs),
which flushes subnormal values to zero through FPCR on Apple Silicon and MXCSR on x86-64.
Offline and background kernel designs therefore use the same floating-point mode.
Raw sample-buffer access stays at the ABI boundary and supports legal in-place bus and channel-array aliasing.

The host serializes preparation and destruction against processing.
Preparation allocates every kernel, plan, history, scratch buffer, and queue before realtime callbacks begin.
The audio thread never acquires editor or host-handler locks,
performs GPU work, signals the GUI, logs, or destroys retired kernels.

### Threads

- **Audio thread:** processes blocks, publishes meter readings into atomics, and pushes analysis samples into a queue.
  It never waits for any other thread.
- **Host interface thread:** creates and closes editors, runs Iced updates and draws, and calls the host's handlers.
- **Kernel design worker:** one per linear-phase bank, which designs crossover kernels.
- **Analysis worker:** owned by the plugin's open editor, and the only consumer of its sample queue.
- **Iced executor:** one cancellable [executor](../plugin-ui/src/executor.rs) per open editor.
  There is no process-global executor.
- **Preset worker:** one operation at a time, admitted and joined through
  [`EditorShutdown`](src/binding.rs) with detached request and completion values.

An editor registers its analysis worker through `CloseActions`, and preset work through its host binding.
Native close joins all of them independently of the Iced program state,
so removal works even while an Iced update still borrows that state.

### Native editor lifetime

[`bridge/mod.rs`](../plugin-ui/src/bridge/mod.rs) attaches a baseview child to the host-owned `NSView` or `HWND`.
It does not create an unrelated standalone application window or replace the host's event loop.
Ordinary parameter gestures call the retained host handler only on the UI thread,
with handler locks released before invoking host code, including COM reference-count methods.
Handler slots retain an `Arc` around the COM reference, so cloning under the lock cannot reenter a host `AddRef`.
UI-only `IComponentHandler2::setDirty` notifications cover persistent non-sound choices and accepted size changes
without inventing sound-parameter gestures.

[`vst3_adapter/view_deferred.rs`](src/vst3_adapter/view_deferred.rs)
coalesces host geometry changes.
Cancellable native UI work applies them outside active Iced update borrows.
Native child ownership remains valid through reentrant operations.
Closing balances host gestures, detaches the child, cancels pending geometry, and joins owned workers.
It also stops the audio thread's metering and analysis copies for the editor,
and so does an attachment that fails after its program booted, when the GPU or the native child is unavailable.
The embedded bottom-right grip sends constrained logical dimensions through the editor binding to `IPlugFrame::resizeView`.
The host's `onSize` acknowledgement is authoritative, so rejected requests do not optimistically resize the child.
macOS host dimensions remain points, while Windows dimensions convert once between logical units and physical pixels.
Windows attachment resolves remembered logical size against the live parent's DPI before creating the child.
Explicit physical host sizes are preserved without another DPI multiplication.

The pinned Iced bridge defers nested runtime polling while retaining queued events and active native dispatch storage.
Windows VST3 removal synchronously retires its child and workers during host callbacks.
The CLAP editor reports edits through a bounded queue that keeps one value slot and one end slot per open gesture.
When the queue is full, each parameter's newest value waits in a fixed slot.
It reaches the host after the queue drains, or just before its gesture end, so a burst never drops the final value.
The view's safe `UiOwner<T>(Option<T>)` uses ordinary automatic drops rather than unsafe `ManuallyDrop` cleanup.
Invalid off-thread final release, or final release whose native retirement fails, deliberately forgets retained UI resources.
Valid owner-thread final release after callback removal drops the UI owners when the callback unwinds.
This is leak containment, not module-unload qualification.
Complete upstream widget-cache reclamation and arbitrary module unloading remain separate production gates.

### Editor size and scale

[`EditorGeometry`](src/geometry.rs) keeps the content size that the host last accepted,
in logical units at a scale of 100 percent, and the editor scale of the instance.
The scale is 100, 125, 150, or 200 percent and multiplies the native window on top of the display scale,
so changing it asks the host for another window and keeps the saved content size.
When the host declines, the earlier scale returns.
`EditorSizes` holds the default size of a plugin and the limits of every size that a host or the grip may choose.
The records use atomics and immutable snapshots, so state callbacks never wait for a window.

### Native frames and refresh

Meters, plots, and the particle picture draw on native frames,
and the bridge forwards redraw requests to baseview's native frame source on both platforms.
On macOS, that source is the view-bound display link.
On Windows, the pinned baseview fork waits on `DwmFlush` in a per-window worker
and invalidates the editor child once per desktop composition,
so its `WM_PAINT` handler renders at the display refresh rate on the UI thread.
Baseview stops that worker before it destroys the child.

Controls follow the host through polling instead.
[`refresh.rs`](../plugin-ui/src/refresh.rs) looks for changes at most 60 times per second
and sends a message only when the observed state changed or the editor waits for work of its own.
The same poll rereads the shared theme about once per second.

## Signal processing

### Linear-phase crossover bank

[`crossover.rs`](../plugin-dsp/src/crossover.rs) orders crossovers with at least one-third-octave spacing.
It designs frequency-sampled, Blackman-Harris-windowed lowpasses with a transition of one octave,
and antisymmetric quadrature kernels with the same delay.
[`linear_bank.rs`](../plugin-dsp/src/linear_bank.rs) owns the shared input history
and computes only the outputs that a partition of 256 samples needs.
Recovery uses quadrature Mid as well as quadrature Side.
After splitting, [`channels.rs`](../plugin-dsp/src/channels.rs)
applies the same swap and polarity weights to both pairs.
A single polarity inversion exchanges the roles of Mid and Side, up to sign.
A plugin forms its bands as differences of the lowpasses, which sum to the delayed input.
[`convolver.rs`](../plugin-dsp/src/convolver.rs) uses 512-point RealFFT transforms with caller-owned scratch.

The half-length is 4096 samples through 48 kHz and doubles above that rate with sample-rate doublings.
The latency is the half-length plus one partition, and the tail is the half-length.

A [kernel design worker](../plugin-dsp/src/kernel_worker.rs) designs replacements while the host plays.
It parks until the processing thread unparks it with a crossover request, a retirement, or a freed ready slot,
and returns complete ordinary and quadrature kernel sets. `Thread::unpark` neither allocates nor locks.
A 250 ms park timeout only bounds a missed wake-up.
Bounded ready and retirement queues transfer ownership without callback-side destruction.
Backpressure delays a replacement rather than dropping allocated kernels on the processing thread.
A new kernel set crossfades over one partition, using the same warm input spectra.
Explicit offline mode designs synchronously for scheduling-independent output.
That exception may allocate and lock, and must not be selected for realtime callbacks.
Stopped destruction joins the worker.

### Minimum-phase crossovers

[`linkwitz_riley.rs`](../plugin-dsp/src/linkwitz_riley.rs)
splits a signal with Linkwitz-Riley crossovers of 24 or 48 dB per octave.
Every band below a crossover also passes the allpass of that crossover,
so the bands of any split sum to one allpass cascade with a flat magnitude.
The state variable filters stay stable while their coefficients glide.
[`quadrature_allpass.rs`](../plugin-dsp/src/quadrature_allpass.rs)
is a pair of parallel IIR paths whose outputs differ in phase by 90 degrees within one degree,
from 20 Hz to 20 kHz or 0.45 of the sample rate.
Side recovery uses it where the linear-phase bank uses its quadrature kernels.
Both work per sample in double precision, without latency, allocation, or locks.

[`phase_switch.rs`](../plugin-dsp/src/phase_switch.rs) changes the phase mode and the slope.
The two paths are not time-aligned, so the output fades out over 10 ms, the plugin switches its path while it is silent,
and the input of the new path fades in over the same time.
The slope is unused in linear-phase mode, so a change there needs no fade.

### Ramps, moments, and denormals

[`ramp.rs`](../plugin-dsp/src/ramp.rs) glides controls linearly over 20 ms, from an offset within the block.
[`moments.rs`](../plugin-dsp/src/moments.rs) maintains double-precision exponentially weighted means,
second moments, and cross moments of any number of stereo signals with a 150 ms time constant.
They give the centered correlation and the measured width, the Side to Mid RMS ratio.
Insufficient power gives an unavailable NaN reading, not zero, and Side alone an infinite width.

### Spatial analysis

[`sample_queue.rs`](../plugin-dsp/src/sample_queue.rs) carries 32768 stereo frames from the callback to one worker.
Each frame carries the generation of its stream, and a full queue drops frames instead of blocking.
[`analyzer.rs`](../plugin-dsp/src/analyzer.rs) owns independent tier plans and scratch,
a common stereo history ring, and an audio-frame clock.
Named `TierLayout` records define base-rate window lengths, hop lengths, and reported frequency ranges.
The multi-resolution layout has six tiers through 48 kHz:

- 32768 samples with a 2048-sample hop below 80 Hz.
- 16384 samples with a 1024-sample hop from 80 to 160 Hz.
- 8192 samples with a 512-sample hop from 160 to 320 Hz.
- 4096 samples with a 512-sample hop from 320 to 640 Hz.
- 2048 samples with a 512-sample hop from 640 Hz to 4 kHz.
- 1024 samples with a 512-sample hop above 4 kHz.

The single-tier layout is one 8192-sample window with a 1024-sample hop over all frequencies,
for a plugin that needs a lighter picture.

Windows and hops scale by powers of two above 48 kHz.
Reported points stay within 20 Hz through 20 kHz and available bins below Nyquist.
Analysis starts at each tier's first hop using zero-filled preceding history.
Input spans stop at exact shared deadlines, making observations independent of host block and worker chunk sizes.
Non-finite channel samples become silence independently without restarting the clock.

The shared [analysis response timing](../../cpp/image-control/ARCHITECTURE.md#analysis-response-timing)
and [per-tier timing table](../../cpp/image-control/ARCHITECTURE.md#multi-resolution-spatial-analysis)
also apply to this analyzer.
At 48 kHz the lowest tier updates every 42.7 ms but spans 682.7 ms of Hann-weighted history,
with approximately 341.3 ms of window-center lag.
Bass therefore builds more slowly despite frames starting after the first hop, not after a full window.
Worker delivery, redraw scheduling, and display persistence affect visible timing separately from analysis.

One complex FFT packs Left and Right into real and imaginary components.
Its transform length is twice the window length, adding interpolation rather than true frequency resolution.
Conjugate symmetry separates channels.
Three-tap spectral Hann and derivative filters provide local power and bounded instantaneous-frequency reassignment.
A full-scale interior sine in one channel has calibrated power one.

Neighboring powers and cross powers over one-thirty-second octave determine stereo position and coherence.
The default position curve places a 12 dB level difference halfway from center to edge
and a 32 dB difference at 99% of that distance.
Spectral coherence distinguishes equal-level in-phase and opposite-phase content, which both remain centered by level.
It is not the centered time-domain estimator used by the correlation meters.

Each callback delivers reusable points plus tier identity, hop duration, absolute audio endpoint,
and a flag identifying the last tier due at that endpoint.
Analysis accepts rates from 8 through 768 kHz.

## Sounds, state, and presets

A sound is every parameter except the audition ones, in id order.
[`SoundSchema`](src/schema.rs)
completes a sound of an older version with the defaults of the parameters that later versions added,
and rejects unknown versions, lengths that no version had, and values outside zero through one.
Each plugin owns its JSON state document and validates all of it before it publishes any part.
A rejected document changes nothing.
The adapters transport at most 16 KiB of it.
[`vst3_adapter/state.rs`](src/vst3_adapter/state.rs) adds a four-byte little-endian length,
CLAP streams carry the same bytes, and the Audio Unit stores them under one key of its class-info dictionary.

A restore is atomic per block: a sequence counter marks a block's parameter read that overlapped a restore,
and that block keeps its previous targets, so the next block applies the whole restored state.
Restores advance a generation that open editors observe,
so pending drafts, gestures, and preset results of the earlier project never overwrite the recalled sound.

[`editing.rs`](src/editing.rs) owns bounded chronological local history
and the A/B comparison behind a short non-audio mutex.
Host automation never enters history or takes that mutex.
History is never saved, while the comparison and the origins of its presets are part of the state document.
An origin stores the identity, name, and recalled sound of a preset, and gives no permission to change its file.

[`presets.rs`](src/presets.rs)
stores one JSON file per preset under `esgrove/<plugin folder>/Presets` in the user's application data,
shared by every format of a plugin and separate from the library of its C++ version.
A file names its plugin, so the library rejects the presets of other plugins.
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

[`theme_preference.rs`](../plugin-ui/src/theme_preference.rs)
reads and writes `esgrove/PluginPreferences.txt` in the same place,
one `theme=` line that the C++ and Rust versions of both plugins share.
A choice applies to every editor of the process at once and reaches other processes with their next poll.
A missing, malformed, or oversized file selects the dark theme.
When the file cannot be written, the chosen theme stays for the process.
[`theme_file.rs`](src/theme_file.rs) owns the text format, without a GUI dependency.

[`user_guide.rs`](../plugin-ui/src/user_guide.rs) opens the user guide.
Each plugin embeds the page of `docs/user-guide/html/` that its C++ version embeds too.
A click writes it to the temporary directory and opens it in the default browser,
and Settings shows the path when that fails.

## Host adapters

The VST3 adapter implements its interfaces on one COM object, and the CLAP adapter uses Clack.
Both take the offset of each parameter's last event in a block, so its ramp starts at that sample.
The [Audio Unit table](src/au_adapter/mod.rs) is a versioned C interface
that a native AudioUnitSDK component calls.
Its first words carry a magic number, a version, and its size, and every entry point contains Rust panics.
The C++ header of a component mirrors the layout, so a change of it needs a new version on both sides.

### Latency reports

[`vst3_adapter/notifications.rs`](src/vst3_adapter/notifications.rs)
coalesces VST3 latency changes and reports them through `restartComponent(kLatencyChanged)`.
Delivery retains pending work without a handler, releases all plugin locks and processing admission
before calling the host, and bounds reentrant follow-up delivery.

The latency depends on the last preparation and on the current parameters.
[`timing.rs`](src/timing.rs)
derives it on every query through `PluginDescription::current_processing`,
so no stored report can become stale.
A preparation returns its longest lengths, and a plugin whose parameters shorten them reports the shorter ones there,
as both plugins do in minimum-phase mode.
A change on the interface thread reaches the host at once.
A change on any other thread, such as automation on the audio thread or a preparation on a worker,
only sets an atomic flag there and is delivered on the main thread. None of this needs an open editor.

- **VST3:** the flag is delivered by the next interface call or by a 50 ms timer
  that runs on the interface thread while the host's component handler is installed.
- **CLAP:** the latency may change only during activation,
  so the plugin keeps the announced value and requests a restart.
  Other threads request the host's main-thread callback, which requests the restart.
- **AU:** the component compares the current latency with its last report
  and notifies the Latency and TailTime properties when they differ.
  A 50 ms timer on the main run loop finds the changes of other threads.

### Host parameter menus

[`EditorBinding`](src/binding.rs) offers an editor the host's own menu items for a parameter,
such as its automation and controller commands.
`host_menu` lists them as plain [`HostMenuItem`](src/host_menu.rs) rows with labels,
check marks, disabled rows, headings, separators, and submenus,
so the editor draws them in its own menu and needs no popup of the host.
`invoke_host_menu` performs one of them, and `dismiss_host_menu` releases the menu without a choice.
An action belongs to the menu that listed it and does nothing after that menu ended.

- **VST3:** the items come from `IComponentHandler3::createContextMenu`,
  and a command goes to the `IContextMenuTarget` of its item.
- **CLAP:** the items come from the host's context menu extension, which also performs the actions.
- **AU:** Audio Unit version 2 has no such interface, so no items are available.

## Editor parts

### Sound editing and settings

[`sound_editor`](../plugin-ui/src/sound_editor/mod.rs) turns the messages of the controls into balanced host gestures.
It also owns exact value entry, Undo and Redo, the A/B comparison, and the preset callout.
It holds no copy of a parameter value, so host automation and recalls stay authoritative.
The plugin supplies `EditRules`, such as the spacing of crossovers or a linked trim that follows another.
Drafts remain local during typing. Enter and focus loss commit valid text as one gesture, and Escape cancels.
The editor checks the restore generation and the binding again after every host callback,
because each one can restore a project or close the editor.

[`setting.rs`](../plugin-ui/src/setting.rs) describes a setting as a `SettingChoice` or `SettingToggle`,
where every option carries the message that selects it.
Settings and the context menus show the same descriptors, so an option does the same in both.
[`interface.rs`](../plugin-ui/src/interface.rs) describes the ones that every plugin offers:
the theme, the editor scale, and both ends of the peak meter range.

### Context menus

A [`MenuArea`](../plugin-ui/src/menu/area.rs) around an element asks for its menu on a right click,
a Ctrl-click on macOS, or Shift+F10 and the Windows menu key while the focus is inside the area.
A focused text field keeps those keys.
The editor answers with a [`ContextMenu`](../plugin-ui/src/menu/mod.rs) of its rows,
which the [overlay](../plugin-ui/src/menu/overlay.rs) draws above the whole editor.
[`sections.rs`](../plugin-ui/src/menu/sections.rs) holds the rows that several elements share.
A slider offers its reset and "Edit value", a button its reset, the peak meters their held peak and range,
and every menu ends with the theme, the editor scale, and the ways to Settings and the user guide.
Items of the host follow the parameter's own rows.

### Keys

`EditorProgram::claims_key` decides which key presses the editor keeps,
from a [`ShortcutState`](../plugin-ui/src/keys.rs) that the program publishes after each update.
Keys that a widget captures also stay in the editor.
The window reports every other key as ignored, so baseview passes it to the host.
An open context menu takes only the keys that it uses.

### Themes

[`theme.rs`](../plugin-ui/src/theme.rs) holds the `DARK` and `LIGHT` palettes, the widget styles,
and the embedded Roboto faces.
Every style resolves its colors from the Iced theme it is drawn with, so an editor changes theme at once.
Particle plots use the `PLOT` palette and stay dark in every theme, because particles add light to a dark plot.
Labels beside a plot follow the theme.

### Meters and histories

The [meters](../plugin-ui/src/meters/mod.rs) sample atomic publications on native frames without editor messages.
The correlation meter adds a display-only trend, recent extrema, and a fading range field.
It expires a reading that the audio thread has not refreshed, after at least 250 ms.
The peak bar rises instantly and falls at 24 dB per second, the marker holds for one second
and then falls at 12 dB per second, and the held-peak readout lasts until it is reset.
[`MeterRange`](src/meter_range.rs) sets the ends of the peak meters in 6 dB steps,
from -60 to -24 dBFS at the bottom and from -24 to +12 dBFS at the top, at least 12 dB apart.
[`history.rs`](../plugin-ui/src/history.rs)
keeps any fixed number of readings in 50 ms buckets of minimum, maximum, and last values,
bounded to the longest selectable span of 60 seconds.

### Particle renderer

The [renderer](../plugin-ui/src/particles/mod.rs) owns the Iced shader widget and one GPU history per source.
A plugin implements [`ParticleSource`](../plugin-ui/src/particles/source.rs) for whatever produces its particles.
A source supplies its identity, stream generation, immutable configuration, look, and particles,
and receives a hook on every native redraw and after every encoded frame.
Its `ParticleStyle` sets the solid layer levels, corner radius, and plot background as pipeline constants.
[`particles.wgsl`](../plugin-ui/src/particles/particles.wgsl) implements the rendering passes:

1. Clear accumulation and bloom when the stream generation changes or the configuration is incompatible,
   including empty batches.
2. On ordinary resize, resample the previous current accumulation into the replacement GPU target.
3. Fade retained linear energy exponentially using elapsed display time and the selected persistence.
4. Add instanced Gaussian cores and halos with spacing-aware horizontal spread and weighted energy.
5. Downsample through five reduced-resolution glow levels with a normalized 13-tap filter.
   Copy the actual quarter-size field before additive glow upsampling for solid density contours.
6. Tent-upsample glow additively and composite tone-mapped energy with the rounded plot background.
   Solid mode uses bicubic reconstruction of that preserved field for layered contours,
   with separate glow and sharp highlights rather than thresholding the accumulated bloom.
   A style can bound the field by the energy right around each pixel, as MS Control does,
   so a dense line stays as thin as its particles.

Accumulation uses half-float textures and ping-pong targets.
Zero-sized or invalid layouts allocate no history, and target dimensions are bounded by device limits and 4096 pixels.
A device that refuses a history, such as when it is out of memory, leaves the plot empty and the editor running.
The widget releases its old history and allocates again once its physical size changes.
Each source has its own stable identity, and its history is released with the last clone of the source.
A paused source keeps its picture without fading and requests no further redraws. The spectrogram always runs.
Generation is checked again at rendering so a tap or reset change after upload cannot inject old observations.
Normal rendering neither reads pixels back nor waits synchronously for GPU completion.
Complete renderer/device-loss fallback is not implemented.
The pinned `iced_baseview` shell owns the compositor, surface, and presentation-error handling.
`iced_wgpu::window::Compositor` owns the device through its engine and translates surface acquisition errors.
The shell reconfigures an outdated surface and recreates a lost surface, but this is not device recreation.
Its out-of-memory branch panics.
The shared `ParticlePipeline` cannot intercept that branch or qualify recovery at the upstream owner.
The existing surface branches remain unqualified by injected Windows faults.

## Verification

The crates have their own unit and property tests, which need no installed plugin or audio device.
The adapter tests run against the small test plugin, so most of them are also cheap enough for Miri.
The CLAP adapter needs `-Zmiri-tree-borrows` there, because Clack does not satisfy the stacked borrows model.
`cargo xtask miri-plugins-rust` runs them.
The plugins test the same code again through their own hosts and packaged bundles.

### Fuzz contracts

[`fuzzing.rs`](src/fuzzing.rs) states what holds for any input.
A rejected state changes nothing,
and an accepted one saves to a document that another instance restores and saves to the same bytes.
An accepted preset encodes to a document that reads the same, and a written theme reads back in front of any other text.
The targets `image_control_documents`, `ms_control_documents`, and `theme_preference` in
[`fuzz`](../../fuzz/Cargo.toml) call them.
The last one replays the seed corpus of the C++ `ThemePreferenceFuzzer`.
A plugin runs the same contracts on its committed documents and on mutations of them in an ordinary test,
because cargo-fuzz does not run on Windows.

### Editor pictures

[`snapshot.rs`](../plugin-ui/src/snapshot.rs) draws a view offscreen on the GPU and returns its pixels.
A plugin uses it in an ignored test that writes pictures of its layouts, for looking at a design by eye.
The pictures are a tool, and tests never compare them.
