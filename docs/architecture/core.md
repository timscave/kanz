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
