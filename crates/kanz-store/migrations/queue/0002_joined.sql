-- Random. Another one each time this machine becomes a copy, also of the same main server, and nothing
-- on a machine that is none. What a main server said is written only while this is what it was when it
-- was asked.
ALTER TABLE machine ADD COLUMN joined TEXT;

UPDATE machine SET joined = lower(hex(randomblob(16))) WHERE main_address IS NOT NULL;
