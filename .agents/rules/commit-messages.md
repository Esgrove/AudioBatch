---
description: Commit message format and prefix conventions
trigger: model_decision
alwaysApply: false
---

# Commit messages

- Start with the project or area prefix, followed by a colon and a concise imperative summary.
  Examples include `cpp:`, `rust:`, `image-control:`, `build:`, `ci:`, `docs:`, `tests:`, and `fixtures:`.
- Use `cargo update` as the whole message for a plain Rust dependency refresh commit,
  and `uv lock --upgrade` for a plain Python one.
- Choose the most specific applicable area. Omit a prefix when none of the established areas fits naturally.
- Never use `feat:` or `chore:`, and never use scoped forms such as `feat(area):` or `refactor(area):`.
- Write the body in the semantic line break style used by the project prose.
- Keep each commit focused on one logical unit of work.
