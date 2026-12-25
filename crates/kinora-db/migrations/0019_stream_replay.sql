-- Keep the source identity and its playback position in the same checkpoint.
-- Removing a resume point also removes the associated source.
ALTER TABLE playback_positions ADD COLUMN stream_replay TEXT;
