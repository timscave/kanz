-- 1 when a version of Kanz set the change aside because it could not read it. A later version that can read it
-- knows it by this. It is 0 again once one can, and once its numbers mean nothing any more.
ALTER TABLE queue ADD COLUMN for_its_format INTEGER NOT NULL DEFAULT 0;
-- 1 when it was `sent` at that moment. This machine sent it, whatever becomes of it here.
ALTER TABLE queue ADD COLUMN was_sent INTEGER NOT NULL DEFAULT 0;
