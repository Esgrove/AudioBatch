# audiobatch-xtask

The repository task runner.
It runs the tasks of the root [`xtask.toml`](../../../xtask.toml) in parallel with the
[cli-tools-xtask](https://github.com/Esgrove/cli-tools) library,
and adds the builtins that the task file refers to.
It is repository tooling, not part of either application.

```shell
# Run the default check group, a named group, or one task with its prerequisites
cargo xtask
cargo xtask test
cargo xtask rust-unit

# Limit a group to one project, or to both applications
cargo xtask --scope rust test
cargo xtask --scope audiobatch all-checks

# List the groups and their tasks, or show what a group would run
cargo xtask list
cargo xtask --dryrun all-checks
```

An installed generic `xtask` hands the run over to this crate through the `runner` setting of the task file.
Each task calls an existing project script, and its log goes to `rust/target/xtask-logs/`.

## Builtins

- `normalization-corpus` tells whether the Git LFS audio in `fixtures/normalization/` is downloaded.
  It sets `AUDIOBATCH_REQUIRE_NORMALIZATION_FIXTURES` to 1 when it is,
  and warns at the end of the run that full-corpus coverage was skipped when it is not.
- `cpp-artifacts` sets `AUDIOBATCH_CPP_CLI` and `AUDIOBATCH_CPP_TESTS` to the C++ Release executables.
  When they are missing it skips itself, which blocks the cross-implementation tasks with a note on how to build them.
- `test-plugin` builds the JUCE test VST3 with `test-plugin/build.sh` when its bundle is missing,
  so the Rust tests that load it cannot skip silently.

```shell
cargo test -p audiobatch-xtask
```

The tests check that `xtask.toml` parses, that every group resolves to tasks, and the builtins' path logic.
