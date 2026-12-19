# ImageControl: remaining macOS checks for the stereo history and full-band panel

The per-band history lanes, the full-band Mid, Side, and Width stage,
and the full-band inspector panel are committed on `main`, from `efe10891` to `511536e5`.
They passed every check that runs on Windows,
except the known Windows failure `CompactLayout.InlineNamesDoNotCommitOrDismissNumericEntry`.
The checks below need a Mac with Homebrew LLVM and Ninja.
Run them from `image-control-plugin/` unless a step says otherwise.

Fix each failure in its own `image-control:` commit, staged with explicit paths.
For a bug, write a test that reproduces it first.
CI runs most of these steps too, so a green `image-control.yml` run on macOS covers the same ground.

## 0. Get the commits onto the Mac

The Windows checkout of `main` is 16 commits ahead of `origin/main` and 2 behind,
so it needs the two remote commits before it can be pushed.
Then pull `main` on the Mac.

## 1. Build and run the unit tests

Apple Clang and libc++ have not built these changes yet.

```shell
./build.sh --test --debug
./build.sh --test
```

Done means both pass, including the Audio Unit build.
Check whether `CompactLayout.InlineNamesDoNotCommitOrDismissNumericEntry` passes on macOS.
If it fails there too, it is not a Windows-only failure.

## 2. Validate with the pinned pluginval

The parameter count changed, so validate Debug and Release at strictness 10:

```shell
cmake -S . -B cmake-build-debug -DAUDIOBATCH_PLUGINVAL=ON
cmake --build cmake-build-debug --config Debug --target ImageControl_pluginval
cmake -S . -B cmake-build-release -DAUDIOBATCH_PLUGINVAL=ON
cmake --build cmake-build-release --config Release --target ImageControl_pluginval
```

## 3. Run the sanitizers

```shell
./sanitize.sh
./sanitize.sh --thread
./sanitize.sh --realtime
```

ThreadSanitizer covers the Mid and Side peak atomics and the metering enable flags.
`RealtimeTests.cpp` has a scenario with peak metering and a non-neutral full-band stage,
which has never been compiled, because it builds only with RealtimeSanitizer.
Done means the detector controls and clean direct-processing cases pass,
and the `BLOCKED` audits list only the known JUCE host and wrapper findings.

## 4. Fuzz the sound state codec

`7e9e480e` added the `SoundStateFuzzer` harness from Windows.
There it compiles with MSVC `/W4 /WX` and replays its nine seeds without an abort,
but the libFuzzer build is unverified.

```shell
./sanitize.sh --fuzz
actionlint ../.github/workflows/image-control.yml
```

Done means the `SoundStateFuzzer.Corpus` CTest replay passes
and the 60-second fuzz run ends with "Every fuzz run passed."
If the build fails, check the global `-fsanitize=fuzzer-no-link` in `cmake/Verification.cmake` first,
since sanitizer builds treat warnings in owned targets, including JUCE modules, as errors.
If a run fails at startup or exit, check the static `FuzzContext` in `tests/fuzz/SoundStateFuzzer.cpp`,
which keeps a JUCE initialiser and an `ImageControlProcessor` alive until the process exits.

## 5. Lint with the RealtimeSanitizer sources

After step 3, lint includes `RealtimeTests.cpp` from the RTSan compilation database:

```shell
./lint.sh --check
```

## 6. Measure coverage

```shell
./coverage.sh --lcov
```

Check the coverage of `src/ui/FullBandPanel.cpp`, which also holds `PeakMeter`,
`src/ui/StereoHistory.cpp`, and `src/ui/StereoHistoryLane.cpp`,
and add tests for uncovered behavior that matters.

## 7. Build the AUv3

The AUv3 target uses the shared source lists, so it includes the new files,
but it has not been built with them.

```shell
./build.sh --auv3
```

## 8. Validate the installed Audio Unit

This installs the plugins and changes the Audio Unit registry,
so run it only when you want them installed:

```shell
./install.sh --reuse --validate
```

## 9. Look at it in a host

The tests make no pixel assertions.
Open the plugin in a host on a Retina display.
Show and hide the history lanes and the full-band panel,
resize the window with the panel open and closed,
and check that the history traces, peak meters, and collapsed rail draw cleanly.
