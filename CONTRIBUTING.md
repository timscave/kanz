# Contributing

Kanz is built mostly by agents, coordinated by an orchestrator, and reviewed by its maintainer.
[`AGENTS.md`](AGENTS.md) is the workflow; this file holds the definitions it uses.

## Definition of Ready

An issue is ready (`status: ready`) when someone who never saw the conversation can pick it up and
know when they are done. It has: why; the scope; what is out of scope; acceptance criteria including
tests; one or more `area:` labels; exactly one `size:` and one `agent:`; no open design question; and
its blockers recorded as GitHub issue relationships. An issue whose blockers are open is
`status: blocked` until they close.

## Agent tier

Every ready issue carries one `agent:` label. One model does all the work here, so the label says how
much review the result needs.

| Tier | When |
|---|---|
| `agent: light` | Mechanical, in one place, with a pattern to copy. |
| `agent: standard` | A normal feature or fix inside one or two layers. |
| `agent: deep` | The rules, the store, the registry, anything where a wrong number could pass a weak test. |

## Branches

`develop` is the default; `main` is released code only; `release/X.Y.Z` is cut from `develop`;
`hotfix/X.Y.Z` from `main`. Pull requests into `develop` are squash-merged through the merge queue;
the title becomes the commit, so it is a Conventional Commit.
