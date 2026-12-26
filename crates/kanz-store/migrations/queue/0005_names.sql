-- The names of the two machines whose addresses are in `machine`, as each said it in hello. An address can
-- belong to another machine later. Nothing where that is not known.
ALTER TABLE machine ADD COLUMN main_name TEXT;
ALTER TABLE machine ADD COLUMN old_name TEXT;
