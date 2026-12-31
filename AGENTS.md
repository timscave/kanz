# AGENTS.md

**Read [`INTENT.md`](INTENT.md) first.** It says why Kanz exists, in a few promises to the person who
uses it. Whatever you add keeps at least one of them and breaks none. If something that is already here
keeps none, open an issue that says so and leave it in place: the owner decides when it goes.

Instructions for every agent working on Kanz, and the short version of
[`CONTRIBUTING.md`](CONTRIBUTING.md). Read [`CLAUDE.md`](CLAUDE.md) and
[`docs/plan.md`](docs/plan.md) before your first change, then the architecture file for your area
(`docs/architecture/<area>.md`, once it exists).

- Tracker (every issue, its state and what it waits on, kept by the orchestrator):
  https://claude.ai/artifact/99yb7Q4eaxZWvD6S69Guxw (private to the owner)
- First release: **0.1.0**, the packaged desktop app for Linux. It opens on the budget with no login.

## Before you write any code

1. **Work only on the issue you were given.** Every issue it is blocked by is closed. If a blocker
   is still open, stop and say so.
2. **Say you are on it:** `gh issue edit <n> --add-label "status: in-progress" --remove-label "status: ready"`,
   and a comment with your machine and model.
3. **Read the issue's acceptance criteria.** They are the definition of done. Out of scope means out
   of scope.

## Which model works on which issue

Claude Opus 5.6 (`claude-opus-5-6`), for every issue. The `agent:` label says how closely the result
is reviewed: `light` a quick read, `standard` a full read of the diff, `deep` a read of the diff
against the rules it implements, with the tests questioned too.

## Branches and pull requests

- `develop` is the default branch and where every pull request goes. `main` holds released code.
- Branch from `develop`: `feat/<issue>-<slug>`, `fix/<issue>-<slug>`, `docs/<issue>-<slug>`,
  `chore/<issue>-<slug>`, `test/<issue>-<slug>`, `ci/<issue>-<slug>`.
- Commits and the **pull request title** are Conventional Commits. Scopes are the `area:` labels:
  `core`, `store`, `commands`, `api`, `mcp`, `cli`, `ui`, `desktop`, `design`, `ci`.
- The body says `Closes #<issue>`. One issue, one concern, one pull request.
- **No attribution.** No `Co-Authored-By` naming an AI, no "Generated with" line, in commits, pull
  requests, issues or comments.
- **Land through the merge queue:** `gh pr merge <n> --auto --squash`. Never `--admin`. If the queue
  drops it, read why on the pull request, fix, push, add it again. If it conflicts with `develop`,
  merge `develop` in first.

## Before you push

- Run `scripts/checks.sh`: format, lint, types, tests, parity.
- Add tests for what you changed. A property test (proptest in Rust, fast-check in TypeScript) where
  there is an invariant, a state-machine test where there is a lifecycle, and for a bug the test
  that fails without the fix.
- Update `docs/architecture/<area>.md` when you change what it describes.

## The repository is public

- Never commit a secret.
- Names, categories and amounts in code, tests, fixtures, pictures, issues and pull requests come
  from the invented sample budget (`docs/design/sample.json`) or are made up. Never from anyone's
  real budget. Never an email address, a machine's name or a home directory.

## Words

Everything a person reads (the interface, errors, documents, issues) is in plain words. One word per
thing: the table is in [`docs/plan.md`](docs/plan.md#words). No dashes used as punctuation, no sales
language, no "not X but Y".

## When you find something else

If you hit a problem outside your issue, **file it, do not fix it in passing**: Why, Scope, Out of
scope, Acceptance criteria, the labels, the milestone, and what it blocks
(`gh api -X POST repos/timscave/kanz/issues/<blocked>/dependencies/blocked_by -F issue_id=<database id of the blocker>`).
A question the mocks do not answer: decide in the spirit of the design, write the decision in an
issue labelled `area: design`, and go on. Name every issue you filed in your final report.

## Your final report

End with one block: the issue, the pull request's URL, its head SHA, the state of the checks and of
the merge queue, the issues you filed, and what the next issue needs to know.
