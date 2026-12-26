# ImageControl

A multiband mid/side stereo imaging effect built with JUCE.
Available as a VST3 for macOS and Windows, and an Audio Unit for macOS, with an optional AUv3 build on macOS.
It lives in the AudioBatch repository and is primarily used in AudioBatch's plugin chain,
but works independently in compatible plugin hosts.
The [user guide](../../docs/user-guide/image-control.md) explains the controls, the displays, and the calculations.
See [ARCHITECTURE.md](ARCHITECTURE.md) for code organization, DSP, rendering, and threading details.

## Key features

- Four frequency bands: Low, Low Mid, High Mid, and High, with three adjustable crossovers.
- Linear-phase crossovers by default, or zero-latency minimum-phase Linkwitz-Riley crossovers at 24 or 48 dB/oct.
- Per-band Swap L/R, then independent left and right polarity inversion before the source trims.
  These switches are disabled on mono input.
- Independent Mid and Side source trims, Width, and Recover per band.
  Width 0 removes Side, 1 leaves it unchanged, and 2 doubles it after the source trim.
  Recover defaults to 0% and adds a quadrature-rotated share of removed Side to Mid only below Width 1.
- Per-band Pan, applied after Width/Recover, so even a narrowed band can be placed to one side.
- Full-band Mid, Side, and Width on the band sum, before output gain and Delta.
- Combinable band solos, output gain, Delta monitoring, click-free bypass, and automatable Mono output.
- A spatial spectrogram for inspecting the input or processed output, with an optional position profile,
  per-band correlation meters, and correlation and width history.
- A collapsible full-band panel with Mid and Side peak meters of the final output.
- Plugin-local undo/redo, persistent A/B comparisons, and a portable user preset library.
- An editor scale of 100%, 125%, 150%, or 200%.

Crossover frequencies stay ordered and at least a third of an octave apart.
Hosts can save and automate the processing parameters in real-time and offline renders.
Width and Recover have independent host parameters, separate from Mid and Side gains.
Recover sits beneath Width, ranges up to 200% in whole-percent steps, and uses a consistent readout including `0%`.
200% doubles the recovered contribution relative to 100%, or +6.02 dB, not the overall output level.
Side Off prevents recovery, while Mid Off leaves recovered content audible.
Width remains editable with Mid Off, and Link affects only gain edits.
Older states retain their existing gains with Width 1 and Recover Off, without a gain-derived migration.
Older states, presets, and A/B slots load with the full-band controls at 0 dB and Width 1.
See [Parameters.h](src/Parameters.h) for parameter ids, ranges, and defaults.

## Editing and presets

The header's curved-arrow Undo and Redo buttons track local parameter edits,
including linked controls and spectrogram gestures.
Its chevron shows or hides the A/B and preset row, and that layout choice is saved with the host project.
The history survives closing the editor but is not saved with a project, and a host state restore clears it.
Incoming host automation and display-setting edits do not create undo entries.
See [Keyboard shortcuts](#keyboard-shortcuts) for editing, navigation, and modifier gestures.
Hover either analysis section to reveal its collapse chevron, or focus it with the keyboard.
Hidden sections expand when clicking anywhere along their collapsed row,
with small chevrons beside the label and at the right.
The same visibility choices are available in Settings.
The band controls' chevron switches between full strips and a compact view.
The compact view keeps Solo and the three channel switches above the Mid, Side, Width, and Pan values.
Compact controls give their space to the spectrogram without resizing its window or changing sound settings.
`Editor scale` in Settings enlarges every control and the window together,
and the host project keeps the scale and the window size.

A and B hold independently editable sound settings, with a copy action for the other slot.
Both slots and the selected slot are saved with the host project.
A/B and presets recall crossovers, Phase, Slope, band routing, Mid, Side, Width, Recover, Pan, the full-band controls,
output gain, and Mono.
Solo, Delta, Bypass, Link, and display preferences stay unchanged.
Switching A/B, copying a slot, and loading a preset each form one undo step.

The preset menu saves, updates, renames, deletes, imports, and exports ImageControl sound presets.
Modified status marks sound settings that differ from the selected preset baseline.
When the preset row is collapsed, its name and a modified asterisk appear in the existing title area.
Both A/B slots retain their selected preset names and baselines with the host project, even without the library files.
Copy changes only the other slot's sound, not its preset identity.
After project restore, explicitly reconnect the library revision before updating, renaming, deleting, or exporting it.
Reconnection does not load sound or replace the stored baseline.
Updates ask for confirmation, and exports use the saved library revision rather than current edits.
Imports add to the library without changing the current sound.
The library is shared by plugin instances and formats, separately from host presets and AudioBatch chain presets.
It lives in `~/Library/Application Support/esgrove/ImageControl/Presets` on macOS
and `%APPDATA%\esgrove\ImageControl\Presets` on Windows.
Projects save their sound independently of these files.

## Keyboard shortcuts

Shortcuts apply while the plugin editor has keyboard focus and the host forwards the keys.
Text fields keep their own editing shortcuts instead of triggering plugin-wide commands.

A right click, a Control-click on macOS, Shift+F10, or the Windows menu key opens the context menu of an element,
the one under the pointer or the one with the keyboard focus.
Every menu ends with the theme, the editor scale, and Settings.

### Editing and monitoring

| Action | macOS | Windows |
| --- | --- | --- |
| Undo local processing edit | Cmd+Z | Ctrl+Z |
| Redo local processing edit | Cmd+Shift+Z or Cmd+Y | Ctrl+Shift+Z or Ctrl+Y |
| Toggle audio Bypass | Cmd+B | Ctrl+B |
| Toggle Delta monitoring | Cmd+D | Ctrl+D |
| Toggle Solo for the band under the pointer | S | S |

### Navigation and display

| Action | Shortcut |
| --- | --- |
| Focus next / previous control | Tab / Shift+Tab |
| Open Settings | Cmd+comma (macOS) / Ctrl+comma (Windows) |
| Open the context menu of an element | Right-click, Control-click (macOS), Shift+F10, or the menu key (Windows) |
| Open the Keyboard shortcuts submenu | F1 or Keyboard shortcuts in Settings |
| Return from shortcuts / dismiss Settings / cancel a preset dialog | Escape |
| Resize with the divider focused | Up / Down, 8 pixels per press |
| Resize the divider finely | Shift+Up / Shift+Down, 1 pixel per press |

### Sliders and value fields

| Action | Key or gesture |
| --- | --- |
| Increase / decrease a focused slider | Right or Up / Left or Down |
| Adjust a focused slider finely | Shift+arrow key, at least one legal value step |
| Fine pointer adjustment | Shift+drag or Shift+scroll |
| Enter an exact value | Click a value field, or press Return / Enter on a focused compact value, then type a value |
| Commit / cancel numeric entry | Return / Enter / Escape |
| Reset a slider | Double-click its track or thumb |

Compact values use suffixes `M` and `S` for Mid and Side gains in dB, and `W` for the Width multiplier.
Pan shows `C` at centre, or an amount followed by `L` or `R`, such as `25L` or `33R`.
When width permits, full control names sit beside their values on the same line.
The concise view has no band headings or separate label rows.
All four retain wheel, arrow-key, fine-adjustment, numeric-entry, and reset gestures.
Recover and Link retain their settings. Expand the full strips to edit them directly.

### Spectrogram gestures

Start band gestures inside a band region, away from crossover lines.
Mid gain edits follow the band's Link setting, while Side gain edits leave Mid unchanged.
The menu offers the display settings, over a crossover its reset and the host's items,
and over a band its Solo, Link, and reset.

| Action | macOS | Windows |
| --- | --- | --- |
| Move a crossover or band | Drag sideways | Drag sideways |
| Reset a crossover | Double-click its line | Double-click its line |
| Open the menu | Right-click or Control-click | Right-click |
| Change band Mid gain | Cmd+drag vertically or Cmd+scroll | Ctrl+drag vertically or Ctrl+scroll |
| Change band Side gain | Option+drag vertically or scroll | Alt+drag vertically or scroll |
| Adjust band gain finely | Add Shift to a gain drag or scroll gesture | Add Shift to a gain drag or scroll gesture |

## Processing and transparency

`Phase` in the Processing section of Settings chooses the crossovers.
Linear, the default, splits the signal with linear-phase crossovers into complementary bands
that sum back to the delayed input.
At neutral settings the output is the input delayed by the plugin latency, bit for bit.
Its crossover filters are redesigned off the audio thread and crossfaded into place.
Minimum splits the signal with Linkwitz-Riley crossovers, 24 or 48 dB/oct as `Slope` selects, with zero latency.
Their bands sum to an allpass with a flat magnitude, so the signal always passes the crossovers,
neutral settings shift its phase with frequency, and the crossovers glide when moved.
Phase and Slope are not automatable, because they change the latency and the filters.
Changing either fades the output out over 10 ms, switches while it is silent,
and fades the input of the new path in over 10 ms.
Band routing, gain, Width, Recover, pan, solo, full-band, Delta, Mono, and bypass changes are smoothed to avoid clicks.

Delta monitors only what the processing changes, with the dry reference aligned to the output,
and in Minimum passed through the same crossovers.
It is silent at neutral settings and respects the selected solo bands.
Bypass restores the input, delayed by the latency of the mode, with processing disabled,
ignoring solos and Delta, without changing latency.
Mono folds the full processed output equally into both channels after Delta or bypass, with a click-free transition.
It is saved and automatable, applies to offline renders, and is reflected in the Post spectrogram.
Pre analysis and per-band correlation meters remain independent of the final Mono fold.

In Linear the FIR filters can ring beyond the latency-compensated input endpoint when bands have different settings.
The plugin reports this finite tail to hosts so they can render it rather than truncate it.
Minimum reports no tail.
Recover uses finite quadrature FIRs in Linear, without adding a second cascaded filter delay,
and a quadrature allpass pair in Minimum, which also phases Mid and Side while some band recovers.
Recover follows the band's routed Side. Inverting just one channel turns the original Mid into Side, up to polarity.
Recovery can retain the audibility of Side-derived detail, such as some reverb tails, when narrowing.
Recover follows the amount of Side amplitude removed by Width, not a constant-power or automatic gain-compensation law.
It does not turn on when pressing global Mono, and it cannot restore material already removed by the Side source trim.
Arbitrary phase relationships can cause cancellation or higher peaks, and swapping L/R need not give the same result.
Its quadrature response is zero at DC and Nyquist.
[Filter tests](tests/CrossoverTests.cpp) bound the sampled fullband gain error across 20 Hz to 20 kHz at supported rates.

The linear-phase filters introduce substantial latency: about 90 ms at 48 kHz.
The plugin reports this to the host for compensation,
making Linear better suited to mixing and offline processing than latency-sensitive live monitoring,
where Minimum fits.
Exact filter lengths and convolution details are in [CrossoverDesign.h](../plugin-shared/dsp/CrossoverDesign.h)
and [LinearPhaseBank.h](../plugin-shared/dsp/LinearPhaseBank.h).
[ImagerTests.cpp](tests/ImagerTests.cpp), [RecoveryTests.cpp](tests/RecoveryTests.cpp), [FullBandTests.cpp](tests/FullBandTests.cpp),
[MinimumPhaseTests.cpp](tests/MinimumPhaseTests.cpp),
and [ProcessorTests.cpp](tests/ProcessorTests.cpp) cover transparency and processing behavior.
The [recovery DSP section](ARCHITECTURE.md#finite-quadrature-recovery) explains the filter design and its limitations.

## Spatial spectrogram

Frequency runs from bass to treble left to right,
and stereo position from full left at the top through the centre to full right at the bottom.
Position follows the level difference between channels, not phase or stereo width:
equal-level anti-phase content sits in the centre just like mono content.
Frequency colours identify spectral regions.
Phase colours distinguish in-phase and anti-phase content.

Brightness represents the analyzed source power from both channels, not the power at a screen position.
Frequency reassignment sharpens tonal traces without replacing their original bin power.
Spectral tilt and automatic scaling make quiet and loud material readable,
so the display is a relative view rather than an absolute level meter.
Content below the displayed range shows as a dim haze, down to a -90 dBFS gate,
so faint sub-bass or air remains distinguishable from silence.
Pre shows the input and Post the processed output, including the difference signal when Delta is active.

`Show position profile` in Settings, or `Position profile` in the spectrogram's menu,
draws a curve over the left end of the plot, over 16 to 24 Hz of the frequency axis.
It shows how the signal's energy spreads between left and right, at the same heights as the plot,
as a curve in decibels below its peak, with lines every 12 or 24 dB.
`Profile range` sets how far down it reaches, from 24 to 60 dB.
`Persistence` sets how long it averages.
The profile starts off, hides with the spectrogram, and empties when the analysis stops or its source changes.

The analyzer and rendering run separately from audio processing.
The display needs Direct3D 11 on Windows and Metal on macOS.
Audio processing and controls remain available without it.
See [SpatialAnalyzer.h](../plugin-shared/analysis/SpatialAnalyzer.h)
and [AnalyzerTests.cpp](tests/AnalyzerTests.cpp) for the analysis contract,
and [test-signals/generate.py](test-signals/generate.py) for reference signals.

The optional correlation row has one horizontal meter per band, from -1 for anti-phase to +1 for in-phase.
It measures each processed band after routing, source trims, Width/Recover, and Pan,
before Delta and Mono, independently of Pre/Post.
Silence or insufficient energy in either channel gives an unavailable reading.
Readings also clear when processing stops, the meters are hidden, or no new callbacks arrive.
The coloured marker shows the live reading, a yellow highlight shows its smoothed trend,
and a soft trail fills the recently observed range, fading its older portions within the same persistence window.
The number and accessible value follow the smoothed trend by default.
Turn off `Smooth correlation numbers` in Settings for live numbers without resetting meter history.
`Persistence` controls both trend smoothing and the range duration, as well as the spectrogram fade.
`Show band correlation` in Settings controls the row independently of spectrogram visibility.

The optional History lanes below the correlation row plot each band's recent correlation in yellow, from -1 to +1,
and its measured Side to Mid width in blue, from mono at 0 to twice as wide as Mid at 2,
with the newest reading at the right edge and the latest values in each lane's header.
Wider readings sit on the top edge with a marker, and silence leaves gaps.
Open them with the `History` handle at the right above the band controls,
or `Show correlation and width history` in Settings.
`History span` selects 5, 10, 30, or 60 seconds, and `History shows` plots correlation, width, or both.
The lanes start hidden, and showing them raises the minimum window height so the spectrogram keeps its space.

The full-band panel on the right holds the full-band Mid, Side, and Width sliders,
peak meters of the final output with Mid in blue and Side in green on a numbered dBFS scale,
the full-band correlation, and the full-band history when the window is tall enough.
The scale runs from -48 to +6 dBFS until `Meter range` in Settings changes it.
The meters are tall vertical bars around the scale while the panel has room for them,
and horizontal bars above it in a short panel.
The history takes at most 140 pixels from vertical meters.
Hide it with the chevron above it or `Show full band history` in Settings to give its height to the meters,
and bring it back from the `Full band history` row at the bottom of the panel.
The bars rise instantly and fall at 24 dB per second,
while a thin marker holds the recent peak for a second and then falls at 12 dB per second.
Each readout keeps the highest peak, highlighted above 0 dBFS, until you click it.
Closed, the panel is a narrow rail with a chevron and live M and S peak meters around the same scale.
Open it with the chevron or `Show full band controls` in Settings.
It takes its width from the spectrogram and band strips, widening only a window narrower than its new minimum.

## Build and install

Requires the JUCE submodule in `cpp/JUCE` of the repository, CMake 4.2 or newer, and a C++23 compiler.
macOS builds require the Xcode toolchain and use Ninja when available.
Xcode 26 and newer install the Metal compiler separately: `xcodebuild -downloadComponent MetalToolchain`.
The minimum deployment target is macOS 15.
Windows builds use Ninja by default, with Visual Studio available through `--generator visual-studio`.
Initialize JUCE from the repository root with `git submodule update --init cpp/JUCE`.

```shell
cargo xtask build --scope plugins-cpp
cargo xtask install --scope plugins-cpp
```

The build writes the Release bundles of ImageControl and [MS Control](../ms-control/README.md)
under `build/plugins-release/`, and `--debug` selects Debug.
Windows builds with Visual Studio use `build/plugins-vs-release/` instead.
See `cargo xtask build --help` and `cargo xtask install --help` for other options.

The installer builds and copies both plugins' VST3s to `~/Library/Audio/Plug-Ins/VST3` on macOS
or `C:\Program Files\Common Files\VST3` on Windows, requesting elevation once if needed.
On macOS it also installs the Audio Units to `~/Library/Audio/Plug-Ins/Components` and refreshes their registry.
Pass `--notarize` on macOS to Developer ID sign, notarize, and staple both local bundles before installation.
`cargo xtask bump image-control` bumps the C++ and Rust plugin versions,
and `image-control-cpp` or `image-control-rs` only one of them.
MS Control releases on its own version, which `cargo xtask bump ms-control` bumps.
`cargo xtask package --scope plugins-cpp` builds one installer per plugin,
or only ImageControl's with `--plugin image-control`.
On macOS, it builds `dist/macos/ImageControl-<version>.pkg` for Apple Silicon
(`apple-m1`, macOS 15+) with interactive Installer Customize checkboxes for `ImageControl VST3`
(`/Library/Audio/Plug-Ins/VST3`) and `ImageControl Audio Unit` (`/Library/Audio/Plug-Ins/Components`),
plus optional `--sign` and `--notarize`.
Both bundles include `THIRD-PARTY-NOTICES.txt` with the notices of JUCE, its bundled libraries,
and the Roboto fonts in `Contents/Resources/licenses/`.
On Windows, it builds `dist/windows/ImageControl-<version>-x64-setup.exe` with Inno Setup 7.
Like the local installation, it installs the single-file `ImageControl.vst3` into `C:\Program Files\Common Files\VST3`,
or into `%LOCALAPPDATA%\Programs\Common\VST3` for a current-user install,
built with the AVX2 baseline and the static Visual C++ runtime, plus optional `--sign`.
The user guide goes beside its uninstaller, and the third-party notices into the `licenses` folder there.
`cargo xtask test --scope plugins-cpp --release --validate` tests and validates the built VST3s with pluginval, without installing the plugin.
`cargo xtask install --scope plugins-cpp --validate` validates the installed VST3s and, on macOS, the registered Audio Units with auval.
Both use pluginval from `PATH` when available.
Otherwise they fetch and build the pinned version in the repository's `.deps/` directory and reuse it on later runs.
This needs Git, the build toolchain, and network access for missing dependencies,
with no global installation or PATH setup.
Setup or validation failures fail the command instead of skipping VST3 validation.
Both accept `--validation-level 5` through `--validation-level 10`, defaulting to 5.
The level controls pluginval strictness. Audio Unit validation always uses auval's strict mode.

### AUv3

`cargo xtask build --scope plugins-cpp --auv3` also builds an AUv3 on macOS,
as an app extension inside the `ImageControl AUv3` Standalone app.
JUCE builds AUv3 only with the Xcode generator, so it goes into a separate `build/plugins-xcode-release/` workspace.
`cargo xtask install --scope plugins-cpp --auv3` installs the app into `~/Applications` and registers its extension,
and `--validate` also runs strict auval on `aufx Egi3 Esgr`.
The AUv3 has its own plugin code and appears as `ImageControl AUv3`,
so it can be installed and compared beside the AUv2 component in Logic Pro.
Both formats share the processor and host state.

The extension runs in the App Sandbox, so its preset library lives in the extension's container,
separate from the library of the VST3 and AUv2.
Preset import and export work through the file panels.
The local build is signed ad hoc and is not part of the installers or CI.

### Tests and lint

```shell
cargo xtask test --scope plugins-cpp
cargo xtask lint --scope plugins-cpp
```

Tests use GoogleTest, fetched by CMake.
Git and network access are needed for missing dependencies.
Lint requires clang-tidy and the shared C++ configuration.
It configures a Debug workspace for its compile database.
On Windows, enable Developer Mode and `git config core.symlinks true` before checkout
so the configuration symlinks are real links, not text placeholders.
`cargo xtask format --scope plugins` runs every formatter that the plugins need,
and `--check` verifies the formatting.
On macOS, `cargo xtask plugins-asan` runs the plugin tests with AddressSanitizer and UndefinedBehaviorSanitizer,
`cargo xtask plugins-tsan` uses ThreadSanitizer,
and `cargo xtask coverage --scope plugins-cpp --lcov` reports plugin source coverage.
All sanitizer builds use RelWithDebInfo for optimization with debug symbols and frame pointers.
`cargo xtask plugins-rtsan` uses Homebrew LLVM to check cold real-time processing and the build-tree VST3 on macOS.
Detector controls and clean direct-processing cases are separate from verified `BLOCKED` JUCE host/wrapper audits.
Diagnostics are retained under `build/plugins-rtsan/realtime-artifacts/`. No plugin is installed.
Offline kernel design is intentionally outside the checked boundary,
and passing checks do not establish audio deadlines.
`cargo xtask fuzz --scope plugins-cpp` builds the libFuzzer harnesses of both plugins' state codecs,
for sound, comparison, and preset provenance, and of their shared theme preference file,
with Homebrew LLVM, AddressSanitizer, and UndefinedBehaviorSanitizer.
It replays their committed corpora and fuzzes each for 60 seconds, or `--seconds <count>`.
Each sanitizer uses a separate build directory and does not build the AudioBatch applications.
Lint also checks RTSan-only sources when their instrumented compilation database exists,
and otherwise reports that those probes need `cargo xtask plugins-rtsan` first.
Pull requests build and test Debug on macOS and Windows.
On `main`, CI builds and tests Debug and Release on both, validates VST3 with pinned pluginval,
and validates the Audio Unit on macOS. On macOS it also runs clang-tidy, AddressSanitizer, UndefinedBehaviorSanitizer,
ThreadSanitizer, RealtimeSanitizer, state codec fuzzing, and coverage.
CI builds the console tools and checks their `--help`, but runs no benchmarks.

### Optional pluginval target

For reproducible VST3 validation, enable the pinned pluginval build and explicitly run its target.

From the repository root:

```shell
cmake -S cpp -B build/plugins-release -DCPP_PROJECT=plugins -DAUDIOBATCH_PLUGINVAL=ON
cmake --build build/plugins-release --target ImageControl_pluginval
```

This needs Git, the build toolchain, and network access for missing dependencies.
The target always uses the pinned version and validates at strictness level 5.
`cargo xtask` builds the same pinned version when pluginval is missing from `PATH`.
Use the matching build directory if using a Visual Studio workspace.

### Benchmarks and reference signals

The benchmark measures full-callback throughput and timing distributions across sample rates and block sizes,
including recovery off, selected/all bands, crossover changes, and optional metering/analysis load.
It also measures isolated imager processing and Width/Recover setters, plus separate analyzer and particle workloads.
CPU-side overlay probes include hovered response curves, and focused callback rows cover Solo/Delta and small blocks.
These measurements exclude GPU drawing and are available for local use only.
`cargo xtask test --scope plugins-cpp --release` configures it but does not build it,
so build it explicitly from the repository root:

```shell
cmake --build build/plugins-release --target ImageControlBenchmark
```

Run `build/plugins-release/image-control/ImageControlBenchmark`.
Use a Release build for measurements. `--quick` shortens the full matrix, and `--help` lists workload controls.
`IMAGE_CONTROL_HARDENING=OFF` permits a separate hardening comparison.

On macOS, [compare_formats.py](benchmarks/compare_formats.py) compares VST3
and Audio Unit rendering speed and PCM output.
It requires both installed formats, a built AudioBatch CLI, uv, ffmpeg, CMake, and generated benchmark inputs.
From the repository root:

```shell
uv run fixtures/benchmark/generate.py
uv run --script cpp/image-control/benchmarks/compare_formats.py --cli /absolute/path/to/audiobatch
```

Generate reference signals with `uv run --script cpp/image-control/test-signals/generate.py`.
Output goes to the ignored `cpp/image-control/test-signals/output/` directory.
Use `--group listening` for manual Width/Recover comparisons.
It selects synthetic decays, pure-Side signals, adversarial phase pairs, and hard-panned transients/bass.
Use `--output /tmp/image-control-signals` to select scratch output.
These inputs are not a record of listening evaluations.

## Future work

- Add a Metal backend for `ParticleRenderer` on macOS.
  [JUCE Metal rendering on macOS](https://github.com/UVI-Dev/JUCE/tree/metal-renderer)
- Investigate keeping a soloed quiet band from auto-scaling too bright in the Post spectrogram.
  The reference could also follow the full-band signal, limiting the lift to about 12 dB,
  either from a light analysis of the full-band output or by holding the reference from before the solo.
  Delta stays exempt, since magnifying small differences is its purpose.
