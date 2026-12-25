# Architecture

ImageControl is a C++23 and JUCE multiband mid/side imaging effect with a spatial spectrogram editor.
It builds independently as VST3 on macOS and Windows, and as an Audio Unit on macOS.
The audio processor has no dependency on AudioBatch's application services, storage, or plugin-chain implementation.
Its namespace is `esgrove::image_control` and its plugin identity is `com.esgrove.imagecontrol`.

[README.md](README.md) describes features and commands.
The repository [agent instructions](../../AGENTS.md), shared [C++ conventions](../AGENTS.md),
and [organization rules](../../.agents/rules/code-organization.md) describe development constraints.
This document explains ownership, signal flow, concurrency, and the numerical contracts behind the implementation.

## Targets and source organization

[CMakeLists.txt](CMakeLists.txt) defines the source lists and JUCE wrapper targets.

- `ImageControl` is the shared plugin code built by `juce_add_plugin`.
  It links JUCE audio processing, audio utilities, DSP, embedded fonts,
  and the libraries of the particle backend, Direct3D 11 on Windows and Metal on macOS.
- `ImageControl_VST3` and `ImageControl_AU` contain JUCE's format-specific client wrappers around the same processor.
  The Audio Unit is an effect, and the VST3 categories are `Fx` and `Spatial`.
  Neither format accepts or produces MIDI.
- `ImageControl_AUSign` signs and verifies the completed macOS Audio Unit bundle after resources are generated.
  The installer copies bundles, not the compiler or JUCE's automatic post-build installation mechanism.
- `ImageControlAUv3` is a second shared-code target from the same sources,
  built only with `IMAGE_CONTROL_AUV3` and the Xcode generator.
  `ImageControlAUv3_Standalone` embeds `ImageControlAUv3_AUv3`, the sandboxed app extension,
  and its framework, all signed ad hoc by Xcode with JUCE-generated entitlements.
  Its plugin code `Egi3` differs from the AUv2 `Egic`, because hosts cannot tell apart two components with the same codes.
- `PluginFonts` embeds the Roboto fonts from the repository's shared `assets/` directory for both plugins,
  and `PluginDirect3DShaders` or `PluginMetalShaders` the shaders of the particle renderer.
- `ImageControlTests` links the real plugin shared code into a GoogleTest executable.
  `ImageControlBenchmark` measures the processor and display CPU workloads.
  `ImageControlPresetWriter` hosts installed formats to prepare the format-comparison benchmark's chain presets.

The code is divided by responsibility rather than by plugin format:

- [`ImageControlProcessor.*`](src/ImageControlProcessor.h) owns the host-facing lifecycle, parameter state,
  analyzer tap, correlation monitoring control, and state synchronization.
- [`Parameters.*`](src/Parameters.h) defines stable parameter IDs, version hints, ranges, defaults,
  display conversions, crossover ordering, and editor-setting property names.
  The finite-value parameter class and its parsing are the shared `FiniteParameter` in
  [`../plugin-shared/ParameterSupport.h`](../plugin-shared/ParameterSupport.h).
- [`dsp/`](src/dsp/MultibandImager.h) contains imaging, the minimum-phase band split, the realized band responses,
  and band correlation.
  The linear-phase filter design, partitioned convolution, and crossover bank,
  the Linkwitz-Riley splitter, the quadrature allpass pair, and the faded phase switch are shared in `../plugin-shared/dsp/`.
  The audio-to-editor SPSC queue, the spatial spectral analysis that it feeds,
  and the stereo position curve are shared in [`../plugin-shared/analysis/`](../plugin-shared/analysis/SpatialAnalyzer.h).
- [`ImageControlEditor.*`](src/ImageControlEditor.h) composes controls, the analysis worker, and the particle renderer.
  [`ImageControlEditorMenus.cpp`](src/ImageControlEditorMenus.cpp)
  registers each element's context menu section with the shared `ContextMenuRouter`, which the editor owns.
  A popup press starts no spectrogram or divider drag, also as a Control click on macOS.
  The spectrogram's section takes the crossover or band at the press position, so its items keep that target.
  [`ui/`](src/ui/BandStrip.h) contains reusable controls, gestures, and display algorithms.

The DSP uses JUCE buffers, FFTs, smoothers, and threads, but does not access components or a graphics API.
`SpatialAnalyzer` knows neither the editor nor the renderer.
`SpectrogramParticleBuilder` converts analysis into graphics data without a component or a graphics device.
`ParticleRenderer` in [`../plugin-shared/ui/particles/`](../plugin-shared/ui/particles/ParticleRenderer.h)
hides the graphics API from the editor.
It owns the `ParticleQueue` that takes the particles and the frame settings,
and the `ParticlePresenter` of the platform's graphics API, which `ParticleBackend.cmake` selects.
The Direct3D backend of Windows is in
[`../plugin-shared/ui/particles/direct3d/`](../plugin-shared/ui/particles/direct3d/Direct3DParticlePresenter.h):
`Direct3DParticlePresenter.*` owns the device and the swap chain, `Direct3DParticlePasses.*` draws the passes,
and `Direct3DParticleTimer.*` measures their GPU time.
Its HLSL programs are in `shaders/` next to them.
`Direct3DShaders.cmake` compiles them with fxc during the build and embeds the bytecode.
The Metal backend of macOS is in `../plugin-shared/ui/particles/metal/`:
`MetalParticlePresenter.mm` owns the layer behind the window and the render thread,
and `MetalParticlePasses.*` draws the passes with the program in `particles.metal`.
`PluginMetalShaders` compiles that program during the build and embeds the library.
The `Particle` type and `ParticleColours.*` next to the renderer need no graphics API, and both backends use them.
The renderer needs no runtime shader files.
A `ParticleRendererStyle` given at construction holds the solid layer levels and the plot corner radius.
Band-response overlay geometry is cached by plot bounds, frequency scale, and ordered crossovers,
and rebuilt when the sample rate, phase mode, or slope of the response model changes,
so hover opacity changes reuse the paths.

## Ownership and execution threads

The host owns `ImageControlProcessor` through JUCE's plugin wrapper.
The processor owns APVTS, the message-thread editor-settings tree, `MultibandImager`, and `StereoSampleFifo`.
Non-owning atomic parameter references and reference-wrapper arrays refer into APVTS
and remain valid for the processor lifetime.
The host takes ownership of the editor returned by `createEditor`.
The editor refers to its processor, which must outlive it.

The main execution domains are:

- **Host processing thread.** Reads parameter atomics once per host block, sets DSP targets,
  processes arbitrary block lengths, applies the final Mono fold, and pushes the chosen analysis tap.
  It owns all mutable convolution history, gain ramps, correlation moments, and Mono smoothing.
- **Kernel design thread.**
  A low-priority `KernelDesignThread` of the shared `LinearPhaseBank` polls crossover requests every 20 ms. It allocates
  and transforms replacement kernels into a spare slot.
- **JUCE message thread.** Owns components, parameter attachments, live editor settings,
  layout, tooltips, VBlank refresh, and application of queued host editor-state restores.
- **Spectrogram worker.** Owns `SpatialAnalyzer` and `SpectrogramParticleBuilder`.
  It is the only consumer of the audio FIFO, submits completed particles to the renderer,
  and publishes the position profile.
- **Particle render thread.** Owns shaders, GPU buffers, render targets, and frame execution.
  It is the `ParticleRenderThread` of the presenter, which sleeps until a frame is requested.
  The editor's components show over its picture.
- **Host state threads.** May save and restore state without being the message thread.
  They use detached snapshots and APVTS's state API, never the live bound editor tree.

Preparation allocates the processing buffers and initial kernels before callbacks begin.
The host must serialize preparation, reset, release, and destruction against processing as required by JUCE.
Reset is allocation-free and clears signal history without resetting the user's parameters.
Release joins the design thread, and editor destruction joins analysis before detaching the particle renderer.
Detaching ends the render thread before the graphics resources go away.
Neither worker uses timeout-based forcible termination.

## Host parameters and controls

APVTS owns three crossover parameters and each band's routing, Mid, Side, Width, Recover, Pan, and Solo parameters,
plus output gain, Bypass, Delta, Mono, and the full-band Mid, Side, and Width,
and the Phase and Slope choices.
Version hints distinguish parameter generations for hosts that use ordering hints, including Audio Unit hosts.
Existing IDs and version hints are persistence and automation contracts, not refactoring details.
The Width parameters append with version hint 6 after the existing Mono generation at hint 5,
then the Recover parameters append with hint 7.
`full_mid`, `full_side`, and `full_width` append with hint 8, after every Recover parameter,
and `phase` and `slope` follow with hint 9.
Each band's `bandN_swap`, `bandN_invert_left`, and `bandN_invert_right` append with hint 10, for N from 1 to 4.
Phase selects Linear or Minimum and Slope 24 or 48 dB/oct, defaulting to Linear and 24 dB/oct.
Neither is automatable, because they change the latency and the filter topology.
They change from the editor, A/B, presets, undo, or a state restore,
and sound states from version 3 onward save them, so earlier states load in linear-phase mode.
The full-band gains share the band gain range and default to 0 dB.
Width ranges from 0 to 2 and defaults to 1. Recover ranges from 0% to 200% and defaults to 0%.
`widthParameterId(band)` and `recoverParameterId(band)` name `band1_width` through `band4_width`
and `band1_recover` through `band4_recover`.
All four Width parameters follow Mono, then all four Recover parameters, preserving every existing host index.
Width uses steps of 0.01 and Recover uses whole percentage points.
Fractional text, host values, and saved plain percentages snap to the nearest whole percent.
Recover percentages convert to linear amplitude by dividing by 100, independent of the 200% ceiling.
Saved state stores plain percentages, while host automation is normalized, so 0–1 maps to 0–200%.
The processor passes `BandWidths` to `setWidths`
and converts host percentages to linear `BandRecoveries` for `setRecoveries`.
Both controls use the same processing path for real-time and offline automation.

The shared `FiniteParameter` implementation preserves the declared ranges and host metadata.
It rejects non-finite direct values and invalid text while retaining the previous value.
Text conversion understands Hz/kHz, dB, signed pan percentages, `C`, and `L`/`R` suffixes.
The JUCE fork also rejects non-finite notification values before broadcasting them to hosts or attachments.
Rejecting only `setValue` would be insufficient because `setValueNotifyingHost` has a separate listener broadcast.

Crossovers are ordered and separated by a minimum one-third-octave ratio.
The processor, DSP, and editor use the same ordering helper.
Host parameters are sampled by block.
Routing, gain, Width, Recover, Pan, Solo, and Delta glides start at the first sample of the block that changed them,
even when that block begins partway through a convolution partition,
so their timing does not depend on how the host splits its blocks.
The shared [`SmoothedGain`](../plugin-shared/dsp/SmoothedGain.h)
delays the glide by the samples already buffered in the partition.
Crossover changes take effect at partition boundaries.
The plugin does not implement a separate sample-accurate VST3 parameter-queue engine.

Width and Recover use their own APVTS slider attachments, not a gain-derived Width macro.
Recover sits beneath Width, displays every amount as a whole percentage including `0%`,
and contributes audio only below Width 1. Its parser accepts legacy Off input as zero.
Width remains available with Mid Off. Side Off prevents recovery, while Mid Off mutes only source Mid.
Link is persisted editor behavior that moves Side with a user Mid gain gesture, not incoming host automation.
It does not link or rewrite Width and Recover.
Gesture ownership is captured at pointer-down so Link changes or teardown cannot unbalance begin/end notifications.

## Local editing, comparison, and presets

`ProcessingState.*` represents detached plain-unit parameter snapshots using stable IDs.
Its versioned XML codec validates sound settings before applying them.
Sound recall includes crossovers, Mid, Side, Width, Recover, Pan, the full-band controls, output gain, Mono, Phase, and Slope.
Sound state version 4 also recalls all twelve band routing switches. Versions 1 through 3 load with them off.
Version-2 states must be complete without Phase and Slope, which then load in linear-phase mode at 24 dB per octave.
Version-1 states must be complete without the full-band parameters, which then load at 0 dB and Width 1,
so older presets, A/B slots, and provenance baselines keep their sound.
Preset import and host restore pass untrusted XML through these codecs,
so `tests/fuzz/SoundStateFuzzer.cpp` fuzzes the sound, comparison, and provenance parsers together.
It requires every accepted state to serialize and parse again to the same values.
It also restores each host state document with `setStateInformation` and saves it again,
and imports each preset file through `UserPresets`, which must keep the name and the sound of the file.
Solo, Delta, and Bypass remain live audition controls. Editor settings, including Link, stay outside sound snapshots.

The shared `../plugin-shared/state/ParameterHistory.*` belongs to the processor, survives editor replacement,
and is never serialized.
Explicit local transactions capture only touched parameters before their writes.
The shared `../plugin-shared/ui/HistoryAttachments.*` separates user writes from parameter-to-control synchronization.
Linked controls and two-crossover spectrogram drags nest their boundaries into one logical transaction.
Host automation does not enter history, and host restore invalidates open transactions and recorded actions.
Replay sends balanced host gestures without recording itself or resetting the DSP.
A pre-replay callback advances matching effective preset references before parameter notifications.
Successful replay retains its exact parameter readback for that direction,
so repeated skewed parameter conversions do not create false modified feedback.

The processor owns two comparison slots and the active selection.
Live parameters are authoritative for the active slot, so headless automation is captured when saving or switching.
Switching saves the outgoing sound and recalls the destination. Copy changes only the inactive slot.
Comparison commands and preset recall share chronological history with ordinary parameter edits.
Both slots and their selection are stored separately from editor preferences in host state.
Legacy states initialize both slots from the restored sound and select A.
Bulk recall retains ordinary parameter-by-parameter host update and smoothing semantics,
not a sample-atomic audio transaction.

`UserPresets.*` is the shared `../plugin-shared/state/PresetLibrary.*` with ImageControl's schema and folder.
It owns a separate per-user library, shared by plugin formats and instances.
The sandboxed AUv3 resolves the same location inside its extension container, so it has its own library.
Each versioned file contains one sound snapshot and preset metadata, not a host-state blob.
Library operations validate names and content, serialize cooperating writers,
check stale selections, and replace files through temporary outputs.
The directory is injectable for tests, and construction does not create it.
The shared `../plugin-shared/ui/ProcessingToolbar.*` schedules filesystem work outside audio and host-state callbacks,
then applies completed user commands on the message thread through checked component lifetimes.
Undo/redo live in the header as vector curved-arrow buttons, alongside a chevron for the A/B and preset row.
The persisted `showProcessingToolbar` editor property defaults to true.
Collapsing that row is immediate and leaves header history actions and asynchronous preset completion handling active.
Preset confirmations and operation errors use the toolbar's own `PluginLookAndFeel`,
including the plugin palette, embedded fonts, compact actions, and restrained semantic icons.
Preset names are edited inline in the selector, with a trailing asterisk marking unsaved name or sound changes.
Save atomically replaces the bound preset's name and sound. Save As creates a new preset after inline name entry.
Workflow tests exercise the real inline editor and inject hidden, peerless presentation for remaining alerts.
Their results use the same asynchronous completion handlers without native modal registration or taskbar entries.
The default production alert presentation remains visible, and library diagnostics stay in tooltips and menu feedback.
Successful metadata completions wait for active local sound gestures before publication,
then recheck restore generation, slot, baseline, and bound revision.
A preset load is read on the worker and recalled when it completes,
unless a local edit, undo, redo, or slot change came in between, which the history's local revision reveals.
Host automation in that interval does not make the load stale.
Project recall never reads the preset library.
An independently versioned `PresetProvenanceState` root sibling stores each slot's optional UUID, name,
and sound baseline.
It carries no file path, fingerprint, or derived modified flag, and `ComparisonState` keeps its own version 1.
The source baseline stays exact.
An optional effective baseline tracks the exact parameter representation established by recall,
so normalization round trips do not imply an edit and distinct published parameter values remain modified.
Malformed provenance clears identity without rejecting valid sound or comparison state.
Host restore clears transient library bindings, and explicit UUID reconnection reads and accepts an exact revision
without changing the project's baseline or sound.
Preset recall publishes provenance before synchronous host parameter callbacks, under the existing state mutex.
Metadata-only changes notify the host, while restores, scans, and transient reconnections do not dirty the project.

## Audio signal flow

`processBlock` and `processBlockBypassed` reach the same `processWithBypass` path.
`ScopedNoDenormals` protects the DSP callback from denormal slowdowns.
The callback reads parameter atomics and supplies changed targets to the imager.
Processing-thread caches reuse dB and percentage conversions while exact raw values are unchanged.
Bypass supplies neutral effective controls without changing saved host values.
Crossover requests are reordered and published only when needed,
while an offline-mode transition still completes outstanding design work.

For stereo input, the imaging representation is

$$
M = \frac{L + R}{2}, \qquad S = \frac{L - R}{2}.
$$

Each signal is divided into four complementary bands,
by the linear-phase bank or, in minimum-phase mode, by the Linkwitz-Riley split described below.
On stereo input, [`BandRouting.h`](../plugin-shared/dsp/BandRouting.h) swaps L/R in each band,
then inverts either channel independently. The dry Delta reference skips routing.
The same matrix acts on ordinary and quadrature Mid and Side,
since inverting one channel exchanges Mid and Side up to a sign.
The formulas below use the routed signals.
Source Mid and Side gains are applied before Width/Recover, followed by reconstruction into left and right,
then per-band Pan and Solo contribution, summation, the full-band stage, output gain, Delta,
the global Mono fold, and the Post tap.
For a band with source trims $g_M$ and $g_S$, Width $w$, and linear Recover $r$,

$$
M' = g_M M + r\max(0, 1-w)g_S Q(S), \qquad S' = w g_S S.
$$

Here $Q(S)$ is the band's finite quadrature-rotated Side signal aligned with its ordinary Mid and Side.
The recovery coefficient follows removed waveform amplitude, not removed power.
At Width 0.5 and Recover 100%, it adds half of the phase-rotated, source-trimmed Side into Mid.
Recover 200% doubles that contribution, a 6.0206 dB amplitude increase relative to Recover 100%,
without applying an equivalent gain to the whole output.
There is no square-root power-transfer law, signal-dependent gain compensation, or automatic center boost.
Recovery is independently controlled and defaults to off, rather than being inferred from gain ratios.
Side Off removes both ordinary and recovered Side. Mid Off removes source Mid but leaves recovered content.
Width 0 eliminates ordinary Side before Pan, Width 1 preserves it, and Width 2 doubles it after the source trim.
Recover adds no quadrature signal at or above Width 1.
In minimum-phase mode, nonzero Recover can still change the phase of the reference paths.
The global Mono parameter does not activate recovery or change Width.
It folds whatever the band processing produces, so recovery must be enabled on a narrowed band to preserve its contribution.
Identical stereo channels have no Side before routing, but inverting one channel turns Mid into Side.
Mono input uses the Mid path and ignores Width, Recover, and Pan.
Only matching mono-to-mono and stereo-to-stereo main bus layouts are supported.

Pan transfers signal rather than simply attenuating one channel.
For a rightward pan amount $p$ between 0 and 1,

$$
L' = (1-p)L, \qquad R' = R + pL.
$$

Leftward pan mirrors this operation.
A fully panned shared signal can therefore peak 6 dB higher in the receiving channel.
The processor neither limits nor clips floating-point output to prevent that boost.

The full-band stage scales the Mid of the band sum by its gain and the Side by its gain times its Width.
Side and Width glide as one product. Mono input has no Side, so only the full-band Mid acts on it.
With centred Pans the sum is already Mid and Side, and unity gains multiply exactly.
A panned sum is converted to Mid and Side only while the stage is away from unity,
because that round trip is not bit-exact, so neutral full-band settings keep the exact pass-through.
Delta subtracts the aligned, unrouted dry reference of the audible bands after the full-band stage and output gain.

Routing, gain, Width, Recover, Pan, Solo, full-band, output gain, Delta, and Mono transitions use linear 20 ms ramps.
Preparation and reset read the current parameter targets before settling the imager smoothers,
so saved recovery applies even to the first FIR pre-ring rather than starting a fresh callback ramp.
In minimum-phase mode they also settle the reference allpass that recovery engages,
so a fresh and a reset imager give the same first block.
When all Pans are centered, the mixer sums Mid and Side bands separately and reconstructs once.
Otherwise it reconstructs and pans each band before summing.

### Crossover design

[`CrossoverDesign.cpp`](../plugin-shared/dsp/CrossoverDesign.cpp) designs symmetric FIR lowpasses by frequency sampling.
The desired magnitude transitions from one to zero over one octave on a logarithmic frequency axis,
using a raised-cosine step centered on the crossover.
The design samples that response on an FFT grid four times the kernel half-length,
inverse-transforms it, centers the impulse response, applies a four-term Blackman-Harris window,
and normalizes the taps to unity DC gain before rounding to float.

The half-length $H$ is 4096 samples through 48 kHz.
It doubles for each doubling above that reference rate, retaining approximately the same frequency resolution.
The complete kernel has $2H+1$ taps.
At 48 kHz it is 8193 taps long.

Three lowpass outputs $F_0$, $F_1$, and $F_2$, together with the input delayed by $H$, define the bands:

$$
B_0=F_0, \quad B_1=F_1-F_0, \quad B_2=F_2-F_1, \quad B_3=x_H-F_2.
$$

Their algebraic sum is the delayed input, independent of crossover placement.
A separate neutral shortcut preserves bit-exact output rather than relying on floating-point cancellation.

The window's main lobe spans about ±23 Hz at 48 kHz, which is wider than a one-octave transition below about 60 Hz.
The lowest crossovers are therefore broader than their target, though they keep their half-amplitude point
and never overshoot.
At 48 kHz the largest deviation from the target is below 0.22 at a 20 Hz crossover, 0.08 at 50 Hz,
0.03 at 100 Hz, and 0.01 at 200 Hz.
`BandResponseModel` models each lowpass as its target smoothed by that lobe,
within 0.003 of the designed kernels from 44.1 to 192 kHz,
and the editor draws those realized band responses rather than the ideal targets.
The float partitioned convolution stays more than 135 dB below a double-precision direct convolution.

### Finite quadrature recovery

Recovery uses odd-length, Type III antisymmetric FIRs with the same half-length $H$ as the ordinary crossover kernels.
`designQuadratureKernel` samples an imaginary spectrum on the same four-times-half-length FFT grid.
Positive-frequency bins contain minus the target magnitude, conjugate negative-frequency bins contain plus the magnitude,
and the DC and Nyquist bins are zero.
The lowpass target is the ordinary crossover magnitude, while the fullband target is unity between the endpoints.
After inverse transformation and centering, the designer projects mirrored tap pairs onto exact antisymmetry,
applies the shared Blackman-Harris window, and stores each float tap with its exact negative partner.
The center tap stays zero. There is no DC normalization, because the quadrature impulse has zero sum.
Relative to the common delay, the useful positive-frequency response is approximately minus 90 degrees:
a cosine becomes a sine, and a sine becomes a negative cosine.

The design produces three quadrature lowpass kernels and a fullband quadrature kernel.
Its low band is the first quadrature lowpass.
The middle bands are differences of neighboring quadrature lowpasses.
The high band is the fullband quadrature output minus the highest quadrature lowpass.
For both Mid and Side, the bands sum to the fullband quadrature output, not the delayed original signal.
Each signal's ordinary and quadrature kernels share its raw spectral history.
The quadrature branch does not filter an already filtered or delayed band, so it is not a cascaded Hilbert stage.
Its fixed finite support adds no extra convolution delay or tail.
Latency remains $H+P$, with a tail of $\frac{H}{f_s}$.

Antisymmetry makes the quadrature response zero at DC and Nyquist.
The fullband filter tests bound gain error to 0.00055 from unity on logarithmic 20 Hz to 20 kHz grids,
with additional 20, 21, 25, and 30 Hz probes at 44.1, 48, 88.2, 96, 176.4, and 192 kHz.
The centered response remains quadrature within a real-component tolerance of 1e-12 on those probes.
These are sampled response bounds, not a continuous-frequency proof or a perceptual preservation guarantee.
The lowest legal 20 Hz crossover retains its finite transition and is not normalized as an ordinary DC-passing lowpass.
Finite-band quadrature is not lossless recovery, loudness matching, automatic gain compensation, or a peak limiter.
For arbitrary source phases, recovered Side can cancel with source Mid or add to it and raise peaks.
Quadrature reduces the channel bias of direct addition, where full $M+S$ recovery would simply select the original Left.
It does not make arbitrary Mid and Side signals orthogonal or preserve their combined power.
The overlapping crossover bands are amplitude-complementary, not an orthogonal energy decomposition.
Recovery is not invariant under swapping L/R, which reverses Side while leaving Mid unchanged.
Global polarity inversion remains consistent with the linear signal law for fixed controls.

### Partitioned convolution and latency

[`PartitionedConvolver.cpp`](../plugin-shared/dsp/PartitionedConvolver.cpp) implements uniform overlap-save convolution,
and the shared [`LinearPhaseBank`](../plugin-shared/dsp/LinearPhaseBank.h) owns the convolvers,
kernel slots, and delay line.
The processing partition $P$ is 256 samples and the transform size is $2P=512$.
Each kernel partition is zero-padded and transformed once during kernel design.
Each Mid or Side input partition is transformed together with the previous partition and retained in a spectral ring.
All three ordinary filters reuse that input transform and history.
The quadrature filters run in parallel on those same Mid and Side histories.
`isRecoveryActive` checks current and target Width/Recover ramps before deciding whether outputs are required.
This includes fades into and out of recovery, rather than only the settled parameter values.
If any stereo band can recover, the bank computes three quadrature lowpasses and the fullband output for Side.
It computes the corresponding Mid outputs only if an active or pending inversion can route Mid into recovered Side.
Selecting fewer bands changes their mix coefficients but does not currently prune individual recovery kernels.
When recovery is inactive, the bank skips all eight extra output convolutions but keeps both histories warm.
Activation therefore needs no second filter warmup, and neither meter visibility nor an open editor enables this DSP.
The exact-neutral shortcut still advances inactive Recover ramps, preserving later automation behavior.

For each filter, the convolver multiplies kernel partitions by appropriately delayed input spectra and accumulates them.
The inverse transform's second half is the next causal output partition.
Spectra use separate contiguous real and imaginary planes to make the multiply-add loop SIMD-friendly.
JUCE supplies the platform FFT implementation.

`MultibandImager::process` adapts any host block length by filling an input partition
while returning samples from the already computed output partition.
It never resizes buffers according to the incoming block length.
In linear-phase mode that adapter adds one partition of latency, giving $H+P$ reported samples.
At 48 kHz this is 4352 samples, about 90.7 ms.
A delay ring aligns the dry reference with the filtered signals before the partition output delay.
The finite tail beyond the latency-compensated endpoint is bounded by $\frac{H}{f_s}$ seconds.
Tail reporting remains conservative regardless of current gains or solos.

### Kernel replacement and offline rendering

Crossover requests are published as three atomic values protected by an even/odd sequence counter.
The design thread retries until it reads one complete request rather than a mixture of requests.
It builds the ordinary and quadrature `KernelSpectra` together in the inactive slot
and publishes `switchPending` with release semantics.

At a processing partition boundary, the audio thread acquires the publication,
convolves the same input history with both kernel slots,
and crossfades ordinary and quadrature outputs coherently over one partition.
All ordinary and recovered band differences use the same active-slot publication and fade progression.
After Mid, Side, and any active recovery outputs finish, it publishes the active slot
and releases the old slot for later redesign.
The callback swaps indices rather than moving or destroying allocated spectra.

With `isNonRealtime()` set by the host, the calling processing thread designs moved crossovers synchronously.
A mutex serializes that work against any design already in flight, and the background designer stands aside.
Realtime pending requests retain bounded slot ownership until their next partition handoff.
While minimum phase plays, the idle bank pushes no partitions,
so every block adopts finished kernels at once without a crossfade, and the designer moves on to the newest request.
A switch to linear phase then starts with the kernels of the latest crossovers.
Entering offline mode supersedes stale pending slots with the latest complete request before processing.
Returning to the active frequencies cancels obsolete pending work instead of replaying it.
Request identity is exact, so small accepted automation changes are not discarded by approximate display equality.
This makes offline results independent of worker scheduling, but deliberately allows allocation and locking offline.
It is not a real-time-safe mode switch policy for a host that mislabels its callbacks.

### Minimum-phase mode

[`MinimumPhaseSplit`](src/dsp/MinimumPhaseSplit.h) splits ordinary and quadrature Mid
and Side with four [`LinkwitzRileySplitter`](../plugin-shared/dsp/LinkwitzRileySplitter.h)
trees sharing one coefficient set, fourth- or eighth-order as Slope selects,
built from topology-preserving-transform state variable filters whose state stays bounded
while their coefficients glide.
Each band is the highpasses of every crossover below it and the lowpass above it.
The split writes the cumulative band sums as the lowpasses of the same `BandSignals` the linear-phase bank writes,
and the sum of every band as the reference,
so the imager's band differences, Solo, Delta, and exact-neutral copy work unchanged.
Neutral bands then sum to the reference, the input through the crossovers' allpasses,
with a flat magnitude but a phase that shifts with frequency.
The signal always passes the crossovers, so the output is not the input bit for bit at neutral settings.
The splitter designs a crossover above 95 percent of the Nyquist frequency at that frequency,
where prewarping would otherwise give unstable poles,
so low sample rates such as 8 kHz stay stable and every rate from 44.1 kHz up designs each crossover exactly.
The overlay model limits its crossovers the same way.
A block that leaves any filter history non-finite, such as after one NaN input sample,
clears every allpass and splitter state at its end, so the next block is finite again without a per-sample check.

Mid and Side use separate instances of the shared [`QuadratureAllpass`](../plugin-shared/dsp/QuadratureAllpass.h) design.
While some band's recovery is engaged, Mid and the ordinary Side pass its reference path,
so the recovered Side stays 90 degrees from them,
and engaging or releasing recovery crossfades between the direct and the allpass-filtered signals over 20 ms.
Crossovers glide over 20 ms, and the coefficients follow them sample by sample instead of swapping kernels.
Every filter runs on every sample, so engaging recovery or soloing a band needs no warmup.

The imager processes each host block in chunks of at most one partition with zero latency and no tail,
so band correlation, the meters, and the Post tap take variable-length chunks.
Bypass crossfades the processed output to the dry input, which is exact once settled.
A Phase or Slope change goes through the shared [`PhaseSwitch`](../plugin-shared/dsp/PhaseSwitch.h):
the output fades out over 10 ms, the new path starts cleared while it is silent,
and its input fades in over 10 ms.
The processor reports the latency of the selected mode through `latencySamplesFor`.
A change on the message thread publishes it at once, and a change from any other thread,
such as host automation on the audio thread, sets an atomic flag that a 50 ms message-thread timer polls
and publishes within one period, so the audio thread never notifies the host, locks, or allocates.
A preparation off the message thread sets the same flag,
so a publication computed from the previous preparation cannot leave the old rate's latency reported.

### Transparency, bypass, Delta, and Mono

Once neutral controls settle, the imager copies its reference directly:
the delayed original channel samples in linear-phase mode, and the allpassed input in minimum-phase mode.
Neutrality includes unity Width and no effective recovery contribution, as well as unity gains and centered Pans.
Recover alone at Width 1 or above does not make a contribution.
It still advances convolution history, including during kernel replacements,
so later processing changes have a warm filter history.
When correlation is disabled, exact-neutral partitions skip the unused output convolutions,
while retaining raw input spectra, delay history, control progression, and pending kernel publication.
Exact neutral Delta clears the output partition rather than reconstructing a nearly zero difference.
These shortcuts also operate during crossover crossfades.

Bypass supplies neutral routing, unity source gains, unity Width, Recover off, centered Pans, all bands audible,
and Delta off through the same ramps.
It does not skip processing or change latency.
In minimum-phase mode it also crossfades to the dry input, since the crossovers' allpass is not transparent.
Both the exposed host bypass parameter and `processBlockBypassed` use this path.

Delta subtracts the aligned reference from the processed result, including Width/Recover.
With solos active, its dry reference contains only the selected bands.
Mono runs last in `ImageControlProcessor`, before the Post analyzer tap.
It smoothly folds the full processed output to $\frac{L+R}{2}$ in both channels, including after Delta or bypass.
The saved, automatable `mono` parameter has version hint 5 and defaults to off for states without it.
Its 20 ms ramp applies identically in real-time and offline callbacks.
Preparation and reset initialize the blend from the parameter so an enabled fold applies from the first output sample.
Pre analysis remains the unprocessed input.

## Correlation, width, and peak meters

[`BandCorrelation`](src/dsp/BandCorrelation.h) measures each processed band's stereo signal
after routing, source trims, Width/Recover, Solo, and Pan,
before global Delta and Mono processing.
It reuses the existing ordinary and quadrature outputs and copies control smoothers for observation,
without advancing the audio path's ramps or adding another filter bank.
The measured values do not depend on the spectrogram's Pre/Post selection.

Each band accumulates exponentially weighted means, second moments, and a cross moment in double precision.
The integration time is 150 ms, with the per-sample weight derived from the prepared sample rate.
Centered covariance divided by the geometric mean of the two centered variances gives correlation.
Values are clamped to [-1, +1].
Insufficient power in either channel, including silence or a fully one-sided band, produces an unavailable NaN reading.

The same centered moments give each band's measured width, the Side to Mid RMS ratio, without extra accumulation:

$$
\sigma_M^2 = \frac{\sigma_L^2 + \sigma_R^2 + 2c}{4}, \qquad \sigma_S^2 = \frac{\sigma_L^2 + \sigma_R^2 - 2c}{4},
\qquad W_{measured} = \sqrt{\sigma_S^2 / \sigma_M^2}.
$$

Width 0 is mono, 1 means equally loud Mid and Side, and the Width parameter multiplies the ratio when Recover is off.
Width uses the same power threshold for Mid and Side.
Only Side power gives positive infinity, and neither gives NaN.
A one-sided band therefore has width 1 while its correlation is unavailable.

A fifth meter measures the full-band sum of the panned bands after the full-band stage,
still before output gain, Delta, and Mono, with the same moments, thresholds, and lifecycle.
Sharing the band pass means the full-band reading needs the band outputs that visible meters already compute.

The audio thread publishes one atomic float per meter per partition for correlation, and another for width.
These are independent meter readings, not a coherent multi-band transaction.

The Mid and Side peak meters measure the final output instead, after Mono, so they show what leaves the plugin.
Each callback raises an atomic per-signal maximum, which only the processing thread writes,
and the editor reads and clears it with an exchange once per refresh.
A raise racing that exchange can drop one block's peak, which a display refreshed every frame tolerates.
Peaks are measured only while an editor requests them, and disabling clears the held values.
The editor requests them whenever it is showing, because the collapsed rail also shows live peaks.

[`StereoHistory`](src/ui/StereoHistory.h) records the correlation and width readings of every band
and the full band on the message thread for the history graphs,
in one [`HistorySeries`](../plugin-shared/ui/HistorySeries.h) of two readings per meter.
A series aggregates them into 50 ms buckets holding each value's minimum, maximum, and last reading,
and retains the longest selectable span, 60 s, whatever span is shown, so changing the span needs no reset.
Time advances by the elapsed seconds between refreshes, not by frame counts.
Unavailable readings add nothing and leave gaps.
A step that is negative, not finite, or longer than 60 s clears it, and it is never serialized.
The editor clears it when neither the lanes nor the full-band panel shows it,
when metering stops, and when the monitoring generation changes.
[`StereoHistoryLane`](src/ui/StereoHistoryLane.h) draws one series over the selected span.
`historyBins`, shared with the series, folds the buckets into bins of at least one pixel,
fixed on the history clock rather than counted back from the newest reading,
so a bucket keeps its neighbours while the lane scrolls and long spans do not shimmer.
The lane draws each bin as translucent min and max envelopes behind the traces of the last values,
at fractional x positions from the history clock, so its painting cost follows its width.
It repaints on every display refresh while it has buckets, so it scrolls smoothly at the display rate.
The editor requests measurement only while its correlation row, history lanes, or full-band panel are visible
and the editor is showing.
Generation counters reject results from a callback finishing after its view was hidden or closed.
Lifecycle transitions invalidate published values, and callback timestamps expire stale readings
when a host stops calling without releasing resources.
Expiry is at least 250 ms and allows two prepared host blocks when those are longer.
Only the processing thread touches the accumulated moments.

The message-thread meter keeps the live marker immediate.
A yellow highlight with a narrow core and soft halo adds an exponential trend, with Persistence as its time constant.
The numerical readout and accessible value follow that trend by default.
`Smooth correlation numbers` binds the persisted `smoothCorrelationReadout` editor property, which defaults to true.
Disabling it selects live numerical and accessible values immediately, without clearing or advancing history.
A soft spatial field fills the range between recent observations and the live reading.
Each observation's coverage fades with a smoothstep age envelope, reaching zero at Persistence without an extra release tail.
A fixed 129-sample field has feathered horizontal edges and layered vertical glow, matching the spectrogram's soft treatment.
The exact extrema remain the minimum and maximum display-observed readings over the trailing Persistence duration.
They do not promise audio-thread extrema between display refreshes.
A fixed ring retains 1/120-second buckets of observed minima and maxima for the maximum Persistence window.
Each extreme keeps its actual observation time so the visual fade is continuous across bucket boundaries.
An extreme can remain in the exact range at most one bucket beyond its nominal expiry.
Shortening or increasing Persistence immediately selects a new window from that retained history,
without resetting the live value or trend.
Elapsed seconds, rather than frame counts or capped animation steps, drive smoothing and expiry.
Unavailable readings, hidden meters or editors, and processor lifecycle generation changes clear presentation history.
A display gap longer than maximum Persistence also reseeds it from the next valid reading.
The snapshot carries the existing lifecycle generation so resets between display refreshes cannot preserve old history.
History is never saved, and display smoothing does not change DSP accumulation or audio output.

## Analyzer transport and stream boundaries

The shared [`StereoSampleFifo.h`](../plugin-shared/analysis/StereoSampleFifo.h) owns fixed stereo audio storage
and a source epoch for each frame.
It uses `juce::AbstractFifo` with one producer, the audio callback, and one consumer, the spectrogram worker.
Storage is 32768 frames, with one slot reserved by the ring's full/empty convention.
Frames that do not fit are dropped rather than blocking processing.

An epoch encodes the selected input/output tap and a generation, with a transient unstable bit while publishing sample rate.
The callback captures the epoch before choosing Pre or Post and pushes with that same token.
Tap, rate, preparation, reset, clear, or analysis-enable transitions invalidate previous generations.
The worker discards stale frames and clears its analysis history before accepting the current generation.
No control-thread action resets FIFO indices or becomes a second consumer.

The worker drains in 4096-frame chunks, examines at most one storage capacity per pass,
and checks shutdown between chunks.
A faster-than-real-time producer therefore cannot keep a pass running forever.
It wakes on VBlank notification or a 50 ms fallback timeout, so the queue keeps draining when display refresh stalls.
When analysis is hidden or bypassed, it drains without running the FFT analysis.
Completion tickets let tests observe a finished pass without consuming audio themselves.

## Multi-resolution spatial analysis

The shared [`SpatialAnalyzer`](../plugin-shared/analysis/SpatialAnalyzer.h) retains stereo history
and runs the independent analysis tiers it is given at construction.
ImageControl gives it the six of `MULTI_RESOLUTION_TIER_LAYOUTS`.
At rates through 48 kHz, the window and hop sample counts are fixed.
**Window samples** is the number of recent audio samples per channel analyzed in each frame.
A longer window resolves nearby frequencies more finely but spreads changes over a longer history.
It excludes the zero padding used to interpolate the FFT spectrum.
**Hop samples** is the number of new audio samples per channel between successive analysis frames.
It sets the update interval, not the amount of history analyzed.
Because each hop is shorter than its window, successive windows overlap and reuse earlier samples.
The following durations are at 48 kHz, rounded to one decimal place:

| Frequency range | Window samples | Hop samples | Window duration (ms) | Approx. center lag (ms) | Update interval (ms) |
| --------------- | -------------- | ----------- | -------------------- | ----------------------- | -------------------- |
| 20 to 80 Hz     | 32768          | 2048        | 682.7                | 341.3                   | 42.7                 |
| 80 to 160 Hz    | 16384          | 1024        | 341.3                | 170.7                   | 21.3                 |
| 160 to 320 Hz   | 8192           | 512         | 170.7                | 85.3                    | 10.7                 |
| 320 to 640 Hz   | 4096           | 512         | 85.3                 | 42.7                    | 10.7                 |
| 640 Hz to 4 kHz | 2048           | 512         | 42.7                 | 21.3                    | 10.7                 |
| 4 to 20 kHz     | 1024           | 512         | 21.3                 | 10.7                    | 10.7                 |

Windows and hops double with each sample-rate doubling above 48 kHz.
Input writes stop at exact hop deadlines, so callback window endpoints do not depend on input span boundaries.
The reported frequency range is limited to 20 Hz through 20 kHz and available FFT bins below Nyquist.
These display windows do not add audio-processing latency.

### Analysis response timing

For window length $N$, hop length $h$, and sample rate $f_s$, the timing in seconds is

$$
T_{\mathrm{window}} = \frac{N}{f_s}, \qquad
T_{\mathrm{center}} \approx \frac{N}{2f_s}, \qquad
T_{\mathrm{update}} = \frac{h}{f_s}.
$$

Each frame analyzes the newest window ending at its audio endpoint, rather than looking ahead.
The Hann window weights samples near its middle most strongly and suppresses samples near its ends.
Center lag describes the approximate age of those most strongly weighted samples, not a fixed onset delay.
A transient therefore tends to become brightest as it reaches the middle of the window.
The next analysis deadline can add up to one hop to that response.
The lowest tier updates every 42.7 ms at 48 kHz, but represents 682.7 ms of history.
Its strongest transient response is roughly 341.3 ms behind the newest input,
which explains why bass appears to build more slowly than the upper frequencies.

After clearing history, each tier emits its first frame after one hop using zero-filled preceding samples.
It does not wait for a complete window of signal.
A newly sustained signal gradually fills the Hann-weighted history over one window duration.
How soon it becomes visible depends on level, frequency, display contrast, and the automatic reference.
Window duration is therefore not a guaranteed wait before the first visible point.

At 44.1 kHz the sample counts are the same, so all table durations scale by $\frac{48}{44.1}$.
The lowest tier then spans 743.0 ms, has approximately 371.5 ms of center lag, and updates every 46.4 ms.
Doubling window and hop sizes makes 88.2 kHz share those timings and 96 kHz share the 48 kHz timings.
Other rates use the actual scaled sample counts in the formulas above.

These are audio-time analysis durations, not measured end-to-end screen latency.
Host block delivery, FIFO backlog, worker scheduling, and the next GPU redraw add display delay.
Persistence retains previous observations and can make a change appear slower without changing analysis deadlines.
The Post tap also observes the processor's already-delayed output, unlike the Pre tap.

### Spectral estimation

Each tier packs left samples into the real part and right samples into the imaginary part of one complex FFT input.
The transform is twice the window length, providing zero-padding interpolation rather than additional true resolution.
Conjugate symmetry separates the two real-channel spectra.
A periodic Hann window and its time derivative are applied as three-tap spectral filters using bins two steps apart.
The derivative estimates instantaneous frequency for reassignment, bounded to the window's main-lobe neighborhood.
Reassignment changes where the point is drawn, not the source power assigned to it.

Stereo position comes from the channel magnitude ratio in dB through
[`StereoPositionCurve`](../plugin-shared/analysis/StereoPositionCurve.h).
The configurable midpoint maps to half the distance from center, and the edge setting maps to 99%.
Position and phase coherence average neighboring bins over a narrow one-thirty-second-octave interval.
Each point's brightness input remains its own normalized combined channel power.

Phase coherence is the real cross spectrum divided by the product of channel magnitudes.
It distinguishes in-phase and anti-phase content, while position alone cannot:
equal-level opposite-polarity audio remains centered.
This spectral coherence is not the same estimator as the time-domain centered correlation meters.

## Particle construction and GPU rendering

### Worker-side particles

[`SpectrogramParticleBuilder`](src/ui/SpectrogramParticles.h) maps each `SpectralPoint` to plot-relative position,
horizontal spread, linear-light color, size, emphasis, and haze share.
The horizontal scale is logarithmic or HTK mel, shared with overlays and input handling.
Position maps full left to the top, center to the middle, and full right to the bottom.

Points below -90 dBFS, before the tilt, are dropped and do not move the reference, so noise never shows.
Displayed level receives a 3 dB-per-octave tilt around 1 kHz
and is mapped into a 36 dB range below an automatic reference.
Content up to 24 dB below that range draws a dim haze, fading linearly in dB,
so faint extremes such as sub-bass and air differ visibly from silence.
The haze crossfades into the particle cores over the bottom quarter of the range,
where the contrast curve keeps the cores dark.
The reference rises immediately and falls at 12 dB per audio second, with a -80 dB lower bound.
This bound is separate from the lower -90 dBFS display gate,
so content between them draws dimly without scaling a quiet passage up to full brightness.
Frames carry their tier identity and absolute audio endpoint.
Simultaneous tier frames share a reference after all due peaks are observed,
and each tier retains its latest peak between updates.
The common release clock advances only once per endpoint, independently of tier count and input chunking.
Contrast emphasizes stronger points and increases toward the highs.
Frame-duration weighting and persistence compensation keep tiers with different hops from drawing at arbitrary brightness.
Colors are either a frequency palette interpolated in linear light or a phase-coherence blend.
Particle frequency colors are partially brightened towards an even luminance, keeping their hues,
so the dark red bass and blue highs are not much fainter than the yellow and green mids.
The overlays use the unmodified palette.
The resulting relative display is not an absolute output-level meter.

### Position profile

The `showPositionProfile` editor setting, false by default,
draws the profile over the left end of the plot, with the plot's vertical axis.
The frequency axis runs from `AXIS_MIN_FREQUENCY`, 16 Hz, a little below the lowest analyzed 20 Hz, to 20 kHz.
On the logarithmic axis the profile covers 16 to 24 Hz, so it overlaps the lowest content a little.
The mel axis has hardly any room there, so the profile covers a fixed 56 pixels.
The plot and its pointer geometry stay as they are.
The frequency colours span the analyzed frequencies, whatever the axis shows below them.
While the setting is off, the worker averages nothing.

[`PositionProfileAccumulator`](src/ui/PositionProfile.h) adds the level of each analyzed point to one of 128 position bins,
leaving out points below the -90 dBFS display gate.
A point between two bins shares its level between them, so a slow pan moves without steps.
Each tier keeps its own exponential average with Persistence as its time constant,
in which a frame's share is set by the tier's hop, and the profile is the sum of the tiers.
Steady content therefore reads the same whichever tier analyzes it, although the tiers run at different rates.
`PositionProfileExchange` passes the sums to the message thread through three buffers, so neither thread waits.

The profile empties on every clear request, source boundary, and sample rate change,
and the editor shows none while analysis is disabled.
When no audio has arrived for 250 ms, such as after the host stops processing,
the worker fades it in real time with the same time constant.
`positionProfileShares` spreads each bin over its neighbours with a Gaussian of 1.5 bins,
and returns the result in decibels below its peak over the `positionProfileRange` editor setting,
24, 36, 48, or 60 dB with a default of 36.
`SpatialSpectrogramView` paints it on the CPU as a translucent filled curve,
whose slopes keep it monotone between two bins, with a line only where it holds energy.
`positionProfileTicks` places level lines in the colour of the curve every 12 dB,
or every 24 dB where the range or the width would crowd them.

### Message-thread refresh and overlays

Every control lives in one content component that the editor scales to 100%, 125%, 150%, or 200% with one transform,
from the `editorScale` editor setting.
The resize limits, including the fixed compact height, are the content limits times the scale,
and the saved width and height are content sizes, so a scale change keeps the layout.
The divider measures its drag in its parent's coordinates, so the strips follow the pointer at every scale.

`ImageControlEditor` uses `juce::VBlankAttachment` rather than an always-running GL repaint loop.
Every refresh applies changed display settings, wakes analysis, advances hover/tooltip animations,
updates the correlation, history, and peak meter components,
submits plot geometry and elapsed fade time, and requests a GL frame.
Message-thread ValueTree notifications mark property-derived settings dirty.
Unchanged frames reuse their derived controls and worker settings, while visibility, bypass, and diagnostics remain live.
Effective analysis enablement also follows host/ancestor visibility and renderer availability.
Hidden or unavailable displays keep draining the audio queue without FFT or particle work.
Unchanged position-curve settings reuse their derived coefficients.
Large refresh gaps are capped for visual animation and fade progression.

`SpatialSpectrogramView` paints axes, grids, band regions, response guides, crossover lines, and status text.
The optional `maximizeSpectrogram` editor setting expands the plot to a two-unit panel inset,
with frequency and L/C/R labels overlaid inside it. Standard outside-axis gutters remain the default.
Both layouts share renderer submission and pointer geometry, and switching balances an active plot gesture.
The setting preserves window dimensions, row visibility, saved full-strip sizing, and sound settings.
Its separate `SpatialSpectrogramViewInput.cpp` owns hit testing and parameter gestures.
The plot itself is left unpainted so the GPU image beneath the components remains visible.
`BandStrip` owns APVTS slider/button attachments, including independent Width and Recover sliders,
and gain-only Link gesture behavior.
The shared `ChannelButtons` sit beside the Mid label in full strips and are disabled on mono input.
Band names and frequency ranges share a heading only when every band's text fits beside Solo and Link.
Otherwise all ranges move to the second line together, keeping the slider rows aligned.
Resizing and live range changes update that shared layout without committing numeric drafts.
Band names use embedded Roboto SemiBold at 16 logical units, with zero-border headings aligned to the slider labels.
Solo fits 16-unit artwork inside its unchanged 20-unit hit and focus target.
The `corner_radius` constants of `../plugin-shared/ui/PluginLookAndFeel.h` centralize surface radii,
including the 8-unit panels and 6-unit plot mask shared by the CPU cutout and GPU composite.
The independent shared `CorrelationMeter` components occupy columns aligned with those strips.
The optional `StereoHistoryLane` row below them uses the same columns.
Both draw across their full column, so their tracks and plots line up with the strip panels
and every row leaves the same gap between bands.
Its persisted `showStereoHistory` property defaults to false, leaving older projects without the lanes,
and `historySeconds` holds one of the selectable spans, falling back to 10 s for any other value.
`historyTraces` names the readings the lanes plot, `both`, `correlation`, or `width`,
and a missing or unknown name plots both.
Showing the lanes raises the minimum editor height by their height and grows a shorter window to it.
[`FullBandPanel`](src/ui/FullBandPanel.h) takes the right side below the header and the toolbar,
either open at 260 pixels or as a 44-pixel rail, and everything else lays out in the remaining width.
Its sliders bind through `HistorySliderAttachment` like the band strips,
so local edits enter undo history and host automation does not.
The persisted `showFullBandPanel` property defaults to false, leaving older projects with the rail.
Opening the panel raises the minimum editor width by the difference from the rail and widens only a narrower window,
and with the spectrogram hidden the fixed height also fits the panel's sliders and peak meters.
The panel shows its correlation meter and full-band history lane only while the remaining height fits them.
The persisted `showFullBandHistory` property defaults to true and hides the lane without changing the editor size.
Its `DisplayDisclosure` sits above the lane, or as a labelled restore row at the bottom of the panel,
and the editor highlights it with its other section handles.
The peak meters stand as vertical bars around the scale, with their readouts below,
while the rows below leave them 140 pixels, where the lane takes at most 140 pixels.
Otherwise they lie over a horizontal scale and the lane takes the height that is left,
so hiding the lane turns the meters vertical in all but the shortest panels.
`PeakMeter` runs its ballistics on the message thread from elapsed seconds:
a bar with instant attack and a 24 dB/s release, a peak-hold marker with a 1 s hold and a 12 dB/s release,
and a held-peak readout that a click resets.
Its accessibility value changes only with the readout or silence, not with every frame of the falling bar.
The meter range spans the straight part of a track, which continues past both ends with its rounded end.
`PeakMeterScale` spans exactly that part of the tracks, with a tick every 6 dB
and the numbers that fit without overlapping, each centred on its tick.
In the rail its ticks reach from the two tracks toward the numbers between them,
and the 0 dBFS ticks continue the meters' 0 dBFS lines in their stronger colour.
Compact layout and row visibility preserve the saved expanded editor height.
The shared [`DisplayDisclosure`](../plugin-shared/ui/DisplayDisclosure.h) draws a line chevron
that stays visible in a quiet colour and points the way its section closes, upward, downward, or to a side,
and fades a tab in behind it while the pointer is near.
The resting chevron keeps a contrast of at least 3 to 1 against the window and panel backgrounds of both themes.
A narrow proximity region retargets the fade immediately, with a bounded 100 ms fade-out after exit.
Hidden sections retain labelled restore rows across the width beside the full-band panel, without adding a display toolbar.
The history handle keeps the right end of the band controls action row in both states,
a chevron while the lanes are shown and a small `History` label while they are hidden,
so the default layout keeps its height.
Pointer-acquired focus stays quiet, while keyboard traversal has a local neutral outline.
The look and feel skips the managed focus outline of a component that a recent pointer press focused,
and draws a fainter one around glyph buttons such as chevrons, whose bounds are larger than their glyph.
Each centered chevron sits in free space above its section: in the padding above the plot,
in the gap above the correlation meters, and in the action row above the band strips.
None of them overlaps content, and the controls target stays clear of editable values.
The divider grip is hidden until hover, dragging, or keyboard focus,
and parts around the correlation handle that shares the middle of the divider.
Spectrum Left/Right keys move a hovered crossover or proportionally move a whole band.
Ordinary steps use ten percent of the crossover or geometric band-centre frequency, and Shift uses one percent,
with each reference-frequency step bounded to 1–1000 Hz.
The band-control disclosure switches to 50-unit compact strips with Solo
and the three channel switches above the Mid, Side, Width, and Pan values.
Both layouts reuse the same controls and attachments.
Focus stays on visible controls and moves to Mid if the focused control disappears.
Its persisted `compactBandControls` choice defaults to false, leaving legacy projects in the full view.
Compacting retains the window dimensions and saved full-strip height, releasing the remaining space to the spectrogram.
The value row uses suffixes and directional pan text, without band headings.
Its values and inline editors use embedded Roboto Mono SemiBold, with measured widths for complete signed values.
Wider columns use full inline control names based on measured text widths, never a separate label row.
The brand title uses embedded Roboto SemiBold rather than synthetic font weight.
With the spectrogram hidden, the fixed-height editor instead follows the compact strip height.
A/B and preset controls reuse the same live toolbar when the header's controls and minimum preset width fit.
The dedicated second row closes automatically while inline and returns only when its saved visibility preference is on.
Automatic placement never changes that preference or the saved expanded height.
The preset name field is capped at 320 pixels in either placement.
Preset identity appears only in the selector, leaving the brand title unchanged when the row is hidden.
`ControlSlider` separates numeric text from fixed display units in its plugin-local value label.
The inline editor shares the readout's font and placement.
Up/Down uses the slider's ordinary fine/coarse nudge path.
Wheel input over the focused numeric editor uses the slider's wheel accumulation and Shift steps,
with the same host and history gestures.
It retains numeric editing after a changed value. Substep and clamped events preserve the uncommitted text.
`SettingsPanel` opens with the shared `ProcessingSettings` section,
whose Phase and Slope choices bind through `HistoryChoiceAttachment`, so a selection is an undoable sound edit,
and Slope is dimmed while linear-phase mode leaves it without effect.
Every other control of the panel edits only the editor state,
except the theme, which every editor of both plugins shares through `ThemePreference`.
The texts, options, and stored values of the panel's choices and toggles come from the descriptors in
[`ui/SettingsChoices.h`](src/ui/SettingsChoices.h) and
[`plugin-shared/ui/SettingsChoices.h`](../plugin-shared/ui/SettingsChoices.h).
It uses natural content height up to the editor's available bottom edge,
bounds any remaining scrolling content to that space, keeps focused controls visible,
validates numeric tokens, and scopes appearance reset separately from sound, visibility, and geometry.
Choices with two or three options are `RadioChoice` rows of radio buttons, so every option stays visible.
The modal Settings callout admits pointer events only to its opener,
so a repeat click completes the ordinary release-driven close action without reopening.
It is a child of the editor's content, like the tooltip bubble, and shows over the particles.
Its Keyboard shortcuts button and F1 enter a shortcuts submenu inside the same callout.
Below it, a footer line shows the version, the UTC date, and the short commit of the build,
from the `BuildInfo.h` that CMake generates when it configures, and reconfigures when the commit changes.
Back or Escape returns to preferences without losing their scroll position or changing sound.
The stereo-position overlay starts at the plot's right edge, leaving the centre-to-edge mapping visible beside Settings.

### Particle rendering

[`ParticleQueue`](../plugin-shared/ui/particles/ParticleQueue.h) receives particles from the worker
and frame settings from the message thread.
A mutex protects pending work, never the audio callback.
Particles accumulate in a bounded queue, and elapsed fade is bounded until the render thread consumes it.
The renderer swaps vector storage for reuse instead of copying the whole queue each frame.

The renderer is attached to the whole editor and receives the plot in the editor's coordinates.
The picture lies below everything that JUCE draws in the window, so any component can show over it.
No backend includes the editor scale, which transforms only the content, in its own scale,
so the editor passes the scale to the renderer to multiply the particle sizes, the corner radius, and the outline width.

The picture is a layer of its own that the system composes behind JUCE's drawing.
`ComponentPeer::setNativeUnderlay` of the JUCE fork puts it there,
and `SpatialSpectrogramView` makes its plot transparent with `openParticlePlot` before it paints the overlays.
It does so only while `ParticleRenderer::isPictureShown` holds, and paints the plot background otherwise.
This has two requirements:

- The editor is opaque, because a window with transparency has no place behind its surface.
- No component that contains the plot is translucent or buffered to an image,
  because JUCE would then blend the opening with what is behind that component.

The message thread places the layer once per display refresh, and the render thread draws into it.
A slow frame delays the picture instead of the editor, and the work of skipped frames adds up in the queue.

With Direct3D the layer is a swap chain behind JUCE's Direct2D surface.
The swap chain holds at most one frame and signals when it takes the next one.
The renderer needs a graphics card with Direct3D feature level 11.0, because the processor is too slow for the particles.
A lost device, such as after a driver update, is replaced at the next frame, and the picture starts empty.
While no device works, the renderer is unavailable and the editors request no frames,
so the presenter tries again once a second as long as the plot is shown.
A window that JUCE does not draw with Direct2D cannot hold the swap chain, so the plot says that it is unavailable.

With Metal the layer is a `CAMetalLayer` behind the one that JUCE's own Metal renderer draws into,
which `JUCE_METAL_RENDERER` in [`ParticleBackend.cmake`](../plugin-shared/ParticleBackend.cmake) enables.
Both layers are tagged as sRGB, so the panel around the rounded plot corners has one colour in both.
The message thread also moves the layer to another window when the editor gets one,
and publishes the size, the scale, and whether macOS shows any part of the window.
The render thread waits for the next picture of the layer before it takes the pending particles,
so a frame shows the newest ones.
While the window is covered it draws only the accumulated picture, so the trails are complete when it shows again.
Closing the editor removes the layer, joins the render thread, and waits for the last frame on the GPU.

The frame pipeline is:

1. Size the accumulation target in physical display pixels and retain its image across a successful resize.
2. Multiply the previous accumulation by an exponential persistence fade.
3. Add instanced Gaussian particle sprites, with sharp cores and emphasis-dependent halos,
   sharing each particle's weight with a wide, coreless haze Gaussian by its haze share.
4. Downsample into five glow levels and upsample additively to build bloom.
5. In solid mode, retain a smooth density field for translucent layers and contour treatment.
   A style can bound the field by the energy right around each pixel, as MS Control does,
   so a dense line stays as thin as its particles.
6. Composite accumulated energy and glow with exposure, tone mapping, background, and rounded plot edges.

macOS uses half-float accumulation textures.
Windows uses full-float textures, or half-float ones on a graphics card that cannot blend full floats.
A failed shader or render target marks rendering unavailable, leaving processing and ordinary controls usable.
Later frames try again, so a plot size that fits restores the spectrogram.
Debug builds report the GPU time of a frame, from the finished Metal command buffer
or from Direct3D queries read several frames later, so the timing never waits for the GPU.

Both backends draw the same picture from the same particles.
On Windows, `ImageControlRenderBenchmark --picture` and `benchmarks/compare_pictures.py` compare the pictures of two builds.
No production DSP depends on a graphics device.

## Saved state and host threading

`getStateInformation` writes JUCE binary XML containing the APVTS parameter tree,
comparison state, and an `EditorState` child.
Editor properties include links, analysis mode, display preferences, correlation visibility, the editor scale,
the content dimensions in logical pixels, and divider height.
Live analysis, meter history, and GPU contents are not persisted.
Mono is persisted with the other audio parameters.
Missing editor properties restore from deterministic defaults, independently of the instance's previous edits.
Missing audio parameters use their declared defaults through APVTS.
Detached restore targets expose the actual clamped and snapped parameter values during reentrant save callbacks,
while retaining the original request separately to avoid repeated skew rounding and preserve preset provenance.
A host recall cancels pending band and Output numeric drafts even when the restored values are unchanged.
Older states without Width or Recover load unity Width and Recover Off, preserving their existing gain-driven sound.
There is no gain-derived Width migration, so unequal saved Mid/Side gains remain independent source trims.

The live editor `ValueTree`, its retained copies, and bound `juce::Value` objects belong exclusively to the message thread.
Host state callbacks use a detached binary editor snapshot under `editorStateMutex`.
A separate recursive state mutex serializes host saves/restores and local processing commands,
and allows synchronous reentrant host save requests.
These APIs allocate and lock and are not intended for real-time processing callbacks.

An off-thread restore publishes its snapshot and analyzer tap immediately, restores APVTS parameters,
and posts an `AsyncUpdater` for message-thread application.
It never waits for message dispatch, avoiding a host worker/message-thread join deadlock.
`getEditorState` also flushes pending restores before returning on the message thread.
The live tree keeps its identity while properties are replaced, preserving component bindings.

Snapshot publication defines ordering.
A later restore replaces the complete pending snapshot.
A later UI property callback patches only that property, preserving unrelated settings from a queued restore.
No-op assignments with no ValueTree notification do not override pending values.
Restore-generated callbacks neither mark the host dirty nor republish intermediate tree properties.
Ordinary user property changes publish the snapshot and notify the host of non-parameter state changes.
The host must finish all in-flight state, editor, async, and audio callbacks before destroying the processor.

## Validation and performance boundaries

Tests exercise the ordinary processor and components, not a separate DSP model.
Independent direct convolution expectations, analytical signals, exact neutral output checks,
and host lifecycle tests establish different parts of the contract.
The suites cover arbitrary blocks and sample rates, endpoint tails, Mono/Delta/bypass interactions,
correlation, FIFO wrap and generation changes, interrupted gestures,
state migration, and concurrent host state callbacks.
Accessibility checks use native component peers, without screenshot assertions.
[CrossoverTests.cpp](tests/CrossoverTests.cpp) checks quadrature taps against independent analytical expectations.
It uses sine sums and cotangent impulses.
It also measures endpoint zeros, sampled response, and complementary recovery bands.
[RecoveryTests.cpp](tests/RecoveryTests.cpp) checks analytical signal laws, source trims, arbitrary blocks, ramps,
warm activation, crossover handoffs, reset, finite tails, polarity, and adversarial cancellation.
Host and control tests cover parameter indices, old-state defaults, headless real-time/offline processing,
Post analysis, independent gestures, and initialization from the first FIR pre-ring.
[MinimumPhaseTests.cpp](tests/MinimumPhaseTests.cpp) checks the minimum-phase mode:
causal impulse responses, the band magnitudes against the analytical Linkwitz-Riley laws, a flat band sum,
silent Delta, exact settled bypass, block-split and offline independence, stability at every sample rate,
and the faded switches with their latency publication.
[EditorScaleTests.cpp](tests/EditorScaleTests.cpp) checks the scaled resize limits and layout,
the compact height lock, the divider drag, and the restored scale.
These numerical contracts do not establish the subjective sound of recovered reverb or transient detail.

`../cmake/Verification.cmake` adds plugin-specific sanitizer, libFuzzer, or source-coverage instrumentation.
CI runs Debug and Release builds and tests on macOS and Windows, pinned pluginval validation,
macOS AU validation, and, on macOS only, clang-tidy, AddressSanitizer, UndefinedBehaviorSanitizer,
ThreadSanitizer, RealtimeSanitizer, state codec fuzzing, and coverage.
It builds the console tools and checks their `--help`, but runs no benchmarks.
Source coverage does not establish GPU correctness or packaged-host integration.
The current unit environment exercises little of the renderer's actual GPU drawing path.

`ImageControlBenchmark` measures full callbacks and isolated imager, analysis, particle, and overlay costs.
It varies rates, block sizes, processing modes, correlation, analysis load, and paced crossover requests.
The baseline workloads explicitly set Width 1 and Recover Off.
Matched narrowed workloads compare recovery Off, selected bands, and all bands,
with correlation and analysis variants and paced moving-crossovers cases.
Two minimum-phase workloads run the panned band workload through the zero-latency crossovers,
without and with recovery.
Direct imager probes cover centered/panned workloads and the same recovery comparisons.
An isolated batched setter probe measures unchanged and changing `setWidths`/`setRecoveries` pairs,
excluding the untimed processing used to advance ramps and observe results.
Separate analyzer and captured-frame particle probes isolate worker-side costs.
Hovered overlay probes exercise response geometry,
while `--focused` selects those probes and small Solo/Delta callbacks.
These probes are available for local use only.
They are observations, not performance improvement evidence without a matched baseline.
`test-signals/generate.py --group listening` supplies deterministic synthetic decays, pure-Side sweeps/combs,
phase/adversarial pairs of both signs, and left/right hard-panned transients with bass for manual comparisons.
Those generated inputs do not establish that any listening evaluation has taken place.
Reported p50/p95/p99/max values describe observed callback work, not an audio-device scheduling guarantee.
GPU drawing, native compositor work, and physical device deadlines are outside those CPU measurements.
The VST3/AU comparison benchmark instead measures end-to-end CLI rendering and validates every 16-bit PCM output.
It cannot establish float-level output identity or isolate DSP cost from host and file I/O.

Real-time plugin code avoids application heap allocation and kernel destruction during normal callbacks,
but third-party wrappers and FFT implementations require separate inspection and validation.
An additional real-time checker has observed first-use thread-local allocation in the JUCE VST3 automation wrapper.
Passing throughput tests or wrapper validation must not be described as proof of allocation-free automation.

`cargo xtask plugins-rtsan` startup-links the selected Homebrew LLVM RTSan runtime into a dedicated test host.
Direct processing and built VST3 probes check first callbacks on fresh threads, without unmarked processing warmup.
The direct cases include active minimum-phase mono and stereo callbacks
and the faded switches between the phase modes and slopes.
Preparation, test coordination, assertions, and intentional offline kernel design stay outside marked regions.
The host verifies one loaded RTSan runtime before checking the exact build-tree bundle.
Clean callback cases reject every detected violation.
Known host/wrapper findings are explicit `BLOCKED` audit contracts,
matching unsafe call names and callback stacks rather than suppressing those calls.
Per-case stdout, stderr, and outcome records remain under `build/plugins-rtsan/realtime-artifacts/`.
The checks detect exercised intercepted calls, not deadline compliance,
arbitrary plugin safety, or every atomic spin loop.
