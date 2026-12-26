# MS Control RS

A Mid/Side utility for single tracks, zero-latency by default, written in Rust with a native Iced and wgpu editor.
It is the Rust version of [MS Control](../../cpp/ms-control/README.md)
and the companion of [ImageControl RS](../image-control/README.md).
It provides VST3 and CLAP for macOS and Windows, plus an Audio Unit for macOS,
and installs alongside the C++ plugin rather than replacing it.
The C++ plugin remains the supported implementation, and the reference for the features, the sound, and the workflow.

The [C++ README](../../cpp/ms-control/README.md) describes the controls,
the layouts, the phase modes, and the stereo scope,
which work the same here. This one covers what differs.

## Differences from the C++ plugin

- The plugin identity is `com.esgrove.mscontrol-rs`, so hosts list it as a separate plugin.
  Projects, automation, and presets of the C++ plugin do not carry over.
- Presets are JSON files in a library of their own,
  `~/Library/Application Support/esgrove/MSControl RS/Presets` on macOS
  and `%APPDATA%\esgrove\MSControl RS\Presets` on Windows.
- Every control glides from the sample of its host event, not from the start of the block.
- The stereo scope draws through Metal or Direct3D 12.
- The Audio Unit is `aufx / Emsr / Esgr`, and the C++ one `aufx / Egms / Esgr`.

Both versions share the theme preference, so a theme chosen in one editor applies to all of them.

## Build and test

The crates belong to the [root Cargo workspace](../../Cargo.toml).
`cargo xtask` builds, tests, and installs both Rust plugins:

```shell
# Build every format for this platform in Release into target/bundled/
cargo xtask build --scope plugins-rust --plugin ms-control
# Test both plugins and the shared crates, and validate the VST3 and CLAP
cargo xtask test --scope plugins-rust --validate
# Build the C++ versions and compare both implementations of each plugin
cargo xtask cross-plugins-parity
# Install only this plugin
cargo xtask install --scope plugins-rust --plugin ms-control

# Build only the installer of this plugin into dist/
cargo xtask package --scope plugins-rust --plugin ms-control
```

`cargo xtask plugins-rust-rtsan-ms-control` checks the audio callback with RealtimeSanitizer on macOS.
The tests need no audio device, installed plugin, or host.

See [ARCHITECTURE.md](ARCHITECTURE.md) for the signal flow, state, and verification,
and the [shared architecture](../plugin-framework/ARCHITECTURE.md) for the code that both Rust plugins use.
