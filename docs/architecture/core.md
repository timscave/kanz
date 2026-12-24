# Core

`crates/kanz-core`: the budget rules. It has no I/O, no clock and no database, so every rule is tested
with plain values, and the same code runs in the server and, compiled to WebAssembly, in the page
(D13).

## Money, dates and formats

- **`Money`** (D6) is an `i64` of milliunits. The operators panic on overflow in every build: a wrong
  amount must never pass silently. What a person or an agent enters is kept within `Money::LIMIT` (a
  thousand billion units), which leaves room for millions of such amounts in one sum.
- **`Date` and `Month`** are plain calendar values from 1900 to 2999, written `2026-12-15` and
  `2026-12` in the API. `Month::day(31)` gives the last day of a shorter month.
- **`Format`** writes amounts and dates for a person: a narrow no-break space (U+202F) for thousands,
  a real minus sign (U+2212), two decimals, no currency. Four number formats and four date formats,
  each named by its example, which is also its value in the API and in Settings.
- **`read_amount`** reads what a person types, a sum included (`120+35.50`, `3x12.5`), and rounds it
  to a hundredth. It works with exact fractions. Either decimal mark works in every format, since
  keyboards differ. A mark followed by exactly three digits separates thousands only when the chosen
  format uses it for that: with `1 234.56` chosen, `1.234` is 1.23.

Property tests: an amount written in any format reads back the same, a sum is the sum of its parts,
no text makes the reader panic, dates agree with a count of days.

## A month

`budget.rs`, decisions D7 to D9.

```
Available        = carried + Assigned + Activity          (spending is negative)
carried          = Available of the month before, or zero when it was below zero
Ready to assign  = left from before - overspent in the month before
                   + income - Assigned - held for later
```

- **`CategoryMonth`** is one category in one month, **`MonthFlow`** what a month adds to the whole
  budget. The store keeps a row of each. A row says all that the months after it need, so a read of a
  month takes the rows of that month and the flows of the budget's months, never its transactions.
- **Held for later.** Money assigned in January leaves less to assign in December, unless January's
  own income pays for it. That is what keeps an old month from looking overdrawn because of what
  later months assigned out of later income.
- **`work_out`** builds every month from the lines and the assignments alone. It is the slow way and
  the truth: `kanz check` compares the kept rows with it, and so do the store's tests.
- **`Identity`** is the balance identity (D8). A transaction that needs a category is a term of its
  own, since it has left the account and no category yet.

Property tests: the identity holds for every generated budget and at every month, moving money
between categories changes no total, a month follows from the one before it alone.

## Targets

`target.rs`, decision D14.

| Kind | This month asks for |
|---|---|
| `Monthly` | the amount, whatever is left from before |
| `Refill` | the amount less what was carried in |
| `ByDate` | (amount less what was carried in) / the months left, this one included |
| `PayOff` | (what was owed when the month began, less what was carried in) / the months left |

- The result is rounded up to a whole unit, and is never more than what is left.
- It is worked out when it is asked for and never stored, so a month that got less makes the later
  ones larger by itself, and one that got more makes them smaller.
- It counts from the start of the month. Assigning, or paying a loan, does not change what the month
  asks for, only what is **more needed**.
- A yearly goal starts again in the month after it is due. A date that has passed asks for all of it.
- The figures shown while a goal is being changed are the status of the changed target: there is no
  second way to work them out.
- `at_this_pace` is the month it ends if later months get what this one got.
- `fund` shares Ready to assign over the targets in order, and stops when it runs out. A category
  below zero is not funded: it is covered first.

## Loans

`loan.rs`. Amounts owed are positive here.

- Interest is `owed * rate / 12`, to the nearest hundredth, added on the first of the month. Payments
  come after it.
- `Schedule::new` walks the payments to the last one, which is only as large as what is left. It
  gives the month it ends, the interest still to pay and the balance after each payment, which is
  the dotted line of the loan's curve.
- **What if I paid more** is a second schedule, and `saves` compares the two.
- When this month's payment is still to be made, its interest is on the account already
  (`interest_added`), so it is not counted twice.
- A payment that does not cover the interest, or that would take more than a hundred years, is
  reported and not looped over.
- `Budget::unfit` tells when changes would leave more paid on a loan than was owed, or money in an
  account that is closed. No write, undo or redo may do either.
- A loan without interest is a schedule at a rate of zero, or a `PayOff` target when it has a date.
  Money lent to someone needs no maths: it is what was lent less what came back.

## Reports and the strip

`report.rs`.

- `parts` cuts a month: groups that hold at least a twentieth of it get a part, biggest first and six
  at most, and the rest share one. The strip, the stacked columns and their legends all use it.
- A `Window` is the months of a report. Averages are over its **full** months: not the one that is
  still running, and none before the budget began. They do not change when another month is chosen.
- `spending` turns activity into amounts spent. Money that came back takes from them, so a month can
  be below zero.

## Records, changes and the budget in memory

`records.rs`, `state.rs`, decisions D9, D12 and D13.

- A **record** is something a person changes: an account, a category, a target, an assignment, a
  transaction. Everything else is worked out.
- A **`Change`** is one record before and after. Without a before it is new, without an after it is
  gone. Its inverse swaps the two. The log keeps these, the patches carry them, and undo is made of
  them.
- **`Budget`** holds every record but the transactions, and the totals worked out from all of them:
  category months, months, account months, balances. It keeps the few transactions that still need a
  category.
- `Budget::apply` takes changes, all or none. It refuses one that does not fit (a record that moved, a
  category that is not there, lines that do not add up), carries each category forward from its
  first month touched, and proves the balance identity in every month that changed.
- Only months in which something happened have a row. The others follow from the one before.
- The server and the page run this same code. A page that applied the same patches has the same
  figures.
