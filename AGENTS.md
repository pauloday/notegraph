# AGENTS.md — notegraph

## Read first

Before doing any work in this repository, read these files in this order:

1. `docs/PROMPT.md` — the original project prompt, verbatim. It is the source of truth for product intent.
2. `docs/DESIGN.md` — the living design document: goals, architecture, data model, UI behavior.
3. `docs/TECH_OPTIONS.md` — the evaluated technology options and the chosen stack.

If any of these files conflict with a task you are given, the task wins, but update the docs in the same change.

## How to work

- **Branches**: never commit directly to `main`. Create a short-lived branch per change (e.g. `vibe/<slug>` or `feat/<slug>`) and open a pull request against `main`.
- **Issues and PRs**: document every change via a pull request. If the change implements or fixes a tracked issue, reference it in the PR body (e.g. `Closes #12`). Create an issue first for any non-trivial piece of work so intent and discussion live in one place.
- **Tests**: every change that adds or alters behavior must include tests. Run the full test suite before opening or updating a PR, and include the commands run in the PR description.
- **Code style**: write idiomatic, readable code in the language of the surrounding code. Prefer clarity over cleverness, small focused functions over long ones, and descriptive names. Keep the core library free of any UI dependencies.
- **Commits**: small, focused commits with clear messages. Do not mix unrelated changes.
- **Memory budget**: this project's defining constraint is minimal RAM and disk usage. Do not add dependencies that pull in GPU stacks, web engines, or heavyweight frameworks. The one exception is the opt-in `gpu_rendering` setting (off by default; see "GPU rendering" in `docs/DESIGN.md`), whose GL libraries must stay loaded at runtime only when it is on. If a dependency is needed, justify its footprint in the PR description.
