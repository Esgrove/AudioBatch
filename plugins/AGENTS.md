# AGENTS.md

`plugins/` is one C++23 and JUCE project with two plugins and the code they share.
ImageControl is a multiband mid/side stereo imaging effect.
It builds as a VST3 on macOS and Windows, and as an Audio Unit on macOS, with an optional AUv3 on macOS.
MS Control is its Mid/Side companion for single tracks, zero-latency by default,
as a VST3 and, on macOS, an Audio Unit.
`shared/` holds the controls, meters, spatial analysis, state, presets, and history that both plugins link,
and the OpenGL particle renderer of ImageControl's spectrogram and MS Control's stereo scope.
This file governs everything under `plugins/`,
and paths below are relative to it unless they start with `../`.
Run the build, format, lint, and test commands below from `plugins/`.

The plugins live in the AudioBatch repository and are mainly used from AudioBatch's plugin chain,
but they are independent plugins, not part of either application.

- Their names, ids, and namespaces never carry AudioBatch branding.
  ImageControl's namespace is `esgrove::image_control`, its bundle id `com.esgrove.imagecontrol`,
  and its plugin code `Egic`.
  MS Control's namespace is `esgrove::ms_control`, its bundle id `com.esgrove.mscontrol`, and its plugin code `Egms`.
  The shared code's namespace is `esgrove::plugin_shared`. Both plugins use the manufacturer code `Esgr`.
- The repository's feature scope and behavioral parity rules for the C++ and Rust applications do not apply here.
- It does not link AudioBatch's application code, so `audiobatch::utils`, `console::`, `utils::format`,
  `utils::enumFromId`, and the logging helpers are not available.
- The root [`AGENTS.md`](../AGENTS.md) still applies,
  including the platform scope, the Python and uv rules, staging with explicit paths,
  and never running destructive git commands.

[image-control/README.md](image-control/README.md) and [ms-control/README.md](ms-control/README.md)
describe the features and commands for users.
[image-control/ARCHITECTURE.md](image-control/ARCHITECTURE.md)
and [ms-control/ARCHITECTURE.md](ms-control/ARCHITECTURE.md) explain ownership,
signal flow, threading, and the numerical contracts. The MS Control one also describes the shared code.
Read the architecture section of the area you change before changing DSP, state, threading, or rendering code.

## Rust implementations

`image-control-rs/` and `ms-control-rs/` contain independent Rust
versions of the plugins in the repository-root Cargo workspace.
They export VST3 and CLAP on macOS and Windows, plus a native AudioUnitSDK AUv2 on macOS.
`shared-rs/` holds what both use, described in [`shared-rs/ARCHITECTURE.md`](shared-rs/ARCHITECTURE.md):
`shared-rs/crates/dsp` the crossover filters, ramps, and spatial analysis,
`shared-rs/crates/framework` the parameters, state, presets, and VST3, CLAP, and AU adapters,
and `shared-rs/crates/ui` the native window bridge, controls, menus, themes, and particle renderer.
These crates know neither plugin. A difference comes in through `PluginDescription` and the static tables.
`image-control-rs/crates/dsp` owns the imager and its display analysis,
`image-control-rs/crates/plugin` its identity, parameters, state, and editor,
and `image-control-rs/crates/xtask` the bundler of both plugins.
`image-control-rs/au/` owns the native AU build of both plugins and the isolated qualification host of ImageControl RS.
The AU component calls Rust through the versioned table in `shared-rs/crates/framework/src/au_adapter/mod.rs`,
with distinct `aufx / Egir / Esgr` and `aufx / Emsr / Esgr` identities, never C++ `Egic` or `Egms`.
Keep that table and `image-control-rs/au/include/ImageControlAUTable.h` in lockstep,
and bump its version on any layout change.
Do not generalize VST3 or CLAP realtime evidence to the AU.
`ms-control-rs/crates/dsp` owns the strip and the scope analysis of MS Control RS,
and `ms-control-rs/crates/plugin` its identity, parameters, bus layouts, state, and editor.
`ms-control-rs/crates/plugin/tests/contracts/table.rs` pins its parameter table in the host order of the C++ plugin,
and `ms-control-rs/crates/plugin/tests/documents/` its saved formats,
as `image-control-rs/crates/plugin/tests/documents/` does for ImageControl RS.
Add a document there when a saved format changes, and keep the older ones.
Each plugin's `fuzz_contracts.rs` runs the contracts of the `../rust/fuzz/` targets over them on every platform.
The package and plugin identities are stable across directory renames.
There is no plugin-local GPUI workspace, vendored embedding patch, or nice-plug runtime.
AudioBatch's application GPUI dependencies remain separate.
Use `cargo xtask build`, `test`, `lint`, and `format --check` with `--scope plugins-rust` for both plugins
and the shared crates.
The scripts in `image-control-rs/` install them and run their parity, realtime, and benchmark checks.
`--plugin image-control` or `--plugin ms-control` limits the build and `install.sh` to one plugin,
and selects the plugin that `parity.sh` and `rtsan.sh` check.
A change in `shared-rs/` affects both plugins, so test both.
To look at an editor design by eye,
run its ignored snapshot test with `EDITOR_SNAPSHOTS` set to an absolute directory outside the repository,
such as `cargo test -p ms-control-plugin-rs --lib editor::snapshots -- --ignored`.
Use root Rust lints and formatting, narrow documented unsafe ABI boundaries, and the plugin realtime contracts below.
For all Rust plugin code, including test helpers, benchmarks, and examples,
return domain-specific structs with named fields for values with distinct meanings instead of raw tuples,
especially three or more values or ambiguous two-value results.
For example, use `ParameterRange { minimum, maximum, step }` instead of `(f64, f64, f64)`.
Tuple aliases are not a substitute for named fields.
Keep conventional coordinates, homogeneous bounds, key-value iterator items, channel endpoints,
and tuples required by external traits when their positional meaning is clear.
Preserve external interfaces and serialized formats when improving internal return types.
Treat Rust state/class identities separately from the C++ persistence contracts.
Cross-implementation state migration is not implied.
The evaluation and remaining platform/lifecycle gates are documented in
[`image-control-rs/docs/rust-evaluation.md`](image-control-rs/docs/rust-evaluation.md).
The C++-specific organization, JUCE, and OpenGL instructions below apply to the C++ implementation.

## Layout

- `image-control/src/ImageControlProcessor.*` owns the host-facing lifecycle, the parameter state, the analyzer tap,
  correlation monitoring, and state synchronization.
- `image-control/src/ImageControlEditor.*` composes the controls, the analysis worker, and the OpenGL rendering.
- `image-control/src/Parameters.*` defines the stable parameter ids, version hints, ranges, defaults, display conversions,
  the crossover ordering rule, and the editor-setting property names.
  It also holds the helpers that several areas share,
  and re-exports the `OptionalRef` alias of `shared/ParameterSupport.h`.
- `image-control/src/ProcessingState.*` holds ImageControl's `SoundSchema`
  and its sound state codecs, which forward to the shared codecs in `shared/state/`.
  `image-control/src/UserPresets.*` is the shared preset library with that schema and ImageControl's folder.
  The local undo history is the shared `shared/state/ParameterHistory.*`.
- `image-control/src/dsp/` holds the imager, the minimum-phase band split, the realized band responses,
  and the band correlation.
  It uses no components or OpenGL.
- `image-control/src/ui/` holds the reusable controls, gestures, and display algorithms.
  `SettingsChoices.*` there describes ImageControl's choices and toggles, and resets the display appearance.
- `image-control/tests/` holds the GoogleTest suites, `TestMain.cpp`, the shared `TestSignals.h`,
  and the RTSan-only `RealtimeTests.cpp`.
  `image-control/tests/fuzz/` holds the `SoundStateFuzzer` libFuzzer harness of the state codecs,
  its dictionary, and its seed corpus of valid version-1, version-2, and version-3 states and malformed ones.
  `SpectrogramOverlayTests.cpp` owns CPU-only overlay geometry and response-cache tests,
  and `ImageControlEditorTests.cpp` owns editor layout and analysis lifecycle tests.
  Processor correlation lifecycle tests live in `CorrelationTests.cpp`,
  the history lane and full-band panel editor tests share `MeterDisplayTestSupport.h`,
  and non-finite parameter notification tests live in `HostContractsTests.cpp`.
  Particle projection and band-strip gestures have their own topic suites,
  and `HistorySeriesTests.cpp` tests the shared history series with other numbers of readings.
  Compact band geometry and input, compact editing workflows, processor state, and preset results have separate files,
  with shared test support headers for helpers used across those files.
  `PluginParity.cpp` hosts cross-implementation workloads from `PluginParityScenarios.*`,
  and those of MS Control from `MSControlParityScenarios.*`.
- `image-control/benchmarks/` holds `Benchmark.cpp` for the `ImageControlBenchmark` command,
  `CallbackBenchmarks.cpp` for processor workloads, `ComponentBenchmarks.cpp` for isolated CPU probes,
  and their shared `BenchmarkSupport.h`.
  `RenderBenchmark.cpp` measures the OpenGL renderer for `ImageControlRenderBenchmark`,
  and `render_benchmark.py` pairs its runs with the Rust renderer benchmark.
  It also holds `PresetWriter.cpp` for `ImageControlPresetWriter`,
  and `compare_formats.py`, which compares the VST3 and the Audio Unit through the AudioBatch CLI.
  `render_workload.py` generates the shared GPU workload, and `render_compare.py` compares saved render captures.
  Benchmarks run locally only. CI only builds the console tools and checks their `--help`.
- `image-control/test-signals/generate.py` writes reference signals
  into the ignored `image-control/test-signals/output/` directory.
- `shared/ParameterSupport.*` holds `FiniteParameter`, the parameter factories, and the unit conversions.
  `shared/analysis/` holds the audio-to-editor SPSC queue,
  the spatial spectral analysis with its multi-resolution and single tier layouts,
  and the stereo position curve with its limits and defaults.
  `shared/dsp/` holds the control glide, the stereo moments, and the crossover filters both plugins use:
  the linear-phase filter design, partitioned convolution, and crossover bank,
  the minimum-phase Linkwitz-Riley splitter and quadrature allpass pair,
  and the phase switch that fades between the modes.
  `shared/state/` holds the `EditableProcessor` base,
  the sound snapshots and codecs, the history, and the preset library,
  and `shared/ui/` the slider, the radio choice with its indicator and segment styles, the band Solo button,
  the history attachments, the meters and their range, the toolbar,
  the section handle in `DisplayDisclosure.*`, the history graphs' bucket ring, binning, and spans in `HistorySeries.h`,
  the tooltip bubble, the desktop overlay helpers, the editor scale, the look and feel,
  the gear button, callout, and Processing and Interface sections of Settings in `SettingsControls.*`,
  the descriptors of the editor settings that Settings offers in `SettingsChoices.*`,
  the context menu router and item builders in `ContextMenu.*`,
  the context menu sections of the sliders, parameter buttons, and meters in `ContextMenuSections.*`,
  the dark and light themes, and the theme preference that every editor of both plugins shares.
  `shared/ui/gl/` holds the particle renderer with its render targets and shaders,
  and the particle type and colours, which need no OpenGL.
  A plugin's `SoundSchema` gives the shared state code its identity, its sound state version,
  the parameters later versions add, an optional migration of older sounds whose values changed their meaning,
  its audition parameters, and its preset identity.
  The comparison, provenance, and preset file versions are shared constants, so a bump changes both plugins.
  `shared/tests/` holds test support that both plugins' suites include,
  with the snapshot mode of the test executables in `SnapshotSupport.h`,
  and `shared/tests/fuzz/` the `ThemePreferenceFuzzer` harness of the shared theme preference file and its seed corpus.
- `ms-control/src/` holds MS Control's processor, editor, and parameters,
  with the minimum-phase and linear-phase processing in `ms-control/src/dsp/`.
  `ms-control/src/scope/` holds the stereo scope's choices,
  its sample projections, colours, gain, and particles, and its Mid/Side history,
  which `ScopeAnalysis.*` runs for the shown displays, all without components or OpenGL.
  `ScopeEngine.*` there owns the OpenGL context and the renderer while the scope is open,
  `ScopePlot.*` paints the guides, labels, and history, `ScopeView.*` is the card with its title row,
  `ScopeChoices.*` describes the scope settings, and `ScopeSettingsSection.*` is their section of Settings.
  `MSControlEditorLayout.cpp` lays the editor out in cards at the height of its band count,
  `MSControlEditorMenus.cpp` holds the context menu sections of its elements,
  `MSControlEditorScope.cpp` runs the stereo scope, `MSControlEditorWindows.cpp` opens Settings,
  and `SettingsPanel.*` is the content of its Settings callout, built from the shared settings sections,
  with the Processing choices of `processingChoices()`.
  `BuildInfo.h.in` is the template of the generated header with MS Control's own version.
  `ms-control/tests/` holds its GoogleTest suites, `TestMain.cpp`,
  `TestSignals.h`, the editor suites' shared `EditorTestSupport.h`, and the RTSan-only `RealtimeTests.cpp`.
  `ms-control/tests/fuzz/` holds the `MSControlStateFuzzer` harness, its dictionary, and its seed corpus.
- `ms-control/MSControl.cmake` adds the MS Control plugin with its own version,
  `ms-control/MSControlTests.cmake` its tests, and `ms-control/MSControlRealtime.cmake` its RTSan scenarios.
  `CMakeLists.txt` includes them after ImageControl.
- `cmake/Verification.cmake` adds the sanitizer and coverage options.
  `CMakeLists.txt` also includes `../cpp/cmake/Optimizations.cmake`,
  so the plugins target the same CPUs and optimizations as AudioBatch.

Every source is listed explicitly:
`PLUGIN_SHARED_SOURCES`, `PLUGIN_SHARED_GL_SOURCES`, `IMAGE_CONTROL_SOURCES`,
and `IMAGE_CONTROL_TEST_SOURCES` in `CMakeLists.txt`,
and `MS_CONTROL_SOURCES` and `MS_CONTROL_TEST_SOURCES` in the MS Control CMake files.
Add a new file to the matching list.
Shared code that needs `juce_opengl` goes in `PLUGIN_SHARED_GL_SOURCES`,
which both plugins and `ImageControlRenderBenchmark` compile.
Include a plugin's headers by their path relative to its `src/` directory, such as `#include "dsp/MultibandImager.h"`,
shared headers by their path relative to this directory, such as `#include "shared/ui/ControlSlider.h"`,
and test helpers by their path relative to the plugin directory, such as `#include "tests/TestSignals.h"`.
Never include with `../`.
`.clang-format`, `.clang-tidy`, `.cmake-format.yaml`, `image-control/tests/.clang-tidy`,
and `ms-control/tests/.clang-tidy` are symlinks to the C++ project's files.
On Windows they need Developer Mode and `git config core.symlinks true` before checkout.

## Plugin Contracts

Hosts, saved projects, and automation depend on these contracts.
Treat a change to any of them as a deliberate compatibility decision, and test it.
They hold for ImageControl, and the MS Control section below lists where it differs.
Shared code must keep both plugins' contracts, so test a shared change against both suites.

- **Parameter ids and version hints are persistence and automation contracts.**
  Never rename, remove, reorder, or re-hint an existing parameter.
  Append a new parameter at the end of the layout in `Parameters.cpp` with the next version hint, currently 10,
  and give it a default that keeps older projects sounding the same.
- **Every parameter is a `FiniteParameter`.**
  It rejects non-finite values and invalid text while keeping the previous value.
- **Neutral settings are bit-exact transparent in linear-phase mode**, the default.
  At neutral settings the output is the input delayed by the latency, bit for bit,
  through the exact-neutral shortcut rather than floating-point cancellation.
  Minimum-phase mode always passes the crossovers, so it is exempt,
  but neutral settings still copy its allpassed reference exactly and give a silent Delta.
  Keep the processor and imager tests that check this passing without a tolerance.
- **Latency and tail are reported to hosts.**
  In linear-phase mode the latency is the kernel half-length plus one partition, 4352 samples at 48 kHz,
  and the tail covers the FIR ring beyond the latency-compensated endpoint.
  Minimum-phase mode has zero latency and no tail,
  and the processor publishes the latency of a Phase change at once from the message thread,
  and within one 50 ms timer period from any other thread.
  Update both reports when the filter design or partitioning changes. Bypass never changes latency.
- **Real-time callbacks do not allocate, lock, block, print, or log.**
  Preparation allocates every buffer and the initial kernels.
  Crossover kernels are designed on the kernel design thread and swapped in at partition boundaries,
  except that the processing thread designs them synchronously when the host sets non-realtime mode.
  Minimum-phase crossovers glide, with their coefficients designed per sample on the processing thread.
  The analyzer queue is single-producer, single-consumer, and drops frames instead of blocking.
  State save and restore allocate and lock, so they stay off the audio thread.
- **Saved state stays loadable.**
  Host state holds the parameter tree, the comparison state, and the editor state.
  Sound snapshots, comparison state, and preset files carry their own version constants.
  Missing properties and parameters restore from fixed defaults, and older states load without a gain-derived migration.
  Bump a version constant only with a tested migration or fallback for the older format.
- **Threads keep their ownership.**
  The live editor `ValueTree` belongs to the message thread.
  Host state callbacks use detached snapshots and never wait for message dispatch.
  Local history is never serialized, and host automation never enters it.
  Only the processing thread touches the correlation moments and convolution history.
- **Only matching mono-to-mono and stereo-to-stereo main bus layouts are supported.**
- **Validation is never skipped silently.**
  A missing pluginval or a failed auval run fails the command.
  RTSan `BLOCKED` audits of JUCE host and wrapper code are not clean results.

### MS Control

- **Parameter ids and version hints are persistence and automation contracts**, as in ImageControl.
  Every parameter of the first version has hint 1, Phase and Slope have hint 2,
  Delta, Mono, and the band solos have hint 3, the third crossover and the fourth band have hint 4,
  and new parameters append with the next hint, currently 5.
  The band count keeps its id and position, and its choices are two, three, and four bands.
  The Listen parameter keeps its Delta choice, which plays Stereo with Delta, for hosts and saved projects.
- **Zero latency and no tail in minimum-phase mode**, the default.
  Every minimum-phase path is a per-sample matrix or a low-order IIR filter.
  Do not add a stage that needs latency there without a deliberate, tested decision.
  Linear-phase mode reports the shared bank's latency, the kernel half length plus one partition,
  and its half length as the tail,
  and the processor publishes the latency of a Phase change as ImageControl does.
- **Neutral settings are bit-exact transparent** for every layout.
  In minimum-phase mode the output is the input with zero latency, through `MidSideStrip::isSettledNeutral`,
  for every band count, because bands with neutral trims and no muting Solo skip the crossovers.
  In linear-phase mode the output is the input delayed by the latency, bit for bit, for every band count.
- **Every control glides from the first sample of the block that changed it**,
  so real-time and offline renders and any host block split give the same output.
- **Mono to mono, stereo to stereo, and mono to stereo main buses are supported.**
  Mono to stereo is stereo processing of identical channels.
  A block processed before preparation never reads past the buffer's channels,
  and linear-phase mode clears it until the bank is prepared, as ImageControl does.
- **Real-time callbacks do not allocate, lock, block, print, or log.**
  Preparation allocates the linear-phase buffers and kernels and starts the bank's design thread,
  which designs crossover kernels except while the host renders offline, as in ImageControl.
- **Saved state stays loadable.** MS Control's `SoundSchema` versions its sound state independently of ImageControl's,
  starting at 1, with the same migration rules.
  Version 3 counts the band count choice from two bands,
  and `migrateOlderSound` in `Parameters.cpp` converts the band count of older sounds and host states.
  The comparison, provenance, and preset file formats are shared with ImageControl and carry the same versions.
  Listen, Bypass, Delta, Mono, and the band solos are audition parameters that stay out of sound snapshots,
  and its preset library is `esgrove/MSControl/Presets`.

## Dependencies

- JUCE, from the [Esgrove/JUCE](https://github.com/Esgrove/JUCE) fork, as the shared `../cpp/JUCE` submodule.
  Fix JUCE bugs in the fork instead of working around them in plugin code.
  Commit the fix on the fork's `master` in JUCE's own code style, keep each patch small and upstreamable,
  push it before the commit that refers to it, and update the submodule in the commit that relies on the fix,
  with a test that pins the fixed behaviour,
  as `image-control/tests/HostContractsTests.cpp` does for non-finite parameter notifications.
  The C++ application and the test plugin build against the same submodule,
  so a submodule update must also pass the C++ workflow.
- GoogleTest, fetched by CMake at a pinned commit, for the unit tests.
- RapidCheck, fetched by CMake at the same pin as `../cpp/CMakeLists.txt`,
  only for the property tests of the versioned state codecs, the minimum-phase filter stability,
  the stereo scope's projections and gain, and the analyzer's noise levels in the unit tests.
  Each property runs through `rc::check` inside a GoogleTest case,
  and `RC_PARAMS="max_success=10000"` runs a deeper sweep.
  The slow noise level property runs a tenth of the configured cases.
- {fmt}, fetched by CMake at the same pin as `../cpp/CMakeLists.txt`,
  only for the console tools: the benchmarks, the preset writer, the parity host, the RTSan test hosts,
  and the snapshot mode of the test executables.
  It is never linked into the plugin or its format wrappers.
- Do not edit third-party code. Fix warnings and build issues in plugin code or plugin configuration first.

## Working Rules

- Prefer modern C++23 idioms.
  Use concepts and `requires` clauses when they express a meaningful type requirement,
  instead of SFINAE or `std::enable_if`.
- Keep the DSP independent of components and OpenGL,
  `SpatialAnalyzer` independent of the editor and the renderer,
  and OpenGL drawing code in the `ParticleRenderer` files in `shared/ui/gl/` only.
- Keep GLSL programs in `shared/ui/gl/shaders/` as `.vert` and `.frag` files,
  embedded by `PluginShaders` at build time.
  Keep Rust WGSL in its own `.wgsl` file and load it with `include_str!`.
  Never maintain shader programs as inline C++ or Rust strings or read them from disk at runtime.
  Follow the root shader-source rules and include GLSL in the plugin's clang-format checks.
- Keep shared helpers in `Parameters.*` or the file of their topic rather than duplicating them in components.
- Preserve DSP operation order, precision, and rounding when optimizing.
  Do not substitute approximate constants, reciprocals, or fast math without verification.
  Prefer multiplication by one half over division by two for floating-point values.
  Measure runtime changes with `ImageControlBenchmark` against a matched baseline.

### macOS And Windows Portability

- Keep every source and test compatible with Apple Clang and libc++ on macOS and MSVC and its STL on Windows.
  A macOS build or clang-tidy pass does not establish Windows compatibility.
  Consider both Debug and Release, since checked iterators and optimizer diagnostics differ between them.
- Treat standard-library iterators as iterators, never as raw pointers.
  Do not declare the result of `std::ranges::find` with `auto*`, even when macOS clang-tidy suggests it.
  Prefer `std::ranges::contains` when only membership matters.
- Review lint autofixes for assumptions about iterator representation, pointer constness, and platform APIs.
- ImageControl's editor and MS Control's open stereo scope need OpenGL 3.3. macOS uses half-float accumulation textures
  and Windows full-float textures.
  Audio processing and controls must keep working when the renderer is unavailable.
- On Windows the OpenGL context covers only the spectrogram view or the plot of the scope,
  so the other components get sharp Direct2D text.
  Its native window covers sibling components, so the tooltip bubble and the Settings callout open as desktop windows.
  Place a new overlay
  that can reach over the spectrogram or the plot with `OVERLAY_PLACEMENT` from `shared/ui/DesktopOverlay.h`,
  or make it a child of that view.
  MS Control uses that placement only while its scope is open, through `MSControlEditor::overlayPlacement`.
- MS Control creates the scope's context when the scope opens and destroys it when the scope closes,
  so a closed scope has no context, no render thread, and no audio copy.
- If only macOS validation is possible, state that limit rather than claiming both platforms were verified.

## Code Style

- Prefer direct brace initialization for data members and namespace-scope constants,
  such as `float sampleWeight {0.0F};` and `constexpr std::size_t BAND_COUNT {4};`,
  instead of copy initialization with `=`.
  Do not extend this to local variables, loop initializers, or constructor initializer lists.
  Only add an empty `{}` initializer when value initialization is needed,
  and keep another form when braces would change type deduction or constructor overload selection.
- Name shared constants in `SCREAMING_SNAKE_CASE`: namespace-scope constants, including file-local ones,
  and static class constants.
  Constants inside a function, including `constexpr` locals, are local variables and use camelCase.
- Prefer named constants over unexplained numeric literals for domain concepts, protocol fields,
  policy limits, and reused values. Keep self-evident arithmetic and conventional values inline.
- Group decimal integer parts only when they have five or more digits.
  Leave four or fewer integer digits ungrouped, such as `4000` and `4000.0`.
  Use apostrophes in C++, such as `48'000`, and underscores in Rust, such as `48_000`.
  Fractional groups remain allowed independently, such as Rust `1681.974_450_955_533`.
  C++ float literals use the uppercase `F` suffix.
- Every source and header file begins with a `///` file comment, before `#pragma once` and the includes,
  that names its main types or functions and their role in the plugin.
- Every function has a `///` docstring that explains what it does and why,
  including threading constraints, real-time safety, and ownership rules.
  Document a function on its definition in the `.cpp` when one exists, not again on the header declaration.
  Header-only code, inline functions, and templates are documented where they are defined.
  Types, enums, aliases, constants, and data members keep their docs in the header.
- When one data member of a struct has a docstring, give every data member one.
  Document either every enumerator of an enum or none of them.
- Prefer full names instead of abbreviations, such as `crossovers` instead of `xovers`.
  Established terms such as `dB`, `id`, `fft`, `min`, and `max` are fine.
  Avoid single character names, except plain loop indices.
- Compare floating-point values with `juce::approximatelyEqual`, and `!juce::approximatelyEqual` for inequality.
  Use `juce::exactlyEqual` only where a bit-exact comparison is the intent, such as neutral-setting checks.
  Direct `==` and `!=` on floating-point values trigger `-Wfloat-equal`, which is an error.
- Index per-sample audio loops with `operator[]`, not the throwing `at()`.
- Plugin code in `image-control/src/`, `ms-control/src/`, and `shared/` never prints to stdout or stderr.
  It runs inside hosts without a console, and output from the audio thread would break the real-time contract.
  `DBG` is acceptable only for debug-build diagnostics off the audio thread,
  such as the shader link failure in `ParticleRenderer.cpp`, because Release builds compile it out.
- The console tools print with `fmt::print`, to `stdout` or `stderr`, with literal format strings.
  Avoid `fmt::println`, because it triggers MSVC warning C4702 inside fmt with warnings as errors.
- Every source builds with the strict warning set in `CMakeLists.txt` and warnings as errors,
  applied per file to the plugin, test, benchmark, and preset writer sources.
  JUCE headers are system includes, so their warnings are not reported.

## Ownership and Pointers

Express ownership in the type.
Prefer a value or a reference, then a smart pointer, and a raw pointer only at a documented API boundary.

- Hold sole ownership in `std::unique_ptr` created with `std::make_unique`,
  and use `std::shared_ptr` only for a genuinely shared lifetime.
- Do not write `delete`.
  Use `new` only where JUCE takes ownership, such as `createEditor` and `createPluginFilter`.
- Pass a required object as `T&` or `const T&`, contiguous elements as a `std::span`,
  and return a value or a `std::optional` instead of a nullable pointer.
- Use the plugin's `OptionalRef<T>` from `Parameters.h` for non-owning references that may be absent,
  and `std::reference_wrapper<T>` for non-null references in assignable containers,
  such as the parameter references into the parameter tree.
  Document who owns the referenced object and how long it stays valid.
- Keep a pointer to a component that may be destroyed first as a `juce::Component::SafePointer`
  and check it before use, especially in asynchronous callbacks.
- Give a class with a reference data member deleted copy and move operations.
- Keep raw pointers at JUCE, OpenGL, and platform API boundaries, such as channel pointer arrays,
  and document on each retained pointer who owns the object, whether it can be null, and how long it stays valid.

## Code Organization

The detailed rules are in [`../.agents/rules/code-organization.md`](../.agents/rules/code-organization.md)
and [`../.agents/rules/comments.md`](../.agents/rules/comments.md), which cover this plugin too.

- Follow the C++ Core Guidelines NL.16 order: types and aliases, special members, functions, then data.
- Within a class, put `public` before `protected` before `private`.
  Put constructors, the destructor, and copy and move operations first, then static methods.
- Keep ordinary methods separate from overrides, grouping overrides by their JUCE interface.
  Within a block, group by return type and alphabetize names, keeping overloads together.
- Put member functions before data members in each access section, and group fields by type.
- Correctness, lifetime dependencies, and real-time contracts take priority over cosmetic sorting.
  Match constructor initializer lists to declaration order,
  and explain a dependency-sensitive declaration order with a short comment.
- Do not define structs, classes, or enums inside classes.
  Declare them at namespace level, or in the anonymous namespace of the one `.cpp` that uses them.
- Give each `.cpp` file a single anonymous namespace right after the project namespace opens,
  for its file-local types, constants, and helpers, instead of `static`.
- Make enums `enum class`.
- Put all plugin code in `namespace esgrove::image_control`, `esgrove::ms_control`, or `esgrove::plugin_shared`,
  with nested namespaces such as `test` and `benchmark`.
  Only `createPluginFilter`, `main`, and forward declarations of third-party types stay outside.
- Do not write classes with only static members, and do not use `using namespace` or namespace aliases.
- Keep headers self-contained, with no reliance on transitive includes and no cyclic dependencies.
- Split a file that reaches about 1000 lines into focused parts by topic,
  as `SpatialSpectrogramViewInput.cpp` is split from `SpatialSpectrogramView.cpp`, but avoid very small files.
- Use `constexpr` and `consteval` whenever possible.
- clang-format sorts the includes, so do not sort them by hand.

## Build And Verification

The build needs CMake 4.2 or newer, a C++23 compiler, and the JUCE submodule,
initialized from the repository root with `git submodule update --init cpp/JUCE`.
macOS builds use the Xcode toolchain and Ninja when available, with macOS 15 as the minimum deployment target.
Windows builds use Ninja by default, or Visual Studio with `--generator visual-studio`.
Both projects take ccache from `../cpp/cmake/CompilerCache.cmake` when it is installed, except with Visual Studio.

```shell
# Build the Release VST3s, and on macOS the signed Audio Units, of both plugins into cmake-build-release/
cargo xtask build --scope plugins-cpp
# Build and run the unit tests of both plugins, in Debug or Release
cargo xtask test --scope plugins-cpp
cargo xtask test --scope plugins-cpp --release
# Also validate both built VST3s with pluginval, without installing them
cargo xtask test --scope plugins-cpp --release --validate
```

The build also accepts `--debug`, `--clean`, `--plugin`, and `--auv3`,
and the test command `--validation-level <5-10>`.
Debug builds go into `cmake-build-debug/`, and Windows builds with Visual Studio into `cmake-build-vs-<type>/`.
pluginval comes from `PATH`, or is built at a pinned version in the repository's `.deps/` directory.
For the pinned validator explicitly, configure with `-DAUDIOBATCH_PLUGINVAL=ON`
and build the `ImageControl_pluginval` and `MSControl_pluginval` targets.
On macOS, `--auv3` also builds the `ImageControlAUv3` target, with plugin code `Egi3`.
Its AUv3 extension is embedded in the `ImageControl AUv3` Standalone app.
JUCE builds AUv3 only with the Xcode generator, so it uses the separate `cmake-build-xcode-<type>/` workspace,
configured with `IMAGE_CONTROL_AUV3=ON` and without tests.
Keep the AUv3 target on the shared source, definition, and library lists in `CMakeLists.txt`.
The extension is sandboxed, so it has its own preset library container.

`./install.sh` builds and copies both plugins into the user's plugin folders,
and `./install.sh --validate` also validates the installed VST3s and, on macOS, the registered Audio Units with auval.
`./install.sh --auv3` also installs the AUv3 app into `~/Applications`
and registers it with Launch Services and PlugInKit.
`./install.sh --help` lists the other build options and the macOS `--notarize` mode.
Both change the installed plugins and the Audio Unit registry,
so run them only when the user asks for an installation or installed-format validation.

The sanitizer and coverage scripts are macOS only, and each uses its own build directory.
All sanitizer builds use RelWithDebInfo for optimization with debug symbols and frame pointers.
Sanitizer builds treat warnings in owned targets, including their JUCE modules, as errors.
Fetched dependencies keep their own warning policies.
`CMakePresets.json` owns the sanitizer configure, build, and test settings.
`sanitize.sh` selects the matching preset and discovers Homebrew LLVM for RTSan and libFuzzer.
Direct `macos-rtsan` or `macos-fuzz` preset use requires `IMAGE_CONTROL_LLVM_PREFIX` set to `brew --prefix llvm`:

- `./sanitize.sh` runs the unit tests of both plugins under AddressSanitizer
  and UndefinedBehaviorSanitizer in `cmake-build-mac-asan/`.
- `./sanitize.sh --thread` runs them under ThreadSanitizer in `cmake-build-mac-tsan/`.
- `./sanitize.sh --realtime` checks the callbacks with Homebrew LLVM RealtimeSanitizer in `cmake-build-mac-rtsan/`.
  It builds `ImageControlRealtimeTests`
  and runs one CTest case per callback scenario through `../tests/realtime_sanitizer.py`.
  It checks detector controls, clean direct-processing cases,
  and the exact build-tree VST3 with its known JUCE host and wrapper findings as explicit `BLOCKED` audits.
  It also builds `MSControlRealtimeTests`, whose clean cases cover each layout neutral,
  active over every band count with recovery engaged and released, through every transition,
  and with the scope tap into a drained and a full queue, in both phase modes.
  Diagnostics are kept under `cmake-build-mac-rtsan/realtime-artifacts/`.
  The checks detect exercised unsafe calls, not audio deadlines.
- `./sanitize.sh --fuzz` builds `SoundStateFuzzer`, `MSControlStateFuzzer`,
  and `ThemePreferenceFuzzer` with Homebrew LLVM, ASan, and UBSan in `cmake-build-mac-fuzz/`.
  It replays `image-control/tests/fuzz/corpus/SoundStateFuzzer/`,
  `ms-control/tests/fuzz/corpus/MSControlStateFuzzer/`,
  and `shared/tests/fuzz/corpus/ThemePreferenceFuzzer/` through CTest,
  then fuzzes each for 60 seconds, or `--seconds <count>`.
  New inputs go to `cmake-build-mac-fuzz/fuzz-corpus/` and crashing inputs to `cmake-build-mac-fuzz/fuzz-artifacts/`,
  so the committed corpus never changes.
  Add a seed there when a state or preference format changes, and keep each harness in step with the code it fuzzes.
- `./coverage.sh --lcov` measures source coverage of `image-control/src/`, `ms-control/src/`, and `shared/`
  across both test executables, and `--open` opens the HTML report.
  The reports are in `cmake-build-mac-coverage/coverage/`.

Run the sanitizers after changing ownership, threading, buffer handling, or callback code.

CTest runs the tests in parallel, each in its own process.
A test that needs a native window opens it with `showOnDesktop` from `shared/tests/DesktopTestSupport.h`,
never `addToDesktop`, because windows of concurrent tests take the keyboard focus from each other.

Benchmarks are not tests, and the test command does not build them.
They need a workspace configured with the tests, which it does:

```shell
cargo xtask test --scope plugins-cpp --release
cmake --build cmake-build-release --config Release --target ImageControlBenchmark
# On macOS. The Visual Studio generator writes cmake-build-vs-release/Release/ImageControlBenchmark.exe.
./cmake-build-release/ImageControlBenchmark --quick
```

Use a Release build for measurements, and `--help` for the workload options such as `--focused`.
`IMAGE_CONTROL_HARDENING=OFF` gives a separate build for comparing the cost of standard library hardening.
The results describe CPU callback work, not GPU drawing or device deadlines,
and are evidence of an improvement only against a matched baseline.
On macOS, `image-control/benchmarks/compare_formats.py` compares the installed VST3
and Audio Unit through the AudioBatch CLI.
It requires both installed formats, so it is not a routine check.

## Testing

- `ImageControlTests` and `MSControlTests` hold plain GoogleTest suites, one topic per file,
  registered with CTest under the `unit` label.
  Run one suite with `ctest --test-dir cmake-build-debug -R <Suite>`,
  or the executable with `--gtest_filter=<Suite>.*`.
- Tests exercise the real processor, imager, and components, not a separate model of them.
  Prefer independent expectations, such as analytical signals, direct convolution, and exact neutral output,
  over values recorded from the current implementation.
- Keep unit tests focused and fast, with bounded waits for worker threads.
  Do not use installed plugins, physical audio devices, screenshots, or pixel assertions.
  Accessibility checks use native component peers.
- To look at a design by eye while changing the UI, write pictures of the real components instead of running tests:
  `ImageControlTests --snapshots <directory>` and `MSControlTests --snapshots <directory>`.
  They write PNGs of the Settings panel and the editors in their main layouts, in both themes.
  `--size` selects the content sizes: `small` for the editor's minimum, `medium` for its default,
  `large` for 1920 by 1080, a custom `<width>x<height>`, or `all`, and each editor clamps a size to its limits.
  `--scale` selects the editor scales, `100`, `125`, `150`, `200`, or `all`.
  Both take comma-separated lists and write every combination, by default `medium` at `100`.
  Add a scene to the plugin's `tests/TestMain.cpp` when a new layout needs a picture.
  The pictures are a tool, not a test, so write them outside the repository and never compare them in a test.
  The OpenGL spectrogram and the particles of the stereo scope are not captured, so their areas stay empty.
- Add tests for new DSP behaviour, parameters, state formats, and host lifecycle contracts.
  A new parameter needs tests of its host index, its default for older states,
  and its automation in real-time and offline processing.
- Each plugin's `RealtimeTests.cpp` builds only in the `realtime` sanitizer configuration,
  where it fails to compile without RealtimeSanitizer.
  Mark only the callback under test as nonblocking, and keep setup and assertions outside the marked region.
- Test the plugin itself, not the shell scripts, Python tooling, or CI configuration.
- The tests' `.clang-tidy` links disable `readability-magic-numbers`, since tests compare against literal expected values.
- Pull requests run `../.github/workflows/pr-plugins.yml`: Debug builds and tests on macOS and Windows,
  and the console tools on macOS.
  `pr-image-control-rs.yml` checks the Rust implementations the same way, with Clippy.
- Pushes to `main` run the full suite in `../.github/workflows/plugins.yml`:
  Debug and Release builds and tests on macOS and Windows, pinned pluginval, Audio Unit validation on macOS,
  and, on macOS only, clang-tidy, AddressSanitizer, ThreadSanitizer, RealtimeSanitizer, state codec fuzzing,
  and coverage.
  It builds the parity host and the console tools, and checks the tools' `--help`, but runs no benchmarks.
  It also builds, tests, and validates the Rust implementations and compares both packaged versions of each plugin.

## Formatting

- After changing any C++ source or header, run `clang-format -i --style=file` on each changed file.
- After changing Rust code under `image-control-rs/`, `ms-control-rs/`, or `shared-rs/`, run `rsorder --fix` on it,
  which moves its items into the order that `../rust/AGENTS.md` describes.
- After changing code or prose, run `slb --fix` on the changed files to reflow their comments, docstrings, and Markdown.
  It lists the violations it cannot fix, which need fixing by hand.
- `cargo xtask format --scope plugins` formats the plugins' C++ sources and headers, CMake files, shell scripts,
  Rust crates, Python scripts with ruff, and prose with slb when installed.
  `--check` only verifies them, and CI runs it for the whole repository.
- The pre-commit hooks in `../.pre-commit-config.yaml` also format the plugin's C++, CMake, Rust, and shell files,
  order its Rust items with rsorder, reflow its prose with slb,
  and check its shell scripts with shellcheck.

## Linting

- After any C++ change, run `cargo xtask lint --scope plugins-cpp` to check the plugins with clang-tidy,
  and fix what it reports.
  It uses the C++ project's `.clang-tidy`, and the tests' `.clang-tidy` for the tests.
- It exits with code 1 when clang-tidy reports any warning, and `--fix` applies the offered fixes.
  `--changed` lints only the files changed since the last commit, including untracked ones,
  and `--staged` only the staged ones.
  A changed header also lints the source file of the same name next to it.
- Lint configures a Debug build with the tests enabled to get its compilation database,
  and generates the required headers.
  It lints the `RealtimeTests.cpp` files only when the RealtimeSanitizer workspace exists,
  so run `./sanitize.sh --realtime` first on macOS to include them.
- If a clang-tidy check is genuinely a poor fit, disable it in the shared `.clang-tidy` with a comment explaining why,
  since the C++ application uses the same configuration.
  Do not silence individual warnings with inline comments.

## Prose Style (Comments, Docstrings, Markdown)

Use [semantic line breaks](https://sembr.org/) for code comments, docstrings, commit messages, and Markdown files.

- Target a soft line length of about 120 characters.
  Break a line only when it would exceed the limit or when a break aids readability.
- Break at semantic boundaries, after a sentence or at a logical clause boundary, never mid-clause.
- Prefer simple sentences separated by periods and commas. Avoid semicolons and em dashes.
- Never use trailing comments on the same line as code. Place the comment on its own line above the code.
- Comments describe what the code does now and why, not the change that introduced it.
  Avoid phrases such as "previously", "no longer", or "this PR".
  Comments on state migrations describe what each step does and why it exists.

Example:

```cpp
/// Designs the replacement kernels for the crossovers of the pending request into the inactive slot.
/// Runs on the kernel design thread, or on the processing thread when the host renders offline.
/// The audio thread switches to the new slot at the next partition boundary.
```

## Notes

- Shell scripts live in this directory.
  Their `common.sh` sets `REPO` to `plugins/` and sources `../common.sh`,
  which holds the helpers shared with the AudioBatch projects.
- `bump-version.sh` bumps the C++ version in `CMakeLists.txt`
  and the Rust version in `image-control-rs/crates/plugin/Cargo.toml`,
  each from its own current value, a patch by default, or `--major` or `--minor`.
  `--cpp` or `--rust` bumps only one of them, and `--commit` commits the version files and tags each bumped version.
  `--ms-control` bumps only the MS Control version in `ms-control/MSControl.cmake`,
  and `--ms-control-rs` only the MS Control RS version in `ms-control-rs/crates/plugin/Cargo.toml`.
  Both release independently.
- `package-macos.sh` and `package-windows.sh` build one installer per plugin, each with its own version,
  or only one with `--plugin image-control` or `--plugin ms-control`.
  The Windows product scripts in `installer/` share their layout through `installer/plugin.iss`,
  and each keeps a fixed AppId of its own.
- `CLAUDE.md` is a symlink to this file. Only edit `AGENTS.md` directly.
