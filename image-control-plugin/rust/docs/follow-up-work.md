# Follow-up work

This document lists the planned ImageControl RS work that is not implemented yet.
The [evaluation](rust-evaluation.md) records the current status and qualification gates.

## Keyboard ownership in the editor

### Problem

Keys that the editor handles also reach the host on macOS,
and keys that the editor does not handle never reach the host on Windows.

- On macOS, a host shortcut on the same key also fires.
  This covers the editor's own shortcuts, such as Cmd+Z, Shift+Z, Y, B, D, S, F1, and the comma,
  and digits, arrows, and Enter typed into a focused numeric field.
  Unclaimed keys, such as Space for transport, correctly reach the host.
- On Windows, the focused editor keeps every key, so host shortcuts such as Space do nothing while it has focus.

Plugin code cannot fix either case,
because the reported status is decided in the pinned `iced_baseview` fork and in `baseview`.

### Cause

The editor runs on the [Esgrove/iced_baseview](https://github.com/Esgrove/iced_baseview) fork at
the revision pinned in the root `Cargo.toml`, which depends on `baseview` 0.4.2 from crates.io.

- The fork never reports a key as handled.
  `src/shell/mod.rs` creates the shared `event_status` as `EventStatus::Ignored`,
  and its only other write sets `Ignored` again when a native event produces no Iced events.
  `on_event` in `src/shell/window.rs` returns that shared status for every event.
  Iced's own result, whether a widget captured the event, never reaches `event_status`.
- On macOS, `baseview` forwards an ignored key to the parent view.
  `key_down`, `key_up`, and `flags_changed` in `src/platform/macos/view.rs` call the superclass for `Ignored`,
  so the event continues up the responder chain into the host.
- On Windows, `baseview` ignores the status for keys.
  The `WM_KEYDOWN`, `WM_KEYUP`, and `WM_CHAR` branch in `src/platform/win/window.rs` returns `Some(0)`,
  which marks every key as handled, and only `WM_SYSKEYDOWN` reaches `DefWindowProc`.
  The keyboard hook in `src/platform/win/hook.rs` routes keys to the focused baseview window first.
- The editor handles its shortcuts in an `iced::event::listen_raw` subscription in `crates/plugin/src/editor.rs`,
  only for events that no widget captured.
  The subscription runs after the status is decided, so even a fixed bridge would report these shortcuts as ignored.

### Fix

1. In the fork, report the Iced result of each keyboard event.
   After the runtime updates the user interface for an event,
   set `event_status` to `EventStatus::Captured` when Iced returned `Status::Captured` for it,
   and keep `Ignored` otherwise.
   A focused numeric field then keeps its keys, because `text_input` captures key presses while it has focus.
2. In the fork, add a window setting for keys the application claims without a widget,
   such as a predicate on the key and modifiers that the bridge evaluates for keys Iced left ignored.
   The plugin passes a claim function built from the same table as `shortcut_message` in `editor.rs`,
   so the claim list and the shortcut handling cannot drift apart.
   Claimed keys report `Captured`.
   Every other key reports `Ignored`, so modifier shortcuts reach the host unless claimed.
3. On Windows, forward ignored keys to the parent.
   This needs a `baseview` change, because 0.4.2 has no status for keys:
   for an `Ignored` key, post the message to the parent window, or return `None` so that `DefWindowProc` runs.
   Either keep a `baseview` fork beside the `iced_baseview` fork, or send the change upstream and update the pin.
4. Update the fork revision in the root `Cargo.toml`, and pass the claim function from `iced_bridge.rs`.

Each fork change stays small and upstreamable, and is pushed before the commit that pins it,
as the plugin instructions require for the JUCE fork.

### Tests

- In the fork, unit tests of the status mapping: captured, ignored, and claimed keys.
- In the plugin, unit tests that the claim function accepts exactly the documented shortcuts,
  and rejects them while a modal dialog or a numeric draft is open, matching `sound_shortcuts_enabled`.
- A native editor case in the packaged host examples on macOS and Windows.
  It attaches the editor to a parent that records the keys it receives,
  sends Space, Cmd/Ctrl+Z, and a digit while a numeric field has focus,
  and requires Space to reach the parent and the other two to stay in the editor.
- Write each test first and confirm that it fails against the current fork and `baseview`.

## AUv3

AUv3 is not needed for Logic on macOS.
It becomes relevant for Logic Pro for iPad or Mac App Store distribution.
The C++ plugin's `build.sh --auv3` build shows how the extension sandbox and the preset library behave
before any Rust AUv3 work.

[truce](https://github.com/truce-audio/truce) v7.0.1, at commit `05a58779db0bd16b72d176b91756583434236b43`,
builds AUv3 as a Swift `AUAudioUnit` subclass in an app extension inside a container application
(`crates/cargo-truce/templates/au3/AudioUnitFactory.swift`, `crates/cargo-truce/src/commands/install/au_v3.rs`).
Read its design and reimplement the ideas in first-party code.
Do not copy its source files, whose license would need its own notices in the bundles.
Points worth reading before a Rust AUv3:

- The Rust plugin builds as a universal `.framework` that Swift reaches through a bridging header.
  It can reuse the versioned AU callback table in [`au.rs`](../crates/plugin/src/au.rs),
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
