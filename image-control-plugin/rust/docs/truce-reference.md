# Truce reference notes

[truce](https://github.com/truce-audio/truce) is a Rust plugin framework
that exports CLAP, VST3, VST2, AUv2, AUv3, and AAX from one plugin crate.
ImageControl RS does not depend on it.
This document records which of its techniques are worth studying for ImageControl RS,
and how each one would change the current first-party VST3, CLAP, and AU delivery.
The emphasis is a native AUv2 built on Apple's AudioUnitSDK without clap-wrapper.

The truce notes describe v7.0.1 at commit `05a58779db0bd16b72d176b91756583434236b43`,
and truce paths are relative to that tree.
AudioUnitSDK notes describe [release 1.4.0](https://github.com/apple/AudioUnitSDK/releases/tag/AudioUnitSDK-1.4.0).
Its commit is `bd98b31feff57a15989fcfab4cd86dc63382b1ac`.
SDK paths are relative to its `include/AudioUnitSDK` and `src/AudioUnitSDK` directories.
Line references drift between releases, so search by symbol name when a path no longer matches.

## Why not adopt truce

- ImageControl RS already ships VST3 and CLAP on macOS and Windows, plus AUv2 on macOS.
  Those are the formats that matter here.
  truce's additional formats are AUv3, AAX, VST2, and LV2, and none of them is needed now.
- Moving would replace qualified wrappers and the native editor lifecycle with a framework
  that has had seven major versions in eight months, each with breaking changes.
- One maintainer writes nearly all of truce.
- truce's VST3 path is a C++ COM shim, which Miri cannot check.
  The current `vst3` binding adapter stays in Rust.
- truce uses the non-SPDX `LicenseRef-TruceLicense-1.0`.
  It is MIT or Apache-2.0 for plugin authors, plus a rider that only restricts reselling truce as a framework.
  Depending on it would need exceptions in [`deny.toml`](../deny.toml) and the root `about.toml`.

## Using the reference

Read truce for its design and reimplement the ideas in first-party code.
Do not copy its source files.
Copied code would need its MIT or Apache-2.0 notice in the bundle's third-party notices,
and the generated notices cover crates, not vendored snippets.
The ideas below are all small enough to rewrite against the existing ImageControl RS types.

## Implementation status

Every item below except AUv3 is implemented in ImageControl RS, with these exceptions and differences:

- **Native AUv2:** implemented as described, with host qualification in Logic,
  Ableton Live, REAPER, and AudioBatch still open.
  The SDK refuses a slice above the maximum frame count before the component renders.
  The component processes out of place, because pulled input buffers may belong to the host.
- **Build-tree auval:** not added. auval needs a registered component,
  so it stays in `install.sh --validate`, which also rejects duplicate registrations and strips loader variables.
- **Panic containment, kernel worker wake-up, block-boundary restore, clap-validator, and the AU cache reset helper:**
  implemented. Restore uses a sequence counter instead of a queued snapshot, which also covers the read after a dequeue.
- **Denormals:** the guard is adopted. On Apple Silicon it speeds up the decaying-tail Recover workload by about 7%,
  and x86-64 was not measured.
- **Ramp start at the event offset:** implemented in both the Rust and the C++ plugin,
  because the C++ glides also started at the partition start and parity requires matching timing.
- **Editor edit queue overflow:** values fold per parameter, as truce does.
- **Key passthrough:** not fixable in the plugin.
  The pinned `iced_baseview` reports every key as ignored, so hosts also receive the editor's own shortcuts.
  [The evaluation](rust-evaluation.md) records the gap and the fork fix it needs.
- **Re-entrant resize:** no change needed. `onSize` only records the size,
  and the editor applies it after every host callback returns, so no grip request runs inside `onSize`.
- **Module unload:** unchanged, as recommended.

## Native AUv2

### Why AUv2

Logic Pro on macOS hosts both AUv2 components and AUv3 app extensions in the same Audio Units menus.
AUv2 remains the common format for plugins distributed outside the Mac App Store.
AUv3 is the only Audio Unit format on iPadOS and iOS,
so it becomes necessary only for Logic Pro for iPad, other iPadOS hosts, or Mac App Store distribution.
JUCE supports both formats.
The C++ ImageControl builds VST3 and AUv2 by default, and an AUv3 with `build.sh --auv3`.
A native AUv2 therefore covers Logic on macOS, and AUv3 stays optional.

### Current delivery

The [AU build](../au/CMakeLists.txt) subclasses `AUEffectBase` from AudioUnitSDK 1.4.0
and calls Rust through the [versioned callback table](../crates/plugin/src/au.rs), as recommended below.
[Native AU component](../ARCHITECTURE.md#native-au-component) describes its locking, offline, parameter, buffer,
and editor behavior.
The component never installs an SDK mutex, so the `AUEntryGuard` lock that `AUBase::SetMutex` enables stays inert.
Host qualification in Logic, Ableton Live, REAPER, and AudioBatch remains open.

### SDK version

Use AudioUnitSDK 1.4.0, not the 1.1.0 that `au/` pins to match clap-wrapper.
The releases between them matter for this component:

- 1.2.0 moves to C++20 and adds `AUConfig.h`.
- 1.3.0 contains minor fixes.
- 1.4.0 moves to C++23 for `std::expected`, and improves exception safety in render paths and buffer allocation.
  It fixes an out-of-bounds read in `AUMIDIBase` deserialization.
  It annotates the real-time paths with `[[clang::nonblocking]]` through the `AUSDK_RTSAFE` macros in `AUUtility.h`,
  so RealtimeSanitizer
  and clang's `-Wfunction-effects` diagnostics can check the component's render path at compile time and run time.
- 1.4.0 keeps render notifications in the lock-free `AUThreadSafeList` (`AUThreadSafeList.h`),
  so render no longer locks a mutex to call them.

C++23 matches the repository's C++ standard, and the SDK's Xcode project targets macOS 11.

JUCE vendors AudioUnitSDK 1.1.0, according to its `JUCE.spdx.json`.
Its `JUCE_UPSTREAM.txt` records two local patches, an Ableton Live element-name workaround
and a parameter-name length fix, but no reason for staying on 1.1.0.
JUCE compiles plugins with C++17 as its minimum (`cxx_std_17` in `extras/Build/CMake/JUCEUtils.cmake`),
and the C++20 and C++23 requirements of 1.2.0 and later are a likely reason.
That is an inference, not a documented decision.

### Recommended approach

Subclass `AUEffectBase` from AudioUnitSDK 1.4.0 in a small Objective-C++ shim,
and call into Rust through a versioned C callback table.
The SDK is Apple-maintained, Apache-2.0, and about 7000 lines.
JUCE's AUv2 wrapper builds on an older release of it,
so the C++ ImageControl Audio Unit already depends on its design in real hosts.

The SDK provides these parts, which a hand-written component would have to implement:

- the `AudioComponentPlugInInterface` dispatch, in `AUPlugInDispatch.cpp`
- stream formats, channel negotiation, and element management
- parameter info, property listeners, and parameter value storage
- the class-info property list for host state and factory presets
- render notification and the input and output buffer plumbing

The subclass overrides these hooks:

- `SaveState` and `RestoreState` (`AUBase.h`)
  embed the Rust state blob from `state::save_bytes` in the SDK's class-info dictionary under one key.
  `RestoreState` returns the error from `state::restore_bytes` instead of discarding it,
  and both work before `Initialize`, because they read and write snapshots only.
- `GetLatency` and `GetTailTime` report the processing latency and tail in seconds.
- `ProcessBufferLists` calls the Rust render callback,
  which admits the block with the existing `AtomicRefCell::try_borrow_mut` pattern.
  A rejected block outputs silence without spinning, matching VST3 and CLAP.
- `SupportedNumChannels` declares only matching mono and stereo layouts.
- `GetParameterInfo`, `GetParameter`, and `SetParameter` map to the shared `Parameters`,
  so the 31 parameter ids and ranges match VST3 and CLAP.

The SDK does not provide two properties, so `GetPropertyInfo`, `GetProperty`, and `SetProperty` add them:

- `kAudioUnitProperty_OfflineRender` switches the Rust DSP to synchronous kernel design,
  which removes the offline-mode limitation.
- `kAudioUnitProperty_CocoaUI` returns the view factory bundle and class.
  The factory opens the Iced editor through the existing native editor bridge.

The subclass never calls `SetMutex`, so no host entry point takes `AUEntryGuard`.
One SDK path still allocates on the render thread,
and the repository does not patch third-party code, so the subclass overrides it.

- `AUBase::ScheduleParameter` appends ramped events to a `std::vector` that reserves 24 entries (`AUBase.cpp`).
  1.4.0 marks the append `AUSDK_RT_UNSAFE`, and a dense automation burst would allocate.
  Override `ScheduleParameter` to write into a fixed-capacity queue
  that keeps the newest event per parameter when full.

Build the subclass and the render callback with `[[clang::nonblocking]]` as well,
so the compiler checks the whole render path that the component owns.

Keep the build in [`au/`](../au/CMakeLists.txt).
Remove the clap-wrapper and CLAP SDK fetches, and move the AudioUnitSDK pin to the 1.4.0 commit.
The Rust static library exports the callback table instead of `clap_entry`,
behind a new `au` feature beside `vst3` and `clap`.
That keeps `au/tests/AUHost.mm`, `au/realtime.cmake`, the finalize and signing target, and the xtask integration.
`au/tests/audit_upstream.py` shrinks to the AudioUnitSDK paths that the component still uses.

Keep the existing component identity, type `aufx`, subtype `Egir`, and manufacturer `Esgr`,
so saved sessions continue to resolve.

### What to borrow from truce's AUv2

truce implements AUv2 without AudioUnitSDK in a plain C component
(`crates/truce-au/shim/au_v2_shim.c`, about 2000 lines).
The SDK replaces most of that, but these parts apply to an SDK-based component as well:

- **Versioned callback table.**
  All shim calls go through one C table, `crates/truce-shim-types/include/au_shim_types.h`.
  Its first word holds a magic number and a version, and the shim checks it before creating an instance.
  The same table can serve a later AUv3 shell.
- **Unique Cocoa view class name.**
  `crates/truce-au/shim/au_v2_view.m` names its `AUCocoaUIBase` class per plugin,
  because libobjc keeps one class per name across every component in a host process.
  When two plugins share a name, REAPER's `classNamed:` returns nil and no editor opens.
  Include the plugin identity and a build-unique suffix in the ImageControl view class name.
- **View liveness.**
  truce's view checks a generation-token registry before touching the instance,
  so a view that outlives `Close` does not use freed state.
- **Fixed view size.**
  AUv2 has no standard resize protocol, and truce pins its container view size.
  ImageControl's embedded grip should resize only its own view within the bounds the host frame allows.
- **Render-thread parameter gating.**
  truce records the render thread and queues a sample-offset event only for `SetParameter` calls from that thread.
  Calls from other threads update the stored value only.
- **Ramp and offset handling.**
  Ramped events become their end value at the ramp's start offset, and offsets are clamped to the block length.
- **Oversized blocks.**
  When the host exceeds the declared maximum frame count, truce zeroes the output instead of allocating.
- **Host notification off the audio thread.**
  A notifier thread calls `AUEventListenerNotify` for editor-side value changes,
  and latency changes are broadcast as `kAudioUnitProperty_Latency` property changes.
- **Validation tooling** in `crates/cargo-truce/src/commands/validate.rs`.
  It runs `auval` with the `DYLD_*` and `LD_*` variables from `cargo run` removed,
  and scans for installed components with the same codes, which explains `-10875` initialization failures.
  `crates/cargo-truce/src/commands/reset_au.rs` clears the AU caches of macOS, Logic, and REAPER.

### Qualification

- Run `au/tests/AUHost.mm` and the AU RealtimeSanitizer cases against the new component.
  The `BLOCKED` audit should become a clean result, or name only the render notification lock if it remains.
- Add `auval -v aufx Egir Esgr` to `build.sh --validate` against a temporarily registered build-tree bundle,
  not only after installation.
- Check offline bounces with crossover changes during rendering in Logic.
- Check state recall, automation, and editor open and close in Logic, Ableton Live, REAPER, and AudioBatch.

Estimated effort is one and a half to two and a half weeks.
The component itself is small, and most of the time goes into host qualification.

## AUv3

AUv3 is not needed for Logic on macOS.
It becomes relevant for Logic Pro for iPad or Mac App Store distribution.
The C++ plugin's `build.sh --auv3` build shows how the extension sandbox and the preset library behave
before any Rust AUv3 work.

truce builds AUv3 as a Swift `AUAudioUnit` subclass in an app extension inside a container application
(`crates/cargo-truce/templates/au3/AudioUnitFactory.swift`, `crates/cargo-truce/src/commands/install/au_v3.rs`).
Points worth reading before a Rust AUv3:

- The Rust plugin builds as a universal `.framework` that Swift reaches through a bridging header,
  with the same versioned callback table as AUv2.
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
Estimated effort is three to five weeks on top of the AUv2 callback table.

## Runtime techniques

### Restoring state between blocks

ImageControl RS already saves from snapshots without touching the audio thread.
Restore stores each parameter atomically and bumps `restore_generation`,
so a block can observe part of a restore while automation runs concurrently.

truce applies parameter values on the host thread.
It queues the custom state in a one-slot `ArrayQueue` with `force_push`, so the newest load wins.
The audio thread applies it at the start of the next block
(`crates/truce-core/src/wrapper.rs`, `apply_queued_state`).
It also publishes the loaded state into the save snapshot at once,
so a save before the next block returns what was loaded.

ImageControl could queue a complete validated `Snapshot` the same way and apply it at the next block boundary.
That would make a restore atomic to one block.
Estimated effort is a few days, including the existing restore contract tests.

### Sample-accurate parameter changes

ImageControl samples automation once per host block.
truce's `crates/truce-core/src/chunked_process.rs` splits the block at parameter change events.
It merges events closer together than a minimum sub-block size,
and re-bases output events to block offsets.

ImageControl's FIR processing advances in partitions and its controls already ramp over 20 ms,
so splitting convolution at event offsets is not worth its cost.
A cheaper improvement is to start each control ramp at its event's sample offset
instead of at the block start, using the last event per parameter as today.
That would remove block-size dependence from automation timing without splitting convolution.
Estimated effort is about a week, with parity checks against the C++ plugin.

### Kernel worker wake-up

The [kernel worker](../crates/dsp/src/kernel_worker.rs) polls every 20 ms.
truce's `AudioTap` stream worker and task pool park and are woken with `unpark`,
with a long timeout only as a safety net (`crates/truce-core/src/audio_tap.rs`, `crates/truce-core/src/tasks.rs`).
Waking the kernel worker when a design request or retirement is queued would shorten crossover changes
and remove idle wake-ups.
`Thread::unpark` does not allocate or lock, so the audio thread may call it.
Confirm that with the RealtimeSanitizer cases.
Estimated effort is one to two days.

### Analyzer transport

The [analyzer transport](../ARCHITECTURE.md#analyzer-transport-and-stream-identity)
already pushes whole stereo frames into an `rtrb` ring, drops frames when it is full, and has a single claimed consumer.
truce's `AudioTap` provides the same guarantees with an interleaved `ArrayQueue`.
It offers nothing ImageControl lacks, and ImageControl's generation tokens go further.

### Denormals

ImageControl RS does not set flush-to-zero or denormals-are-zero during processing.
truce's `DenormalGuard` in `crates/truce-core/src/denormal.rs` saves the floating-point control register,
sets FTZ and DAZ on x86 or `FPCR.FZ` on aarch64, and restores it when the callback returns.
The guard covers the whole wrapper callback.
Its comments record a validator run that was about 2.4 times slower without it.

Decaying FIR history and the 20 ms ramps can produce subnormal values after the input stops.
Measure the tail with the existing benchmarks before and after a guard.
A guard changes results only for subnormal values, but verify the parity matrix and bit-exact neutral output.
Estimated effort is one to two days.

### Panic containment in callbacks

ImageControl wraps the VST3 factory in `catch_unwind`, but not the process callbacks.
truce wraps every extern and audio callback, and zeroes the output when a panic is caught.
A panic unwinding across `extern "C"` aborts the host process.
Wrapping the VST3, CLAP, and future AU process entry points would turn that into a silent block.
Estimated effort is about a day.

### Re-entrant resize

truce stores a resize request that arrives during another GUI call in a packed `AtomicU64`,
and applies it on the next size query (`crates/truce-vst3/src/lib.rs`, `pending_resize`).
VST3 forbids `resizeView` from inside `onSize`.
Compare this with the ImageControl grip path in [`host/view.rs`](../crates/plugin/src/host/view.rs)
when working on the open resize and mixed-DPI gates.

### Key passthrough

Unused keys reach the host only through iced_baseview's ignored-event status,
and no test covers host passthrough.
truce makes the egui editor return each key it has not claimed as ignored.
Modifier shortcuts go to the host unless claimed, a focused text field keeps all keys,
and claims last one frame (`crates/truce-egui/src/claims.rs`).
ImageControl could adopt an explicit claim list of its documented shortcuts,
and add a native editor case that checks a DAW shortcut such as Space reaches the host.

### Module unload

Legal module unload is an open qualification gate.
truce pins its own module with `dladdr` and `dlopen` when it starts its worker pool,
so a host `dlclose` cannot unmap code that parked threads still run (`crates/truce-core/src/tasks.rs`).
ImageControl joins its workers on close, so it does not need the pin for correctness.
A pin is a fallback if a host is found to unload while UI teardown is still pending.
It would make unload a no-op rather than proving it legal.

### Editor edit queue overflow

The CLAP editor queues edits in an `ArrayQueue` of 1024.
truce folds a parameter change into the queued change for the same parameter when its event list is full,
rather than dropping it (`crates/truce-core/src/events.rs`).
Folding per parameter would make the latest editor value win under a burst of gestures.

## Validation

- Add [clap-validator](https://github.com/free-audio/clap-validator) to `build.sh --validate` and CI.
  truce's `crates/cargo-truce/src/commands/validate.rs` runs it next to pluginval and auval.
- Run auval in `build.sh --validate`, as described for the native AUv2.
  truce strips the `DYLD_*` and `LD_*` variables that `cargo run` injects before running auval.
  It also scans for installed components with the same codes,
  which explains `-10875` initialization failures.
- Add an AU cache reset helper modeled on `crates/cargo-truce/src/commands/reset_au.rs`,
  for stale registrations during AU and AUv3 development.
- truce's screenshot baselines are not proposed.
  The repository's GUI tests assert behavior through controls, not pixels.

## Suggested order

| Step | Effort | Gain |
|---|---|---|
| Panic containment in process callbacks | ~1 day | Host survives a plugin panic |
| clap-validator and build-tree auval | 1–2 days | Format conformance on every validation run |
| Native AUv2 on AudioUnitSDK | 1.5–2.5 weeks | Removes every documented clap-wrapper limitation and the entry lock |
| Kernel worker unpark | 1–2 days | Faster crossover changes, no idle polling |
| Denormal guard, measured | 1–2 days | Possible tail CPU reduction |
| Block-boundary state restore | a few days | Block-atomic restore |
| Ramp start at event offset | ~1 week | Block-size-independent automation timing |
| AUv3 on the shared callback table | 3–5 weeks | iPadOS and Mac App Store delivery, sandboxed presets |

The native AUv2 is the main format step, because it covers Logic on macOS.
AUv3 waits for an iPadOS or Mac App Store goal, and builds on the AUv2 callback table.
