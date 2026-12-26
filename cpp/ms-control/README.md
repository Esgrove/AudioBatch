# MS Control

A Mid/Side utility for single tracks, zero-latency by default,
built with JUCE as a companion to [ImageControl](../image-control/README.md).
Available as a VST3 for macOS and Windows, and an Audio Unit for macOS.
ImageControl usually sits on the master bus before the limiter.
MS Control goes on individual tracks, for a quick Mid boost, a narrowing, or a pan.
It keeps ImageControl's control semantics for Mid, Side, Width, Recover, and Pan,
and the same A/B comparisons, user presets, and plugin-local undo,
without the fixed four bands or, by default, ImageControl's latency.
An optional stereo scope takes the place of ImageControl's spectrogram.
The [user guide](../../docs/user-guide/ms-control.md) explains the controls, the displays, and the calculations.
See [ARCHITECTURE.md](ARCHITECTURE.md) for the signal flow, the recovery and band designs, and the threading.

## Key features

- Mid and Side source gains from Off (-60 dB) to +12 dB, then Width from 0 to 2.
- Recover from 0% to 200%, which adds a quadrature-rotated share of the Side that Width below 1 removes to Mid,
  as in ImageControl. Side Off prevents recovery, while Mid Off leaves recovered content audible.
- Pan after Width and Recover, with a Pan law choice in Settings:
  Transfer moves the signal of the attenuated channel into the receiving one, as ImageControl does,
  and Balance only attenuates.
- Bands 2, 3, or 4, two by default.
  Each band adds Mid, Side, and Width trims that stack on the global controls,
  split by crossovers that default to 120 Hz, 500 Hz, and 5 kHz.
  Recover and Pan stay global.
- Swap L/R, then invert either channel's polarity at the input or independently in each band before its trims.
  Recover uses the Side signal after routing.
- Output gain from -24 dB to +12 dB.
- Listen: Stereo, Mid, or Side.
- Delta, which outputs only what the processing changes, and Mono, which folds the final output to mono.
- Solo for each band, to hear one or several bands alone.
- Click-free Bypass, exposed as the host bypass parameter.
- Mid and Side peak meters, a correlation meter, and a Side to Mid width readout of the output.
- An optional stereo scope of the output with five displays, shown one at a time or four in a grid.
- Mono to mono, stereo to stereo, and mono to stereo layouts.
- Zero-latency Linkwitz-Riley crossovers at 24 or 48 dB/oct by default,
  or ImageControl's linear-phase crossovers with its latency.
- A bit-exact pass-through at neutral settings, with any band count in both phase modes.
- A dark and a light theme, shared with ImageControl, and an editor scale of 100%, 125%, 150%, or 200%.

Every control glides over 20 ms from the first sample of the block that changed it,
so real-time and offline renders give the same output for any host block size.
The band count, Phase, Slope, and Pan law are not automatable.
They change from the editor, a preset, A/B, undo, or a state restore, and crossfade between topologies.
Bands above the current count keep their trims and routing settings but have no effect.
See [Parameters.h](src/Parameters.h) for the parameter ids, ranges, and defaults.

## Layouts

Both mono input layouts disable band routing but retain its settings.
Mono to stereo processes the input as a stereo signal with identical channels, so it has no Side.
Mid, Pan, and the input polarity switches act as on a dual-mono stereo track,
and the editor dims Side, Width, Recover, Swap, and the band Side and Width trims.
Inverting one channel makes the signal pure Side, so the editor dims Mid and the band Mid trims instead,
and Swap stays dimmed.
With Transfer, a fully panned mono track peaks 6 dB higher in the receiving channel.
With Balance, it keeps its level there.
Mono to mono applies Mid, the band Mid trims, Output, and Invert L, and dims every stereo control.

## Phase behavior

`Phase` chooses Minimum, the default, or Linear.

Minimum trades ImageControl's linear phase for zero latency and no tail.
With the crossovers skipped and Recover at 0%, every path is a per-sample matrix, so the phase is unchanged.
While Recover is above 0%, Mid and Side pass through an IIR allpass network,
which shifts the phase of the whole signal with frequency but keeps its magnitude.
Turning Recover on or off crossfades between the dry and allpass paths over 20 ms, which can briefly comb filter.
The signal skips the crossovers while all active bands have neutral trims and routing and no Solo mutes a band.
Changing any of those conditions crossfades the crossovers in over 20 ms.
Their bands sum to an allpass with a flat magnitude that shifts the phase with frequency.
`Slope` chooses fourth- or eighth-order Linkwitz-Riley crossovers, 24 or 48 dB/oct.
Delta subtracts the input passed through the same allpass networks, so it plays only what the controls change.
With soloed bands it subtracts only those bands of the input, so it plays what changes in them.
The recovered signal follows ImageControl's law with a different filter,
so the two plugins agree on control semantics, not on sample values.

Linear runs the bands through ImageControl's linear-phase crossovers,
whose bands sum to the input delayed by the latency, about 90 ms at 48 kHz, which the plugin reports to the host.
Recover adds a quadrature copy of the routed Side without shifting the phase of the ordinary Mid and Side.
At neutral settings the output is the delayed input, bit for bit, with any band count,
and Delta subtracts the delayed input.
Slope has no effect there, and Settings dim it.

Changing Phase or Slope fades the output out over 10 ms, switches while it is silent,
and fades the input of the new path in over 10 ms.
The host learns a new latency at once, or within 50 ms when Phase changes off the message thread,
such as during a state restore on a worker thread.

## Editing and presets

The header holds Settings, Undo and Redo, the Listen buttons, Mono, Delta, and Bypass,
and the A/B selector with its copy action and the preset menu.
The selector and the preset menu stand between them in a wide window, and in a row of their own in a narrower one.
Listen plays the Stereo output, or its Mid or Side alone on both channels.
Delta and Mono are separate switches that combine with it:
Delta with Listen Mid plays what the processing changes in Mid, and Mono folds whatever plays, also while bypassed.
Cards group the controls below them: Input with Swap and the polarity switches, Levels with Mid and Side,
Image with Width and Recover, Output with Pan and the output gain,
Bands with the band count and one row per band with Solo, channel switches,
and trims, and Meters with the output readings.
Soloing every band plays the same as soloing none.
The window resizes freely from 740 by 512 to 2040 by 1200 pixels at a scale of 100%,
and neither the band count nor the stereo scope changes its size.
Extra width goes to the sliders and the peak meters, and extra height mostly to the bands,
whose sliders move from one line to two lines and then to a line each.
The peak meters take most of the Meters card, and all the width beyond the largest size of the correlation meter.
The controls share ImageControl's slider gestures:
double-click to reset, Shift for fine steps, the arrow keys, and numeric entry.
Command Z undoes, Command Shift Z or Command Y redoes, Command B toggles Bypass, Command D toggles Delta,
and Command comma opens Settings, with Control in place of Command on Windows.
A right click, a Control-click on macOS, Shift+F10, or the Windows menu key opens the context menu of an element,
the one under the pointer or the one with the keyboard focus.
Every menu ends with the theme, the editor scale, and Settings.
Sliders and switches offer a reset and the host's own items, Pan adds the Pan law,
and the crossovers, the Bands card, and the band count add Phase and Slope.
The meters offer a peak hold reset and their range, and the stereo scope its options.
The gear opens Settings, the same panel as in ImageControl.
Its Processing section holds the Pan law and the crossover Phase and Slope, which are sound settings with undo.
Its Stereo scope section holds the options of the scope.
Its Interface section chooses the theme, which every editor of both plugins shares,
the editor scale, and the range of the peak meters, from a bottom of -60 to -24 dBFS to a top of -24 to +12 dBFS.
The host project saves the scale, the meter range, and the scope options with the size of the window,
outside the sound settings.

A/B, presets, and undo recall every sound setting,
including the band count, band routing, crossovers, Phase, Slope, and the Pan law.
Listen, Mono, Delta, the band solos, and Bypass stay live audition controls.
The Listen parameter keeps a fourth choice, Delta, for hosts and older projects.
It plays Stereo with Delta, and the editor shows it that way.
The history survives closing the editor but is not saved with a project, and host automation does not enter it.
The preset menu saves, updates, renames, deletes, imports, and exports MS Control sound presets,
as ImageControl's menu does.
The library is shared by MS Control instances and formats, separately from ImageControl's library.
It lives in `~/Library/Application Support/esgrove/MSControl/Presets` on macOS
and `%APPDATA%\esgrove\MSControl\Presets` on Windows.
Projects save their sound independently of these files.

## Stereo scope

The scope shows the stereo image of the final output, after Listen, Output, and Bypass.
Listen Side plays Side on both channels, and the scope still shows it in the direction of Side.
It is off by default. The handle at the right edge of the editor, or Show stereo scope in Settings,
opens and closes it inside the window, which keeps its size.
It stands beside the controls in a wide window and below them in a high one.
In a window too small for both it takes the place of the controls, and the header and the meters stay.
Scope placement, in Settings and the scope's context menu, keeps it to the right, left, below, or above instead,
whatever the size of the window.
While it is closed it copies no audio, analyzes nothing, and draws nothing on the GPU, so it costs nothing.

| Display | What it shows |
| --- | --- |
| Lissajous | The samples of both channels, with mono as a vertical line and inverted polarity as a horizontal one |
| Polar sample | The same samples folded into a half disc |
| Polar level | The level of each frequency by its direction |
| Mid/Side history | The recent levels of Mid and Side |
| Position histogram | The level at each position from left to right, averaged over the persistence, as a filled line |

The Single layout shows one display, and the Grid layout four at once.
The arrows, the name between them, and the Left and Right keys choose the display.
In the grid they change the quadrant clicked last, and a double click shows one quadrant alone and returns to the grid.
Settings and the scope's context menu offer its rendering, colours, trace, persistence, gain, history span,
pause, and frame rate, and dim or disable the options that the shown displays do not use.
Persistence is a slider from 0.05 to 3 seconds in Settings, and a few of its values in the context menu.
Level colours run from dark blue for quiet samples through cyan, green, and yellow to amber, with red near full scale.
The scope needs a stereo output,
and Direct3D 11 on Windows or Metal on macOS for every display but the history and the histogram.

## Build and install

MS Control builds with ImageControl in the same CMake project, with the same requirements:

```shell
# Build both plugins
cargo xtask build --scope plugins-cpp
# Run their unit tests, and validate both built VST3s with pluginval
cargo xtask test --scope plugins-cpp --validate
# Install both plugins, on macOS into the user's plugin folders and on Windows into the system-wide VST3 folder
cargo xtask install --scope plugins-cpp
```

The `MSControl_pluginval` target validates the VST3 with the pinned pluginval.
`cargo xtask package --scope plugins-cpp --plugin ms-control` builds its installer,
and `cargo xtask bump ms-control` bumps its own version.
[`cpp/plugin-shared/AGENTS.md`](../plugin-shared/AGENTS.md) describes the tests, sanitizers, fuzzing, coverage, and lint.

## Future work

- A Side high-pass that removes stereo low end without enabling bands.
- A level match readout with a button that sets Output.
- Factory presets as host programs.
- An AUv3 build.
