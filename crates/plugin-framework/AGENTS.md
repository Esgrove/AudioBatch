# AGENTS.md

This file governs the Rust versions of ImageControl and MS Control:
the crates `image-control*`, `ms-control*`, `plugin-dsp`, `plugin-framework`, and `plugin-ui`.
Paths below are relative to this directory.
The plugin and realtime contracts, naming, and testing rules in
[`cpp/plugin-shared/AGENTS.md`](../../cpp/plugin-shared/AGENTS.md) apply too,
but not its JUCE, Direct3D, and Metal instructions.
[`crates/AGENTS.md`](../AGENTS.md) describes the Rust code style.

`../image-control/` and `../ms-control/` contain independent
Rust versions of the plugins in the repository-root Cargo workspace.
They export VST3 and CLAP on macOS and Windows, plus a native AudioUnitSDK AUv2 on macOS.
The `plugin-*` crates hold what both use, described in
[`ARCHITECTURE.md`](ARCHITECTURE.md):
`../plugin-dsp` the crossover filters, ramps, and spatial analysis,
`../plugin-framework` the parameters, state, presets, and VST3, CLAP, and AU adapters,
and `../plugin-ui` the native window bridge, controls, menus, themes, and particle renderer.
These crates know neither plugin. A difference comes in through `PluginDescription` and the static tables.
`../image-control-dsp` owns the imager and its display analysis,
`../image-control` its identity, parameters, state, and editor,
and `../xtask` the bundler of both plugins.
`../plugin-framework/au/` owns the native AU build of both plugins
and the isolated qualification host of ImageControl RS.
The AU component calls Rust through the versioned table in `../plugin-framework/src/au_adapter/mod.rs`,
with distinct `aufx / Egir / Esgr` and `aufx / Emsr / Esgr` identities, never C++ `Egic` or `Egms`.
Keep that table and `../plugin-framework/au/include/ImageControlAUTable.h` in lockstep,
and bump its version on any layout change.
Do not generalize VST3 or CLAP realtime evidence to the AU.
`../ms-control-dsp` owns the strip and the scope analysis of MS Control RS,
and `../ms-control` its identity, parameters, bus layouts, state, and editor.
`../ms-control/tests/contracts/table.rs` pins its parameter table in the host order of the C++ plugin,
and `../ms-control/tests/documents/` its saved formats,
as `../image-control/tests/documents/` does for ImageControl RS.
Add a document there when a saved format changes, and keep the older ones.
Each plugin's `fuzz_contracts.rs` runs the contracts of the `../../fuzz/` targets over them on every platform.
The package and plugin identities are stable across directory renames.
There is no plugin-local GPUI workspace, vendored embedding patch, or nice-plug runtime.
AudioBatch's application GPUI dependencies remain separate.
Use `cargo xtask build`, `test`, `lint`, and `format --check` with `--scope plugins-rust` for both plugins
and the shared crates.
`cargo xtask install --scope plugins-rust` installs them,
`cargo xtask package --scope plugins-rust` builds an installer for each,
and `../../scripts/image_control_benchmark.sh` measures the processing of ImageControl RS.
`cargo xtask cross-plugins-parity` compares them with the C++ versions,
and the `plugins-rust-rtsan-*` tasks check their callbacks.
`--plugin image-control` or `--plugin ms-control` limits the build, the installation, and the packaging to one plugin.
A change in the `plugin-*` crates affects both plugins, so test both.
To look at an editor design by eye,
run its ignored snapshot test with `EDITOR_SNAPSHOTS` set to an absolute directory outside the repository,
such as `cargo test -p ms-control-plugin-rs --lib editor::snapshots -- --ignored`.
Use root Rust lints and formatting, narrow documented unsafe ABI boundaries, and the plugin realtime contracts.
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
[`rust-evaluation.md`](../image-control/docs/rust-evaluation.md).
