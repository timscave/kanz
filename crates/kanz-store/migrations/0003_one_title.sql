-- A transaction has one title, in the person's words. It takes the place of the payee, which was a
-- record of its own, and of the memo. The parts of a split keep their note.

-- Each payee as it was last called, those that are gone since too.
CREATE TEMP TABLE called AS
SELECT record_id AS id, json_extract(coalesce(after, before), '$.name') AS name, max(version)
FROM application_rows WHERE entity = 'payee' GROUP BY record_id;
CREATE INDEX temp.called_by_id ON called (id);

-- Every transaction, as it is and as the log has it on each side of a change. They get the same
-- title, so that the log still adds up to the records and undo gives the titles back. A memo that
-- adds nothing to the name goes, and the rest are on one line.
CREATE TEMP TABLE titled AS
SELECT side, row, position, json_remove(json_set(record, '$.title', trim(CASE
        WHEN name IS NULL THEN memo
        WHEN memo = '' OR memo = name THEN name
        ELSE name || ': ' || memo
    END)), '$.payee', '$.memo') AS record
FROM (
    SELECT side, row, position, record, record ->> '$.payee' AS payee,
        trim(replace(replace(record ->> '$.memo', char(13), ''), char(10), ' ')) AS memo
    FROM (
        SELECT 'now' AS side, id AS row, 0 AS position,
            json_object('payee', payee_id, 'memo', memo) AS record FROM transactions
        UNION ALL
        SELECT 'before', version, position, before FROM application_rows
        WHERE entity = 'transaction' AND before IS NOT NULL
        UNION ALL
        SELECT 'after', version, position, after FROM application_rows
        WHERE entity = 'transaction' AND after IS NOT NULL
    )
) LEFT JOIN called ON called.id = payee;
CREATE INDEX temp.titled_by_row ON titled (side, row, position);

DROP INDEX transactions_by_payee;
ALTER TABLE transactions DROP COLUMN payee_id;
ALTER TABLE transactions RENAME COLUMN memo TO title;
UPDATE transactions SET title = titled.record ->> '$.title' FROM titled
WHERE side = 'now' AND row = id;

UPDATE application_rows SET before = titled.record FROM titled
WHERE side = 'before' AND row = version AND titled.position = application_rows.position;
UPDATE application_rows SET after = titled.record FROM titled
WHERE side = 'after' AND row = version AND titled.position = application_rows.position;

-- What only added, named, hid or joined payees touched nothing that is left. It stays in History.
UPDATE applications SET record_id = NULL WHERE record_id IN (SELECT id FROM called);
DELETE FROM application_rows WHERE entity = 'payee';
DELETE FROM application_rows WHERE entity = 'transaction' AND before = after;

DROP TABLE payees;
DROP TABLE temp.titled;
DROP TABLE temp.called;
