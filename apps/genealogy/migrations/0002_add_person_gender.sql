-- Gender as GEDCOM SEX codes: M (male), F (female), U (unknown). Existing people become Unknown.
ALTER TABLE person ADD COLUMN gender TEXT NOT NULL DEFAULT 'U' CHECK (gender IN ('M','F','U'));
