# ImageControl RS

ImageControl RS is an independent Rust multiband stereo-imaging plugin with a native Iced/wgpu editor.
It provides VST3 and CLAP on macOS and Windows, and an experimental self-contained AUv2 on macOS.
It shares the repository's Cargo workspace, but does not use AudioBatch's application services or GUI.
It installs alongside the C++ ImageControl plugin rather than replacing it.
C++ is the feature, close user-experience, and audio reference, not an exact internal implementation blueprint.
Compatibility with older RS state or normalized automation is not required.

The implementation targets macOS and Windows.
Debug and Release packages, bounded native VST3/CLAP editor lifecycle cases, and packaged parity pass on Windows.
Initial editor geometry is checked against the parent DPI.
Broader native input, genuine mixed-DPI transitions, application GUI/playback, renderer recovery,
resource reclamation, and legal module unload remain open qualification gates.
See [platform and format status](docs/rust-evaluation.md#platform-and-format-status).
The C++ plugin remains the supported implementation.

## Features

- Four complementary linear-phase FIR bands with independent Mid, Side, Width, Recover, Pan, and Solo controls.
- A Phase parameter that replaces them with minimum-phase bands without latency,
  and a Slope parameter that selects 24 or 48 dB per octave for those.
- A full-band Mid, Side, and Width stage on the band sum, then output trim, latency-aligned Delta,
  latency-preserving bypass, and a final Mono fold, with 20 ms control ramps.
- Bit-exact delayed input at settled neutral settings, with warm convolution history for processing changes.
- Background crossover-kernel design for realtime use and synchronous deterministic design for offline rendering.
- Six-tier spatial spectral analysis with frequency reassignment, stereo position, and phase coherence.
- GPU particles or solid density contours, persistent energy, five-level bloom, and history-preserving resize,
  with Logarithmic/Mel frequency axes, frequency/phase coloring, and adjustable stereo-position curves.
  Content up to 24 dB below the display range draws as a dim haze, so faint bass and air differ from silence.
- Consistent Iced controls, embedded font weights, compact numeric editing, and modal display settings.
  Plot gestures move crossovers or whole bands, adjust source gains, and support reset and keyboard shortcuts.
- Local Undo/Redo, independently editable A/B sounds with copy, and a per-user Rust JSON preset library.
- An embedded resize grip with host-approved logical window sizes retained across close/reopen and saved projects.
- Pre/Post analysis, persistence and contrast, correlation trends and fading range fields,
  hide/stop analysis controls, frame-rate diagnostics, and shortcut help with the C++ tooltips.
- Dark and light themes that follow the shared preference of every ImageControl and MS Control editor,
  an editor scale of 100 to 200%, a selectable meter range, and an optional position profile beside the plot.
- Context menus on the controls, bands, plot, meters, and background,
  with the host's own parameter items in VST3 and CLAP.
- Per-band and full-band history lanes of correlation, measured Side to Mid width, or both,
  over a 5–60 s span.
- A collapsible full-band panel with its sliders, Mid and Side peak meters of the final output with C++ ballistics
  and a resettable held peak, and the full-band correlation meter and history lane.
- Thirty-six stable parameters, all automatable except Phase and Slope,
  and independent versioned state for sound, comparisons,
  preset origins, complete editor layout, display preferences, and window geometry.

At 48 kHz, linear-phase processing latency is 4352 samples
and the conservative tail beyond compensation is 4096 samples.
Minimum phase reports neither, and a change of Phase tells the host about its new latency.
Long bass-analysis windows affect display responsiveness, not the reported audio latency.
The spectrogram uses relative adaptive brightness and is not an absolute level meter.

Recover ranges from 0–200%, matching C++.
It adds a finite quadrature-rotated contribution from removed Side amplitude when Width is below one.
At 200%, the recovered contribution is twice its 100% amplitude, not twice the overall output level.
It is not automatic loudness compensation or a power-preserving width law.

Preset files are independent RS JSON, not C++ XML imports or migrated C++ projects.
The Presets callout supports load, Save/Save As, rename, delete, reconnect, and explicit absolute-path import/export.
Filesystem work runs asynchronously and is joined on native editor close.
Stale selections are rejected rather than silently overwriting another instance's changes.

Crossovers use a true logarithmic `f64` mapping, with useful plain-unit snapping for stepped controls,
not JUCE float emulation. Parameter IDs remain stable, but older RS normalized automation is not promised compatibility.
The current implementation is the first supported iteration.
Parameter/project-state and preset schemas are at version 3.
Version 2 added the full-band controls, and version 3 Phase and Slope.
Older data loads with a neutral full band, linear phase, and 24 dB per octave.
Prototype data has no compatibility guarantee and is not migrated.
Before using it with existing data, move aside prototype preset files.
Their library is `~/Library/Application Support/esgrove/ImageControl RS/Presets` on macOS
or `%APPDATA%\esgrove\ImageControl RS\Presets` on Windows.
Recreate Rust plugin instances and host/chain presets saved by prototype builds.
Some prototypes also used version 1, so a matching version number alone does not establish compatibility.
Leave the independent C++ ImageControl library unchanged.
The detached codec uses `Snapshot`, `AnalysisTap`, and `DisplayPreferences` directly, without duplicate state mirrors.

## Build and test

Run `cargo xtask` from any directory of the repository, and the scripts from `plugins/image-control-rs/`.
Both cover [MS Control RS](../ms-control/README.md) together with this plugin.
`--plugin image-control` or `--plugin ms-control` limits the build and `install.sh` to one of them.
Use the Rust toolchain declared by the [root workspace](../../Cargo.toml), a native platform build toolchain,
and a GPU supported by wgpu's Metal or Direct3D backend.
The Rust plugin does not require JUCE to compile.
The macOS AU build additionally requires CMake and an Apple C++/Objective-C++ toolchain.
It fetches an immutable AudioUnitSDK 1.4.0 revision into the selected build tree.
The component statically links the Rust library and does not depend on an installed CLAP or VST3.
Build-tree validation can build the repository-pinned pluginval and clap-validator when they are not on `PATH`.

```shell
# Release VST3 and CLAP, plus AUv2 on macOS, without installation.
cargo xtask build --scope plugins-rust

# Debug build, unit tests, native contracts with packaged editor open/close/reopen,
# and build-tree pluginval and clap-validator validation.
cargo xtask test --scope plugins-rust --validate

# Release build and the same tests.
cargo xtask test --scope plugins-rust --release

# Only ImageControl RS.
cargo xtask build --scope plugins-rust --plugin image-control

# Static checks and additional verification.
cargo xtask format --check --scope plugins
cargo xtask lint --scope plugins-rust
cargo xtask miri-plugins-rust
cargo xtask deny-plugins-rust
./rtsan.sh
./rtsan.sh --format clap
./rtsan.sh --format au
./rtsan.sh --plugin ms-control
```

The default artifacts are `target/bundled/ImageControl RS.vst3`, `ImageControl RS.clap`,
and on macOS `ImageControl RS.component`, relative to the repository root.
The formats of MS Control RS are next to them.
The Windows CLAP artifact is a single file. The macOS CLAP and AU artifacts are bundles.
With cargo-about and jq installed, the build adds `THIRD-PARTY-NOTICES.txt` to `Contents/Resources/licenses/` of each bundle.
`CARGO_TARGET_DIR` overrides the artifact location, resolved from the invocation directory before scripts change directories.
Explicit external target roots are allowed, with canonical path checks rejecting symlink escapes.
Debug packages go to `bundled-debug` instead of `bundled`.
Every script provides `-h` and `--help`.

The packaged realtime checks require macOS, nightly Rust, uv, jq,
and a Homebrew LLVM runtime with the same LLVM major.minor version as the nightly compiler.
They verify allocation and mutex detector controls separately from required-clean callback cases.
Passing these exercised scenarios does not establish audio deadlines or arbitrary host compatibility.

## Cross-implementation tests and local benchmarks

The packaged parity host compares both actual VST3s with deterministic signals and independent neutral,
gain, pan, mono, latency, and tail expectations.
It uses plain-unit parameter mappings, not shared normalized IDs or project-state migration.
Peak residual must stay below `1e-5` full scale and RMS residual below `1e-6`, with exact neutral checks retained.
Parity runs on the build-tree packages and does not install either plugin.
The same host compares MS Control and MS Control RS with `--plugin ms-control`.

```shell
# Build C++ once, then its independent packaged-plugin comparison host.
cargo xtask build --scope plugins-cpp
cmake --build ../../build/plugins-release --config Release --target ImageControlParity
cargo xtask build --scope plugins-rust
./parity.sh --cpp "$PWD/../../build/plugins-release/image-control/ImageControl_artefacts/Release/VST3/ImageControl.vst3" \
    --executable "$PWD/../../build/plugins-release/image-control/ImageControlParity_artefacts/Release/ImageControlParity"
./parity.sh --plugin ms-control --cpp "$PWD/../../build/plugins-release/image-control/MSControl_artefacts/Release/VST3/MS Control.vst3" \
    --executable "$PWD/../../build/plugins-release/image-control/ImageControlParity_artefacts/Release/ImageControlParity"

# Optional local DSP benchmark.
cargo bench -p image-control-dsp --bench dsp -- --quick

# Optional local GPU benchmark.
cargo bench -p image-control-plugin-rs --features render-benchmark --bench spectrogram

# Optional local packaged-processing benchmark.
./benchmark.sh --case recover --frames 960000 --runs 5 --warmup 1
```

Use the `.exe` parity host on Windows.
The saved state and preset formats have fuzz targets in [`rust/fuzz.sh`](../../rust/fuzz.sh),
and ordinary tests run the same contracts on every platform.
The benchmarks are local measurement tools, not correctness checks.
Use Release builds and a matched baseline, and treat DSP, GPU completion, and complete-process timings separately.

## CI verification

Pull requests lint, build, and test both Rust plugins in Debug on macOS and Windows.
On `main`, CI builds and tests them in Debug and Release on both.
It validates VST3 with pinned pluginval strictness 10 and CLAP with pinned clap-validator, exercises CLAP host scenarios,
checks packaged C++/Rust parity, and runs Miri, RealtimeSanitizer, and the cargo-deny license audit.
macOS CI also checks the native CLAP and AU editors of ImageControl RS and validates both installed Audio Units.
CI runs no benchmarks.

## Install

Close hosts using ImageControl RS or MS Control RS before replacing the installed bundles.

```shell
./install.sh
./install.sh --no-build --validate
```

The default per-user VST3 destinations are `~/Library/Audio/Plug-Ins/VST3` on macOS
and `%LOCALAPPDATA%/Programs/Common/VST3` on Windows.
CLAP uses the sibling `CLAP` folder. The macOS Audio Unit uses `~/Library/Audio/Plug-Ins/Components`.
Use `--destination <directory>`, `--clap-destination <directory>`, and `--au-destination <directory>`
to select format-specific folders, and `--validation-level <5-10>` for installed validation.
Rescan the host and select **ImageControl RS** or **MS Control RS**.
The installer never replaces the C++ bundles.
Installed AU validation registers and checks the distinct `aufx / Egir / Esgr`
and `aufx / Emsr / Esgr` components with strict auval.
It fails when another installed component declares the same codes, and runs auval without `DYLD_*` or `LD_*` variables.
`./reset-au-cache.sh` clears stale macOS, Logic, and REAPER Audio Unit caches during development.
Build-tree tests load the exact artifacts without installation or registrar changes.
Local macOS signing is ad-hoc, not Developer ID signing or notarization.

## Scope and limitations

- The VST3 retains its own class identity and `com.esgrove.imagecontrol-rs-own` bundle identity.
  CLAP uses descriptor ID `com.esgrove.imagecontrol-rs-own`.
  The AU uses component identity `aufx / Egir / Esgr` and bundle identity `com.esgrove.imagecontrol-rs.au`.
  Formats share the Rust state codec, not JUCE ImageControl project compatibility or the removed Nice experiment.
- The AUv2 is a native AudioUnitSDK component, described in [Native AU component](ARCHITECTURE.md#native-au-component).
  It supports offline rendering, state before initialization, and restore error reporting.
  It has not been qualified in every host, and state saved by its clap-wrapper builds does not load.
  Clean VST3 or direct CLAP checks do not qualify the AU.
- Only matching mono-to-mono and stereo-to-stereo main buses and 32-bit floating-point processing are supported.
  Each parameter's last host event in a block sets its value, and its ramp starts at that event's sample.
- Audio preparation supports actual rates from 1 through 2,822,400 Hz.
  Spatial analysis supports 8 through 768 kHz, reporting unavailable outside that range without disabling audio.
- Presets store sound, excluding Solo, Delta, Bypass, editor preferences, and local history.
  Project preset origins retain identity and a sound baseline, not permission to overwrite a library revision.
  After project recall, reconnect explicitly before changing the corresponding library entry.
- Windows CLAP exposes the custom Iced editor.
  Bounded callback-removal and lifecycle cases pass, but broader input, genuine mixed-DPI transitions,
  and actual application GUI workflows remain qualification gates.
- Full Iced device-loss recovery, native accessibility qualification, legal module unload/reload,
  and complete upstream widget-cache reclamation are not established.
  Invalid off-thread or reentrant final release retains UI resources as leak containment, not unload qualification.

See [ARCHITECTURE.md](ARCHITECTURE.md) for ownership, DSP, analysis, rendering, state, and verification contracts.
The bounded `editor_compare` example hosts explicit C++ and Rust build-tree bundles with the same stereo comb.
Use it for manual layout and spectrum comparison without audio hardware.
The [current-status evaluation](docs/rust-evaluation.md) summarizes the selected stack and remaining gates.
[Follow-up work](docs/follow-up-work.md) describes planned changes,
including Windows keyboard qualification and AUv3.
[Plugin agent instructions](../plugin-framework/AGENTS.md) and [repository instructions](../../AGENTS.md) govern development.
