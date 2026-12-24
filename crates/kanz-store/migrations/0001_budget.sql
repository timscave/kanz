-- Amounts are whole milliunits, months are '2026-12' and dates '2026-12-15', so that both sort.
-- References are checked when a transaction commits: a change may write its rows in any order.

CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    currency TEXT NOT NULL,
    numbers TEXT NOT NULL,
    dates TEXT NOT NULL,
    week_starts TEXT NOT NULL,
    began TEXT NOT NULL
) STRICT;

CREATE TABLE accounts (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    on_budget INTEGER NOT NULL,
    position INTEGER NOT NULL,
    closed INTEGER NOT NULL,
    reconciled TEXT
) STRICT;

CREATE TABLE category_groups (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    colour TEXT NOT NULL,
    position INTEGER NOT NULL,
    hidden INTEGER NOT NULL
) STRICT;

CREATE TABLE categories (
    id INTEGER PRIMARY KEY,
    group_id INTEGER NOT NULL REFERENCES category_groups DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    hidden INTEGER NOT NULL,
    pinned INTEGER,
    note TEXT NOT NULL
) STRICT;

CREATE TABLE payees (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    hidden INTEGER NOT NULL
) STRICT;

CREATE TABLE loans (
    account_id INTEGER PRIMARY KEY REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    original INTEGER NOT NULL,
    rate INTEGER NOT NULL,
    payment INTEGER NOT NULL,
    payment_day INTEGER,
    category_id INTEGER REFERENCES categories DEFERRABLE INITIALLY DEFERRED,
    who TEXT NOT NULL,
    interest_through TEXT
) STRICT;

CREATE TABLE targets (
    category_id INTEGER PRIMARY KEY REFERENCES categories DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    amount INTEGER NOT NULL,
    by_month TEXT,
    yearly INTEGER NOT NULL,
    loan_id INTEGER REFERENCES loans DEFERRABLE INITIALLY DEFERRED,
    paused INTEGER NOT NULL,
    since TEXT NOT NULL
) STRICT;

CREATE TABLE assignments (
    category_id INTEGER NOT NULL REFERENCES categories DEFERRABLE INITIALLY DEFERRED,
    month TEXT NOT NULL,
    amount INTEGER NOT NULL,
    PRIMARY KEY (category_id, month)
) STRICT, WITHOUT ROWID;

CREATE TABLE notes (
    month TEXT PRIMARY KEY,
    text TEXT NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE transactions (
    id INTEGER PRIMARY KEY,
    date TEXT NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    payee_id INTEGER REFERENCES payees DEFERRABLE INITIALLY DEFERRED,
    memo TEXT NOT NULL,
    amount INTEGER NOT NULL,
    cleared TEXT NOT NULL,
    kind TEXT NOT NULL,
    transfer_id INTEGER REFERENCES transactions DEFERRABLE INITIALLY DEFERRED,
    transfer_account_id INTEGER REFERENCES accounts DEFERRABLE INITIALLY DEFERRED,
    deleted TEXT,
    -- The memos, folded for search. NULL when there is none.
    search TEXT
) STRICT;

CREATE INDEX transactions_by_date ON transactions (date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_by_account ON transactions (account_id, date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_by_payee ON transactions (payee_id, date, id) WHERE deleted IS NULL;
CREATE INDEX transactions_by_memo ON transactions (search, id) WHERE search IS NOT NULL;
CREATE INDEX transactions_to_clear ON transactions (account_id, cleared, date, id)
    WHERE deleted IS NULL AND cleared <> 'reconciled';
CREATE INDEX transactions_deleted ON transactions (deleted, id) WHERE deleted IS NOT NULL;
CREATE INDEX transactions_by_transfer ON transactions (transfer_id) WHERE transfer_id IS NOT NULL;
CREATE INDEX transactions_by_transfer_account ON transactions (transfer_account_id)
    WHERE transfer_account_id IS NOT NULL;

CREATE TABLE transaction_lines (
    transaction_id INTEGER NOT NULL REFERENCES transactions DEFERRABLE INITIALLY DEFERRED,
    position INTEGER NOT NULL,
    -- A category, 0 for Ready to assign, NULL when it still needs one.
    category_id INTEGER,
    amount INTEGER NOT NULL,
    memo TEXT NOT NULL,
    -- The transaction's date, or NULL when it is deleted.
    date TEXT,
    PRIMARY KEY (transaction_id, position)
) STRICT, WITHOUT ROWID;

CREATE INDEX lines_by_category ON transaction_lines (category_id, date, transaction_id);

-- Kept totals. They say nothing the records do not: `kanz check` works them out again.

CREATE TABLE category_months (
    category_id INTEGER NOT NULL,
    month TEXT NOT NULL,
    carried INTEGER NOT NULL,
    assigned INTEGER NOT NULL,
    activity INTEGER NOT NULL,
    available INTEGER NOT NULL,
    PRIMARY KEY (category_id, month)
) STRICT, WITHOUT ROWID;

CREATE TABLE months (
    month TEXT PRIMARY KEY,
    income INTEGER NOT NULL,
    assigned INTEGER NOT NULL,
    activity INTEGER NOT NULL,
    overspent INTEGER NOT NULL,
    uncategorised INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE account_months (
    account_id INTEGER NOT NULL,
    month TEXT NOT NULL,
    money_in INTEGER NOT NULL,
    money_out INTEGER NOT NULL,
    PRIMARY KEY (account_id, month)
) STRICT, WITHOUT ROWID;

CREATE TABLE balances (
    account_id INTEGER PRIMARY KEY,
    working INTEGER NOT NULL,
    cleared INTEGER NOT NULL,
    uncleared INTEGER NOT NULL,
    to_reconcile INTEGER NOT NULL
) STRICT;

-- The change log.

CREATE TABLE changes (
    id INTEGER PRIMARY KEY,
    -- Seconds since 1970.
    at INTEGER NOT NULL,
    operation TEXT NOT NULL,
    -- What a person can filter History by: transactions, budget or accounts.
    area TEXT NOT NULL,
    -- What it did, in the words of its result.
    did TEXT NOT NULL,
    reason TEXT,
    -- Made by the budget itself, such as interest.
    automatic INTEGER NOT NULL,
    -- Which way it came: app, api, mcp, cli.
    door TEXT NOT NULL,
    connection_id INTEGER,
    -- What it did and why, folded for search.
    search TEXT NOT NULL,
    applied INTEGER NOT NULL,
    -- The version of its latest application.
    version INTEGER NOT NULL
) STRICT;

CREATE INDEX changes_by_area ON changes (area, id);

-- Each time a change was applied, undone or redone. It takes the next version.
CREATE TABLE applications (
    version INTEGER PRIMARY KEY,
    change_id INTEGER NOT NULL REFERENCES changes,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    connection_id INTEGER,
    -- The record it made or changed, and what it did to the balances, as JSON.
    record_id INTEGER,
    effect TEXT,
    -- Of a write that may be sent again, and what it asked.
    idempotency_key TEXT,
    request TEXT
) STRICT;

CREATE INDEX applications_by_change ON applications (change_id, version);
CREATE INDEX applications_by_connection ON applications (connection_id, at)
    WHERE connection_id IS NOT NULL;
CREATE UNIQUE INDEX applications_by_key ON applications (idempotency_key)
    WHERE idempotency_key IS NOT NULL;

-- What an application did to each record, as JSON, before and after.
CREATE TABLE application_rows (
    version INTEGER NOT NULL REFERENCES applications,
    position INTEGER NOT NULL,
    entity TEXT NOT NULL,
    record_id INTEGER NOT NULL,
    before TEXT,
    after TEXT,
    PRIMARY KEY (version, position)
) STRICT, WITHOUT ROWID;

CREATE INDEX application_rows_by_record ON application_rows (entity, record_id, version);

-- Outside the change log: the apps that may reach the budget.
CREATE TABLE connections (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    token_hash TEXT UNIQUE,
    created INTEGER NOT NULL,
    last_used INTEGER,
    revoked INTEGER
) STRICT;

CREATE TABLE admin_log (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    did TEXT NOT NULL
) STRICT;
