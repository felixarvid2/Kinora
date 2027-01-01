-- Existing copies are always manual.
ALTER TABLE downloads ADD COLUMN travel INTEGER NOT NULL DEFAULT 0 CHECK (travel IN (0,1));
