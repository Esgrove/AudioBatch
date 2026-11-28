---
description: Commenting conventions for the C++ sources, the test plugin, and the documentation next to them
trigger: glob
globs: cpp/**, test-plugin/**, image-control-plugin/**
paths:
  - "cpp/**"
  - "test-plugin/**"
  - "image-control-plugin/**"
alwaysApply: false
---

# Commenting conventions

## Comment formatting

Comments in code and files that a change touches, and the documentation related to them, may be reformatted.
Follow the semantic line break rules in `cpp/AGENTS.md`, or in `image-control-plugin/AGENTS.md` for the plugin.
The Rust port has the same rules in `rust/AGENTS.md`.
Leave comments in files the change does not touch as they are, unless asked to reformat them.

- Avoid dashes and semicolons in prose. Use commas and periods to separate ideas.
- Quote literal user input values, for example "y", "yes", "n", and "no".
- Avoid trailing end-of-line comments. Put a comment on its own line above the code.
- Avoid banner comments. Use a doc comment or a focused file to explain a group of related items.

## Comments describe the current state, not change history

Comments, including doc, block, and line comments and those in CMake and YAML files,
must document what the code currently does and why.
Do not narrate the change that introduced the code,
the previous state of the PR, or what something "used to" do.

Avoid phrases like:

- "Before this PR / change / refactor..."
- "Previously..." / "Formerly..." / "Earlier..."
- "Used to..." / "No longer..." / "Now both/have/holds..."
- "As of the X split / migration / refactor..."
- "This PR / commit / branch..."

A reader of the merged file should be able to understand the comment
without any knowledge of the diff that produced it.

Code that migrates saved settings or caches stays for good:
its comments describe what the migration does and why each step exists, not the change that introduced it.

## Item documentation

- Start every source and header file with a file-level comment describing its concern and main contents.
- Document every public type, function, and constant, including non-obvious behavior, invariants, and side effects.
  Give functions a docstring unless the name and signature say everything.
- Put documentation on the definition, not on a forward declaration,
  following the placement rules in `.agents/rules/code-organization.md`.

## Data member docstrings

When one or more data members of a struct have a `///` docstring, give every data member one.
This applies to options and result structs in particular.

## Enum value docstrings

Document either every enumerator in an enum or none of them, rather than documenting just one value.
For self-explanatory enumerator names, prefer no individual docstrings.
Put shared context and any needed clarification in the enum's top-level docstring instead.

## Shell function doc comments

Put a brief doc comment immediately above every shell function.
Explain its purpose and any non-obvious inputs or side effects.
