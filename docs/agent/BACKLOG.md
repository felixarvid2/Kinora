# Agent backlog

The DeepSeek agent ([README](README.md)) takes the first unchecked task that is not marked
`(claimed: claude)`, does it with tests, and ticks it off with a `Done:` line. Reorder, add or
remove tasks freely; new tasks go at the end of their section. Each task should fit in one run
(about 1500 changed lines at most) and be checkable in CI, without hardware, a display, a keychain
or the real internet.

## Robustness of parsers (untrusted input)

- [x] NFO parser (`crates/kinora-media/src/nfo.rs`): robustness tests with hostile input (a 50 MB
  file, deeply nested elements, thousands of repeated tags, entity references, invalid UTF-8,
  truncated XML). Reading must be capped (size and element count, documented in a comment and in
  `TECHNICAL_DECISIONS.md`), never panic, and stay linear in the input size. Cap where `kinora-library`
  reads the file too.
  Done: `parse` reads at most 4 MB, 20 000 elements, 32 levels of nesting and 64 KiB per value, and
  keeps at most 32 ids, 100 genres and 1 000 credits; `kinora-library` reads no more than 4 MB of a
  file and ignores larger ones. Seven tests feed 50 MB, a million nesting levels, thousands of
  repeated tags, entity references, invalid UTF-8 and truncated XML (each fails without its cap).
- [x] M3U/M3U8 import (`crates/kinora-core/src/m3u.rs`): the same kind of robustness tests (huge
  files, very long lines, NUL bytes, `#EXTINF` without an entry, relative paths that climb out with
  `..`, URLs with unusual schemes). Decide and document what is accepted; never panic; cap the
  number of entries and say so in the import result.
  Done: `m3u::parse` now returns `M3uParse { entries, skipped, truncated }`. It reads at most 8 MiB of a
  file (`read_capped`), keeps 10 000 entries, skips (not cuts) lines over 4 096 bytes, refuses
  NUL/control characters, relative paths that climb out of the playlist's folder with `..`, `file://`
  URLs naming a host, and every URL scheme but http(s), rtsp, rtmp(s) and mms(h) (so `edl://`,
  `lavf://`, `fd://`, `ftp://` are out). Absolute paths are kept. `import_playlist` returns the
  playlist plus `skipped` and `truncated`, and the Playlists page says when lines were left out.
  Thirteen new unit tests cover huge and linear-time input, long lines and titles, NUL bytes, invalid UTF-8,
  lone `\r` line endings, orphan `#EXTINF`, odd durations, `..`, schemes and the file cap.
- [x] File-name identification (`crates/kinora-media/src/identify.rs`): table-driven tests for hard
  names (years in titles such as `2001 A Space Odyssey (1968)`, `S01E01E02` multi-episode files,
  `1x02`, absolute anime numbering, release-group tags, Unicode titles, names without an extension,
  very long names). Fix what the tests show is wrong, and add a bounded-time test for a name of
  100 000 characters.
  Done: the last `(year)` in the path is the film's year and a year inside a title stays in it
  (`2001 A Space Odyssey (1968)` is the 1968 film, `1917.2019.1080p.mkv` the 2019 one), and a number
  at the end of a title stays in it (`Blade Runner 2049`, `Fahrenheit 451`); a title that
  is only a year (`1917`, `2012`) is a title whose year comes from the folder
  (`2012 (2009)/2012.mkv` is the 2009 film) or stays unknown (`2012.mkv`); a name whose only title is
  the extension or the folder is read from its file name. An episode's year comes from its folders and
  a trailing `(year)` is dropped from the show folder (`1923 (2022)/1923.S01E01E02.mkv` is the 2022
  show `1923`). The name hunch reads is capped at 4 096 characters (`PATH_MAX`). New tests:
  `hard_movie_names` (17 names), `hard_episode_names` (9), `a_name_that_is_not_utf8_is_read_lossily`
  and `a_very_long_name_is_capped`, where a 2 MB name must identify in under 2 s (it took 59 s with
  the cap removed here).
- [x] Subtitle discovery (`crates/kinora-media/src/subtitles.rs`): tests for language and forced or
  SDH tags in sidecar names (`film.sv.srt`, `film.en.forced.srt`, `film.en.sdh.srt`, `film.swe.srt`,
  upper-case extensions), and a cap on how many sidecars are considered for one video.
  Done: `find_for` looks at at most 1 000 subtitle files for one video (`MAX_SIDECARS`) and lists at
  most 32 (`MAX_SUBTITLES`), the first in path order of those looked at; up to 1 000 subtitle files
  the folder listing's order does not matter. The naming rules are unchanged (name compared without case,
  a two- or three-letter part is the language and the first one wins, `forced`/`foreign`, `sdh`/`cc`/
  `hi`/`default`, other parts ignored, the lowercase extension is the format). New tests next to the
  existing `matches_by_name_language_and_forced_flag`: `hard_sidecar_names` (22 rows),
  `only_sidecars_of_that_video_are_found`, `at_most_max_sidecars_are_read`,
  `at_most_max_subtitles_are_listed`, `a_name_that_is_not_utf8_is_read_lossily` (Unix) and
  `a_path_without_a_name_finds_nothing`. TD-22 records the accepted names and the limits.

## Database and large libraries

- [x] Query plans: tests in `kinora-db` that run `EXPLAIN QUERY PLAN` on the library grid queries
  (`list_items` and `count_items` for each sort and filter, and `search`) against a database with
  a few thousand items, and fail when one scans the whole `items` table where an index could be
  used. Add the missing indexes as a new schema version and update `DATABASE_SCHEMA.md`.
  Done: `src/query_plans.rs` builds 5 100 items over three libraries and runs the plan of the
  queries behind `page_ids_query`, `count_query` and `search_ids_query`, extracted from
  `list_items`, `count_items` and `search`: every grid kind, sort, direction and filter, the
  movies view's two kinds, "All libraries" and the home rows must not read the whole table
  (SCAN with no index), and a single library's grid must read its page off an index without
  sorting (LastPlayed and filtered grids excepted). Migration 0013 adds the date added, rating
  and number (expression) order indexes, and a sort's tie-breakers now follow its direction so
  one index serves both ways. The test fails with 0013 removed and with the old mixed order.
- [ ] Search: matching that ignores diacritics and case for Swedish and other Latin letters
  (`Amélie` found by `amelie`, `Ålder` by `alder`), with tests, without slowing the 50 000-item
  test down. Document the behaviour in the user guide.

## Metadata

- [ ] Phase 4 acceptance, measured: a fixture of at least 100 correctly named films (title and
  year, including remakes with the same title and different years, and titles with punctuation)
  matched against the local TMDB mock used by the `kinora-metadata` tests; assert an automatic
  match rate of at least 95 % and no wrong match. Record the measured rate in `ROADMAP.md` as
  measured against the mock, not the real service.
- [ ] Matching with a provider that answers slowly or with errors: tests that a 429 or 5xx
  answer backs off through the shared rate limiter, that a timeout leaves the item `unmatched`
  (not `failed`) so a later run retries it, and that one bad provider does not stop the others.

## Media server

- [ ] `docs/SERVER_API.md`: a reference for every route in `kinora-server` (method, path,
  authentication, request and response fields, error codes), written from the router, with a test
  that fails when a route exists in the router but not in the document.
- [ ] `kinora-server list-libraries` and `list-users`: a `--json` option for scripts, with tests,
  documented in `docs/RASPBERRY_PI.md`.

## Interface

- [ ] Every page has exactly one `h1`: a Vitest test that renders each page component with the
  mock backend and checks it, and fixes for pages that have none or more than one (page names are
  what screen readers announce on a page change, see `src/hooks/useRouteFocus.ts`).
- [ ] Dates and durations in the interface: unit tests for `src/lib/format.ts` in both languages
  (English and Swedish) for edge cases (0 s, over 24 h, negative or NaN input, far-future dates),
  and fixes for what they find.
