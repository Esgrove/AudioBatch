# audiobatch-xtask

The repository task runner.
It runs the tasks of the root [`xtask.toml`](../../xtask.toml) in parallel with the
[cli-tools-xtask](https://github.com/Esgrove/cli-tools) library,
and adds the builtins that the task file refers to.
It is repository tooling, not part of either application.

```shell
# Run the default check group, a named group, or one task with its prerequisites
cargo xtask
cargo xtask test-all
cargo xtask test-rust

# Limit a group to one project, or to both applications
cargo xtask --scope rust test-all
cargo xtask --scope audiobatch all-checks

# List the groups and their tasks, or show what a group would run
cargo xtask list
cargo xtask --dryrun all-checks

# Build, test, format, or lint, each with its own options
cargo xtask build --scope cpp --debug
cargo xtask test --scope plugins --release --validate
cargo xtask format --check
cargo xtask lint --changed

# Build the HTML user guides from docs/user-guide, which the format subcommand does as well
cargo xtask guides

# Package the Rust plugins without signing them
cargo xtask bundle ms-control --release

# Install the local builds, or build the installers for distribution
cargo xtask install --scope cpp --app-only
cargo xtask package --scope plugins
cargo xtask package --scope plugins-rust --plugin ms-control --notarize
```

See [Editing and building the user guides](../../docs/user-guide/README.md) for shared sections,
component snapshots and HTML verification.

An installed generic `xtask` hands the run over to this crate through the `runner` setting of the task file.
The log of every task goes to `target/xtask-logs/`.

`./build.sh` and `./install.sh` in the repository root install this crate as `audiobatch-xtask`.
The binary carries a digest of its sources, and `audiobatch-xtask is-current` compares it with the checkout,
so the scripts fall back to `cargo xtask` for an outdated one.
CI restores the binary from the Actions cache with [`setup-xtask`](../../.github/actions/setup-xtask/action.yml).

## Builtins

`src/tasks.rs` and `src/main.rs` list the builtins, one for each kind of build, test, lint, format, and audit task.
Three of them only prepare the environment of other tasks:

- `normalization-corpus` tells whether the Git LFS audio in `fixtures/normalization/` is downloaded.
  It sets `AUDIOBATCH_REQUIRE_NORMALIZATION_FIXTURES` to 1 when it is,
  and warns at the end of the run that full-corpus coverage was skipped when it is not.
- `cpp-artifacts` sets `AUDIOBATCH_CPP_CLI` and `AUDIOBATCH_CPP_TESTS` to the C++ Release executables.
  When they are missing it skips itself, which blocks the cross-implementation tasks with a note on how to build them.
- `build-test-plugin` builds the JUCE test VST3, so the Rust tests that load it cannot skip silently.

```shell
cargo test -p audiobatch-xtask
```

The tests check that `xtask.toml` parses, that every group resolves to tasks, and the builtins' path logic.
