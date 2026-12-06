-- Smaller copies: the height the server transcodes to (NULL for the
-- original file), and progress as a share of the running time for them,
-- whose final size is not known in advance.
ALTER TABLE downloads ADD COLUMN max_height INTEGER;
ALTER TABLE downloads ADD COLUMN progress REAL;
