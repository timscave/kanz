# The operations

An operation is declared once (D3). The routes, the OpenAPI document, the MCP tools and the commands
are made from the list, so they have the same names, inputs, results and refusals.

| Crate | Holds |
|---|---|
| `kanz-ops` | the operations the budget in memory can answer, as pure functions |
| `kanz-commands` | the registry with all of them, and the ones that read the file or the change log |

## One operation

A definition has a name, a route, a kind (`read`, `write` or `destructive`), a title, a description
and the types of its input and result, whose schemas come from `schemars`.

- A **read** is a function from the input and the budget to an answer.
- A **write** is a function from the input and the budget to a `Plan`: the records it changes, and
  one sentence that says what it did. History, the notice in the app and every other door show that
  sentence.

Neither touches a file or a clock. The page runs the same functions on its own copy of the budget
(D13, `crates/kanz-wasm`), so what it shows before the server answers is what the server will answer.
The schemas are the `schema` feature of `kanz-ops`, which the page leaves out.

`find_transactions`, `list_changes`, `get_change`, `explain`, `undo` and `redo` need the file, and
live in `kanz-commands`.

`find_transactions` looks through the **register**: every transaction in short, in memory, kept at
the version of the budget. Only the ones to show are read from the file. That is what keeps a search
of 30 000 at about a millisecond.

## Names

Accounts, groups, categories and payees are named by their number or by what a person types. Case
and accents do not count. A part of a name is enough when it fits one record. When it fits several,
or none, the refusal has the candidates: nothing is guessed.

## What a write goes through

1. The fields every write takes (`dry_run`, `idempotency_key`, `reason`, `based_on`, `patch`) are
   taken out of its input.
2. A key that was used for the same request answers with the first result. For another request it is
   refused.
3. The write is planned. For a connected app the plan is held against the limits: 5 000.00 moved,
   50 lines, 120 changes an hour. The owner has none.
4. The budget with the plan applied is compared with the budget now. That is the `effect`: Ready to
   assign, each category's Available and each account's balance, before and after.
5. A dry run stops here. Otherwise the store commits it, and its followers get the patch.

Writes run one at a time. Reads run beside them, on a read-only connection and the budget of the
same version.

A refusal is a `Problem`: a code for programs, a message for people, what to do next, and the
candidates or changes it is about.

## By itself

On the first use of a day the budget adds the interest that is due on its loans, a change for each
loan and month. These changes cannot be undone.

## The samples

`sample/budget.json` is the budget of the mocks as 670 operations, each at its day and time.
`sample::seed` runs them. A test holds the result against every figure the mocks show, except those
of [#57](https://github.com/timscave/kanz/issues/57).

`sample::seed_large` makes the budget of the time limits, also by operations and the same every time:
five years, 30 000 transactions, 60 categories in 20 groups, 15 goals and three loans.
`tests/timing.rs` holds every read to 5 ms and every write to 10 ms on it.

## Parity

`docs/parity.json` lists every operation with its route and its kind. A test compares it with the
registry, and each door has a test that compares its own list with it. After adding an operation,
write it again with `KANZ_WRITE=1 cargo test -p kanz-commands --test parity`.
