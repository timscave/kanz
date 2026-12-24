# The functional reference

The prototype that came before Kanz was built. **Its features, wording and rules carry over. Its look
does not**: that is in [`../design/`](../design/DESIGN.md). Open `index.html` in a browser to use it.

| File | What |
|---|---|
| `index.html` | the whole prototype, running |
| `doc.js` | the specification: decisions, crates, operations, data model, requirements, glossary, command line, guardrails, consistency rules |
| `view.js` | every screen, in code |
| `flows.js` | the lifecycles of a change, a transaction, a reconcile, a goal, a loan and a connection |
| `body.html`, `app.css` | the page around them |

## What has changed since

| The reference says | Now |
|---|---|
| A responsive web app, installable on a phone | A desktop app with one layout, from about 1100 px wide |
| Passkeys, a recovery code, OAuth for a public `/mcp` | A token per launch on the same machine, and long-lived tokens for another one later. The rest waits for a browser or phone client. |
| Adding offline, changes "waiting to send" | Not built. The change model can carry it: writes have idempotency keys and versions. |
| The command line opens the database, MCP is a second door | The HTTP API is the only way to the budget. Only the admin commands that work with no server open the file, under the server's lock. |
| Transactions are cleared, then reconciled and locked; an account has a cleared, an uncleared and a working balance | A transaction counts from the moment it is entered, and an account has one balance. Reconcile compares it with the real one and locks nothing. |
| A transaction has a payee, which is a record, and a memo | It has one title, which is any text. Titles used before are suggested, with their usual category. |

The Connected app and Sign-in machines in `flows.js` are there for the same later clients: only
revoking a connection applies now.
