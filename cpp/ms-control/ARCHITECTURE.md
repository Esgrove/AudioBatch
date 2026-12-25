# Architecture

MS Control is the Mid/Side companion to ImageControl, zero-latency by default,
a second plugin target in the CMake project of ImageControl.
This document explains how its parts work together: the targets, the threads, the signal flow,
the recovery and band designs, the linear-phase mode, the layouts, the stereo scope, and the saved state.
[README.md](README.md) describes the features for users,
and [`../plugin-shared/AGENTS.md`](../plugin-shared/AGENTS.md) the contracts and the commands.

## Targets and source organization

`MSControl.cmake` adds the `MSControl` plugin with its own version, bundle id `com.esgrove.mscontrol`,
and plugin code `Egms`, in the formats ImageControl builds, VST3 and, on macOS, AU.
`CMakeLists.txt` includes it after ImageControl, so both plugins share the options, warnings, fonts,
and the sources of `../plugin-shared/`.
`MSControlTests.cmake` adds the `MSControlTests` GoogleTest executable with the `unit` label,
and `MSControlRealtime.cmake` the RTSan-only `MSControlRealtimeTests` scenarios.

- `src/MSControlProcessor.*` owns the host-facing lifecycle, the bus layouts, the parameter reads,
  the processing callback, the output meters, and the stereo scope tap.
  It derives from `plugin_shared::EditableProcessor`,
  which owns the parameter tree, the editor settings, A/B, the preset provenance, local undo, and host state.
- `src/MSControlEditor.*` composes the header, the toolbar, the cards of controls, the band rows, and the meters,
  drawn by the CPU with JUCE graphics, and the optional stereo scope.
  `src/MSControlEditorLayout.cpp` lays them out,
  `src/MSControlEditorMenus.cpp` registers their context menu sections with the shared router,
  `src/MSControlEditorScope.cpp` opens, closes, and runs the scope,
  and `src/MSControlEditorWindows.cpp` opens Settings and chooses where overlays go.
  `EditorSurface` holds every control as a direct child with a stable id and draws the cards behind them.
- `src/SettingsPanel.*` is the content of the Settings callout:
  the shared `ProcessingSettings` with the Pan law, Phase, and Slope, the `ScopeSettingsSection` of the stereo scope,
  the shared `InterfaceSettings`,
  and the build information from the generated `BuildInfo.h`, which carries MS Control's own version.
  The shared `TooltipOverlay` shows every tooltip, including the preset library feedback, as a bubble in the content,
  because plugin wrappers create no JUCE tooltip window.
- `src/Parameters.*` defines the stable parameter ids, ranges, defaults, choices, the crossover ordering rule,
  the editor-state property names, and MS Control's `SoundSchema`.
- `src/dsp/MidSideStrip.*` holds the per-sample minimum-phase processing,
  with the shared quadrature allpass pair and Linkwitz-Riley crossovers from `../plugin-shared/dsp/`.
  `src/dsp/LinearPhaseStrip.*` holds the linear-phase processing with the shared `LinearPhaseBank`,
  and `src/dsp/StripControls.*` the control glides both strips share.
  They use no components and no parameter tree, so tests drive them directly.
- `src/scope/` holds the stereo scope. Its calculations use no components or graphics API:
  its choices, the projections and the gain of its sample displays, the colour of each sample in `ScopeColours.*`,
  and the Mid/Side history on the shared `HistorySeries` in `ScopeHistory.*`.
  Each advances per sample on one thread, so no result depends on the block split.
  `ScopeParticles.*` turns samples into the shared renderer's particles of the sample displays,
  inside a viewport of the plot, with weights that follow audio time.
  One block draws a limited number of particles, so only a block above the limit draws a subset of its samples.
  `ScopeSpectralParticles.*` turns one frame of the shared `SpatialAnalyzer` into the particles of Polar level,
  which keep no state between frames, so several viewports can share one analysis.
  `ScopeHistogram.*` averages the power of the same frames at 129 stereo positions for Position histogram.
  The history's spectral centre frequency comes from the same frames.
  `ScopeAnalysis.*` reads the scope queue and runs only the calculations that the shown displays need.
  `ScopeEngine.*` owns that analysis with the particle renderer,
  `ScopePlot.*` paints the guides, the labels, the history, and the histogram over the particles,
  `ScopeView.*` is the card with its title row, and `ScopeChoices.*` describes the settings it offers.
- `tests/` holds the GoogleTest suites, one topic per file, `TestMain.cpp`, `TestSignals.h`,
  and the RTSan-only `RealtimeTests.cpp`.
  `tests/fuzz/` holds the `MSControlStateFuzzer` harness of the state codecs, the host restore, and the preset import,
  with its dictionary and its seed corpus.

## Shared code

`../plugin-shared/`, in namespace `esgrove::plugin_shared`, holds what both plugins use, so they edit and behave alike:

- `ParameterSupport.*`: `FiniteParameter`, the gain, Width, Recover, Pan, frequency, choice, and switch factories,
  and the dB, percent, and pan conversions.
- `analysis/`: `StereoSampleFifo`, the lock-free stereo queue from the audio thread to an analysis thread,
  which ImageControl's spectrogram worker drains.
  `SpatialAnalyzer` gives every frequency bin a stereo position, channel balance, level, and phase coherence,
  and `StereoPositionCurve` maps a level difference to a position.
  The analyzer takes its tier layouts at construction.
  `MULTI_RESOLUTION_TIER_LAYOUTS` are the six tiers of ImageControl's spectrogram,
  and `SINGLE_TIER_LAYOUTS` is one 8192-sample window over all frequencies, for displays with less time to analyze.
  ImageControl's worker thread runs the analyzer, and MS Control's scope runs it on the message thread.
- `dsp/`: `SmoothedGain`, the linear control glide,
  and the time-weighted stereo moments behind correlation and width.
  `CrossoverDesign.*` designs ImageControl's linear-phase lowpass and quadrature kernels,
  `PartitionedConvolver.*` convolves with them,
  and `LinearPhaseBank.*` runs them on Mid and Side with their design thread.
  `QuadratureAllpass.*` designs and runs the zero-latency quadrature allpass pair of the recovery,
  and `LinkwitzRileySplitter.*` the minimum-phase Linkwitz-Riley band split.
  `PhaseSwitch.*` fades the output out and the new path in when the phase mode or the slope changes.
- `state/`: `EditableProcessor`, the detached sound snapshots and their versioned XML codecs,
  the local `ParameterHistory`, and the `PresetLibrary`.
  A plugin's `SoundSchema` gives its plugin identity, its sound state version,
  the parameters later versions add with their fallbacks for older states,
  an optional migration of older sounds whose values changed their meaning, its audition parameters,
  and its preset file identity and library folder, so each plugin versions its sound state independently.
  The element names and the comparison, provenance, and preset file versions are shared by both plugins.
- `ui/`: `ControlSlider`, the peak and correlation meters with their `MeterRange`,
  `RadioChoice` with its round indicators or joined segments, the headphone `SoloButton` helpers,
  `ChannelButtons` for input and per-band routing,
  the history attachments, the processing toolbar with its A/B and preset workflows and the undo and redo arrows,
  `TooltipOverlay`, `EditorScale`, and `PluginLookAndFeel`.
  `SettingsControls.*` holds the gear button, the `SettingsCallout`,
  and the Processing and Interface sections that each plugin's Settings panel composes.
  `SettingsChoices.*` describes each editor setting with a few options, or on and off, once,
  with how to read and apply it, so every view of a setting offers the same texts and values.
  `Theme.*` holds the dark and light palettes,
  and `ThemePreference.*` the preference file that every editor of both plugins follows.
  `DisplayDisclosure.*` is the handle that closes and opens a section,
  and `HistorySeries.h` the bucket ring, binning, and spans of the history graphs, for any number of readings.
  ImageControl folds its sections with the handle, and MS Control opens its scope with it.
  Both draw history graphs from the series.
  `ContextMenu.*` holds the context menu router, which each editor creates, and the item builders.
  `ContextMenuRouter` listens on an editor's content and all its children.
  A right click, a Control click on macOS, Shift+F10,
  or the Windows menu key opens the section of the nearest registered element under the pointer
  or with the keyboard focus, then Theme, Editor scale, Settings, and User guide.
  A text editor keeps its own menu.
  A button under a menu press is not clicked.
  The editor forwards its key presses and key state changes,
  because JUCE's Windows peer reports the menu key only as a key state change.
  `ContextMenuBuilder` adds parameter items, each one undo step with a host gesture,
  editor setting items outside the history, actions, and the host's own items for a parameter.
  Menus run asynchronously, so every item does nothing once its editor or element is destroyed.
  The function that shows a menu is injected, so tests inspect menus without a window.
  `ContextMenuSections.*` holds the sections of the sliders, parameter buttons, peak meters with their scale,
  and correlation meters, so each offers the same items in either plugin.
  A popup press starts no slider gesture, keeps a meter's held peak, and starts no preset name edit.
- `ui/particles/`: the fading, glowing particle picture of ImageControl's spectrogram and MS Control's stereo scope.
  `ParticleRenderer` is what the editors use, and `ParticleQueue` hands the particles to the render thread.
  Each plugin gives the renderer its own Solid layer levels.
  The `Particle` type and the colours in `ParticleColours.*` need no graphics API, and both plugins compile them.
- `ui/particles/direct3d/`: the Direct3D 11 backend of the renderer, which Windows uses, with its HLSL shaders.
- `ui/particles/metal/`: the Metal backend of the renderer, which macOS uses, with its Metal shaders.
- `ParticleBackend.cmake` selects the backend of the platform with its sources, libraries, and tests.
- `tests/`: test support that both plugins' suites include,
  `PresetWorkflowTestSupport.h` for the toolbar workflows, `SystemErrorTestSupport.h` for system error text,
  `ThemeTestSupport.h` for a scoped theme and contrast ratios,
  `ContextMenuTestSupport.h` for reading and choosing menu items,
  and `SnapshotSupport.h` for the snapshot mode of the test executables.

## Ownership and threads

- The host's audio thread calls `processBlock`.
  Each block reads every raw parameter value once into `StripTargets`,
  hands them to the strip, processes the buffer in place, updates the output meters while an editor shows them,
  and pushes stereo output to the scope queue while its tap is enabled.
  It never allocates, locks, or logs.
- The message thread owns the editor, the live editor `ValueTree`, the history, and the preset menu.
  The editor reads the meters each frame through a `VBlankAttachment` and starts and stops metering with its lifetime.
- The scope queue has one producer, the audio thread, and one consumer, the message thread.
  `setScopeTapEnabled` turns the tap on and off from the message thread,
  and `getScopeFifo` gives the reader the queue with its sample rate and current epoch.
- The open scope's particle renderer draws on its own render thread.
  The message thread hands it particles, the fade, and the plot through `ParticleRenderer`,
  and requests one frame per display refresh instead of continuous repainting.
- Host state save and restore run on host threads with detached snapshots, as in ImageControl,
  through `EditableProcessor`.

`prepareToPlay` designs the recovery and crossover filters for the sample rate,
falling back to 48 kHz for a zero, negative, or non-finite host rate, as ImageControl does,
prepares the linear-phase strip, which allocates its buffers and kernels and starts the bank's design thread,
reports the latency of the selected mode, and starts every control at its current value without a glide.
The minimum-phase strip allocates nothing, because every buffer is a fixed-size member.
In minimum-phase mode the latency and the reported tail are zero, since the IIR filters ring for only milliseconds.
In linear-phase mode they are the bank's latency and kernel half length, as described below.

## Signal flow

In minimum-phase mode, `MidSideStrip::process` runs per sample, for stereo input:

1. The utility stage swaps L and R, then inverts the polarity of either channel.
2. The strip forms $M = (L+R)/2$ and $S = (L-R)/2$ and splits the bands when needed.
   In each band, `BandRouting.h` applies Swap L/R, then independent left and right polarity inversions.
   It uses the same matrix for ordinary and quadrature Mid and Side, since a single inversion exchanges them up to sign.
   The following formulas use routed signals and global gains $g_M$ and $g_S$ multiplied by the band trims.
3. Width and Recover give $S' = w\,g_S\,S$ and $M' = g_M\,M + r\,\max(0, 1-w)\,g_S\,Q(S)$,
   where $Q$ is the quadrature Side, $r$ the linear recovery amount, and $w$ the global Width times the band Width.
4. Reconstruction and Pan.
   For a rightward pan amount $p$ from 0 to 1, Transfer gives $L' = (1-p)L$ and $R' = R + pL$,
   and Balance gives $L' = (1-p)L$ and $R' = R$. Leftward pan mirrors both.
5. The output gain, then Delta, which subtracts the input reference, the Listen selection, Bypass,
   and Mono, which folds the final output equally into both channels.

Every control is a `SmoothedGain` that glides linearly over `SMOOTHING_SECONDS`, 20 ms,
from the first sample of the block that changed its target.
The switches, the Pan law, the Listen choices, Delta, Mono, the bypass, the band topologies,
and the level of each band that the solos leave are weights between 0 and 1,
so each change crossfades instead of jumping,
and the polarities glide between 1 and -1.
`heardBands` in `StripControls.cpp` gives every band level 1 while none or all of the bands in use are soloed,
and otherwise only the soloed ones. Solos above the band count do not act.
The Delta choice of the Listen parameter is the stereo signal with the Delta weight on,
so it plays what the Delta switch plays, and the editor shows it as Stereo with Delta lit.
Because glides start at block boundaries and advance per sample,
real-time and offline renders and any split of the host blocks give the same output.

`MidSideStrip::isSettledNeutral` holds when no glide is moving and every control sits exactly at its neutral value:
neutral trims and no muting Solo in the bands in use, Recover 0, unity gains, Width 1, centred Pan,
no swap or inversion, Listen Stereo, Mono off, Delta off unless the strip is bypassed, and Output 0 dB.
Then `process` leaves the buffer untouched, so the output is the input bit for bit.
The gain parameters store 0 dB on a 0.01 dB grid, so `gainFromDecibels` treats any value within half a step of 0 dB
as exact unity, and a recalled neutral sound stays bit-exact.
The bypass crossfades to the unprocessed input, and a settled bypass of neutral bands also returns the input untouched.
With a band trim, band routing, or a muting Solo engaged, a settled bypass still runs the full path,
which outputs the input bit for bit,
so the crossovers keep running and the output after the release does not depend on the host block split.

## Zero-latency recovery

Recover needs a copy of Side rotated by 90 degrees.
`designQuadraturePair` designs two parallel IIR allpass paths of second-order sections in $z^{-2}$,
the reference path and the quadrature path, which also delays its input by one sample.
Across the covered band, from 20 Hz to 20 kHz or to 0.45 of the sample rate when that is lower,
the quadrature path lags the reference path by 90 degrees within one degree.
The design adds sections until it meets that bound, up to 16 per path, and runs in `prepareToPlay`.

Mid and Side each run through independent reference and quadrature paths on every stereo sample.
While recovery is engaged, the reference paths supply ordinary Mid and Side,
and the routed quadrature Side supplies recovery without a warmup.
Recovery engages while the Recover target is above zero, independently of Width,
so Width automation across 1 never switches the path.
Turning Recover on or off crossfades between the dry and allpass paths over the glide,
which can briefly comb filter. That is the main audible cost of zero latency.
Mono input has no Side to recover, so Recover stays off and Mid never passes the allpass paths.

The recovery follows ImageControl's law, adding $r\,\max(0, 1-w)$ of the quadrature Side to Mid,
but ImageControl's default mode uses linear-phase FIR filters,
so there the two plugins agree on control semantics and not on sample values.

## Bands

The shared `LinkwitzRileySplitter` splits a signal with fourth-order Linkwitz-Riley crossovers in double precision,
each a second-order Butterworth filter applied twice, and it also supports eighth-order crossovers.
Slope chooses between them.
Its filters are topology-preserving-transform state variable filters with prewarped cutoffs,
which match the bilinear transform of the analog crossovers
and keep their states meaningful while the crossovers glide,
so a moving crossover does not swell the output as direct-form biquads do at low frequencies.
A crossover above 95 percent of the Nyquist frequency is designed at that frequency,
where prewarping would otherwise give unstable poles,
so low sample rates stay stable and every rate from 44.1 kHz up designs each crossover exactly.
Two bands sum to one allpass at the crossover.
Three bands split at the first crossover, split the upper part at the second,
and pass the low band through the allpass of the second crossover,
so all three bands sum to the same cascade of two allpasses with a flat magnitude.
Four bands split once more at the third crossover and compensate the bands below it the same way,
so they sum to the cascade of three allpasses.
Ordinary and quadrature Mid and Side each have a splitter, separate from the dry Mid and Side splitters for Delta.
The splitters of one topology share one coefficient set, designed once per sample while a crossover glides.

The crossovers follow ImageControl's ordering rule, `orderCrossovers`, at least a third of an octave apart.
The crossover sliders show the ordered frequencies the processor applies, not the raw parameter values.
They glide like every other control, and the strip designs new coefficients only when a glided value changes.
The strip has four topologies: the single band without crossovers, and the splits into two, three, and four bands.
`playedTopology` in `StripControls.cpp` plays the single band while all active bands have neutral trims and routing
and no Solo mutes a band. Splitting would only add the phase shift of the crossovers.
Any other targets play the split of the band count.
So a neutral strip is bit-exact for every band count, and the first trim or routing edit crossfades the crossovers in.
The splits keep separate filter states and crossfade by weight.
A block that leaves any allpass or splitter history non-finite, such as after one NaN input sample,
clears every filter state at its end, so the next block is finite again without a per-sample check.
A split clears its filter states when it becomes audible again, so it never resumes stale ringing.
Delta subtracts the unprocessed input passed through the same phase networks as the processed signal:
the reference allpass paths while Recover is engaged, and the band splits summed without routing or trims.
These networks run alongside the processed ones, so Delta hears only what the controls change,
and neutral bands or a Recover that Width 1 leaves without effect give a silent Delta.
The band levels of the solos scale the bands of both the processed signal and that reference,
so a solo plays only its bands, and Delta with a solo only what the controls change in them.

## Linear-phase mode

With Phase at Linear,
`LinearPhaseStrip` runs the bands through the shared `LinearPhaseBank` with MS Control's three crossovers,
the filters ImageControl's default mode uses.
The global swap and polarities act before the bank. Band routing acts after the split, before the trims.
The bank delays Mid and Side and computes ordinary and quadrature lowpasses for both, partition by partition.
The ordinary bands sum to the delayed input and the quadrature bands to their respective fullband quadrature outputs.
The gains, Width, recovery, band trims, Pan, Listen, Output, and bypass glide per sample on
that aligned output through the same `StripControls` as the minimum-phase strip,
so every control still starts at the first sample of the block that changed it.
Recovery adds the routed Type III quadrature Side without shifting the phase of ordinary Mid or Side.
At neutral settings the strip copies the delayed input, bit for bit, for every band count,
and Delta subtracts the delayed input.
While solos mute bands, Delta subtracts the delayed input without the muted bands instead.
The dry reference skips band routing. The bank filters the signal after the global swap and polarities,
so the strip delays those stage values with the input and turns the muted bands back through them.
That reference is exact while the swap and polarities are settled, and close while they glide.
The bank computes its filter outputs only once a control needs them,
so neutral band trims and routing, no solos, and no recovery leave only the bank's delay.

The latency is the kernel half length plus one partition, 4352 samples at 48 kHz,
and the tail the half length, in linear-phase mode only, whatever the band count or Recover.
The bank designs new crossover kernels on its design thread and crossfades them in at a partition boundary,
or designs them on the processing thread while the host renders offline.
The idle linear-phase strip keeps following the crossovers while Minimum plays,
and its bank adopts finished kernels at once rather than waiting for a partition, so a switch starts with the newest.
A Phase or Slope change goes through `PhaseSwitch`: the output fades out over 10 ms,
the new path starts cleared while it is silent, and its input fades in over 10 ms.
The processor publishes the latency of the selected mode through `latencySamplesFor`, at once on the message thread,
and for a change on any other thread within one 50 ms period of the message-thread timer that polls its atomic flag.
A preparation off the message thread sets the same flag,
so a publication computed from the previous preparation cannot leave the old rate's latency reported.

## Layouts

The processor accepts mono to mono, stereo to stereo, and mono to stereo main buses.
Both mono input layouts disable per-band channel switches and use neutral band routing without changing saved values.
Mono to stereo copies the input to both channels and processes a stereo signal with no Side,
so Pan places the track and later stereo processing in the chain gets a stereo signal.
Mono to mono processes the single channel through the Mid gains, the band Mid trims, Invert L, and Output.
The input channel count comes from the bus layout at preparation, and processing never reads past the buffer's channels,
so a block processed before preparation stays within the buffer.
The linear-phase strip clears such a block until its bank is prepared.
The editor dims the controls that have no effect on the signal the strip produces for the layout and polarities,
so mono to stereo with one channel inverted dims Mid instead of Side,
and it dims Recover while no band's effective Width is below 1.

## Meters

The audio thread raises the Mid and Side peaks of the output with relaxed atomic stores
and publishes its correlation and Side to Mid width from exponentially weighted stereo moments.
The editor exchanges the peaks for zero each frame, so every frame shows the peak since the previous one,
and a peak raised during the exchange can drop for one block, which a display refreshed every frame tolerates.
Metering runs only while an editor is open, and starting it clears the moments,
so a reopened editor shows no stale reading.
Mono output has no Side, correlation, or width, so those readings are NaN and the editor dims their meters.

The stereo scope tap sits beside the meters and pushes the final output into a `StereoSampleFifo`, bit for bit,
after Listen, Delta, Output, Mono, Bypass, and the phase fades, so it carries what the host gets.
Listen Side is the exception: it plays Side on both channels, which would look like Mid.
The tap turns the right channel back to the opposite polarity by the share of the solo, which glides like the strip,
so the scope shows Side where it lies in the stereo image. The meters keep measuring the output.
It has its own atomic flag, independent of metering, off by default and never saved.
While it is off, a block only reads the flag and the queue's epoch.
Enabling it starts a new epoch, and `prepareToPlay` publishes the sample rate, which starts one when the rate changes.
Each block captures the epoch before processing, so the queue rejects a block that was in progress at the change,
and the reader discards queued frames of an earlier epoch.
Frames that do not fit are dropped, and the output never depends on the tap.
Mono output has no Side, so it is not queued.

## Stereo scope

The scope is closed by default. A handle in the right margin opens its card inside the window.
The audio thread pushes the output into the queue of the [tap](#meters),
the message thread analyzes it and builds the particles once per display refresh,
and the render thread of the `ParticleRenderer` draws them.
The scope needs no worker thread, because one refresh usually analyzes at most a few thousand samples.
The queue, the `SpatialAnalyzer`, the renderer with its colours, the `HistorySeries`, and the disclosure handle
are the shared parts that ImageControl's spectrogram and history lanes use too.

Opening the scope never resizes the window, because some hosts handle such a request badly.
`MSControlEditorLayout.cpp` places its card beside the cards of controls, where it shares the spare width up to a square,
or below them with the full width and all the height they do not need.
Where both fit, the card goes where its shorter side is longer.
Where neither fits, it takes the place of every card but Meters.
The Scope placement setting fixes one side instead: right, left, below, or above.
The scope then never changes sides with the size of the window.
It shrinks below its preferred size first, and covers the cards only where even that has no room.
A narrow scope leaves the Colours and Rendering buttons out of its title row,
and a small pane leaves out the labels that would touch.
The look of the particles is the scope's own,
because it draws far more particles into each place than a spectrogram.
The width of a trace shows how much Side a signal has, so nothing spreads it:
there is no glow or halo, and the solid layers end where the particles do.
Mono draws as a line that reaches at most 6 logical pixels to each side at any level.
Their weight follows the size of the pane and the persistence, so the grid is as bright as a single display.
The plot shows one display, Lissajous, Polar sample, Polar level, Mid/Side history, or Position histogram,
or four of them in a grid of two rows, or of one row in a plot more than twice as wide as high.
The grid stays one plot for the renderer: `ScopePlot::getPanes` gives each display its quadrant as a `ScopeViewport`,
the particles of every display are built inside its viewport, and the plot paints the separators and the labels.
Colours, rendering, persistence, and gain therefore apply to all quadrants.
The title row and the Left and Right keys act on the quadrant pressed last, which the plot remembers and never saves.
A double click copies the display of a quadrant to `scopeMode` and switches to the single layout,
and `scopeGridModes` stays as it is, so another double click restores the same grid.

Opening the scope creates a `ScopeEngine`, and closing it or the editor destroys it,
which detaches the renderer and stops its render thread before the component it is attached to goes away.
The picture lies below everything that JUCE draws in the editor, whose paint leaves the plot free for it,
so the tooltip bubble and Settings show over the plot as children of the editor.
ImageControl's [particle rendering](../image-control/ARCHITECTURE.md#particle-rendering) explains how.

Every display refresh runs `MSControlEditor::updateScope` on the message thread:

1. The tap follows the state: on while the scope is open, not paused, showing on screen, and the output is stereo.
   A `ComponentMovementWatcher` also turns it off when the editor or an ancestor hides without another refresh.
2. `ScopeAnalysis` reads the queued frames of the current epoch in blocks, at most one full queue.
   A new epoch or sample rate restarts every calculation.
   Only what the shown displays need runs, once for all of them:
   the gain and the sample particles, the single tier `SpatialAnalyzer`, the histogram on its frames,
   or the history, which needs the analyzer only for its frequency colours.
3. The particles and the elapsed time go to the renderer, and the renderer is asked for one frame.
   The plot repaints itself only for the moving history and the histogram, which the CPU draws.

A paused scope keeps its picture and requests no frames.
The frame rate in the corner of the plot is an average over half a second of the frames the renderer drew,
or of the display refreshes while only the CPU moves the picture.

`ScopeChoices.*` describes every option once, for the title row, the context menu of the scope, and Settings.
`usedScopeOptions` tells which options the shown displays use.
The menu disables the others, and `ScopeSettingsSection` in Settings dims them and keeps them editable.
All of them are editor settings, so none enters undo, A/B, or presets.

A mono output dims the card and shows an empty plot.
The card keeps its full alpha and draws a veil of the panel color over itself,
because a lower alpha would blend away the opening for the particles.
Without a usable graphics device the plot says that the display is unavailable,
while the history, the histogram, and every control keep working.

## Saved state and editing

`EditableProcessor` saves the parameter tree, the A/B comparison state with each slot's preset provenance,
and the editor state, which holds the editor scale and the content size.
MS Control's `SoundSchema` versions its sound state from 1
and lists Listen, Bypass, Delta, Mono, and the band solos as audition parameters,
so every other parameter is part of the sound.
Sound state version 2 adds Phase and Slope, so version-1 sounds load in minimum-phase mode at 24 dB/oct.
Version 3 adds the third crossover and the trims of the fourth band, and its band count choice counts from two bands.
Older sounds count their bands from one, so the schema's `migrateOlderSound` hook moves two
and three bands to the choice one lower, and turns a single band, which played without its band trims,
into two bands with every band trim neutral, which plays the same.
Version 4 adds `bandN_swap`, `bandN_invert_left`, and `bandN_invert_right` for bands 1 through 4.
These automatable switches append with host version hint 5 and default to off for versions 1 through 3.
`processingStateFromXml` runs the hook on older sound states of presets and comparison slots.
A host parameter tree carries no version, so `EditableProcessor::setStateInformation` takes a tree
that lacks the parameters a version added as older than that version and runs the same hook on it.
A/B, presets, and undo recall exactly those, so the audition parameters stay live controls.
The band count, Phase, Slope, and Pan law are sound settings that hosts cannot automate.
Presets live in the `esgrove/MSControl/Presets` library folder, separate from ImageControl's.

The editor scale multiplies one content component that holds every control in logical pixels,
independently of the host's display scaling, and the window size limits follow it.
The content takes any size from 740 by 512 to 2040 by 1200 logical pixels, and starts at 1080 by 512.
The smallest height fits four bands, so a band count change only shares the height of the Bands card differently.
The height per band alone decides whether its sliders stand on one line, on two, or each on its own.
The main cards and the Meters card take a small, limited part of the extra height,
and the correlation meter keeps its height, so its axis labels stay at its line.
The scale and the scope settings are editor settings, outside sound snapshots, A/B, presets, and undo.
`scopeViewSettings` reads the scope settings, and a missing or invalid one reads as its default.
The editor state holds the content size as `windowWidth` and `windowHeight`.
An older state holds `editorWidth`, the width of the controls without an open scope, and a height of its band count.
It opens at the whole width that its window had, at the smallest height.

Settings open in the shared `SettingsCallout`, which scales and closes with the editor.
It is a child of the content.
The panel takes its natural height, or the height below the gear when that is less, and then scrolls.
It keeps the control with the keyboard focus in view.
The Pan law, Phase, and Slope bind through `HistoryChoiceAttachment` there like the choices of the main editor,
and the panel dims the Pan law for a mono output and Slope while it has no effect.

## Validation boundaries

- `MSControlTests` checks the parameters, the processing against analytical L/R signals and their formulas,
  the bit-exact neutral output of every layout in both phase modes, block-split and offline independence,
  the linear-phase bands, recovery, latency, tail, and mode switches,
  the designed recovery filters against an independent long double evaluation from 44.1 kHz to 192 kHz,
  the scope tap against the output of each layout and phase mode,
  the band sums and trims against analytical crossover responses,
  the editor and its context menus, the stereo scope, the meters,
  the state codecs,
  and the shared A/B, preset, and undo workflows, with RapidCheck properties for linearity, symmetry,
  and state round trips.
- `MSControlRealtimeTests` runs the callback under RealtimeSanitizer on macOS,
  neutral, active over every band count with recovery engaged and released,
  through every transition, and with the scope tap into a drained and a full queue,
  for each layout in both phase modes, each scenario in its own process.
- `MSControlStateFuzzer` fuzzes the state codecs, the host restore through `setStateInformation`,
  and the preset import with ASan and UBSan on macOS.
- pluginval validates the VST3 on both platforms, and auval the Audio Unit on macOS.
