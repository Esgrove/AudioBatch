---
name: create-github-issue
description: >-
  Draft or file an implementation-ready GitHub issue for a code-factory repository,
  resolving open questions and design alternatives before filing, with repository evidence,
  acceptance checks, and an ordered implementation and verification plan.
  Use when asked to create, file, open, or write up a GitHub issue, ticket, epic, or sub-issue.
argument-hint: "[change to file] [draft-only] [queue]"
---

# Create a GitHub issue
Plan and file an implementation-ready GitHub issue in `Esgrove/AudioBatch`.
Use `gh` with an explicit repository target so issues are never filed against the wrong remote.
This skill plans and files the work.
It does not implement the change, open a pull request, or start the dispatcher.

Arguments: $ARGUMENTS
Treat the text after the command as the requested work and filing instructions.
An explicit request to file, open, or create an issue (including invoking `/create-github-issue`)
authorizes filing it only after all open questions, scope boundaries,
and design alternatives are resolved with the user.
For `draft-only`, a preview, or a request only to draft or write up a ticket,
return the title and Markdown body without writing to GitHub.
Drafts can be prepared offline.
Note any duplicate or base-branch checks that could not be verified.
Queueing is a separate opt-in.

## 1. Confirm the target, evidence, and scope

- Read the root `AGENTS.md`, the `AGENTS.md` of every project the change touches, and `.factory.local.toml`,
  which is untracked and exists only in the main checkout.
- Before filing, run:

  ```sh
  gh repo view Esgrove/AudioBatch --json nameWithOwner,defaultBranchRef,hasIssuesEnabled,isArchived
  ```

  Confirm it resolves to `Esgrove/AudioBatch`, has issues enabled, and is not archived.
  If any check fails, return the draft and report the blocker instead of writing to a different repository.
- Inspect the affected implementation, public entry points, related tests, docs, and examples.
  Identify the module or package that owns the behavior and follow it through relevant callers and sibling paths.
  Look for matching issues and pull requests, including recently closed work,
  with `gh issue list` and `gh pr list` using `--repo Esgrove/AudioBatch --state all --search '<specific terms>'`.
  If an issue already covers the work, link it instead of filing a duplicate.
  Do not edit an existing issue unless asked.
- Identify the intended base branch and distinguish what is on it from local-only changes or open pull requests.
  If the plan depends on unpublished work, name the prerequisite instead of treating it as available.
  For a defect, record the triggering inputs, observed versus expected result,
  and relevant version or commit when known.
  Distinguish a confirmed reproduction from a report or hypothesis.
  Link durable evidence without publishing tokens, private data, or unredacted local logs.
- Keep one agreed outcome per issue and one independently mergeable outcome per sub-issue.
  Include regression fixes and necessary companion updates in the same scope.
  Ask before opening extra prerequisite issues or splitting work unless the user already requested it.
  Use a tracking parent for an approved split, giving it the goal, boundaries, and child order
  rather than a duplicate implementation plan.

### AudioBatch scope

- A feature or a shared behavior covers both the C++ and the Rust application in one issue, unless the user names one.
  State the shared expectation, such as a fixture, `tests/cli_integration.py`, or `tests/gui_controls.json`,
  and never plan implementation-specific expected values or wider tolerances.
- ImageControl and MS Control in `plugins/` are separate from the applications and get their own issues.
- Support only macOS and Windows.
  Add `factory-platform:macos` or `factory-platform:windows` only
  when the changed code or its acceptance cannot be built or tested on the other one.
  Do not add a label only for an additional audit that runs on one platform, such as Miri or RealtimeSanitizer,
  since CI covers both.
- When the applications differ and the better behavior is a matter of preference, ask the user before filing.
- Do not queue work that needs a push to the JUCE fork or another pinned fork first,
  a physical audio device, an installed plugin, or visual judgment of the GUI.
  File it unqueued and say which part the user must do.

## 2. Resolve all questions and alternatives before filing

An issue must be fully ready for implementation when it is created,
with nothing left for a builder to clarify or guess.
Handle all questions, ambiguities, and design alternatives with the user before calling `gh issue create`.

- After inspecting the codebase, identify every open question, ambiguity, edge case, or viable alternative
  that affects behavior, scope, public contracts, compatibility, failure handling, acceptance, or issue splitting.
- Present the viable alternatives and their trade-offs, state a clear recommendation grounded in the codebase,
  and ask the user to choose or confirm before creating the issue.
- Group related questions into one concise round when possible rather than asking them one at a time.
  Wait for the user's answers before filing.
  Do not create a partial issue, leave `TBD` items, or defer open decisions to the builder.
- If the request and repository context already settle every decision
  and only incidental implementation details remain, proceed without asking unnecessary questions.
- Apply the same clarification step for `draft-only` requests when open decisions would change the draft.
  Ask first, or if a preliminary draft is explicitly requested, call out the open decisions
  and your recommendation instead of hiding assumptions.
- Record the confirmed decisions in the issue body, including brief rationale or rejected alternatives
  when that prevents a fresh builder from revisiting settled choices.
- A known prerequisite with a defined contract can be filed with a native GitHub dependency,
  but not queued while blocked.

## 3. Write an issue a fresh builder can pick up

Use a short imperative title describing the outcome, with no trailing period.
Start it with the area prefix from `.agents/rules/commit-messages.md`, such as `rust:`, `cpp:`, or `image-control:`,
and leave the prefix out when the change covers both applications.

Use this body for each implementable issue.
Replace all placeholders and drop optional sections that add no information.

```markdown
## Context
Describe the problem, who or what it affects, and why it matters in two or three sentences.
For a defect, include the smallest reproduction, observed and expected results, and the source of the evidence.

## Scope and constraints
- In scope: one deliverable, including required companion changes.
- Out of scope: nearby work or supported behavior that must not change.
- Relevant code: file paths and symbols that own the behavior and exercise the public path.
- Dependencies: related issue or PR links, blocking prerequisites, or required inputs if any.
- Public contract: CLI, API, config, persisted state, or compatibility impact if applicable.

## Acceptance
- [ ] Given a specific setup or input, a named public operation produces the expected observable result.
- [ ] A supported sibling or failure case remains correct, with the expected observable result named.

## Implementation plan
1. For a defect, add a regression test through the public interface that fails before the fix for the right reason.
2. Make the agreed behavioral change in the owning module and update affected callers or formats.
3. Update the companion tests, examples, schema, or docs that the contract requires.

## Verification and delivery
- Run the exact scoped test or command for each acceptance item and state what passing looks like.
- Run the scoped checks of each touched project, such as `cargo xtask test --scope cpp` and `cargo xtask test --scope rust`.
- Name the CI workflows that prove the rest, such as the driven GUI tier or Windows on the pull request,
  or parity and the audits, which run only after the merge to `main`.
- Mark checks that run on only one platform as required only on that host, and otherwise left to CI.
- Note any logical commit boundaries or PR conventions required by the repository.
```

- Keep acceptance about observable outcomes, not edits.
  Keep the ordered plan separate.
  Each mandatory outcome must map to an implementation step and a check the reviewer can repeat.
- Name real paths, symbols, fixtures, flags, inputs, and expected outputs based on the checkout.
  Give enough detail to reproduce or implement the work without chat history.
  Capture all agreed design decisions, chosen alternatives, and hard constraints explicitly,
  leaving no open questions for the builder while leaving incidental implementation choices to them.
- Trace cross-module contracts such as config formats, schemas, API types, CLI docs, and test fakes.
  State any breaking behavior and what users must change.
- Include targeted test and lint commands from the scripts of each touched project,
  using isolated local fixtures rather than live external services.
- Prefer acceptance that can be proved before merge.
  No verifier role is configured and nothing is served, so never plan acceptance for after the merge.
  Checks left to CI are additional verification, not acceptance items.

Before filing, read the title and body as a standalone handoff.
Confirm that every question and design alternative has been resolved with the user
so the issue is ready for implementation with nothing left to clarify.
Do not leave placeholders, open questions, unchosen alternatives, unverified code references,
or acceptance that could pass while the reported defect remains.

## 4. File and verify
- Check existing labels with `gh label list --repo Esgrove/AudioBatch`.
  When present, use `bug` for defects, `enhancement` for new or changed capabilities,
  and `documentation` for docs-only work.
  Leave other tasks unlabeled unless a relevant label is agreed.
  Use an issue type only if the repository supports it.
  Set an assignee, milestone, or project only when requested and verified.
  Do not create labels, types, milestones, or projects as part of filing.
- Pass the Markdown through `--body-file` using a temporary file outside the checkout,
  or `--body-file -` to read from stdin.
  Create a tracking parent first when needed and link children with `--parent`.
  Use `--blocked-by` for real prerequisites and link them in the body.
  A sub-issue relationship alone is not a dependency.
  Check `gh issue create --help` for the flags supported by the installed CLI.
  Report any relationship you cannot verify.
  Leave the ready label off the initial create command.

```sh
gh issue create --repo Esgrove/AudioBatch --title "$title" --body-file "$body_file"
gh issue view "$issue_url" --repo Esgrove/AudioBatch --json url,state,title,body,labels,parent,blockedBy
```

Read back the created issue and verify its content and requested metadata or relationships
before queueing or reporting success.
If a create call partially fails, check for the issue before retrying so you do not file a duplicate.

## 5. Queue only when explicitly requested

- The ready label (`factory-ready` by default) can trigger a builder on the next dispatcher tick.
  Filing an implementation-ready issue does not grant permission to add that label.
- Verify the effective repository, base branch, and config paths with `code-factory validate`.
  Confirm it targets `Esgrove/AudioBatch` and that the plan applies to its base branch.
  Resolve `labels.ready` and `priorities` from the factory config, local overrides, and defaults.
  Verify the labels exist on GitHub and apply a priority only if the user specified one from the configured `priorities`.
  If queue metadata cannot be verified, leave the issue unqueued and report why.
- Add the ready label last with `gh issue edit "$issue_url" --repo Esgrove/AudioBatch --add-label "$ready_label"`
  only to an open implementation issue with verified metadata,
  reproducible acceptance, and no unresolved decisions or open blockers.
  Do not queue a tracking parent or alter other factory lifecycle labels.
  Verify the label after applying it.

## 6. Report

Return the issue number and URL, its scope, and whether it was queued or left unqueued.
For a split, list the parent and each child in dependency order.
Report any incomplete creation, linking, or queueing separately from confirmed results.
When waiting on user input, present the open questions, viable alternatives with trade-offs,
and your recommendation without filing yet.
For `draft-only` or blocked issues not filed, provide the draft title and full body and explain why they were not filed.
