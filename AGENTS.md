# AGENTS.md

AudioBatch analyzes and batch processes audio files.
This repository holds two versions of it side by side, each with its own agent instructions:

- `cpp/audiobatch/`: the C++23 and JUCE application.
  Read [`cpp/AGENTS.md`](cpp/AGENTS.md) before changing it, the test plugin, or the shared files in `cpp/`.
- `crates/`: the Rust application, with its fuzz targets in `fuzz/`.
  Read [`crates/AGENTS.md`](crates/AGENTS.md) before changing them.

Each version also has an `ARCHITECTURE.md`, [`cpp/audiobatch/ARCHITECTURE.md`](cpp/audiobatch/ARCHITECTURE.md) and [`crates/ARCHITECTURE.md`](crates/ARCHITECTURE.md),
which explains how its parts work together.
The ImageControl and MS Control plugins are independent of both applications, with their own instructions:

- `cpp/image-control/`, `cpp/ms-control/`, and `cpp/plugin-shared/`: the C++ plugins and the code they share.
  Read [`cpp/plugin-shared/AGENTS.md`](cpp/plugin-shared/AGENTS.md) before changing them.
- The crates `image-control*`, `ms-control*`, `plugin-dsp`, `plugin-framework`, and `plugin-ui`: the Rust plugins.
  Read [`crates/plugin-framework/AGENTS.md`](crates/plugin-framework/AGENTS.md) before changing them.

Every build writes to `target/` or `build/` at the repository root, except the fuzz targets in `fuzz/target/`,
with one directory per CMake project and configuration, such as `build/app-debug/`,
and `cargo xtask build` copies the finished applications to `build/bin/`.
Installers go to `dist/`.

## Planning

When Plan Mode is active or when creating or adjusting an implementation plan,
read and follow `.agents/skills/plan-workflow/SKILL.md`.

## Agent Commands and Rules

Reusable command prompts live in [`.agents/commands/`](.agents/commands/)
and scoped rules live in [`.agents/rules/`](.agents/rules/).
`.claude/commands`, `.cursor/commands`, and `.opencode/commands` link to `.agents/commands/`.
Each `.agents/skills/<name>/SKILL.md` links to `.agents/commands/<name>.md`,
so Google Antigravity and other agents that discover slash commands as skills can use them.
`.claude/skills` links to `.agents/skills/`.
`.claude/rules` links to `.agents/rules/`,
the `.mdc` files in `.cursor/rules/` link to its files because Cursor reads only `.mdc` rules there,
and `opencode.json` loads them as opencode instructions.
`CLAUDE.md` is a symlink to `AGENTS.md` in every directory that has one.
Edit only the canonical files in `.agents/` and `AGENTS.md`.

- `/all-checks [scope] [check-only]` runs the complete applicable verification suite and fixes found issues by default.
  Add `check-only` to report without applying fixes,
  and `coverage`, `fuzz`, `mutants`, or `deny` to add those long-running checks through xtask.
- `/code-review [scope]` reviews current project code without editing.
  Add `changes` for local changes or `base=<ref>` for branch changes plus local work.
- `/update-deps [dependency|all] [version] [check-only]` updates the Rust and Python dependencies
  and adapts the code to their release notes.
- `/update-gpui-kit [version] [check-only]` moves the Rust workspace to a new gpui-kit release with its `gpui` pins,
  runs `cargo upgrade -i` and `cargo update`, and adapts the GUI to the release notes.
  Add `check-only` to report without editing.
- `/guidelines-review [scope]` applies small, behavior-preserving organization and style fixes.
  Add `check-only` to report without editing, or `changes` to limit cleanup to local changes.
- `/audit-docs [scope]` audits the documentation for drift from the scripts, workflows, and manifests it describes,
  without editing.
- `/address-pr-comments [pr]` validates each review comment against the code, explains false positives with evidence,
  and fixes confirmed issues with reproducing tests first, without pushing or replying.
- `/commit` commits completed work in separate, logical units with explicit-path staging.
- `/plan-workflow [goal]` creates or adjusts an implementation plan with the scope, parity, commit,
  testing, and verification standards.
- `/code-factory` turns the session into the producer that keeps the code-factory issue queue.
- `/create-github-issue [change to file] [draft-only] [queue]` drafts or files one implementation-ready issue.
- `/plan-github-issues [findings or request] [draft-only|file] [queue]` splits work into issues of one pull request each.
- `/review-github-issues [all|issue]` reviews the implementation plans of open issues without editing.

The review and check commands default to the whole repository.
Scopes are `all`, `audiobatch` for both applications and shared support, `cpp`, `rust`, and `plugins` for the plugins,
with `imagecontrol` and `image-control` as aliases of `plugins`.
Each command documents its scope, safety boundaries, and reporting requirements.

## Factory Work

The `code-factory` CLI builds, reviews, and merges GitHub issues of
this repository with local agents in git worktrees under `.worktrees/`.
Its configuration is `.factory.local.toml`, which is untracked like its `.factory-state/` directory.
These rules apply to its builder, reviewer, and estimator runs.

- The role prompt and its task decide how to publish.
  A builder pushes its own branch and opens its pull request ready for review,
  even where the commands in `.agents/commands/` say not to push.
- Do not run the `/code-review`, `/all-checks`, `/guidelines-review`, or `/audit-docs` commands in a role run.
  Run the scoped checks of the touched projects, and the audits that the change needs, when the host can run them.
  The full matrix runs only after the merge to `main`.
- Leave checks that the host cannot run to CI, as [Host Platform Checks](#host-platform-checks) describes.
  A builder names them in the pull request and marks it ready for review without waiting for their results.
  A reviewer does not request changes or withhold approval because they were not run.
  Neither one parks the lane or adds a `Verify #N after merge` line for them.
  Failing pull request checks still go back to the builder, on either platform.
- A worktree starts with an empty `cpp/JUCE`.
  Before building C++ code, the plugins, or the test plugin,
  initialize it from the worktree root with
  `git submodule update --init --reference "$(git rev-parse --git-common-dir)/modules/JUCE" cpp/JUCE`,
  which borrows the objects of the main checkout.
  Leave it initialized and unmodified when the run ends.
  code-factory removes a clean submodule with the worktree, but holds the worktree when the submodule has local changes.
  Never run `git submodule deinit`, `sync`, or `set-url` in a worktree.
  They change the configuration that all worktrees share.
- The Rust tests that load the test plugin skip themselves when it is not built.
  `cargo xtask test --scope rust` builds it first.
  Build it with `cargo xtask build-test-plugin` for direct Cargo runs
  when the change affects plugin hosting, and never report skipped tests as passed.
- The user works on the same machine.
  Do not run the driven C++ GUI tier (`cargo xtask test --scope cpp --tier gui`),
  which takes over the pointer and keyboard focus.
  Run `tests/cli_integration.py` directly for the CLI contracts, and let CI run the GUI tier.
  Never run `install.sh` or `cargo xtask install`, open audio devices, or use production application storage.
- Classify changes to DSP, realtime callbacks, plugin hosting, unsafe code, file replacement, cache formats,
  or numeric parity as `thorough`, and ordinary features in both applications as `balanced`.
- Changes to the JUCE fork or another pinned fork need a push to that fork first, so they are not factory work.

## Platform Scope

AudioBatch supports only macOS and Windows, as the README states.
Linux is not a target, and VST3 plugin hosting does not exist there for this project.
Do not add Linux builds, CI jobs, code paths, dependencies, tests, or documentation,
and do not discuss Linux support or Linux tooling in plans, reviews, or answers.
The only exception is `format.yml`, which runs the text-only formatting checks on an Ubuntu runner.
Never build or test the applications or plugins there.

## Host Platform Checks

Develop on either macOS or Windows, and require only the checks that the current host can run.

- Running a check that needs the other platform is never required to finish, commit, or review a change.
  This includes the macOS-only audits, such as Miri, RealtimeSanitizer, ThreadSanitizer, fuzzing, and C++ coverage,
  when working on Windows, and the MSVC builds and Windows tests when working on macOS.
  The `platforms` of the tasks in `xtask.toml` tell where a check runs.
- CI covers the other platform.
  Pull requests build and run the unit tests on both, and the full suites run after the merge to `main`.
  Do not emulate the other platform, look for another machine, or hold the work until those results exist.
  The pull request checks must still pass on both platforms before a merge.
- This applies to every instruction in this repository that asks for a check, including the project `AGENTS.md` files.
- List the relevant checks that were left to CI in the final report or pull request, and never report them as passed.
  They are not failures or blockers.
- Run the relevant checks that the host supports.
  A tool that is missing on a supported host is a setup gap to report, not a platform limit.
- Still write portable code for both platforms, and fix a failure that CI finds on the other one.

## Shared Files

- `assets/` holds the icons and fonts that both applications bundle.
- `common.sh` holds the shell helpers of the root scripts and of `scripts/`,
  such as platform detection and colored output,
  and the macOS signing that CMake calls.
- `cargo xtask` builds, tests, formats, and lints all projects from the repository root,
  through `crates/xtask` and the tasks in `xtask.toml`.
  `cargo xtask build`, `test`, `format`, and `lint` take `--scope cpp`, `rust`, `audiobatch`, or `plugins`,
  or `plugins-cpp` and `plugins-rust` for one implementation of the plugins, and document their options in `--help`.
  They replace the per-project scripts of the same names.
- `build.sh` is a wrapper of `cargo xtask build` that takes the project as its first argument.
  `build.sh` and `install.sh` first install the task runner of this checkout as `audiobatch-xtask` with Cargo
  when it is missing or outdated, except in linked worktrees.
  Scripts call `run_xtask` in `common.sh`, which uses that binary when it matches the sources, and Cargo otherwise.
  A generic `xtask` on `PATH` is a different program that hands over to this one, so never replace it.
- `cargo xtask install` builds both applications and all plugins, or the projects of a `--scope`, and installs them.
  It installs one group after the other: each CLI, each GUI with its licenses, and the plugins of each implementation.
  Cargo installs the Rust CLI.
  Every other group is copied beside its destinations and verified before its first file is replaced,
  and a failure restores the previous version of that group.
  Groups installed before a failure keep the new version, and the error lists them.
  Windows plugins that need administrator rights are replaced one by one in the same way.
  `install.sh` is its wrapper that takes the project as its first argument.
- `cargo xtask format` runs clang-format, cmake-format, cargo fmt, rsorder, shfmt, ruff, jq with two-space indentation,
  and slb in parallel, and `--check` only verifies the formatting.
  `cargo xtask lint` reports warnings without applying fixes, which `--fix` applies.
- `docs/user-guide/` holds the Markdown of the user guides, with one guide for both applications and one per plugin,
  the shared part `stereo.md`, and the SVG diagrams.
  `cargo xtask guides` builds one self-contained HTML page of each into `docs/user-guide/html/`,
  with the formulas as MathML, and `cargo xtask format` does the same after the prose formatting.
  The applications and the plugins embed their page, and the installers copy it.
  Commit the pages with their sources, because `cargo xtask format --check` fails for an outdated page or a broken link.
  Update the guide when a control, a setting, or a calculation that it describes changes.
- `cargo xtask package` builds the installers of both applications and all plugins in parallel,
  into `dist/windows/` or `dist/macos/`, with the options `--scope`, `--plugin`, `--formats`, `--sign`, and `--no-build`.
  The Rust plugins get a distribution build of their own in `target/bundled-dist/`,
  apart from the local builds in `target/bundled/`.
  Every app, CLI, and plugin gets a generated `THIRD-PARTY-NOTICES.txt` from `crates/xtask/src/notices.rs`.
  The Rust notices need [cargo-about](https://github.com/EmbarkStudios/cargo-about) with the `cli` feature,
  configured by the root `about.toml`.
- `cargo xtask package`, or `audiobatch-xtask package` with the installed task runner,
  detects the platform and builds its kind of installer.
  `package-macos.sh` and `package-windows.sh` are its wrappers that take the project as their first argument,
  each for its own platform.
- On Windows it compiles x64 Inno Setup 7 installers.
  Their product scripts are in `installer/windows/`, one per product, and include the shared settings in `common.iss`.
  The plugins also include their shared VST3 and CLAP layout from `plugin.iss`,
  and the applications their shared App/CLI layout and PATH handling from `application.iss`.
  The GUI and the CLI are staged in different directories,
  because Windows ignores the case that separates `AudioBatch.exe` from `audiobatch.exe`.
  Setup installs for all users by default and offers a current-user install, follows the Windows dark mode,
  and keeps a fixed AppId per product, so newer installers upgrade in place.
  Distribution builds target AVX2 (`x86-64-v3`) with the static Visual C++ runtime,
  and the packaging fails when a binary imports the runtime DLLs.
  `--sign` signs through signtool and ISCC's sign tool.
- On macOS it builds non-relocatable Apple Silicon `.pkg` installers (`arm64`, macOS 15+, `apple-m1` baseline).
  Each installer exposes customizable App/CLI or plugin format choices,
  with optional Developer ID `--sign` and `--notarize` modes, while local builds and installations remain `native`.
  With `--notarize`, each packaging task submits its installers without waiting and releases its build locks,
  so Apple processes them while the others still build.
  The `notarize-installers` task then waits for all results and staples the tickets.
  The scripts named `package-macos.sh` in `cpp/`, `rust/`, and `plugins/` are the previous implementation,
  which nothing calls.
  They stay only until a signed and notarized package of `cargo xtask package` has been checked on a Mac,
  so do not extend them.
- `scripts/` holds the benchmarks, the CLI snapshot, the shell completions, and the reset of the Audio Unit caches,
  which remain shell and Python scripts.
- `xtask.toml` defines the repository tasks that `cargo xtask` runs in parallel through `crates/xtask`.
  Each task runs a builtin of that crate or a command,
  with its scope, platforms, locks, and prerequisites.
  Plain `cargo xtask` runs the `check` group.
  The `test-all`, `audits`, `cross`, `coverage`, `fuzz`, `mutants`, `deny`, and `all-checks` groups select more,
  and `--scope` limits a run to the named projects.
  Its `update` group refreshes the lockfiles within the current requirements
  before the checks, leaving incompatible upgrades to `/update-deps` and `/update-gpui-kit`.
  Add a task there when a new check script or tier is added, and keep the all-checks group in step with its checklist.
- `cargo xtask bump` bumps the versions of the C++ application, the Rust workspace, and the test plugin together,
  a patch by default, or `--major` or `--minor`.
  It refreshes the root `Cargo.lock` and the application packages pinned in `fuzz/Cargo.lock`.
  `--commit` commits only the version files and adds an annotated `vX.Y.Z` tag.
  ImageControl, MS Control, and the Rust plugins each have a version of their own,
  which it bumps when named, such as `cargo xtask bump ms-control-rs`.
- `fixtures/` holds the committed audio fixtures that both test suites read in place,
  and `fixtures/README.md` lists them with what each one tests.
  `fixtures/generate.sh` regenerates the ordinary audio with ffmpeg and the plugin expected outputs,
  not every fixture collection or independent expectation dataset.
  It calls `fixtures/serato_overview.py` to add the rainbow Serato Overview tag that ffmpeg cannot write.
  When an input changes intentionally, review dependent plugin outputs, independent metric expectations,
  C++ test values, Rust `test-fixtures` values, and affected golden snapshots.
  Follow the [scoped capture procedure](fixtures/README.md#regeneration-provenance).
  It covers input identities and `fixtures/checksums.sha256`.
  Do not refresh unrelated expectations or identities to make a failure pass.
  `fixtures/metrics_expected.py` generates independent source-metric expectations and requires jq.
  The real recordings under `fixtures/metadata/` are immutable inputs, with independently inspected expectations.
- `cpp/test-plugin/` holds `AudioBatch Test MS`, the JUCE VST3 effect that both test suites load,
  described in `cpp/test-plugin/README.md`,
  with a gain, a mid/side width, and a latency parameter that the hosts must compensate.
  The C++ build adds it with its tests,
  and `cargo xtask build-test-plugin` builds it into `build/test-plugin-release` for the Rust tests.
  It builds with the JUCE submodule in `cpp/JUCE`, and `cargo xtask format --scope cpp` formats it.
  `uv run fixtures/plugin_expected.py` computes its expected outputs with numpy into `fixtures/plugin_expected/`.
  When its processing changes, update the script, regenerate the files,
  and update the expectation lists in `cpp/audiobatch/tests/PluginPresetTests.cpp` and the Rust `test-fixtures` crate.
  Review and update only the affected checksum entries using the fixture identity-capture procedure.
- `cpp/image-control/` holds ImageControl, a multiband mid/side stereo imaging effect,
  as a VST3 and, on macOS, an Audio Unit and an optional AUv3, described in `cpp/image-control/README.md`.
  `cpp/ms-control/` holds MS Control, its zero-latency Mid/Side companion for single tracks with an optional stereo scope,
  as a VST3 and, on macOS, an Audio Unit, described in `cpp/ms-control/README.md`,
  and `cpp/plugin-shared/`, the controls, state, presets, history, and particle renderer that both plugins link.
  They are real plugins for processing audio, mainly from AudioBatch's plugin chain, and not part of either application.
  Their C++ and independent Rust implementations are outside the application feature scope
  and behavioral parity rules.
  Their names and ids never carry AudioBatch branding.
  `cargo xtask build --scope plugins-cpp` builds both with the JUCE submodule in `cpp/JUCE`,
  and `cargo xtask test --scope plugins-cpp` runs their GoogleTest unit tests.
  `cargo xtask install --scope plugins-cpp` builds both and installs them into the plugin folders.
  `crates/image-control/` and `crates/ms-control/` contain their own-wrapper VST3, CLAP,
  and Audio Unit versions in Rust with Iced and wgpu,
  and the `plugin-dsp`, `plugin-framework`, and `plugin-ui` crates what both use,
  all in the root Cargo workspace.
  `cargo xtask build --scope plugins-rust` builds both, as `ImageControl RS` and `MS Control RS`,
  without replacing the C++ plugins.
  `cargo xtask install --scope plugins-rust` installs both.
  The project includes `cpp/cmake/Optimizations.cmake`, so it targets the same CPUs and optimizations as AudioBatch.
  `cpp/image-control/benchmarks/compare_formats.py` renders files through its VST3
  and Audio Unit with the AudioBatch CLI, and compares their speed and output.
  `cpp/image-control/test-signals/generate.py` writes stereo sines, sine combs,
  and noise at set level differences into its ignored `output/` directory, for checking the spatial spectrogram by eye.
- `fixtures/spectrogram_expected/` holds short PCM16 inputs and sparse NumPy power expectations for the spectrogram,
  which both test suites read in place.
  `uv run --script fixtures/spectrogram_expected.py` regenerates them independently of either application's DSP,
  and `fixtures.yml` runs it with `--check`.
  Both applications share the bounded `spectrogram_cache` table and its `SPEC` codec.
  Their grids may differ by one intensity step in at most one cell per hundred,
  because the single-precision `juce::dsp::FFT` and `realfft` round their last bits differently.
  The Rust shared-cache tests measure that documented exception against the C++ test executable.
- `fixtures/limiter_model.py` fits the empirical limiter model of the gain-adjusted integrated loudness estimate.
  Its observations come from the Rust `limiter_probe` example, and `fixtures/README.md` describes both.
  When the fit changes, update the `LIMITER_LOSS_*` constants and the expected estimates in both applications.
- `fixtures/normalization/` holds a larger collection for comparing the normalized output of both applications.
  It has music-like audio in representative supported formats, sample rates, and bit depths,
  from a fifth of a second to 30 seconds long, with a wide range of tags and edge cases.
  The audio is stored with Git LFS, so run `git lfs install` once per clone.
  `uv run fixtures/normalization/generate.py` regenerates it with ffmpeg and mutagen.
  `cargo xtask parity` and the parity workflow read it, and the Rust golden tests do when the LFS files are present.
- `fixtures/benchmark/generate.py` generates the long audio inputs for the Rust Criterion benchmarks.
  Its `output/` directory is ignored by git, and the benchmarks skip files that are absent.
  Run it through uv before measuring decoding or file analysis throughput.
- `cpp/audiobatch/tests/fuzz/corpus/` holds the seeds of the C++ libFuzzer harnesses, run by `cargo xtask fuzz --scope cpp`.
  The Rust cargo-fuzz targets `serato_tags` and `cli_arguments` in `fuzz/` share their input layouts,
  `serato_tags` fuzzing the `cli-tools-serato` parsers that the Rust application shares with cli-tools,
  and `cargo xtask fuzz --scope rust` replays that corpus in place next to its own seeds in `fuzz/corpus/`.
  Change a harness input layout in both projects together.
  [`crates/README.md`](crates/README.md#fuzzing) lists the other Rust targets and their seeds.
  `cargo xtask rust-miri` checks shared host lifecycle, VST3 and in-process CLAP hosting, both dev test plugins,
  playback callback admission, and cache blob readers under Miri.
- `.agents/rules/` holds the rules for the C++ sources of the C++ application, the test plugin, and the plugins,
  and the commit message conventions in `commit-messages.md`.
  Each rule's `trigger` frontmatter tells Antigravity when to apply it.
  `.claude/rules` is a symlink to it, and the `.mdc` files in `.cursor/rules/` are symlinks to its files,
  because Cursor reads only `.mdc` rules there.
  OpenCode has no rules directory, so `opencode.json` loads `.agents/rules/*.md` through its `instructions` globs.
  Edit the canonical files in `.agents/rules/` only.
- RealtimeSanitizer checks the audio callbacks of all three C++ and Rust projects on macOS with Homebrew LLVM:
  the `cpp-rtsan`, `rust-rtsan`, and `plugins-rtsan` tasks of `cargo xtask`,
  with one `plugins-rust-rtsan-*` task per format of the Rust plugins.
  `tests/realtime_sanitizer.py` is their shared bounded runner, which runs each scenario in its own process.
  It separates detector controls and clean callback cases from verified `BLOCKED` audits of known dependency findings.
  A `BLOCKED` audit is not a clean result, and these checks detect exercised unsafe calls, not audio deadlines.
- `tests/callback_benchmark.py` compares paired, hardware-free playback callback runs of a baseline and a candidate
  Release executable of either application, for changes to callback synchronization.
  [`docs/performance.md`](docs/performance.md) records the measured CLI, VST3, and callback comparisons
  and how to reproduce them.
  Benchmarks run locally only, never in CI.
- `tests/cli_integration.py` runs the same executable-level CLI contracts against either built CLI through uv.
  Pass `--cli <absolute-executable-path>` and optionally `--artifacts <directory>` for failure diagnostics.
  It isolates application storage with `AUDIOBATCH_DATA_ROOT`
  and normalizes only temporary fixture copies with `--delete`.
  CTest runs it with the `integration` label, and the Rust workflow runs it after building the CLI.
- `tests/gui_controls.json` lists the main-window controls that both GUIs expose with the same stable id,
  accessibility role, and label, and maps each shared role to the native GPUI and JUCE roles.
  The C++ `ManifestControlsExistWithRoles` integration case
  and the Rust `integration_manifest_controls_exist_with_roles` test both read it,
  so a control renamed, removed, or given another role in one application fails both suites.
  Add a control there when both applications gain it, and drive GUI workflows through these ids.
  Both GUI integration tiers send real pointer, key, wheel, and file-drop events to the production view
  and assert application results, never screenshots or pixels.
  The C++ tier drives a transparent desktop window through `cpp/audiobatch/tests/GuiDriver.*`,
  and the Rust tier uses gpui-kit's test window helpers.
- `pyproject.toml` configures ruff and ty for the Python scripts of the repository,
  and pins them in `uv.lock`.
  Python scripts generate fixtures, compare or drive the real applications and plugins, and run local benchmarks.
  Do not add Python tests of the shell scripts, Python tooling, or CI configuration.
  Run Python only through [uv](https://docs.astral.sh/uv/), never a bare `python3`.
  Each script declares its Python version and packages in an inline `# /// script` block
  and runs in its own environment with `uv run --script`, so add a script's packages there.
  Also add them to the `dev` dependency group in `pyproject.toml`, so ty can resolve the script imports.
  From the repository root, check the scripts with `uv run ruff format`, `uv run ruff check --fix`,
  and `uv run ty check`.
- `.pre-commit-config.yaml` runs clang-format and cmake-format on `cpp/`,
  rsorder, cargo fmt, and cargo clippy on the Rust workspace, ruff and ty on the Python scripts,
  shfmt and shellcheck on the shell scripts, actionlint on the GitHub workflows,
  `slb --fix` on the prose of comments, docstrings, and Markdown,
  and basic file checks through [prek](https://prek.j178.dev).
- CI builds, tests, lints, format-checks, sanitizes, fuzzes, and measures coverage of the applications and plugins.
  It runs no benchmarks and no tests of the scripts themselves.
  Pull requests run only quick checks: `format.yml`, the `pr-*.yml` workflows of the touched projects,
  and `fixtures.yml` when `fixtures/` changes.
  `pr-cpp.yml`, `pr-rust.yml`, `pr-plugins.yml`, and `pr-image-control-rs.yml` build Debug,
  and run the unit tests on macOS and Windows in parallel.
  The Rust workflows also run Clippy.
  The driven GUI tier and the C++ CLI contracts run only on macOS, and the Rust CLI contracts on both platforms.
  Pull request workflows restore the caches that the full suites save on `main`, so keep their cache keys identical.
  The full suites `cpp.yml`, `rust.yml`, `plugins.yml`, and `parity.yml` run only after a push to `main`.
  `cache-cleanup.yml` deletes the caches of closed pull requests and the ones that a newer run on `main` superseded.
  The C++ workflows cache only the ccache directory, never build directories, under `CCACHE_DIR`.
  Every job and every step in the workflows has a `timeout-minutes` limit, with room for a build without a warm cache.
  Each full suite uses one macOS and one Windows runner, with Debug, Release, and audits as sequential steps.
  Its platform matrix admits one runner at a time to limit public-runner concurrency.
  Formatting runs on Ubuntu, while the independent fixture checks and parity each keep their own macOS runner.
  New commits cancel superseded runs of the same workflow and branch,
  except for the fuzz campaign, because a cancelled campaign loses the corpus it grew.
  `.github/workflows/cpp.yml` builds and checks the C++ project, and `rust.yml` the Rust application.
  Their path filters include their own project, fixtures, the test plugin, assets, shared shell helpers,
  the root `tests/` scripts, and their workflow files, and exclude Markdown-only changes.
  The C++ workflow excludes the normalization collection.
  `format.yml` runs `cargo xtask format --check` on every change with pinned formatter versions.
  `fixtures.yml` checks that `fixtures/plugin_expected/` matches what its script writes,
  and verifies the independent spectrogram and source-metric expectations with their generators' `--check` modes.
  `cpp.yml` builds and tests Debug and Release on macOS and Windows,
  and runs coverage, clang-tidy, the sanitizers, RealtimeSanitizer, and fuzzing.
  `rust.yml` checks out only the JUCE submodule, to build the test plugin.
  Its macOS suite runs Miri, fuzzing, and RealtimeSanitizer with nightly Rust,
  alongside stable-toolchain tests and coverage.
  The realtime steps require clean first-party callbacks with `rust-rtsan`,
  then verify known blockers with `rust-rtsan-diagnostic`.
  Explicitly non-blocking decoder mutation steps retain their outcomes, summaries, and diagnostic artifacts.
  Its path filters also include the C++ fuzz corpus that the Rust fuzz job replays.
  Its Windows suite downloads the LFS fixtures and requires the full normalization corpus.
  `fuzz.yml` runs a weekly fuzz campaign of both applications on macOS, and on demand with its time, job,
  and Rust target inputs.
  It continues from the minimized corpora of the last successful run on `main`,
  fuzzes the Rust parser targets and both C++ harnesses as required steps,
  and the Rust decoder as a non-blocking step.
  It uploads the grown corpora after a successful run on `main`, and the crashing inputs after a failure.
  `mutants.yml` runs the Rust mutation tests weekly in four serial macOS shards,
  reporting missed mutants as findings and uploading them, while a failing baseline fails the run.
  `parity.yml` compares the levels both CLIs report and the files they write when normalizing,
  downloading the LFS fixtures for the macOS CLI comparison.
  It also runs the shared-cache tests in both directions.
  `plugins.yml` builds and tests ImageControl and MS Control in Debug and Release on macOS and Windows,
  validates their VST3s with the pinned pluginval, and validates their Audio Units on macOS.
  It builds, tests, and validates the formats of the Rust implementations on both platforms,
  and compares both packaged versions of each plugin.
  It also runs clang-tidy, AddressSanitizer, ThreadSanitizer, RealtimeSanitizer, state codec fuzzing,
  and coverage on macOS,
  and Miri, RealtimeSanitizer, and a license audit for the Rust implementations.
  Its path filters cover the plugins, JUCE submodule, shared C++ style, optimization, and pluginval configuration,
  native CPU detection helper, the shared realtime runner,
  the `plugin-host-core` and `vst3-host` crates that its Rust host tests use,
  the Python configuration, and the workflow itself, excluding Markdown-only changes.

## Isolated Application Storage

`AUDIOBATCH_DATA_ROOT` selects an absolute storage root for integration tests and isolated runs.
Under it, both applications share `AudioBatch/analysis.db`,
while Rust-specific settings, logs, and plugin data stay in `AudioBatch-rs/`
and C++-specific data in `AudioBatch/`.
An unset variable preserves the native production paths.
A supplied invalid root must never fall back to normal application storage.
In-process tests inject their paths instead of changing environment variables while workers or other tests run.

## Feature Scope

Feature requests apply to both the C++ and Rust applications by default.
Implement the feature in both versions, including matching behavior, presentation, settings, and tests where applicable.
Work on only one version when the user explicitly specifies C++ or Rust.
Do not infer single-version scope from the currently open file or the implementation discussed most recently.

CLAP hosting is a Rust-only capability on macOS and Windows.
The bundled JUCE has no CLAP hosting support, so the C++ application's supported plugin formats remain unchanged.
This format capability difference does not relax parity for operations both applications support.

## Behavioral Parity

For the same input and supported operation, the C++ and Rust applications must produce the same meaningful results.
This includes parsed metadata, names, positions, colors, numerical values, analysis results, and processed audio.
Different results are bugs to investigate and fix, not features of the implementations.
Small loudness and normalization differences are allowed within the existing documented test tolerances.
These allowances do not extend to parsed metadata.
True peak must agree between the applications within a relative difference of 1e-6, about 0.00001 dB.
libebur128 in the C++ application interpolates in single precision with differently contracted multiply-adds,
so the two can differ by one single-precision step.
`crates/core/tests/shared_cache.rs` checks the bound against the C++ test executable.
The two applications are equal, and neither implementation is a reference for the other.
The file format and independently verified expectations decide what is correct.
When the applications differ, fix the worse side, and never make one worse merely to match the other.
When the better behavior is a matter of preference, ask before choosing.

Use shared, independent expectations and cross-implementation tests where possible.
Do not add implementation-specific expected values or widen tolerances merely to make divergent results pass.
A passing test with a tolerance establishes only its bounded contract, not exact equality.
Keep presentation fallbacks separate from parsed source values,
and apply the same presentation rules in both applications.

An exception requires a strong, documented reason,
such as a platform capability or a dependency behavior that cannot reasonably be reconciled in project code
without unsafe or impractical third-party patches.
Using different libraries does not by itself justify different results.
Document each exception beside the affected behavior and tests, including its cause, scope, and measurable bounds.
Keep exceptions narrow, and revisit them when their technical constraints change.

## Working Rules

### Numeric calculations and performance

- Group decimal integer parts only when they have five or more digits.
  Leave four or fewer integer digits ungrouped, such as `4000` and `4000.0`.
  Use groups of three from the right for larger integer parts, such as Rust/Python `40_000` and C++ `40'000`.
  Fractional groups remain allowed independently, such as `1681.974_450_955_533`.
  Preserve radix literals, fractional precision, identifiers, and serialized or user-facing formats.
- Prefer multiplication by one half over division by two for floating-point calculations,
  such as `value * 0.5f` for C++ `float` and `value * 0.5` for `double` or inferred Rust floating-point values.
  Leave integer division unchanged.
  Preserve overflow-safe midpoint helpers and expressions whose numerical contract requires another evaluation.
- Evaluate fixed calculations at compile time when doing so makes the code clearer or removes runtime work.
  Prefer existing named mathematical constants, such as Rust's `FRAC_PI_2` instead of `PI * 0.5`.
  Otherwise reuse invariant results at the narrowest appropriate scope, outside repeated sample or comparison loops.
  Keep mutable processing state separate from shared immutable calculation data.
- Prefer named constants over unexplained numeric literals when a value represents a domain concept,
  protocol field, policy limit, or reused value. Keep self-evident arithmetic and conventional values inline.
- Preserve operation order, precision, rounding, and the behavioral parity contracts when optimizing numeric code.
  Do not substitute approximate constants, arbitrary reciprocals, or fast math without verification.
  Validate DSP tables against the native reference on every supported architecture before replacing native calculations.
- Fused multiply-add operations, such as Rust's `mul_add` and C++ `std::fma`, are allowed.
  They round once instead of twice, so they change the last bits of a result.
  Check them where tests compare exact values,
  such as Rust's bit-exact true peak contract against the ebur128 crate, the goldens, and peak normalization output.
  Elsewhere results only need to be close enough that no difference is visible or audible.
- Measure runtime changes with the existing benchmarks.
  [`docs/performance.md`](docs/performance.md) describes the benchmark procedures and the recorded results.
  Compilers often already optimize division by two and common subexpressions,
  so distinguish clearer source code from demonstrated performance improvements.

### Shader sources

- Keep first-party shader programs in dedicated files with their native language and stage extensions,
  such as `.vert`, `.frag`, `.glsl`, `.hlsl`, `.wgsl`, or `.metal`, rather than inline strings in host-language code.
  Keep them beside the owning renderer or in its shader directory so editors and shader tools can parse them directly.
- Embed shader files at build time, using generated resources in C++ and `include_str!` in Rust.
  Packaged applications and plugins must not depend on source-tree paths or runtime shader file reads.
  Register every shader as a build input so edits rebuild its embedded resource.
- Include shader sources in the applicable formatting and validation checks.
  Preserve shader arithmetic, precision, interfaces, and rendering behavior during extraction or formatting.
  Generated embedding code is a build artifact, not a second maintained copy of the shader.

### Repository work

- Always run the automatic fixers on the changed files after making code or prose changes,
  before checking the guidelines by hand.
  Run `rsorder --fix` on changed Rust code, which moves items into the order `crates/AGENTS.md` describes,
  then `slb --fix`, which reflows comments, docstrings, and Markdown with semantic line breaks
  and lists the violations it cannot fix.
  Fix those and the `rsorder` warnings, such as missing docstrings and `# Errors` sections, by hand.
  The prek hooks run the same tools on every commit.
- The repository-root `Cargo.toml` and `Cargo.lock` define the shared Rust workspace for AudioBatch
  and the Rust plugins.
  Shared dependencies and Rust lints belong there. Plugin-only dependencies stay in the crate manifests of the plugins.
  Cargo commands work from the root. Scope application or plugin work with explicit packages rather than `--workspace`.
  Every crate lives in `crates/`, one level deep.
- Building, testing, formatting, linting, sanitizers, coverage, and fuzzing go through `cargo xtask`,
  which works from any directory.
- First-party scripts provide both short and long forms for optional arguments whenever possible.
  Reuse the same spelling and short character for the same concept across scripts, and document both in help.
  Reserve `-h` for help and `-v` for verbosity. Do not reuse them for another option in a script without that feature.
  Preserve existing spellings as compatibility aliases when standardizing names.
  Keep positional arguments and `--` passthrough intact.
  Common pairs include `-h/--help`, `-v/--verbose`, `-d/--debug`, `-c/--check` in checkers,
  `-c/--clean` in builders, `-j/--jobs`, `-t/--test`, `-V/--validate`, `-L/--validation-level`,
  `-N/--no-build`, `-B/--build-only`, `-A/--artifacts`, `-f/--fix`, and `-F/--fail-fast`.
  Parameter-taking shell entry points print useful help and exit successfully
  before builds, installations, required-tool checks, or other side effects.
  Use `REPO_ROOT` from root `common.sh` for repository-level paths.
  Do not reconstruct the root through project `..` paths.
- Stage with explicit paths, such as `git add cpp` or `git add crates`.
- Keep README updates concise and targeted, preserving existing structure and useful content.
  Do not fully rewrite or broadly condense an existing README unless explicitly requested.
  Focus additions on purpose, key capabilities, essential setup and commands, and important caveats.
  Link to architecture, agent instructions, or focused reference documentation instead of duplicating implementation details.
  Do not turn READMEs into detailed UI walkthroughs.
  Keep rolling requirements such as the Rust toolchain version in their authoritative configuration, not duplicated prose.
- Commit messages and all prose follow the semantic line break style described in the project files.
- Never use `feat:` or `chore:` commit prefixes, including scoped forms such as `feat(area):` or `chore(area):`.
  Prefer a descriptive project or topic prefix, such as `rust:`, `image-control:`, `build:`, or `docs:`.
- **NEVER run destructive git commands**, such as `git checkout -- <file>`, `git restore`, `git reset --hard`,
  `git clean`, or `git stash drop`.
  Ask the user to do it manually if something needs undoing.
- `CLAUDE.md` is a symlink to this file. Only edit `AGENTS.md` directly.
