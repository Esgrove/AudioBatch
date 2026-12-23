# Repository restructure plan

Status: all phases are implemented on `main`. [Final verification](#final-verification) lists what is still open.
Written on 2026-12-23 against `main` at `54e2ff53`.
Delete this file in the last commit of the work.

## Goals

- Make compilation caches work on Windows, across worktrees, and in CI.
- Compile shared C++ code once per build tree instead of once per target.
- Replace most shell scripts with xtask tasks that run in parallel where that is safe.
- Organize the repository by language with flat directories, and finish moving the Cargo workspace to the root.
- Keep GitHub Actions within its free limits.

### Not in scope

- No change to application or plugin behavior, file formats, plugin identities, package names, or bundle ids.
- No change to test expectations, tolerances, goldens, or `fixtures/checksums.sha256`.
- `cpp/JUCE` stays where it is, and the JUCE fork is not modified.

## Baseline

Measured on the Windows development machine, except for the CI rows.
Each phase compares its result with these numbers.

| Measurement | Today |
|---|---|
| ccache calls rejected on Windows | 1160 of 1208, unsupported compiler option |
| C++ application, Debug: JUCE compiles | 216 for 52 files, 808 job seconds |
| C++ application, Debug: own compiles | 351 for 143 files, 2259 job seconds |
| C++ application, Debug: all jobs | 3249 job seconds |
| Plugins, Debug: JUCE compiles | 149 for 53 files, 573 job seconds |
| Plugins, Debug: all jobs | 2029 job seconds |
| Rust Release libraries | 808 for 508 packages |
| Local build directories | `cpp` 8.0 GB, `plugins` 7.9 GB, `rust/target` 6.5 GB |
| GitHub Actions caches | 12.6 GB, default limit 10 GB |
| Plugins PR workflow, successful runs | 15 to 26 minutes, without a CMake cache |
| Shell scripts | about 9900 lines without comments and blanks, in 49 files with repository paths |
| Cold xtask build | 27 seconds, 657 MB |
| xtask startup for `list` | 950 ms through `cargo xtask`, 30 ms for the binary without its handover to cargo |

Checked with small experiments:

- The same compile is rejected by ccache with `/Zi` and cached with `/Z7`.
  A repeated compile then takes 0.1 to 0.2 seconds instead of 3 to 4.
- With `CCACHE_BASEDIR` and `CCACHE_NOHASHDIR`, a small file compiled in one directory is a cache hit in another,
  both with Debug flags and with Release `/GL` flags. This has not been tried on a full build yet.
- ccache does not share JUCE objects between targets, because their definitions differ. Only phase 6 fixes that.
- Cargo's `resolver.feature-unification` setting is ignored on stable Rust 1.100, so the plan does not rely on it.

## Target layout

```text
Cargo.toml  Cargo.lock  xtask.toml
build.sh  install.sh            install audiobatch-xtask when needed, then run it
crates/                         every Rust crate, one level deep
fuzz/                           the separate cargo-fuzz workspace
cpp/
  CMakeLists.txt                selects the project to build
  CMakePresets.json
  JUCE/  cmake/                 unchanged locations
  audiobatch/                   the C++ application
  image-control/  ms-control/  plugin-shared/
  test-plugin/
installer/windows/              every Inno Setup script
scripts/                        remaining shell and Python scripts
assets/  fixtures/  tests/  docs/
target/                         Cargo output, ignored
build/                          CMake output, ignored, such as build/app-debug
```

### Path map

| From | To |
|---|---|
| `rust/crates/<name>` | `crates/<name>` |
| `plugins/image-control-rs/crates/plugin` | `crates/image-control` |
| `plugins/image-control-rs/crates/dsp` | `crates/image-control-dsp` |
| `plugins/image-control-rs/crates/xtask` | merged into `crates/xtask` |
| `plugins/image-control-rs/benchmarks` | `crates/image-control/benchmarks` |
| `plugins/image-control-rs/au` | `crates/plugin-framework/au` |
| `plugins/ms-control-rs/crates/plugin` | `crates/ms-control` |
| `plugins/ms-control-rs/crates/dsp` | `crates/ms-control-dsp` |
| `plugins/shared-rs/crates/dsp` | `crates/plugin-dsp` |
| `plugins/shared-rs/crates/framework` | `crates/plugin-framework` |
| `plugins/shared-rs/crates/ui` | `crates/plugin-ui` |
| `rust/fuzz` | `fuzz` |
| `rust/target` | `target` |
| `rust/scripts/*.py` | `scripts/` |
| `rust/AGENTS.md`, `rust/ARCHITECTURE.md` | `crates/AGENTS.md`, `crates/ARCHITECTURE.md` |
| `cpp/src`, `cpp/tests` | `cpp/audiobatch/src`, `cpp/audiobatch/tests` |
| `plugins/image-control`, `plugins/ms-control` | `cpp/image-control`, `cpp/ms-control` |
| `plugins/shared` | `cpp/plugin-shared` |
| `plugins/cmake/Verification.cmake` | `cpp/cmake/` |
| `test-plugin` | `cpp/test-plugin` |
| `cpp/installer`, `rust/installer`, `plugins/installer` | `installer/windows/` |
| `rust/README.md` | `crates/README.md` |
| Rust plugin `README.md` and `ARCHITECTURE.md` files | the matching `crates/image-control`, `crates/ms-control`, and `crates/plugin-framework` |
| `plugins/image-control-rs/docs`, `plugins/image-control-rs/deny.toml` | `crates/image-control/` |
| `cpp/README.md`, `cpp/ARCHITECTURE.md` | `cpp/audiobatch/` |
| `cpp/AGENTS.md` and the C++ part of `plugins/AGENTS.md` | `cpp/AGENTS.md`, with a file per project where the rules differ |
| `cpp/.clang-*`, `cpp/.cmake-format.yaml` | unchanged, with the plugin versions kept beside the plugin projects where they differ |
| `rust/.gitignore`, `plugins/image-control-rs/.gitignore` | merged into the root `.gitignore` |

Cargo package names do not change, so `cargo -p audiobatch-core` and `cargo -p image-control-plugin-rs` keep working.
The `CLAUDE.md` symlinks move with their `AGENTS.md` files.

### Decisions already made in this plan

- **Language first, not product first.** Each build system gets one root, and nesting drops the most.
- **One top-level `cpp/CMakeLists.txt`.** The plugin project needs a home once `plugins/` is gone.
  It is thin and selects `app`, `plugins`, or `test-plugin`.
  Each still gets its own build tree, so their compiler flags do not mix.
  One tree for everything is left as a later option.
- **`build.sh` and `install.sh` stay at the root.**
  They install the project's xtask binary first and then run it, with their current options.
- **Project logic lives in this repository.**
  `crates/xtask` extends the cli-tools runner with its own builtins and subcommands, as Bongari's xtask does.
  cli-tools only changes when the scheduler itself has to.
- **xtask before the moves.**
  Paths then live in one Rust module, and the moves do not have to edit scripts that are about to be deleted.

## Rules for every phase

- Work on `main` in small commits, with explicit-path staging and the area prefixes of `commit-messages.md`.
- Push only when asked. After a push, start the next phase only when the full suites on `main` pass.
- Keep pure renames in their own commit with no content edits, so `git log --follow` and blame keep working.
  Such a commit may not build on its own. The next commit repairs the paths, and both are pushed together.
- Run `rsorder --fix` on changed Rust code, then `slb --fix`, then the prek hooks, on every commit.
- This machine runs the Windows checks. The macOS-only checks, such as Miri, the sanitizers, fuzzing, coverage,
  signing, and the Audio Units, are left to CI and are listed as such, not reported as passed.
- Do not run the driven C++ GUI tier or an install script on this machine without asking first.

## Before starting

- Decide what to do with the unfinished work outside `main`. None of it is touched by this plan:
  - `.worktrees/pr52` has 35 uncommitted files, although its pull request is merged.
  - `.worktrees/clack-miri` has changes to `Cargo.toml` and `Cargo.lock`.
  - `claude/inspiring-mclaren-a03807` has two commits that are not on `main`.
- Pause code-factory from phase 3 until phase 4 is done.
  Open issues 27, 48, 65, 66, and 67 may name old paths and need an update before a builder takes them.
- Free some disk space. The drive has about 31 GB left, and each move causes one full rebuild next to the old output.

## Phase 1: Working caches

No files move in this phase.

### 1.1 Cache C++ compiles on Windows

- In `cpp/CMakeLists.txt`, `plugins/CMakeLists.txt`, and `test-plugin/CMakeLists.txt`,
  set `CMAKE_MSVC_DEBUG_INFORMATION_FORMAT` to `Embedded` for configurations with debug information.
- Set `CMAKE_POLICY_DEFAULT_CMP0141` to `NEW` before adding JUCE.
  JUCE then leaves out its own `/Zi`, which `JUCEHelperTargets.cmake` supports.
- Check that no `/Zi` is left in the generated `build.ninja`, including the fetched dependencies.

Commit: `build: embed MSVC debug information so ccache can store it`

### 1.2 Share one ccache

- Add `cpp/cmake/CompilerCache.cmake`, used by all three projects.
  It finds ccache and sets the compiler launcher with `CCACHE_BASEDIR` as the repository root and `CCACHE_NOHASHDIR`.
  Builds from an IDE and from a terminal then behave the same.
- Remove the `CCACHE_DIR` exports of `cpp/build.sh`, `cpp/test.sh`, and `parity.yml`
  that put the cache inside a build directory.
  Local builds use the normal user cache, with a documented size limit of 10 GB.
  The macOS packaging builds keep their separate cache.
- Known side effect: debug information can name source paths of the worktree that compiled the file first.
  Document `CCACHE_DISABLE=1` for the rare case where that matters.

Commit: `build: share one ccache between projects and worktrees`

### 1.3 Use Ninja by default on Windows

- Switch the default generator in `cpp/build.sh`, `cpp/test.sh`, `plugins/common.sh`, and `test-plugin/build.sh`.
  Keep Visual Studio available as an explicit option, and for `--open`.
- Update the places that look for the Visual Studio build directory:
  the `cpp-artifacts` builtin, `find_cpp_cli` in `rust/common.sh`, the presets, and the packaging scripts.
- Keep distribution packaging on its own build directory and flags.

Commit: `build: default to Ninja on Windows`

### 1.4 Cache only ccache in CI

- Replace the cached CMake build directories in `cpp.yml`, `pr-cpp.yml`, and `parity.yml` with the ccache directory,
  limited to 750 MB per operating system.
- Add the same cache to `plugins.yml` and `pr-plugins.yml`, which have none for C++ today.
- Use the key `<os>-ccache-<project>-<juce commit>-<commit sha>` with a restore prefix,
  so each run on `main` refreshes it.
  Today's key only changes with the CMake files, so its contents go stale.
- Install Ninja and ccache on the Windows runners.
- Let parity restore the `rust-suite` cache instead of saving its own 1 GB copy.
  Keep its own cache only if this makes the workflow clearly slower.

Commits: `ci: cache compiler output instead of build directories`, `ci: cache the C++ plugin builds`

### 1.5 Clean up caches

Add `.github/workflows/cache-cleanup.yml` with `actions: write` and no checkout:

- When a pull request closes, merged or not, delete the caches of `refs/pull/<number>/merge`.
- After the full suites on `main`, daily, and on demand, keep the newest cache of each listed key prefix
  and operating system and delete the older ones.
  The list covers the ccache, `rust-suite`, `plugins-suite`, and parity prefixes.
  Leave the LFS and uv caches alone, since equal keys there can belong to different systems.
- The daily run also deletes caches of closed pull requests, which covers forks with a read-only token.
- A manual run has a `dry_run` input, on by default, which only lists what it would delete.

Commit: `ci: delete superseded and closed pull request caches`

### Done when

- A second clean Debug build of each C++ project gets at least 95% cache hits.
- A clean build in a second worktree reuses the first one's cache.
- `cpp/test.sh --unit` and `plugins/build.sh --test` pass in Debug and Release on this machine.
- CI caches total less than 10 GB after the cleanup, and the plugins PR workflow is faster than its baseline.
- The change in build directory size from `/Z7` is measured and recorded here.

### Results

Measured on 2026-12-23 on the Windows development machine with 32 logical cores.

| | Before | After |
|---|---|---|
| Rejected ccache calls | 1160 of 1208 | 0 |
| Hits of a second clean C++ Debug build | none | 749 of 754 (99.3%), in 21 s instead of 175 s |
| Hits of a second clean plugins Debug build | none | 393 of 420 (93.6%) |
| Hits of a second clean test plugin build | none | 65 of 67 |
| Debug build directory of the C++ application | 4.8 GB | 6.5 GB |
| Debug build directory of the plugins | 3.9 GB | 6.7 GB |
| GitHub caches | 12.6 GB of 10 GB | measured after the first run on `main` |

- `/Z7` makes the build directories larger, because every object file holds its own debug information.
- The plugins stay just under the 95% goal.
- Not checked yet: the hit rate in a second worktree, the Visual Studio path, and all of CI, which needs a push.

## Phase 2: xtask replaces the daily scripts

Until phase 3, the crate lives in `rust/crates/xtask`.

### 2.1 Prepare the AudioBatch crate

The binary is `audiobatch-xtask`. The name `xtask` belongs to the generic runner from cli-tools,
which is already installed on this machine and must not be overwritten.

- Remove `.with_delegation()` from the crate.
  It makes even the built binary hand every run back to `cargo run`, as the `runner` setting says.
  Keep that setting, so that the generic `xtask` still finds the project runner.
  Commit: `xtask: run tasks without a second cargo call`
- Add direct subcommands with clap next to the task runner, as in Bongari's `main.rs`.
  A subcommand such as `build` or `test` parses its own typed options, including ones with values.
  It then registers builtins that hold those options, and starts the matching task group through `run_with_args`.
  The pinned library already supports this. Everything else is passed to the runner unchanged.
  Commit: `xtask: add project subcommands with typed options`
- Add an `xtask` Cargo profile without debug information or dependency optimization,
  and use it for the alias and the installed binary.
  Commit: `xtask: build with a lighter profile`
- Add the shared modules. `paths.rs` is the only place with repository paths.
  `cmake.rs`, `cargo.rs`, and `tools.rs` configure, build, and find tools.
  `msvc.rs` loads the Visual Studio environment once per run.
  Commit: `xtask: add the shared build helpers`
- Merge the bundler from `image-control-xtask` with its tests. Commit: `xtask: bundle the Rust plugins`
- Move both `cli-tools` pins, the Serato parser and xtask, to one revision.
  Review the parser changes in between, because a new pin needs the matching C++ change.
  Commit: `build: pin cli-tools to one revision`

### 2.2 Install xtask from the root scripts

- Embed a digest of the crate's `Cargo.toml`, `build.rs`, and `src/` in the binary at build time.
  `audiobatch-xtask is-current` compares it with the checkout and sets the exit code.
  Unlike Bongari's digest, leave out `Cargo.lock`, which changes often here for unrelated reasons.
  The cli-tools revision stays in the crate's own manifest, so a new pin does count.
- Add two helpers to the root `common.sh`:
  - `run_xtask` runs `audiobatch-xtask` when it is on `PATH` and current, and `cargo xtask` otherwise.
  - `install_xtask` runs `cargo install --locked` with the lighter profile, and does nothing when the binary is current.
- `build.sh` and `install.sh` call `install_xtask` first, and then `run_xtask`.
  - `--help` prints the usage without building or installing anything.
  - In a linked worktree, skip the installation. `run_xtask` still uses the installed binary if it matches.
    Otherwise code-factory branches would replace the binary of the main checkout.
  - When the installation fails, for example because Windows locks a running binary,
    print a warning and continue with `cargo xtask`.
- The scripts keep their arguments, such as `./build.sh rust --cli-only`, and translate them for xtask.
  This matters for `-d`, which means debug in the scripts but dry run in xtask.
- Until its command is ported, each script still calls the project scripts after installing xtask.
  Tasks never call the root scripts, so that the two cannot call each other in a loop.

Commit: `build: install xtask from the root scripts`

### 2.3 Port the daily commands

| Command | Replaces |
|---|---|
| `cargo xtask build [-S <scope>] [--debug] [--cli-only]` | `build.sh` in the projects and `test-plugin`, called by the root `build.sh` |
| `cargo xtask test [-S <scope>] [--tier <tier>]` | `test.sh`, `plugins/build.sh --test` |
| `cargo xtask lint [-S <scope>] [--fix]` | `lint.sh` |
| `cargo xtask format [-S <scope>] [--check]` | `format.sh` |

- Split Rust builds from test runs. Only the build holds the `cargo-target` lock.
- Give every task a fixed share of the cores, passed on to Ninja, Cargo, nextest, and CTest,
  so nested tools do not start too many jobs.
- Lint all C++ sources through one clang-tidy pool, keeping the per-project configurations and the header filter rules.
- Use one fixed Cargo package and feature selection for the applications and plugins in build, lint, and test,
  and check the effect on the number of compiled libraries.
- Keep `desktop-gui` as an exclusive lock. The driven C++ GUI tier stays opt-in locally.

The table shows `cargo xtask`, but `audiobatch-xtask` takes the same arguments.
On Windows the installed binary also avoids a file lock, because a build cannot replace an xtask that runs from `target`.

One commit per command, such as `xtask: replace the format scripts`, each deleting the scripts it replaces.

For each port:

1. Record the commands the old script runs, for every supported option.
2. Test in the xtask crate that the new task produces the same commands, without running them.
3. Run both on this machine and compare exit codes, test counts, and reported findings.
   Also check that a deliberately broken file or test makes the new task fail.
4. Switch CI, `xtask.toml`, the prek hooks, and the docs, and then delete the script.

### 2.4 Prebuilt xtask in CI

- Add `.github/actions/setup-xtask`, which restores the binary or builds it, and puts it on `PATH`.
- Key: operating system, architecture, and a hash of the xtask crate. Its manifest holds the cli-tools revision.
- `run_xtask` then finds a current `audiobatch-xtask`, so CI and local runs use the same code path.
- Build with an explicit CPU baseline, because `.cargo/config.toml` sets `target-cpu=native`
  and runners have different CPUs.
- Save only on `main`. Pull requests restore it, and build from source when they change xtask.
- This stays free: it uses the included 10 GB of cache on a public repository. Local machines keep compiling xtask.

Commit: `ci: reuse a prebuilt xtask binary`

### 2.5 Update the rules

- `AGENTS.md`, the project files, `all-checks.md`, and `plan-workflow` describe xtask as the entry point,
  and no longer say that every task calls a script.
- `.factory.local.toml` is untracked and may name scripts. Show the needed edits instead of changing it silently.

Commit: `docs: describe xtask as the build and test entry point`

### 2.6 Weighted scheduling, only if needed

Measure `cargo xtask check` with the fixed shares first.
If cores stay idle or the machine is overloaded, add weighted resources to the scheduler in `Esgrove/cli-tools`:
a `cpu` capacity that defaults to the number of cores, and a share that each task claims.
Property tests check that the claimed total never exceeds the capacity and that every task finishes.
This is the only planned cli-tools change. AudioBatch can pin it only after a push, so it needs your go-ahead.

Commit in cli-tools: `xtask: schedule tasks by weighted resources`

### Done when

- `build`, `test`, `lint`, and `format` no longer exist as shell scripts, apart from the root `build.sh` wrapper.
- `./build.sh` works on a machine without `audiobatch-xtask`, with a current one, and with a stale one,
  and leaves the generic `xtask` binary unchanged.
- `cargo xtask check` finds the same problems as before and is faster than the old one, with both times recorded here.
- The CPU stays fully used but the machine stays responsive during `cargo xtask check`.

### Results

Measured on the same machine as phase 1.

| | Before | After |
|---|---|---|
| Format check of the repository | 52 s | 3.5 s |
| Shell script lints | 49 s | 13 s |
| clang-tidy of all 311 C++ sources | one project at a time | 460 s in one pool |
| C++ application unit suites, Debug | 64 s | 8 s |
| C++ plugin tests, Debug | 472 s | 49 to 64 s |
| Rust unit tests, 1364 of them | not measured | 33 s |
| Cold build of the task runner | 27 s, 657 MB | 54 s on a busy machine, 457 MB |
| Starting a task | 950 ms | 90 ms with the installed binary |

- The two rows of C++ tests are faster because CTest now runs them in parallel.
  The plugin tests that open a native window take turns through a lock between the processes,
  because they took the keyboard focus from each other.
- The macOS paths have run only as unit tests of the planned commands, so CI has to confirm them.
- `cargo xtask check` as a whole still needs a comparison with the old one.

## Phase 3: Rust layout

1. Rename only: move the crates, `fuzz`, the docs, and the Python scripts as in the path map.
   Commit: `rust: move the crates to the repository root`
2. Repair paths:
   - Root `Cargo.toml`: `members = ["crates/*"]`, the explicit `default-members`, path dependencies, and `exclude`.
   - `include_bytes!`, `include_str!`, `#[path]`, and `CARGO_MANIFEST_DIR` uses for fonts, icons, fixtures,
     `tests/gui_controls.json`, benchmarks, and fuzz seeds.
   - `.cargo/mutants.toml`, `.config/nextest.toml`, `deny.toml`, `about.toml`, `pyproject.toml`, `.gitattributes`,
     `.pre-commit-config.yaml`, `dependabot.yml`, and the path filters of the workflows.

   Commit: `rust: update the paths of the moved crates`
3. Remove the `target-dir` override,
   and move the RealtimeSanitizer output of the plugins from `plugins/image-control-rs/target` to `target`.
   Set the cache workspaces in CI to the default.
   Commit: `build: use the default Cargo target directory`

The `.gitattributes` rules must move in the rename commit. Otherwise Git can convert line endings in the goldens
and fuzz seeds, which are compared byte for byte.

### Done when

- `cargo xtask test -S rust`,
  the Rust plugin tests, lints, and `cargo deny` pass on this machine with the same test counts as before.
- `cargo metadata --locked` works for the root and for `fuzz`, and neither lockfile changes third-party versions.
- `git diff -M --stat` shows the goldens, fixtures, and fuzz seeds as pure renames.
- No tracked file mentions `rust/crates`, `rust/fuzz`, `rust/target`, or the old `-rs` directories.
- You delete the old `rust/target` after checking it, which frees about 6.5 GB.

### Results

The crates, the fuzz workspace, and the default `target` directory are in place,
with 926 files moved as pure renames and both lockfiles unchanged.
Steps 2 and 3 are one commit, because they change the same lines.
The shell scripts stay in `rust/` and `plugins/` until phase 5 replaces them, so those directories disappear only then.
The Rust tiers run the same tests as before the move, with 1364 unit tests, 68 GUI tests, and 33 CLI contracts.

## Phase 4: C++ layout

1. Rename only: move the application, plugins, test plugin, and installers.
   Commit: `cpp: move the application, plugins, and test plugin side by side`
2. Add the top-level `cpp/CMakeLists.txt` and one `CMakePresets.json`.
   Replace uses of `CMAKE_SOURCE_DIR` with project-relative paths, since the application is no longer the top level.
   Keep `PROJECT_IS_TOP_LEVEL` checks working through an explicit project option.
   Commit: `cpp: select the project from one CMake entry point`
3. Move build output to `build/<project>-<preset>` at the repository root, which also shortens Windows paths.
   Commit: `build: keep CMake output in one directory`
4. Update the clang-tidy, clang-format, and cmake-format configuration lookup, the include paths of `plugin-shared`,
   the shared fuzz corpus paths, the workflows, and the hooks. Split `plugins/AGENTS.md` into `cpp/` and `crates/`.
   Commits: `cpp: update the paths of the moved projects`, `docs: describe the new layout`

`#include "shared/..."` becomes `#include "plugin-shared/..."` in the C++ plugins.
Keep this in its own commit, because it touches many files without changing behavior.

### Done when

- Debug and Release builds and unit tests of the application, both plugins, and the test plugin pass on this machine.
- The Rust tests load the moved test plugin and do not skip.
- Plugin ids, codes, bundle names, versions, and parameter tables match those of a build from before the move.
- pluginval passes for both plugins, and the CLI parity checks give the same results as before.

### Results

- 605 files moved as pure renames. The entry point, the presets, and the build directories are one commit,
  because each of them needs the others to build.
- The finished applications go to `build/bin/` instead of `cpp/` and `rust/`,
  where the executable `cpp/audiobatch` would collide with the new directory.
- The build directories hold the targets of a project one level deeper, such as `build/app-debug/audiobatch/`.
- The moved projects run the same tests, with 38 application suites and 982 plugin tests in Debug.
  Both plugins report byte-identical VST3 module information.
- `version.h.in` read the name of the top-level CMake project, which a unit test caught after the move.

## Phase 5: Remaining scripts

- Port, one commit each: coverage, sanitizers, RealtimeSanitizer, fuzzing, Miri, mutation tests, parity,
  the dependency audit, and both version bumps.
  Most run only on macOS, so compare their commands in tests here and their results in CI.
  Keep `BLOCKED` RealtimeSanitizer audits separate from clean results.
- Let the six parity runs share one build and then run in parallel, each with its own temporary output.
- Port packaging and installation last. Keep these safeguards of the current scripts:
  - the static runtime check, the Inno Setup 7 version check, and the fixed AppIds,
  - the baseline CPU checks and the artifact hashes for reused builds,
  - signing identities and passwords stay out of logs, and nothing is signed or notarized without the explicit option,
  - third-party notices in every bundle.
- `./install.sh` stays as a wrapper. From here on it only installs xtask and hands its options over.
  The benchmark, snapshot, completion, fixture, and Audio Unit cache scripts move to `scripts/` and remain shell.
- Delete the helpers in the `common.sh` files as their last callers go.

Example commits: `xtask: replace the coverage scripts`, `xtask: package the Windows installers`

### Done when

- Unsigned installers built by the old and new commands contain the same files, versions, and AppIds.
- `rust/` and `plugins/` no longer exist.
- You have tested one install, upgrade, and uninstall of each product on Windows.
- A signed and notarized macOS package has been checked on a Mac before the old macOS script is deleted.

### Results

- Coverage, the sanitizers, RealtimeSanitizer, fuzzing, Miri, mutation tests,
  parity, and the version bumps are xtask builtins or subcommands,
  and `cargo xtask install` and `cargo xtask package` replace the last scripts.
- The version bumps made the same commits, trees, and tags as the old scripts in eight comparison runs.
- The Windows installers are built in parallel and stage the same files as before, with one exception.
  The old script copied the C++ GUI and CLI into one directory, where Windows ignores the case of `AudioBatch.exe`
  and `audiobatch.exe`, so its installer contained the CLI twice and no GUI.
  The new one stages the CLI in a directory of its own. AppIds, versions, and the other settings are unchanged.
- The third-party notices are the same, apart from carriage returns that jq added on Windows. jq is no longer needed.
- RealtimeSanitizer no longer accepts an explicit instrumented bundle, because it always checks the current sources.
- `cargo xtask parity` reports one known gap on Windows.
  The C++ CLI rejects `aiff_mono_96000_32f_1s.aifc`, because JUCE registers only `.aiff` and `.aif` there.
  The old script failed in the same way, and CI compares the applications only on macOS.
- Still open: `rust/` and `plugins/` hold the previous `package-macos.sh` with its helpers
  until a signed and notarized package has been checked on a Mac.
  Then delete `package-macos.sh` with its three project scripts, `cpp/common.sh`, `rust/`, `plugins/`,
  and the packaging and notices helpers in `common.sh`.
- Still open: one install, upgrade, and uninstall of each product on Windows.

## Phase 6: Compile shared C++ once

This phase has the largest expected gain and the highest risk, so it starts with a prototype and a decision.

1. **Prototype.** Build JUCE and the application core as static libraries for the CLI and the unit tests only.
   Measure compile work, binary size, and Release link time. Stop here if the gain is small.
2. **One JUCE configuration per library.** Every target that links a library must use the same JUCE definitions,
   because different ones break the one-definition rule without any compiler error.
   Today the GUI differs from the CLI and tests in ASIO, WASAPI, DirectSound, strict pointers, and DPI settings.
   Generate the definitions from one CMake list, and fail the configuration when a target adds its own.
3. **Test hooks.** `AUDIOBATCH_TESTING` changes sources and headers in the GUI, `PluginScanner.cpp`,
   and `CallbackAccess.h`. Move these behind small interfaces where that is simple.
   Otherwise build one tested variant that both test executables share, separate from the shipped one.
4. **Plugins.** Share JUCE and `plugin-shared` between ImageControl and MS Control.
   Keep every module that reads `JucePlugin_*` macros in the plugin targets,
   including `juce_audio_plugin_client` and the audio processor modules.
5. **Sanitizers and packaging.**
   Check that the instrumented and distribution builds still compile every library with their own flags.

Commits: `cpp: build JUCE once for the console targets`, `cpp: share the application core between targets`,
`plugins: share the JUCE modules between the plugins`

### Expected gain

Compiling every file once would save at most about 1700 of the application's 3249 job seconds
and 600 of the plugins' 2029. The test variant and the plugin macros make the real gain smaller.

### Done when

- Each JUCE module compiles once per configuration, apart from the documented exceptions.
- All unit tests, CLI contracts, and parity checks pass, and processed audio stays identical.
- The `docs/performance.md` benchmarks show no runtime regression, since link-time optimization now crosses libraries.

### Results

Clean Release build of the C++ application, CLI, unit tests, and GUI tests on Windows with 32 logical cores,
without ccache:

| Measurement | Before | After |
|---|---:|---:|
| Compile and link work | 4709 s | 2742 s |
| Wall time | 238 s | 212 s |
| Build directory | 7758 MB | 6138 MB |
| Files that the CLI recompiles after a new commit | 52 | 3 |

- The wall time falls less than the work, because link-time optimization of four large executables dominates it here.
  Machines with fewer cores, such as the CI runners, gain more.
- JUCE wrote the version with the commit count into the header that almost every source includes.
  Every commit therefore recompiled everything and missed ccache, in CI too.
  One generated header without a version replaces it.
- The core has no test hooks any more, so it compiles once for all executables.
  The GUI compiles twice, once as shipped and once with the hooks that its tests need.
- The GUI tests dispatch native messages themselves instead of permitting modal loops in JUCE,
  so they test the same JUCE build that ships. The macOS part of that needs its first CI run.
- The configuration fails when a target links JUCE modules itself or adds JUCE definitions.
- The plugins keep compiling their own JUCE modules.
  `juce_gui_basics` and the processor modules read the name and formats of each plugin.
  Sharing the others would save 4 to 10 percent of the plugins' compile work,
  which does not justify keeping their host, plugin, and sanitizer configurations identical.

## Final verification

1. Run `/audit-docs` over the changed documentation and fix the drift it finds.
2. Run `cargo xtask all-checks` on this machine and fix every finding.
3. Check that the full suites on `main` pass on both platforms, which covers the macOS-only checks.
4. Record the baseline measurements again, and move lasting results to `docs/performance.md`.
5. Delete this plan. Commit: `docs: remove the finished restructure plan`

### Status

- The documentation is audited and corrected.
- The complete check run was stopped, because other work changed the same checkout at the same time.
  The C++ application passed its unit tests, CLI contracts, clang-tidy, shared-cache tests,
  and both AddressSanitizer builds after phase 6, and the plugins their parity comparison.
  The Rust tests, the C++ plugin Debug tests, and the Rust coverage have not run since phase 6.
- In the stopped run, one test failed in each of the two AddressSanitizer builds on the overloaded machine:
  `CLI_argument_parsing` hung after JUCE killed two pool threads by force, and `Preview_enrichment` failed.
  Both passed eight more runs per build. Clang-tidy and the sanitizer suites no longer run at the same time.
- The full suites were queued for `f4ab47eb` when this was written, so no macOS build or macOS-only check has finished,
  including the macOS message dispatch of the GUI tests.
  The cache cleanup failed to start there, because of the name of the C++ workflow in its trigger, and needs a new run.
- The driven C++ GUI tests have not run since they dispatch messages themselves.
- The CLI speed has not been compared since phase 6, nor the ccache hit rate of a second worktree.
- The C++ application does not read `.aifc` files on Windows, so five corpus comparisons fail there.
- The installers, and a signed and notarized macOS package, still need the tests that phase 5 lists.

## Risks

| Risk | Mitigation |
|---|---|
| A ported task silently checks less than its script | Compare commands and test counts, and prove that each task can fail |
| Mixed JUCE settings cause subtle crashes in phase 6 | One definition list, a configure-time check, and a prototype first |
| Parallel tasks overload the machine | Fixed core shares per task, and weighted scheduling if those are not enough |
| An old installed xtask runs outdated checks | The digest check, with `cargo xtask` as the fallback |
| Moves break open branches | Settle the listed worktrees first, and pause code-factory for phases 3 and 4 |
| Line endings change in byte-exact files | Move the `.gitattributes` rules in the rename commit and check for pure renames |
| `/Z7` makes build directories larger | Measure in phase 1, and reduce debug information for dependencies if needed |
| CI caches grow past 10 GB again | Size limits per cache and the cleanup workflow |
| A runner lacks the CPU features of the cached xtask | Explicit baseline target instead of `native` |

Every phase can be reverted on its own, and the work can stop after any phase and leave the repository usable.
