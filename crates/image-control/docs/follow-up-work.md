# Follow-up work

This document lists the planned work on ImageControl RS and MS Control RS that is not implemented yet.
The [evaluation](rust-evaluation.md) records the current status and qualification gates.

## Windows keyboard qualification

The editor reports each key's status to baseview through the pinned forks.
A key reaches the host unless a widget captured it or the editor claims it
as a shortcut with `claims_key` in `crates/image-control/src/editor.rs`.
On Windows, the [Esgrove/baseview](https://github.com/Esgrove/baseview) fork posts ignored keys to the parent window,
which upstream baseview does not do.

The macOS behavior is checked natively by the `clap_editor` example,
whose host parent view records the keys that reach it.
Windows still needs the same check:

- In `examples/support/clap_editor_windows.rs`,
  subclass the parent window procedure to record `WM_KEYDOWN`, `WM_KEYUP`, and `WM_CHAR`.
- Post Space, Ctrl+Z with `SetKeyboardState` holding Ctrl,
  and a digit after clicking the Output value field to the editor's child window,
  and require only Space to reach the parent.
- Add a Windows CI step that runs the example after the Release build.

The `key_forwarding` unit tests in the baseview fork run only on Windows.
They need GitHub Actions enabled on the fork, or a local run on Windows.
Send the baseview and iced_baseview changes upstream, and move the pins once upstream releases them.

## Audio Unit checks of MS Control RS

The [native AU hosts](../../plugin-framework/au/tests/AUHost.mm)
expect the parameters and the latency of ImageControl RS.
MS Control RS builds its component from the same project, and only strict auval of the installed component checks it.
Give the qualification and realtime hosts the parameter ids, bus layouts,
and latencies of the selected `IMAGE_CONTROL_AU_PRODUCT`,
and run them for both plugins in `cargo xtask test` and `cargo xtask plugins-rust-rtsan-ms-control`.

## AUv3

AUv3 is not needed for Logic on macOS.
It becomes relevant for Logic Pro for iPad or Mac App Store distribution.
The C++ plugin's `cargo xtask build --scope plugins-cpp --auv3` build shows how the extension sandbox
and the preset library behave
before any Rust AUv3 work.

[truce](https://github.com/truce-audio/truce) v7.0.1, at commit `05a58779db0bd16b72d176b91756583434236b43`,
builds AUv3 as a Swift `AUAudioUnit` subclass in an app extension inside a container application
(`crates/cargo-truce/templates/au3/AudioUnitFactory.swift`, `crates/cargo-truce/src/commands/install/au_v3.rs`).
Read its design and reimplement the ideas in first-party code.
Do not copy its source files, whose license would need its own notices in the bundles.
Points worth reading before a Rust AUv3:

- The Rust plugin builds as a universal `.framework` that Swift reaches through a bridging header.
  It can reuse the versioned AU callback table in [`au.rs`](../../plugin-framework/src/au_adapter/mod.rs),
  which the AUv2 component already calls.
- The factory class needs `@objc(AudioUnitFactory)`,
  or optimized Swift builds strip it and the extension fails with XPC error 4097.
- An Xcode project generated from a template builds the app and extension targets,
  and signing goes from the inside out: framework, then extension with its entitlements, then the container.
- `fullState` stores the state blob on top of `super.fullState`,
  and `supportsUserPresets` must be true for Logic and GarageBand to offer saving presets.
- The code records Logic sizing behavior, including the autoresizing mask Logic needs before it resizes the view.
- Installation evicts stale registrations with `pluginkit -r`, restarts `pkd`,
  and polls `pluginkit -m` because `pluginkit -a` reports success even when `pkd` is down.

For ImageControl RS, the App Sandbox is the main cost.
The preset library resolves inside the extension's container,
so sharing presets with the other formats needs an App Group container or an explicit import.
Absolute-path import and export need system file panels or security-scoped bookmarks.
Hosts can also load an AUv3 out of process with a remote view,
so the wgpu editor needs qualification in both loading modes.
Estimated effort is three to five weeks.
