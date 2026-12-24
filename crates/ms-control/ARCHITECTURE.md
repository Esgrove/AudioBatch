# MS Control RS architecture

MS Control RS processes one track in Mid and Side, with zero latency by default.
[README.md](README.md) covers its purpose, its differences from the C++ plugin, and the commands.
The [shared architecture](../plugin-framework/ARCHITECTURE.md) describes the instance,
the host adapters, saved sounds, presets,
the crossover filters, the native editor, and the particle renderer.
This document describes what MS Control RS adds.

## Crates

- [`ms-control-dsp`](../ms-control-dsp/src/lib.rs) owns the strip,
  its controls and meters, and the analysis of the stereo scope.
  It knows no plugin format, saved state, or GUI framework.
- [`ms-control-plugin-rs`](src/lib.rs) owns the identity,
  the parameters, the state document, and the editor.
  [`plugin.rs`](src/plugin.rs) implements `PluginDescription`, through which every format reaches the strip.

The bundler of the task runner, [`audiobatch-xtask`](../xtask/src/bundle/mod.rs),
packages this plugin like ImageControl RS.
On macOS it builds the Audio Unit from the [project](../plugin-framework/au/CMakeLists.txt) that both Rust plugins share,
with `IMAGE_CONTROL_AU_PRODUCT=ms-control`.
The qualification host of that project covers only ImageControl RS, so only the strict auval run of `cargo xtask install --validate` checks the component of MS Control RS.

## Signal flow

[`StripProcessor`](../ms-control-dsp/src/processor.rs) processes one frame at a time:

1. The swap and the polarity switches act on the input, before any filter.
2. Mid and Side take their gains, Side its Width, and Recover adds the removed Side to Mid, shifted by 90 degrees.
   A split stereo band first swaps Left and Right,
   then applies its polarity switches to both ordinary and quadrature signals.
   Its trims multiply the global gains and Width. Delta keeps the unmodified split as its reference.
3. Pan, the output gain, Delta, Listen, the Bypass crossfade, and the mono fold follow, in this order.
   [`stages.rs`](../ms-control-dsp/src/stages.rs) holds these stages, which keep no history.
4. The meters and the queue of the open scope read the final output and never change it.
   Listen Side plays Side on both channels, and the queue turns the right one back to the opposite polarity,
   so the scope shows Side in its own direction.

Every control glides over 20 ms from the sample of its host event.
The strip advances its glides per sample, so neither the block size nor offline rendering changes the output.
A stage whose controls have settled at neutral returns its input exactly.

### Phase modes

[`minimum_phase.rs`](../ms-control-dsp/src/minimum_phase.rs) has no latency.
It uses the shared Linkwitz-Riley splitters and the quadrature allpass pair.
A strip whose bands in use have neutral trims, no channel changes and no muting solo skips the crossovers,
so neutral settings return the input bit for bit for every band count.
A change of the band count crossfades between splits, and a split that becomes audible starts with a clear history.
Delta subtracts the input behind the same filters, so it plays only what the controls change.

[`linear_phase.rs`](../ms-control-dsp/src/linear_phase.rs)
runs the same stages on the output of the shared crossover bank, behind its latency.
Neutral settings return the delayed input bit for bit.
The bank and its design worker exist from preparation until release, and this mode is silent without them.

The shared phase switch fades the output out, changes the path while it is silent, and fades the new input in.
Both paths then start without history.

### Layouts

Mono to mono, stereo to stereo, and mono to stereo are supported.
Mono to stereo processes the input as two identical channels.
Both mono input layouts ignore the per-band channel switches without changing their stored values.
A mono input has no Side, so nothing recovers from it, and a mono output has no Side, Pan, or scope.
The processor publishes its layout, and the editor dims the controls without an effect.

A block that a host sends before the first preparation is processed as if prepared for 48 kHz with minimum phase,
and is silent with linear phase.
An unusable sample rate falls back to 48 kHz.

## Parameters and state

[`params.rs`](src/params.rs) lists the 48 parameters in the host order of the C++ plugin.
Their positions are persistence and automation contracts, and a new parameter is appended.
The band count, Phase, Slope, and Pan Law are not automatable.
Listen, Bypass, Delta, Mono, and the band solos audition the result,
so sounds, presets, A/B, and undo leave them alone.

[`state.rs`](src/state.rs) stores one JSON document at version 2:
every parameter, both comparison slots with the origins of their presets, the editor size and scale,
and the choices of [`editor_preferences.rs`](src/editor_preferences.rs).
Version 2 adds the per-band channel switches at ids 36 through 47.
Older projects, comparison slots and presets default all twelve switches to off.
It rejects unknown fields and values outside their ranges, and a rejected document changes nothing.
[`tests/documents/`](tests/documents/) pins the saved formats.
Older documents also hold the width of the controls, which is read and dropped,
and a height below the smallest one, which grows to it.

## Editor

[`editor.rs`](src/editor.rs) holds the Iced program, its messages, and its state,
on top of the shared [editor parts](../plugin-framework/ARCHITECTURE.md#editor-parts).

- [`layout.rs`](src/editor/layout.rs) places every card and control without any widget.
  The cards share the whole window, from 740 by 512 to 2040 by 1200 units, and four bands fit the smallest height.
  The height per band decides whether its sliders stand on one line, on two, or each on its own.
  An open scope stands beside the cards or below them, where its shorter side is longer.
  In a window too small for both, it takes the place of every card but Meters.
  The Placement setting fixes one side instead, where the scope shrinks before it covers the cards.
  The toolbar stands in the header from a width of 1030 units.
- [`view.rs`](src/editor/view.rs), [`cards.rs`](src/editor/cards.rs),
  and [`settings.rs`](src/editor/settings.rs) build the widgets.
- [`choices.rs`](src/editor/choices.rs) and
  [`scope/options.rs`](src/editor/scope/options.rs) describe every setting once,
  for Settings and the menus.
- [`menus.rs`](src/editor/menus.rs) lists the rows of the context menu of each element.
- [`effects.rs`](src/editor/effects.rs) knows which controls have an effect in a layout.
  The others are dimmed and keep working.

The size of the window belongs to the user and the host.
Neither the band count nor the scope changes it.
Only a restored project and a change of the editor scale ask the host for another size.
A crossover shows the frequency that the processor applies, which its neighbors can move.
The meters take one set of readings for each frame, whichever meter draws first.
Closing the window switches off the metering and the scope queue.

### Stereo scope

An open scope owns a [`ScopeFeed`](src/editor/scope/feed.rs), and closing it drops the feed.
While the picture moves, the audio thread copies its final output into a bounded queue,
and drops frames when the queue is full.
[`ScopeAnalysis`](../ms-control-dsp/src/scope/analysis.rs) reads the queue on the thread of the editor,
once for every frame of the window, so the scope has no worker thread.
A pause and a mono output stop the queue, the analysis, and the requests for frames.
A paused scope keeps its picture, and a mono output shows an empty plot.
Resuming starts a new stream, so audio from before the pause never shows.

[`ScopePicture`](src/editor/scope/picture.rs) hands the particles to the shared
[particle renderer](../plugin-framework/ARCHITECTURE.md#particle-renderer).
At most as many particles wait as one frame can draw, and newer ones replace the oldest.
[`plot.rs`](src/editor/scope/plot.rs) draws the guides, the labels, the Mid/Side history,
and the position histogram over them.
The history and the histogram need no particles, so a plot that shows only them has no particle passes.

## Verification

- The tests of `ms-control-dsp` check the strip against analytical signals, exact neutral output,
  and the independence of the output from block sizes and offline rendering.
- [`tests/contracts`](tests/contracts/main.rs) checks the parameter table, the state,
  and the presets against literal expectations, and drives the VST3 and CLAP interfaces in every layout.
- [`tests/realtime.rs`](tests/realtime.rs) counts the heap calls inside the audio callback in every layout
  and phase mode, through every transition, and with a drained and a full scope queue.
  A build with `--cfg audiobatch_rtsan` marks the same callbacks for RealtimeSanitizer,
  which `cargo xtask plugins-rust-rtsan-ms-control` runs after an allocation control.
- The tests beside the editor drive its messages with a recording host and without a window or a GPU.
  The ignored test in [`snapshots.rs`](src/editor/snapshots.rs) writes pictures of the editor for looking at them.
- [`tests/fuzz_contracts.rs`](tests/fuzz_contracts.rs)
  runs the contracts of the `ms_control_documents` target in [`fuzz`](../../fuzz/Cargo.toml).
- The `ImageControlParity` host of the C++ project compares the packaged VST3s of both versions in every layout
  and phase mode.
