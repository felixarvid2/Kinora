# Test fixtures

- `tvmaze-*.json` and `mb-*.json` are real responses recorded from the TVmaze
  API (data CC BY-SA, tvmaze.com) and the MusicBrainz API (data CC0) in
  December 2026.
- `caa-*.json` is a real Cover Art Archive listing (recorded December 2026).
- `tmdb-*.json` are **hand-written** to follow TMDB's documented v3 response
  schema (no API key was available when they were written). The ids and
  values are illustrative. Replace them with recorded responses when a key
  is available; the parsers only read documented fields.
- `poster.jpg` is a tiny generated JPEG used as downloaded artwork.
