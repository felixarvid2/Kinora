-- The largest picture height to stream from a Kinora server; the server
-- transcodes down to it. NULL plays the original file.
ALTER TABLE remote_servers ADD COLUMN stream_max_height INTEGER;
