-- What another machine needs to know about this file (docs/architecture/sync.md). What belongs to
-- the machine is in `queue.db` by now: the connected apps and the admin log were moved there before
-- this runs, and no budget file has them again.

DROP TABLE connections;
DROP TABLE admin_log;

CREATE TABLE budget (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- Random, made once. A copy of the file keeps it.
    identity TEXT NOT NULL,
    -- How many times the main server was replaced. A file that is brought to another machine brings
    -- its count.
    replaced INTEGER NOT NULL
) STRICT;

INSERT INTO budget VALUES (1, lower(hex(randomblob(16))), 0);

-- Random, given when the main server saves it. Two files with the same one at a version have the
-- same history up to there. The empty text only lets the column be added: `kanz check` finds one.
ALTER TABLE applications ADD COLUMN stamp TEXT NOT NULL DEFAULT '';
-- When the person made it, and the day it was then, where it was made. `at` is the moment it was
-- saved. `made_at` is only there when another device said it. Nothing in both for what the budget does
-- itself, and for what is older than this.
ALTER TABLE applications ADD COLUMN made_at INTEGER;
ALTER TABLE applications ADD COLUMN made_on TEXT;
-- What was asked, as JSON, and the data format of it. Nothing for the same two.
ALTER TABLE applications ADD COLUMN input TEXT;
ALTER TABLE applications ADD COLUMN format INTEGER;

-- Not random here: two files of one budget that are migrated apart still agree.
UPDATE applications SET stamp = version || '-' || at;
