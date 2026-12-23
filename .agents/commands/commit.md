---
name: commit
description: Commit completed work in separate, logical units.
---

# Commit work

Inspect the worktree and review the complete diff before committing.
Identify which changes belong to the current task.
Leave unrelated or pre-existing changes untouched.

Before staging, run `rsorder --fix` on the changed Rust files, then `slb --fix` on all changed files,
and review what they change. The prek hooks run them again on commit.

Split independent changes into separate commits.
Keep changes that form one coherent feature or fix together.
Stage only the files or hunks for the logical unit being committed, using explicit paths such as `git add cpp`,
`git add crates`, or `git add plugins`, never `git add -A`, `git add .`, or `git commit -a`.
Verify the staged diff before creating its commit.
Repeat for each remaining unit.

Use the message format and prefix rules in `.agents/rules/commit-messages.md`.
Do not amend existing commits or push changes.
Only a code-factory builder run pushes, with the exact publish command from its task.
Never run destructive git commands, such as `git checkout -- <file>`, `git restore`, `git reset --hard`, or `git clean`.
