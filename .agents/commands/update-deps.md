---
name: update-deps
description: Update AudioBatch Rust and Python dependencies, then adapt the code to their release notes.
argument-hint: "[dependency|all] [version] [check-only]"
---

# Update dependencies

Move the project to newer dependency releases and adapt the code to what changed.
Arguments: $ARGUMENTS
Treat arguments or instructions appended to this command as the dependency, target version, and options.
If the arguments line still shows a literal `$ARGUMENTS` placeholder, use the text the user wrote after the command.
Without a dependency, or with `all`, refresh every dependency.
A named dependency with a version such as `1.2.0` or `v1.2.0` selects that release.
A named dependency without a version selects its latest release.
`check-only` reports the available updates, the breaking changes, and the code they touch, without editing anything.

The dependencies live in these manifests and lockfiles:

- Rust: `[workspace.dependencies]` in the root `Cargo.toml` and the root `Cargo.lock`,
  shared by `crates/*`.
  Plugin-only dependencies stay in their own crate manifests.
  The nightly fuzz crate in `fuzz/` is excluded from the workspace and has its own `fuzz/Cargo.lock`.
- Python: `pyproject.toml` and `uv.lock` for the repository scripts and tooling.
  Standalone `uv run --script` files declare their own inline dependencies.

Keep the exact `=` pins as they are unless the user names them:
`gpui-pre` and `gpui-pre-platform` move together with gpui-kit, and `vst3` and the Clack crates are deliberate pins.
Use `.agents/commands/update-gpui-kit.md` instead of this command to update gpui-kit and its `gpui-pre` pins.
The Esgrove forks and cli-tools follow a branch, so `cargo update` moves them to its latest commit.
Review their new commits as you would the notes of a release,
and keep the commits in `Cargo.lock` and `fuzz/Cargo.lock` equal.
The `baseview` git revision, which must match the one that `iced_baseview` names, the `cpp/JUCE` submodule,
and the C++ dependencies fetched by CMake stay outside the routine refresh.
Change them only when the user names them.
Do not add Linux code paths or features, even where release notes describe Linux changes.

## Find the releases

1. Read the current versions from the manifests.
2. List the available releases, for example with `cargo outdated`, `cargo search`, `uv tree --outdated`,
   `gh release list -R <owner>/<repo>`, or the package registry.
   Stop and report if nothing newer than the current versions exists.
3. For each dependency with a major or otherwise breaking update, and for any named dependency,
   read the full notes of every release after the current one up to the target, not only the latest,
   because breaking changes accumulate across skipped releases.
4. Collect the breaking changes, deprecations, renamed or removed APIs, changed default features,
   and new minimum toolchain versions.

## Update the pins and lockfiles

1. Set any named Rust dependency to the target as a full `major.minor.patch` version in `[workspace.dependencies]`.
2. Run `cargo upgrade -i` from the repository root.
   Here `-i` is `--incompatible`, which also takes semver-breaking releases.
   It skips exact pins on its own.
   It requires `cargo-edit` (`cargo install --locked cargo-edit`).
3. Run `cargo update` to refresh `Cargo.lock`.
4. If `fuzz/` shares updated crates, refresh its lockfile with `cargo update --manifest-path fuzz/Cargo.toml`.
   `cargo xtask bump` owns the application package entries in that lockfile, so do not edit those.
5. For Python, run `uv lock --upgrade` (or `uv lock --upgrade-package <name>`), then `uv sync`.

Summarize the results for the user:
list every dependency that changed version, and flag any major bump for review.

## Adapt the code

1. Build everything the update touches with `cargo check --workspace --all-targets --all-features`,
   and `cargo check --manifest-path fuzz/Cargo.toml` when the fuzz lockfile changed.
   Fix each compile error at its cause, following the migration advice in the release notes.
2. Search the code for every API that the notes list as changed, removed, or renamed,
   because not every break is a compile error.
   Behavior changes can alter results, cache contents, or how the tests behave,
   especially in decoding, DSP, plugin hosting, file I/O, defaults, and error types.
3. Look for improvements the notes make possible, and apply the small ones that are clearly better:
   a new API that replaces a local workaround, a bug fix that makes a workaround unnecessary,
   or a new option that matches an existing custom implementation.
   List larger or debatable improvements for the user instead of doing them.
   Respect behavioral parity with the C++ application:
   do not change user-visible behavior or measured results in only the Rust application without asking,
   and report any such change the update forces.
4. Keep `AGENTS.md`, `crates/AGENTS.md`, `crates/ARCHITECTURE.md`, and the READMEs accurate
   if the update changes what they state.
   Write them as current state, not as a changelog.

## Verify

1. Run the formatter, linter, and tests for every affected area, following `.agents/commands/all-checks.md`.
   At minimum, run `cargo xtask format --check --scope rust`, `cargo xtask lint --scope rust`,
   and `cargo xtask test --scope rust` from the repository root,
   and the ImageControl Rust checks when its crates changed dependencies.
2. Do not widen tolerances or edit expectations, goldens, or checksums to make a test pass.
   A failing test after the update is either a real regression or a deliberate upstream change:
   find out which, and report it.

## Report

Do not commit unless the user asks.
When committing, follow `.agents/rules/commit-messages.md`:
a plain lockfile refresh uses the dependency refresh message, and code adaptations get their own area-prefixed commits.
Summarize:

- the old and new versions of each changed dependency, with major bumps called out,
- each code change and the release note that required it,
- improvements applied and improvements left for the user to decide,
- the verification that ran and its results, and anything that could not run.
