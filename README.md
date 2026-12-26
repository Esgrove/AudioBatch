# AudioBatch

Audio analysis and batch processing tools for macOS and Windows.
Measure sample peak, true peak, and integrated loudness (EBU R128), cache results in SQLite,
and normalize or process files through plugin chains.
Both applications provide a GUI with waveform and spectrogram previews, artwork, and playback, plus a CLI.

The user guides explain how to use [AudioBatch](docs/user-guide/audiobatch.md),
[ImageControl](docs/user-guide/image-control.md), and [MS Control](docs/user-guide/ms-control.md),
with the calculations behind them.
See [Editing and building the user guides](docs/user-guide/README.md) to update the guides and their HTML pages.

## Projects

- [`cpp/audiobatch/`](cpp/audiobatch/README.md): the C++23 and JUCE application, `AudioBatch` and `audiobatch`.
  Hosts VST3 effects and, on macOS, Audio Units.
- [`crates/`](crates/README.md): the Rust application, `AudioBatchRs` and `audiobatch-rs`, built on gpui-kit.
  Hosts VST3 and CLAP effects on both supported platforms.
- [`cpp/image-control/`](cpp/image-control/README.md): ImageControl, an independent four-band stereo imaging effect,
  and [MS Control](cpp/ms-control/README.md), its zero-latency Mid/Side companion for single tracks.
  Both are available as VST3 and, on macOS, an Audio Unit,
  and as [independent Rust versions](crates/image-control/README.md) with CLAP.

The two applications are equal implementations of the same behavior, and neither is a reference for the other.
The applications share `AudioBatch/analysis.db`, but keep settings, logs, plugin lists, chains, and presets separate.
Their CLIs use matching analysis and normalization options and table, CSV, and JSON output.

Shared resources include [`assets/`](assets), [test fixtures](fixtures/README.md),
and the [test VST3 plugin](cpp/test-plugin/README.md).
See [Performance](docs/performance.md) for dated measurements and reproduction instructions.

## Build And Install

Follow each project's README for prerequisites.
The root wrappers build both applications and install them alongside ImageControl
and MS Control in their C++ and Rust versions:

```shell
./build.sh
./install.sh
cargo xtask test
cargo xtask format --check
```

Select a project to run just its part, for example `./build.sh rust` or `./install.sh cpp --app-only`.
The build copies the finished applications to `build/bin/`.
Use `--debug` for Debug application builds and each command's `--help` for its options.
`cargo xtask list` shows every build, test, lint, and audit task.
`cargo xtask package` builds the distribution installers of both applications
and of the C++ and Rust versions of ImageControl and MS Control.
It detects the platform, and `--scope`, `--plugin`, and `--formats` limit what it packages.
`./package-macos.sh` and `./package-windows.sh` call it, for example `./package-macos.sh plugins-rust`.
On macOS, these are Apple Silicon `.pkg` installers in `dist/macos/` with customizable App/CLI
and VST3/Audio Unit checkboxes, with CLAP for the Rust plugins, supporting `--sign` and `--notarize`.
Distribution has a fixed `apple-m1` baseline. Local builds remain native.
Each app, CLI, and plugin includes a generated `THIRD-PARTY-NOTICES.txt` in its `licenses/` directory,
and the installers add the user guide.
The Rust installers need `cargo install --locked cargo-about --features cli` to generate theirs.
`--no-build` requires unchanged artifacts from a successful distribution build, not local build outputs.

On Windows, these are x64 Inno Setup installers in `dist/windows/`.
They install for all users or only the current user, with App/CLI components and the CLI on PATH.
Distribution targets AVX2 (`x86-64-v3`) and links the Visual C++ runtime statically,
so no redistributable is needed.
It requires Inno Setup 7 (`winget install JRSoftware.InnoSetup.7`).
The Rust installers also need cargo-about.
`--sign` signs the binaries, setups, and uninstallers with signtool,
using `WINDOWS_SIGN_CERT_SHA1`, or `WINDOWS_SIGN_PFX` with `WINDOWS_SIGN_PFX_PASSWORD`.

### macOS signing setup

Developer ID distribution needs no App ID or App Store Connect record, only two certificates and a notary profile.
Set this up once per Mac:

1. In Xcode, open Settings → Accounts, select the team, and choose Manage Certificates.
   Add **Developer ID Application** and **Developer ID Installer**.
   The private keys stay in the login keychain of that Mac.
   To use another Mac, export both certificates with their keys from Keychain Access as a `.p12` and import it there.
2. Create an app-specific password at [appleid.apple.com](https://appleid.apple.com) and store a notary profile:

   ```shell
   xcrun notarytool store-credentials audiobatch-notary --apple-id <apple-id> --team-id <team-id>
   ```

3. Check the exact identity names with `security find-identity -v -p basic | grep "Developer ID"`,
   then copy [`.env.local.example`](.env.local.example) to the git-ignored `.env.local` and fill it in.
   Signing reads it, and variables already set in the environment override it.
   Set `CODESIGN_IDENTITY` and `INSTALLER_SIGN_IDENTITY`
   when the certificate names differ from `Developer ID Application: <org> (<team-id>)`
   and `Developer ID Installer: <org> (<team-id>)`.

Then run `cargo xtask package --notarize`.
It submits each installer as soon as it is built, keeps building the others while Apple processes it,
and staples all tickets at the end.

## Formats And Compatibility

Both applications read WAV, AIFF, FLAC, and MP3 and write normalized or processed output as AIFF.
C++ also registers Ogg Vorbis and uses Core Audio for AAC and Apple Lossless on macOS.
Rust reads AAC and Apple Lossless on both platforms, using a native macOS backend for selected AAC streams.
See the project READMEs for format boundaries.
A few rare variants open in only one application, and the other one reports the file as unreadable.
Only Rust reads 64-bit float WAV, 20-bit AIFF, and AIFC of the types `in24`, `in32`, and `fl64`.
Only C++ reads RF64, 24-bit `sowt` AIFC, and WAV files whose headers have unusual sizes.

Lossless normalization is sample-exact between implementations in peak mode
and differs by at most one PCM step in loudness mode.
Lossy decoding can differ.
Rust supports mixed VST3 and CLAP chains on macOS and Windows.
CLAP hosting is Rust-only because the bundled JUCE has no CLAP host.
Audio Unit hosting remains C++-only on macOS.
Plugin chains and presets are implementation-specific and cannot be shared.
Only plugin scanning is isolated in a worker process.
A plugin crash or hang during processing, playback, or editing can still affect the application.

## File Safety

**Normalization and plugin processing replace originals by default.**
Replaced files go to the system trash unless the CLI uses `--delete`.
Existing output is protected unless overwrite is enabled.
Cancellation preserves uncommitted originals and keeps completed output.
Both CLIs handle Ctrl-C and exit with status 130.

## Development

Build and test every project with `cargo xtask`, which works from any directory.
Cargo commands work at the repository root, sharing [workspace dependencies](Cargo.toml) and `target`.
For example, `cargo check -p audiobatch-cli` or `cargo test -p audiobatch-core`.
`cargo xtask` runs the checks of all three projects in parallel from the root [`xtask.toml`](xtask.toml),
and the [xtask runner](crates/xtask/README.md) describes its groups and scopes:

```shell
cargo xtask
cargo xtask test --scope rust
cargo xtask all-checks
```

Read [repository agent instructions](AGENTS.md) and the project's own instructions before making changes.
Implementation details are in the [C++ architecture](cpp/audiobatch/ARCHITECTURE.md)
and [Rust architecture](crates/ARCHITECTURE.md).
