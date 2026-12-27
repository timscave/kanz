-- For a change that was here while the history of the budget was replaced: the numbers of the rows whose changes
-- went out of the budget then, and that were in front of whoever made this one. From the first to the last of
-- each run of them, such as [[20, 27], [3, 3]]. Some have a higher number here than this one, although they are
-- older: only the budget file had them. Nothing for none.
ALTER TABLE queue ADD COLUMN knew TEXT;
