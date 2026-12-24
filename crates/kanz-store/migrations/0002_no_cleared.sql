-- A transaction counts from the moment it is entered: there is no cleared state, and a reconcile
-- locks nothing. An account keeps the balance it was matched at instead.

DROP INDEX transactions_to_clear;
ALTER TABLE transactions DROP COLUMN cleared;

-- What a reconcile of before matched is not known, so such an account is asked for once more.
ALTER TABLE accounts ADD COLUMN matched INTEGER;

ALTER TABLE balances DROP COLUMN cleared;
ALTER TABLE balances DROP COLUMN uncleared;
ALTER TABLE balances DROP COLUMN to_reconcile;
-- An account that holds nothing has no row. One with transactions had one, for their number.
DELETE FROM balances WHERE working = 0;

-- The log is read into records that have no such field, and undo looks at which records a change
-- touched. What only marked a transaction touched nothing that is left. The change stays in History.
UPDATE application_rows
SET before = json_remove(before, '$.cleared'), after = json_remove(after, '$.cleared')
WHERE entity = 'transaction';
DELETE FROM application_rows WHERE entity = 'transaction' AND before = after;
