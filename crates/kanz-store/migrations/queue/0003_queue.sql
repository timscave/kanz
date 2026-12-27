-- The changes of this machine that its main server has not saved yet, and those it has
-- (docs/architecture/sync.md).

CREATE TABLE queue (
    -- It is never used again.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The order they are sent in.
    position INTEGER NOT NULL UNIQUE,
    -- What the main server gets as `idempotency_key`.
    key TEXT NOT NULL UNIQUE,
    -- The data format of `operation` and `input`.
    format INTEGER NOT NULL,
    operation TEXT NOT NULL,
    -- The exact input. Nothing once `kanz.db` has the change or nothing was left to do.
    input TEXT,
    -- What the caller sent, to know a retry from another write with the same key.
    request TEXT NOT NULL,
    reason TEXT,
    made_at INTEGER NOT NULL,
    made_on TEXT NOT NULL,
    -- app, api, mcp or cli.
    door TEXT NOT NULL,
    -- The connected app on this machine that asked, for its limits.
    connection_id INTEGER,
    -- The version of `kanz.db` that the budget it was made on came from.
    based_on INTEGER NOT NULL,
    -- What it did here, in its own sentence, and to the balances, as `applications` keeps it.
    did TEXT NOT NULL,
    effect TEXT,
    -- The records it touched here: [["transaction", 512, "replaces"], ["assignment", 14, "2026-12", "adds"]].
    touches TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued', 'sent', 'saved', 'conflict', 'dropped')),
    -- The conflicts that have to be settled before this one can go: [12, 15].
    waits_for TEXT NOT NULL DEFAULT '[]',
    -- The version it has in `kanz.db`. Nothing for one that had nothing left to do.
    version INTEGER,
    -- Why it is a conflict: changed, refused, only_here, unreadable or waits.
    why TEXT,
    -- And the refusal, as every refusal is written.
    problem TEXT,
    -- When it was saved or dropped.
    ended INTEGER
) STRICT;

-- The queue never gets smaller, and few of its rows wait, are a conflict or have no version. Every state
-- that is shown counts them, and every start asks which.
CREATE INDEX queue_waiting ON queue (position) WHERE state IN ('queued', 'sent');
CREATE INDEX queue_conflicts ON queue (position) WHERE state = 'conflict';
CREATE INDEX queue_without_a_version ON queue (position) WHERE version IS NULL;
CREATE INDEX queue_of_a_connection ON queue (connection_id, made_at) WHERE connection_id IS NOT NULL;

-- Every temporary number that was given for a change, and the real one once it is known.
CREATE TABLE numbers (
    temporary INTEGER PRIMARY KEY,
    -- account, group, category, transaction, change or version.
    kind TEXT NOT NULL,
    -- The key of the change that made it, or interest/<loan>/<month>. For a version,
    -- offline/<number>.
    key TEXT NOT NULL,
    -- Its place among the numbers of that kind which the change made.
    place INTEGER NOT NULL,
    -- For a version: the version of `kanz.db` its budget was made from.
    real INTEGER,
    UNIQUE (key, kind, place)
) STRICT;
