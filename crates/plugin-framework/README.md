# Shared crates of the Rust plugins

Three library crates hold what the Rust versions of ImageControl and MS Control have in common.
None of them is a plugin or knows one, and they are not published.

- [`plugin-shared-dsp`](../plugin-dsp/src/lib.rs): crossover filters in both phase modes, control ramps, stereo moments,
  and spatial analysis.
- [`plugin-shared-framework`](src/lib.rs): parameters, saved sounds, local history, presets,
  and the VST3, CLAP, and Audio Unit adapters.
- [`plugin-shared-ui`](../plugin-ui/src/lib.rs): the Iced window bridge, controls, menus, meters, themes,
  and the GPU particle renderer.

[ARCHITECTURE.md](ARCHITECTURE.md) explains how a plugin uses them, and their ownership, threading, and contracts.
The crates belong to the [root Cargo workspace](../../Cargo.toml),
so Cargo commands run from anywhere in the repository:

```shell
cargo test -p plugin-shared-dsp -p plugin-shared-framework -p plugin-shared-ui --all-features
cargo clippy -p plugin-shared-dsp -p plugin-shared-framework -p plugin-shared-ui --all-targets --all-features
```

The tests need no audio device, installed plugin, or host.
Some tests of the particle renderer need a GPU that wgpu supports through Metal or Direct3D 12.
On Windows without a GPU, they run on WARP, the software Direct3D 12 adapter,
which can crash with an access violation when several threads of one process use their own devices.
Add `-- --test-threads=1` to `cargo test` there.
`cargo xtask test` is not affected, because nextest runs each test in its own process.
A change here affects both plugins, so run the tests of [`image-control`](../image-control/README.md)
and [`ms-control`](../ms-control/README.md) too.
`cargo xtask test --scope plugins-rust` runs all of them.
[`AGENTS.md`](AGENTS.md) governs development.
