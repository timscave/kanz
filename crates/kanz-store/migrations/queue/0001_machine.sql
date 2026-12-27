-- What belongs to this machine and never travels with a budget file (docs/architecture/sync.md).

-- One row. A file without it counts as not made.
CREATE TABLE machine (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- The name of this machine: random, 16 hexadecimal digits, made with this file.
    name TEXT NOT NULL,
    -- The identity of the budget here. Nothing while there is none.
    budget TEXT,
    -- Random. Another one each time the history here is replaced by another.
    history TEXT NOT NULL,
    -- The replacement count this machine knows, and the highest one it was told of. When `seen` is
    -- above `replaced`, a main server is no longer the main server.
    replaced INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    -- On a copy, the main server it follows. Both are there or none.
    main_address TEXT,
    main_token TEXT,
    -- The main server this machine took the place of, until that one knows it.
    old_address TEXT,
    old_token TEXT,
    -- On a copy, the last version of `kanz.db` and its stamp. Written before `kanz.db` gets it, so
    -- that it is known when `kanz.db` is lost.
    version INTEGER NOT NULL,
    stamp TEXT,
    -- 1 while `kanz.new.db` still has to take the place of `kanz.db`.
    incoming INTEGER NOT NULL,
    -- When this machine last had everything the main server had.
    synced_at INTEGER,
    -- The next temporary numbers. They only go up.
    next_record INTEGER NOT NULL,
    next_change INTEGER NOT NULL,
    next_version INTEGER NOT NULL,
    CHECK ((main_address IS NULL) = (main_token IS NULL))
) STRICT;

-- These two were in the budget file up to 0.2.0.

-- The apps and machines that may reach the budget here.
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
