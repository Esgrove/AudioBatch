---
name: all-checks
description: Run the complete applicable AudioBatch verification suite, fix issues, and report remaining coverage gaps.
argument-hint: "[all|audiobatch|cpp|rust|plugins] [check-only] [coverage] [fuzz] [mutants] [deny] [additional instructions]"
---

# Run all checks

Run the project's checks, not just a plan or a list of commands.
This command is for interactive runs.
Automated code-factory runs use scoped checks, as the Factory Work section of `AGENTS.md` describes.
Arguments: $ARGUMENTS
Treat arguments or instructions appended to this command as the requested scope, mode, and constraints.
If the arguments line still shows a literal `$ARGUMENTS` placeholder, use the text the user wrote after the command.
Default to the whole repository, fixing issues found by the checks and rerunning affected validation.
`check-only` runs non-autofixing checks and reports issues
without editing tracked source, configuration, lockfiles, or test expectations.
Do not use autofixing commands in check-only mode. State the selected scope and mode before starting.

The `coverage`, `fuzz`, `mutants`, and `deny` modes add the long-running checks of the same name,
each run through its xtask group with the selected scope, such as `cargo xtask --scope rust mutants`:

- `coverage` runs the coverage of both applications and reports the summaries and report paths.
- `fuzz` fuzzes every Rust target and C++ harness, including the decoder diagnostic campaign.
- `mutants` runs `rust/mutants.sh` and reports the missed and timed-out mutants.
  Without `check-only`, add tests that kill the non-equivalent missed mutants.
- `deny` audits the Rust dependencies with cargo-deny.

The coverage and fuzzing steps listed below run in every full run on macOS.
The modes run them through xtask instead, and add mutation testing and the dependency audit,
which a full run otherwise leaves out.

`cargo xtask all-checks` runs the checks below in parallel from the root `xtask.toml`,
with `--scope cpp`, `rust`, `plugins`, or `audiobatch` for a narrower scope,
and logs each task under `target/xtask-logs/`.
Use it as the runner when it fits the request, and read its result recap and warnings.
This checklist stays authoritative: run any check it lists that the task file lacks,
and the fixes and reporting below apply the same way.

## Scope and preparation

Accept these scope selectors, case-insensitively:

- `all`, or no scope: the whole repository, including both applications, the plugins, and shared tooling.
- `audiobatch`: both `cpp/audiobatch/` and the application crates in `crates/`,
  plus their shared fixtures, test plugin, assets, tests, and tooling.
  Exclude ImageControl-specific work.
- `cpp`: the C++ application and shared support that affects it.
- `rust`: the Rust application and shared support that affects it, including the JUCE test plugin.
- `plugins`, `imagecontrol`, `image-control`, or `imagecontrol plugin`:
  `cpp/image-control/`, `cpp/ms-control/`, `cpp/plugin-shared/`, their crates in `crates/`, and `plugins/`
  and the shared C++ configuration, JUCE, assets, helpers, and tests it depends on.

Read root `AGENTS.md`, the selected projects' instructions and architecture documents,
and their verification scripts and relevant `.github/workflows/` files before running commands.
For the plugins, read `cpp/plugin-shared/AGENTS.md` and `crates/plugin-framework/AGENTS.md`,
the `README.md` and `ARCHITECTURE.md` of `cpp/image-control/`
and `cpp/ms-control/`, and the applicable `.agents/rules/` files.
The current scripts and workflows are authoritative if this checklist becomes stale.
Support only macOS and Windows. Run each project's commands from its own directory.
Only the checks that the current host can run are applicable.
Leave the others to CI, as the Host Platform Checks section of `AGENTS.md` describes.

1. Record `git status --short`, the host, compiler and toolchain versions, and the selected scope.
   Preserve existing work. Do not stage, commit, clean build directories, or run destructive Git commands.
2. Check prerequisites before expensive builds.
   These include the JUCE submodule, CMake, the native C++ toolchain, uv, and the Rust toolchain as applicable.
   Full macOS checks also need Homebrew LLVM and Ninja, nextest, cargo-llvm-cov, cargo-fuzz,
   nightly Rust with Miri and rust-src, and the matching Rust/LLVM runtime required by `rust/rtsan.sh`.
   Inspect script help for exact requirements.
   Do not silently install global tools, modify `.env.local` or other local configuration, or alter toolchain defaults.
   Initialize missing submodules or download LFS objects only when permitted, without overwriting local changes.
3. For application checks, ensure `fixtures/normalization/` contains materialized LFS audio, not pointer files.
   Use the repository's Git LFS setup and `git lfs pull` when downloads are permitted.
   Otherwise report the full-corpus checks as blocked, not passed.
4. Make a checklist of every applicable tier below.
   Run independent checks separately so one failure does not hide later checks.
   Do not run competing builds in the same workspace or desktop GUI suites concurrently.
   Avoid concurrent full-core builds and benchmarks. Preserve exit codes when capturing logs.
5. Use the existing isolated test runners. Never normalize committed fixtures in place,
   scan installed plugins, open physical audio devices, or use production application storage.
   Do not invoke `install.sh` as part of routine checks.

## Formatting and shared tooling

For `all`, run `cargo xtask format --check` from the repository root.
It covers both projects, the plugins, the test plugin, shell scripts, Python, prose, and JSON in parallel.
Add `--scope cpp`, `rust`, or `plugins` for a single project.

The format tasks can skip optional tools such as shfmt and slb when absent.
Record those omissions explicitly.
From the repository root, run `slb` over the whole repository, including `.agents/`,
and `rsorder crates fuzz` for the Rust item order
and documentation warnings.
In fix mode, run `rsorder --fix` and `slb --fix` with the same paths instead, which also list what they cannot fix.
From the repository root, run `uv run --frozen ruff format --check`, `uv run --frozen ruff check`,
and `uv run --frozen ty check` for Python.
Check shared JSON with the root formatter's jq two-space formatting contract.
Do not use autofixing pre-commit hooks in a check-only run.
`cargo xtask format` without `--check`, and `cargo xtask lint --fix`, apply fixes, so use them only in fix mode.
In fix mode, run `prek run --all-files` as a final check and review any hook edits before finishing.

For `all` or application scopes, also verify independent expectations from the repository root:

- On macOS, `uv run --script fixtures/spectrogram_expected.py --check`
  and `uv run --script fixtures/metrics_expected.py --check`.
  They compare exact bytes, and NumPy and SciPy round differently on Windows.
- Compare test-plugin expectations with `fixtures/plugin_expected.py` without rewriting committed expectations.
  This generator has no `--check` or output-directory option.
  Copy the generator and its required source WAV files into a matching scratch directory,
  run the copied script through uv, and compare the generated file set and bytes with `fixtures/plugin_expected/`.
  Do not delete or regenerate the working tree's expected-output directory.

## C++ application

From the repository root, run the following for both `debug` and `release`, replacing `<type>` with the build type:

1. `cargo xtask build-cpp-<type>` to build and package both GUI and CLI without installing.
2. `cargo xtask test-cpp-<type>` to build and run the unit suites.
3. `cargo xtask test-cpp-cli-<type>` for the executable CLI contracts.
4. `cargo xtask test-cpp-gui-<type>` for the driven GUI contracts.

Each task builds what it needs, including the test plugin, and `--dryrun` prints its commands.
The driven GUI tier needs a usable desktop session and owns pointer and focus while running.
Do not enable visible stepping or automate the desktop outside the test process.
If no desktop is available, report GUI coverage as blocked.
The executable CLI contracts have their own task and do not need one.

Run `cargo xtask lint-cpp --scope cpp` for the ordinary sources' full clang-tidy pass.
Do not replace a full check with `cargo xtask lint --changed` or `--staged`.

From `cpp/`, run `./sanitize.sh` on either platform.
On Windows, also run `./sanitize.sh --clang` when the LLVM toolchain is available,
reporting a missing toolchain rather than pretending this variant ran.
On macOS, also run:

- `./sanitize.sh --thread`.
- `./sanitize.sh --realtime`, then `cargo xtask lint-cpp-realtime`.
  This includes the real-time-only source omitted from the ordinary compilation database.
- `./fuzz.sh --build-only`, then `cargo xtask lint-cpp-fuzz`.
- `./fuzz.sh --no-build --replay`, then `./fuzz.sh --no-build --fuzz --seconds 60`.
- `./coverage.sh --lcov`, without opening a browser.

Sanitizer unit runs do not replace normal CLI and GUI integration tests.
Keep sanitizer configurations separate, and retain fuzz artifacts without changing committed seeds.

## Rust application

From the repository root:

1. `cargo xtask build-rust-debug build-rust-release` for Debug and Release packaging without installation.
2. On macOS, `cargo build -p audiobatch-gui --features snapshot` for the feature omitted by ordinary builds.
3. `cargo xtask lint-rust --scope rust`, covering the application packages and the separately excluded fuzz crate.
4. `cargo xtask test-rust` for the unit and service tier.
5. `cargo xtask test-rust-gui`.
6. `cargo xtask test-rust-optimized`.
7. `cargo xtask test-rust-cli`.
8. `cargo xtask test-rust-doc` for documentation tests not run by nextest.
9. On macOS, `cargo test --manifest-path fuzz/Cargo.toml --test decoder_regressions`.
   Cargo also links the fuzz targets for it, which have no entry point for the MSVC linker.

The test tasks build the JUCE test VST3 first, so the tests that load it cannot silently skip.
They also require the complete normalization corpus when its LFS files are present,
and warn at the end of the run when they are not.
A full run must not claim normalization coverage from a locally skipped corpus.
Inspect test output for skipped cross-language shared-cache checks too.

On macOS, also run from `rust/`:

- `./miri.sh`.
- `./fuzz.sh --build-only`, then `./fuzz.sh --no-build --replay`.
- `./fuzz.sh --no-build --fuzz --targets parsers --seconds 60` for required mutation coverage.
- `./fuzz.sh --no-build --fuzz --targets decoder --seconds 60` as a separately reported diagnostic campaign.
  A finding in a third-party decoder does not turn a failed campaign into a clean result.
- `./rtsan.sh --skip-native --artifacts ../target/rtsan/artifacts/first-party`.
- `./rtsan.sh --diagnostic` for native and ownership audits with their documented blockers.
- `./coverage.sh --lcov`, without opening a browser.

Do not substitute Miri for native integration tests or invent a Rust `sanitize.sh`.
RTSan requires matching nightly Rust and Homebrew LLVM versions.
An unavailable or mismatched runtime is blocked validation, not a successful sanitizer run.

## Cross-implementation contracts

Run this tier for `all` and `audiobatch` after both applications are built.
For a single-implementation scope, run it when compatible counterpart binaries are available,
without expanding code edits outside the requested scope. Otherwise report the missing coverage.

Set `AUDIOBATCH_CPP_TESTS` to the absolute built C++ `AudioBatchTests` executable
and run `cargo test --release -p audiobatch-core --test shared_cache -- --nocapture`.
Set `AUDIOBATCH_CPP_CLI` to the absolute built Release C++ CLI for parity commands.
Resolve actual platform-specific artifact paths rather than assuming the macOS path on Windows.

- `./scripts/parity.sh --release ../fixtures`.
- `./scripts/parity.sh --release ../fixtures/normalization`.
- `./scripts/parity.sh --release --normalize --peak 0 ../fixtures/normalization`.
- `./scripts/parity.sh --release --normalize --peak -1 ../fixtures/normalization`.
- `./scripts/parity.sh --release --normalize --lufs -14 ../fixtures/normalization`.
- `./scripts/parity.sh --release --normalize --lufs -23 ../fixtures/normalization`.

On macOS, also run the independent AAC reconstruction contracts.
They require FFmpeg, FFprobe, and `afconvert`, with both Release CLIs available.
Run `uv run --script scripts/test_aac_reconstruction.py` with both required CLI arguments:
`--cpp-cli <absolute-cpp-cli-path>` and `--rust-cli <absolute-rust-cli-path>`.
Use the current binaries rather than stale packaged copies.
This checks Core Audio reconstruction, edit-list alignment, and PNS-disabled controls beyond ordinary parity.
Report missing prerequisites as blocked coverage.

The parity runner copies normalization inputs, isolates storage, and uses `--delete` only on temporary copies.
Do not use `scripts/snapshot.sh` as a substitute. Its normalization mode has system-trash side effects.
Do not relax tolerances or update goldens, checksums, or input identities to make failures pass.

## ImageControl and MS Control plugins

From the repository root, run for both `debug` and `release`:

1. `cargo xtask build-plugins-<type> test-plugins-<type>`.
2. `cargo xtask validate-plugins-<type>`, which uses the pinned pluginval build in `.deps/` or the one on `PATH`.

Missing validator dependencies are failures or blocked setup, never silent validation skips.

On macOS, also run from `plugins/` `./sanitize.sh`, `./sanitize.sh --thread`, `./sanitize.sh --realtime`,
and `./coverage.sh --lcov`.
Then run `cargo xtask lint-cpp --scope plugins` on either platform.
Run lint after the macOS real-time build so it can include RTSan-only sources.

For ImageControl RS, MS Control RS, and the shared Rust crates, run `cargo xtask lint-rust --scope plugins`,
then for both build types `cargo xtask build-plugins-rust-<type> test-plugins-rust-<type> validate-plugins-rust-<type>`,
and `cargo xtask test-rust-no-default-features` and `cargo xtask deny-plugins-rust` once.
With the C++ Release build and its `ImageControlParity` target available,
run `./parity.sh` from `plugins/image-control-rs/` with `--cpp`
and `--executable` to compare both packaged implementations,
and again with `--plugin ms-control` and the C++ MS Control VST3.
On macOS, also run `cargo xtask miri-plugins-rust`, `./rtsan.sh --format vst3`, and `./rtsan.sh --plugin ms-control`.

Audio Unit validation through `./install.sh --reuse --validate` installs plugins and changes the native registry.
Do not run it without explicit permission for those side effects.
Report it as not run unless authorized, and follow the current workflow for each build type when authorized.
The installed-format comparison benchmark also requires installation and is not a routine check.

## Completion and reporting

Wait for every started check and record its exit status.
Keep passing, failing, blocked, skipped, and diagnostic outcomes distinct, including exact commands and directories.
Report a check that could not run because of a missing tool or service as blocked, not passed.
List the checks that need the other platform separately as left to CI.
They are neither passed nor blocked, and do not keep the run from being complete on this host.
A successful RTSan wrapper can include verified `BLOCKED` dependency findings. Report those separately,
not as proof that every production callback is clean or that audio deadlines were met.

Unless `check-only` was requested, diagnose and fix issues found by the checks with minimal scoped changes.
Use the applicable formatters and lint autofixes where appropriate, and inspect every autofix for portability.
Rerun failed checks and validation affected by the changes until they pass or a concrete blocker remains.
In check-only mode, report findings and suggested fixes without applying them.
Never weaken tests, sanitizer controls, warning policies, or independent expectations to obtain a pass.

Finish with a concise summary of failures first, diagnostics and artifact paths, validation gaps,
any generated artifacts that were regenerated or replaced,
and a final `git status --short` comparison identifying any unexpected modifications.
State which host and architecture were actually checked.
Do not claim Windows validation from a macOS run, or another architecture from the native run.
Performance benchmarks and profiles are additional work only when requested or needed to verify a performance change.
