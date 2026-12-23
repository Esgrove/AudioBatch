---
name: plan-workflow
description: Create or adjust implementation plans following AudioBatch scope, parity, commit, testing, coding guideline, and verification standards. Use whenever Plan Mode is active or when creating, updating, or refining an implementation plan.
argument-hint: "[goal or plan to adjust]"
---

# Plan implementation work

Apply these standards whenever Plan Mode is active, when authoring a new implementation plan,
or when adjusting an existing plan.
Arguments: $ARGUMENTS
Treat arguments or instructions appended to this command as the goal, scope, or plan to adjust.
If the arguments line still shows a literal `$ARGUMENTS` placeholder, use the text the user wrote after the command.

## Creating or adjusting a plan

- When creating a new plan, structure every task, test, commit, and verification step around the rules below.
- When adjusting an existing plan, preserve the requested scope and technical direction
  while adding any missing scope, parity, commit, regression test, coding guideline, or verification steps.
- Keep plans proportional to the task complexity without omitting the required testing, commit, or verification steps.

## Scope and parity

- Plan feature work for both the C++ and Rust applications,
  with matching behavior, presentation, settings, and tests,
  unless the user explicitly names only one version.
  Do not infer single-version scope from the open file or the most recent discussion.
- Keep ImageControl and MS Control work in `plugins/` separate from the application parity rules.
- Plan for macOS and Windows only, as `AGENTS.md` defines the platform scope.
- Where both applications produce results, plan shared, independent expectations and cross-implementation tests,
  such as the shared `fixtures/`, `tests/cli_integration.py`, `tests/gui_controls.json`, and the parity workflow.
  Do not plan implementation-specific expected values or widened tolerances to make divergent results pass.
- Read the agent instructions of every touched project before planning its changes:
  root `AGENTS.md`, `cpp/AGENTS.md`, `crates/AGENTS.md`,
  and `plugins/AGENTS.md`.

## Factory issues

- When the plan is meant for code-factory, write it as issues with `.agents/commands/plan-github-issues.md`,
  and follow the Factory Work section of `AGENTS.md` for what a role run can check locally.

## Task and commit structure

- Structure each subitem or task as one or more logical, self-contained commits.
- Follow `.agents/rules/commit-messages.md` and `.agents/commands/commit.md` for commit splitting and message format.
- Use the project or area prefix when appropriate, such as `cpp:`, `rust:`, `image-control:`, `build:`, or `docs:`,
  and never use `feat:` or `chore:`.
- Include a concise commit body explaining what changed and why.
- Stage with explicit paths, and do not amend existing commits or push changes unless explicitly asked.

## Bugfix and shortcoming tests

- Whenever a task fixes an identified bug, issue, or shortcoming,
  plan test cases that reproduce the issue before implementing the fix.
- Confirm those tests fail against the existing behavior,
  then verify they pass after the fix to demonstrate the resolution and prevent future regressions.
- Add the reproducing tests to both test suites when the behavior is shared,
  following the testing conventions in the project agent instructions.
- When a fix changes fixture inputs or expectations,
  follow the scoped regeneration procedure in `fixtures/README.md` and refresh only the affected entries.

## Parsers, formats, and numeric bounds

- When a task changes a parser, a codec, an on-disk or cache format, or a numeric bound,
  plan property tests of its invariants with proptest in Rust and RapidCheck in C++,
  such as round trips, rejection of malformed input, and ordering or quantization bounds.
- When the code reads untrusted input, such as files, tags, plugin data, or process output,
  plan a fuzz target or harness for it, or extend an existing one, with seeds in its committed corpus.
  Keep the shared input layouts of the C++ harnesses and the Rust targets in step.
- When the task changes logic that `.cargo/mutants.toml` examines,
  plan `rust/mutants.sh --in-diff <base>` and tests for the mutants it reports as missed.

## Per-task lightweight verification

- Require lightweight, targeted checks and tests for each task and commit
  rather than deferring all validation to the end.
- Prefer fast scoped checks run from each project's own directory,
  such as `cargo xtask test --scope cpp`, `cargo xtask test --scope rust` or `cargo test -p <package>`,
  and `cargo xtask test --scope plugins`.
- After every code change, and before the manual guideline checks,
  run `rsorder --fix` on touched Rust code, then `slb --fix` on every touched file.
- Check touched shell scripts with shfmt and `shellcheck -x`,
  and Python scripts with `uv run ruff format`, `uv run ruff check --fix`, and `uv run ty check`.
- Require running the repository pre-commit hooks (`prek`, configured in `.pre-commit-config.yaml`) for each commit.

## Coding guidelines

Plan for the repository's organization, style, and documentation conventions from the start
rather than deferring cleanup to the end:

- **Project conventions**: follow the structure, naming, and testing rules in the agent instructions of each touched project,
  and `.agents/rules/code-organization.md` and `.agents/rules/comments.md` for the C++ sources.
- **Numeric and shader code**: follow the numeric calculation, performance, and shader source rules in `AGENTS.md`,
  preserving operation order, precision, and the bit-exact true peak contract,
  and measure runtime changes with the existing benchmarks.
- **Scripts**: give optional arguments short and long forms with the shared spellings,
  print help before side effects, and use `REPO_ROOT` for repository-level paths.
- **Docs and comments**: describe current behavior rather than change history,
  use semantic line breaks, and keep README, `ARCHITECTURE.md`, and `AGENTS.md` updates concise and targeted.
- **Guideline check for larger edits**: when a task adds modules, changes public APIs, or refactors existing code,
  include a lightweight guideline pass over the changed files matching `.agents/commands/guidelines-review.md`,
  using the project `AGENTS.md` files, `.agents/rules/code-organization.md`, and `.agents/rules/comments.md` as authority.

## Final full verification

- Before the final verification, plan an `/audit-docs` pass over the documents the change affects,
  and fix the drift it finds.
- Always include a final task after all implementation items are complete to run the full applicable checks,
  tests, builds, and lints, following `.agents/commands/all-checks.md`.
- Require fixing any findings, warnings, formatting issues, or test failures surfaced by the full run before finishing.
- Require only checks that the development host can run.
  Name the relevant checks of the other platform as left to CI, not as tasks or completion criteria,
  following the Host Platform Checks section of `AGENTS.md`.

## Plan checklist

Before presenting or updating a plan, verify that it covers:

- [ ] Feature scope covers both applications unless the user named one, with shared tests for shared behavior
- [ ] Each subitem or task maps to one or more logical commits with project prefixes and a concise commit body
- [ ] Every bugfix or shortcoming task writes reproducing tests first, then verifies the fix and prevents regression
- [ ] Each task includes targeted lightweight checks, tests, and pre-commit hooks (`prek`)
- [ ] Changes to parsers, formats, numeric bounds, or untrusted input plan property tests, fuzzing, or mutation checks
- [ ] Implementation tasks explicitly adhere to repository coding and documentation guidelines
- [ ] An `/audit-docs` pass over the affected documents precedes the final verification
- [ ] A final task runs the full applicable checks, tests, builds, and lints and fixes any findings or errors
- [ ] No step requires a check that the development host cannot run
