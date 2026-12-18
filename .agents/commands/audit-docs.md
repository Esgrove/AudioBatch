---
name: audit-docs
description: Audit the agent instructions, architecture documents, and READMEs for drift from the scripts, workflows, and manifests they describe, without editing.
argument-hint: "[all|audiobatch|cpp|rust|imagecontrol] [focus]"
---

# Audit the documentation for drift

Check that the documentation still describes the repository as it is. Do not edit any file.
Arguments: $ARGUMENTS
Treat arguments or instructions appended to this command as the scope and focus.
If the arguments line still shows a literal `$ARGUMENTS` placeholder, use the text the user wrote after the command.

## Scope

Accept the scope selectors of `.agents/commands/code-review.md`, case-insensitively, defaulting to `all`.
The documents in scope are the root `AGENTS.md` and `README.md`, the selected projects' `AGENTS.md`,
`ARCHITECTURE.md`, and `README.md` files, the crate and directory READMEs under them,
`fixtures/README.md`, `test-plugin/README.md`, `docs/`, and the commands and rules in `.agents/`.
The sources of truth are the scripts and their `--help` output, the `.github/workflows/` files,
the Cargo and CMake manifests, `xtask.toml`, `.pre-commit-config.yaml`, `pyproject.toml`, and the code itself.

## What to check

- **Commands and options**: every command, script option, and example in the documents exists and works as described.
  Compare each documented option with the script's `--help`, and each documented script with the files on disk.
- **Paths and layout**: every file, directory, crate, module, and source file a document names exists,
  and the workspace layout lists every crate and module that exists.
- **Workflows**: the CI descriptions match the jobs, steps, triggers, path filters, and artifacts of the workflows.
- **Versions and pins**: documented dependency pins, toolchains, and SDK versions match the manifests.
  Rolling requirements belong in their configuration, so flag duplicated values in prose.
- **Contracts**: documented tolerances, formats, cache versions, and parity exceptions match the code and tests.
- **Cross references**: links and anchors resolve, and statements about the other application stay true.
- **Style**: run `slb` on the documents and report its findings,
  and flag prose that narrates change history instead of describing the current state.

Read the code before reporting a claim as wrong, and quote the document line and the evidence that contradicts it.
Do not run builds, tests, or other commands with side effects. Reading files and `--help` output is enough.
Support only macOS and Windows, and never report missing Linux documentation as drift.

## Report

List the findings by document, most misleading first, each with the line, what is wrong, and the evidence.
Separate stale statements from missing documentation of something that exists.
End with the documents that were checked and found accurate, and anything that could not be verified.
