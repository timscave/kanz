-- What a person has to choose about, and what waits for that (docs/architecture/sync.md).

-- The place in the queue of whoever made this change, or kept it last. What this machine had in its
-- budget at that place was in front of them.
ALTER TABLE queue ADD COLUMN seen INTEGER NOT NULL DEFAULT 0;
-- The last place that was given while this change was still in the budget here, once it was taken out of
-- it. When it comes into it again, it gets a new place.
ALTER TABLE queue ADD COLUMN until INTEGER;
-- The conflicts that a person dropped it with: [12]. One that was dropped by itself has its own number.
ALTER TABLE queue ADD COLUMN dropped_with TEXT NOT NULL DEFAULT '[]';

-- Whoever made a change that is here already had in front of them what was before it. Nobody noted when
-- one was set aside, so it counts as gone since the next one was made.
UPDATE queue SET seen = position;
UPDATE queue SET until = position WHERE version IS NULL AND state IN ('conflict', 'dropped');

CREATE INDEX queue_depending ON queue (position) WHERE waits_for <> '[]';

-- For the number of a new group or category that counts as the one of somebody else: the version of
-- `kanz.db` that it stands for that one since.
ALTER TABLE numbers ADD COLUMN since INTEGER;
