# Plan: MS Control stereo scope and context menus

This plan adds an optional stereo scope to MS Control, with five displays drawn by the shared OpenGL particle renderer,
and right-click context menus to every element of both C++ plugins.
It also tries a position profile in ImageControl that reuses the scope's analysis.
The plan is not implemented. Remove this file once the work has landed.

## Scope and decisions

- The work covers the C++ plugins in `plugins/` only.
  The Rust implementation in `image-control-rs/` and both AudioBatch applications are unchanged,
  and the application parity rules do not apply.
- No parameter is added, so parameter ids, version hints, sound state versions, automation, latency,
  and the bit-exact neutral output are untouched.
  Every new option is an editor-state property with a fixed default, stored by name where it is a choice,
  and an unknown or missing value falls back to the default.
- The scope offers five displays: Lissajous goniometer, Polar sample, Polar level, Mid/Side history,
  and Position histogram.
- The scope renders with OpenGL through ImageControl's particle renderer, moved to the shared code.
- The scope is a square card on the right of MS Control's editor, closed by default.
  Opening it widens the editor, and closing it restores the width.
- Windows and macOS are the only platforms.
  The sanitizers, fuzzing, coverage, and Audio Unit validation run on macOS only.

## Stereo scope design

### Data flow

1. The audio thread pushes the output, after Listen, Output, and Bypass,
   into the single-producer, single-consumer `StereoSampleFifo`, only while the scope is enabled.
   Frames that do not fit are dropped. The push never allocates, locks, or blocks.
2. The editor's VBlank callback pops the new frames on the message thread,
   runs the analysis and the particle builder of the shown displays,
   submits the particles to the renderer, and requests one OpenGL frame.
   The work per frame is a few thousand samples at most, so the scope needs no worker thread.
3. The renderer fades the accumulated picture by the elapsed time, adds the particles, builds the glow,
   and composites the plot, as it does for ImageControl's spectrogram.

Particle weights follow the audio time each particle covers,
so brightness does not depend on the sample rate or the display refresh rate.
The fade is `exp(-dt / persistence)`, so 60 Hz and 144 Hz displays decay alike.

### Displays

| Display | Domain | What it draws |
|---|---|---|
| Lissajous goniometer | Time | One point per sample at `x = (R - L) / sqrt(2)`, `y = (L + R) / sqrt(2)`, so mono is vertical, a single channel lies on a diagonal, and inverted polarity is horizontal |
| Polar sample | Time | The Lissajous point reflected through the origin when `y` is negative, in a half disc with 45 degree lines around the in-phase wedge |
| Polar level | Frequency | Energy by direction in the same half disc, with the radius in dB over the meter range |
| Mid/Side history | Time | Scrolling Mid and Side level envelopes over the history span, drawn by the CPU with the shared history lane code |
| Position histogram | Frequency | Energy by stereo position from left to right, with the level in dB |

The frequency-domain displays use the spatial bin analysis ImageControl's spectrogram uses,
so each point carries a frequency, a stereo position, a level, and a phase coherence.

### Rendering and colours

Rendering is Particles or Solid layers, as in ImageControl. Colours are Level, Frequency, or Phase.
An option is dimmed where it has no effect.

| Display | Particles | Solid layers | Level | Frequency | Phase |
|---|---|---|---|---|---|
| Lissajous, Polar sample | Dots, or a connected trace | Density contours of the figure | Brightness and hue by sample level, the alert colour near clipping | Low, mid, and high band traces in their palette colours, adding to white where they coincide | Blue for in-phase to red for anti-phase |
| Polar level | One particle per bin at its direction and level | Layered envelope | By bin level | By bin frequency | By bin coherence |
| Position histogram | One particle per bin, `x` its position and `y` its level | Layered profile | By bin level | By bin frequency | By bin coherence |
| Mid/Side history | No effect | Filled lanes | By level | By spectral centroid | By the correlation at that time |

The connected trace places extra particles along each segment at a constant total weight,
so fast segments are dimmer, as on an analog scope, without a second shader.
The Frequency colour of the time-domain displays comes from a three-band split on
the display side with the shared Linkwitz-Riley splitter, never in the audio path.
The solid-layer thresholds are tuned for the spectrogram's density,
so the scope gets its own layer levels, tuned by eye on a real build.

### Options

| Property | Values | Default |
|---|---|---|
| `showStereoScope` | Boolean | false |
| `scopePaused` | Boolean | false |
| `scopeLayout` | `single`, `grid` | `single` |
| `scopeMode` | The five displays | `lissajous` |
| `scopeGridModes` | Four display names | Lissajous, Polar level, Position histogram, Mid/Side history |
| `scopeRendering` | `particles`, `solid` | `particles` |
| `scopeColours` | `level`, `frequency`, `phase` | `level` |
| `scopeTrace` | `dots`, `connected` | `connected` |
| `scopePersistence` | Seconds, from a fixed list | 0.3 |
| `scopeGain` | `auto`, or fixed dB steps | `auto` |
| `scopeHistorySeconds` | The history span choices | 10 |
| `showScopeFps` | Boolean | false |

Auto gain follows a blend of the peak and RMS level with a fast attack and a slow release in audio time,
within fixed bounds, so quiet material fills the plot and silence is not scaled up.

### Card, controls, and grid

- The scope is a seventh card from the top of the main cards to the bottom of the Meters card,
  278, 358, or 386 logical pixels square for one, two, or three bands.
  `editorWidth` keeps holding the width of the controls, so toggling the scope restores the size.
- The title row reads `‹ Lissajous ›`: previous and next arrows around the display name, wrapping at the ends.
  Clicking the name opens the list of displays. Left and Right cycle while the scope has keyboard focus.
  Two small buttons cycle Colours and Rendering on a click and open their lists on a right-click,
  and a toggle switches between the single and the grid layout.
  The controls sit in the title row, outside the plot,
  because the native OpenGL window on Windows covers sibling components.
- The grid layout shows four displays in a two by two grid.
  A right-click on a quadrant changes its display, and a double-click opens it as the single view and back.
  The arrows cycle the quadrant clicked last, which gets a quiet outline.
  The renderer keeps one plot: the particle builder maps each display into its quadrant
  and drops particles outside it, and the view paints the separators and labels.
  Colours, Rendering, persistence, and gain apply to all four quadrants.
- A quadrant is about 130 logical pixels at one band and about 185 at three.
  Check the snapshots first. A larger scope size that makes the editor taller is a separate layout decision.
- Every control has a stable id and an accessible name, such as "Previous display".

### Close and disable

- `showStereoScope` off detaches the OpenGL context, so there is no render thread, no native child window,
  and no audio tap. The editor paints with the CPU as it does without the scope.
- `scopePaused` stops the analysis and the drawing while the card stays,
  like ImageControl's "Stop spectrogram analysis".
- The scope also stops while the editor or an ancestor is hidden.
- Mono output has no Side, so the card dims and shows no trace, like the correlation meter.
- When the renderer is unavailable the card says so, and the processing and the controls keep working.

### Platform notes

- The context follows `OPENGL_SURFACE`: the whole editor on macOS and the scope view alone on Windows.
  On macOS every component therefore paints through JUCE's OpenGL renderer while the scope is open.
  If that switch is visible, attach the context to the scope view alone there too.
- On Windows the tooltip bubble and the Settings callout follow `OVERLAY_PLACEMENT`
  while the scope is open, as in ImageControl.

## Context menus

One shared router listens on the editor content.
A right-click, a Control-click on macOS, Shift+F10,
or the menu key finds the nearest registered element under the pointer or the focus,
and shows that element's section above a general one with the Theme, the Editor scale, and Settings.

- Parameter items go through `ParameterHistory`, so each is one undoable edit.
- The host's own parameter menu is appended when `getHostContext()` provides one.
- Settings rows and menu items are built from the same descriptors, so they cannot drift apart.
- Text editors keep JUCE's own menu.
- A presenter seam hands tests the built `juce::PopupMenu`, so no test opens a window.

| Element | Items |
|---|---|
| Any slider or toggle | Reset to default, Edit value, host automation items |
| Pan, crossovers, and Bands in MS Control | Pan law, Phase, Slope, band count |
| Peak meters and their scale | Reset peak hold, meter range maximum and minimum |
| Stereo scope | Layout, Display, Rendering, Colours, Trace, Persistence, Gain, History span, Pause, Show frame rate, Hide |
| Spectrogram in ImageControl | Analyze input or output, Colours, Frequency scale, Rendering, Persistence, Contrast, Maximize, Stop analysis, Hide, Reset appearance, and over a band or crossover Solo, Link, and Reset |
| Correlation meters and history lanes | Show band correlation, Smooth numbers, Show history, Span, Traces |
| Full-band panel, toolbar, and divider | Show panel, Show panel history, Show toolbar, Reset strip height |

## Tasks and commits

Each task is one commit with a concise body that says what changed and why,
staged with explicit paths, without amending or pushing.
Before each commit run `clang-format -i --style=file` and `slb --fix` on the touched files,
`./lint.sh --changed`, the touched suites through `./build.sh --test` or `ctest -R <Suite>`, and `prek`.
Run the commands from `plugins/`.

### Phase A: context menus

1. `plugins: add the shared context menu router and item builders`.
   `shared/ui/ContextMenu.*` with the router, the item builders, the general section, and the presenter seam.
   Tests cover the dispatch to the nearest element, the keyboard triggers, the ticks, and the undo entries.
2. `plugins: describe the settings choices once for Settings and menus`.
   The Settings panels of both plugins read shared descriptors.
   Behaviour is unchanged, so the existing Settings suites pass without edits.
3. `plugins: open context menus on sliders and meters`.
   `ControlSlider`, `PeakMeter`, and `CorrelationMeter`, with tests of each menu.
4. `ms-control: add context menus to the editor`, with a test per element.
5. `image-control: add context menus to the editor`,
   with the position-aware spectrogram menu and an entry in the keyboard shortcuts panel, with tests.

### Phase B: shared groundwork

These commits move code without changing behaviour, so ImageControl's suites pass unchanged.

6. `plugins: share the stereo sample queue`. `StereoSampleFifo` moves to `shared/analysis/`.
7. `plugins: share the particle renderer and its colours`.
   The renderer, its render targets, its shaders, and the palette and phase colour helpers move to `shared/ui/gl/`,
   with the shaders embedded by a shared binary data target. ImageControl keeps its own particle builder.
   Verify with `ShaderSourceTests`, and with `ImageControlRenderBenchmark` and `render_compare.py`
   before and after the move.
8. `plugins: share the stereo position curve`, extracted from the spectrogram particles.
9. `plugins: share the display disclosure and the stereo history lane`.

### Phase C: MS Control stereo scope

10. `ms-control: tap the output for the stereo scope`.
    Tests: the tap pushes only while enabled, for every bus layout,
    through bypass, and independently of the block split,
    and the bit-exact neutral output tests keep passing.
    Add an RTSan scenario with the tap enabled to `MSControlRealtime.cmake`.
11. `ms-control: add the stereo scope projections`.
    The Lissajous and Polar sample projections, the auto gain, the Mid/Side history, the band split,
    and the colour mapping of each scheme.
    Analytical tests: mono is a vertical line, a single channel a diagonal, and inverted polarity horizontal.
    RapidCheck properties: the rotation preserves energy, swapping the channels mirrors `x`,
    the gain stays within its bounds, and non-finite samples draw nothing.
12. `plugins: share the spatial bin analysis`.
    Reuse `SpatialAnalyzer` with a single tier when it allows that,
    and otherwise add a single-resolution analysis built on its position and coherence functions.
    Tests: panned sines land at the expected position, anti-phase content reads negative coherence,
    and a property that the binned energy matches the input energy.
13. `ms-control: build the stereo scope particles`.
    A particle builder per display with a viewport, feeding the shared renderer, and `juce_opengl` for MS Control.
    Tests: each display lands inside its viewport, nothing leaks across quadrants,
    and each colour scheme gives the expected colour for analytical signals.
14. `ms-control: show the stereo scope card`.
    The view, the title row with its arrows and buttons, the single and grid layouts, the expand gesture,
    the width limits, the editor-state defaults, the context lifecycle, the disclosure handle,
    the Windows overlays, and snapshot scenes of both layouts in `tests/TestMain.cpp`.
    Tests: older states open without the scope, toggling restores the width, the arrows wrap,
    the keys cycle, a double-click expands and restores, and invalid property values fall back.
    Add a seed with the scope properties to the `MSControlStateFuzzer` corpus.
15. `ms-control: add the scope options to Settings and its context menu`, with the per-display dimming.
16. `docs: describe the stereo scope and the context menus`.
    Both READMEs and ARCHITECTURE files, and the layout, shader, and OpenGL rules in `plugins/AGENTS.md`.

### Phase D: ImageControl position profile

17. `image-control: add the position profile beside the spectrogram`.
    It accumulates the position histogram from the worker's existing spectral points, without another FFT,
    behind `showPositionProfile`, false by default, with a Settings toggle and a context menu entry.
    The proposed place is a marginal profile along the plot's right edge, aligned with its left to right axis.
    Compare snapshots of that and of a variant in the full-band panel before choosing.

### Phase E: verification

18. A guideline pass over the changed files, matching `.agents/commands/guidelines-review.md`.
19. `/audit-docs plugins`, and fix the drift it finds.
20. `/all-checks plugins`: Debug and Release builds and tests, lint, format, and pluginval,
    and on macOS the sanitizers, RTSan, fuzzing, coverage, and Audio Unit validation.
    Fix every finding before finishing.
21. A manual frame-rate check at 144 Hz, 4K, and 200% editor scale, for every display in both layouts,
    with the frame-rate readout.

## Risks and limits

- Commit 7 is the one refactor with a visual risk for ImageControl, hence the render comparison before and after.
- The macOS painting switch while the scope is open needs a check on a Mac.
- A macOS build does not establish Windows compatibility, and a Windows build does not establish macOS compatibility.
  State which platform a check ran on.
- Per-quadrant Colours and Rendering would need a renderer with several plots, so they are left out.
