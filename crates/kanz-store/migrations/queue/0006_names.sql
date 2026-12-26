-- The names of the two machines whose addresses are in `machine`, as each said it in hello. An address can
-- belong to another machine later. Nothing where that is not known.
ALTER TABLE machine ADD COLUMN main_name TEXT;
ALTER TABLE machine ADD COLUMN old_name TEXT;

-- The highest replacement count of the budget here that another machine told this one, 0 for none. Unlike
-- `seen`, a backup that is restored here does not raise it.
ALTER TABLE machine ADD COLUMN heard INTEGER NOT NULL DEFAULT 0;

UPDATE machine SET heard = seen WHERE main_address IS NOT NULL OR seen > replaced;
