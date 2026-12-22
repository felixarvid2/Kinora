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
- [x] WebDAV listings (`crates/kinora-network/src/dav.rs`): robustness tests for the `PROPFIND`
  answer a server sends (a huge body, thousands of entries, deep nesting, entity references,
  missing or odd `href`s, `href`s that point outside the folder asked for, invalid UTF-8). Cap the
  body read and the number of entries, document the caps in `TECHNICAL_DECISIONS.md`, never panic.
  Done: `parse_multistatus` reads at most 8 MiB of an answer (`MAX_BODY`) and keeps at most
  10 001 responses (`MAX_RESPONSES`: 10 000 children plus the folder's own), and `list_at`
  refuses an answer whose body or `Content-Length` is larger with `Unreachable`. An `href` is
  accepted only as an absolute `http(s)` URL or an absolute path; a relative one, another scheme,
  no path, a `.`, `..` or control character segment (also encoded), an empty name and an `href`
  outside the requested folder or several folders down are skipped, and the name comes from the
  path below the folder. Named and character references are resolved and an unknown reference is
  kept; invalid UTF-8 is read lossily. Ten new unit tests (a huge and a more-than-10 001 answer,
  more children than 10 000, 100 000 levels of nesting, entity references, odd `href`s,
  outside-folder `href`s, invalid UTF-8, and an over-size answer with `Content-Length` and
  chunked against a loopback server);
  TD-23 records the rules and the caps.
- [x] DLNA (`crates/kinora-network/src/dlna.rs`): the same for SSDP answers and the DIDL-Lite XML a
  media server returns (huge or truncated XML, thousands of items, missing `res` elements, URLs with
  schemes other than http). Test with canned answers only, no network.
  Done: `parse_xml` reads at most 8 MiB, 50 000 elements, 32 levels of nesting and 32 attributes per
  element, and keeps at most 10 000 entries; past a cap the answer is cut as if truncated, so what
  was read is kept, and it is linear and never panics (invalid UTF-8 is read lossily). Titles keep an
  entity or character reference it cannot resolve (`&bogus;`, `&#0;`); a `size`, `childCount` or
  duration that is negative or too large is ignored instead of overflowing (`9223372036854775807:00:00`
  used to panic the debug build). SSDP answers with bare `\n` line ends are read, and the 2 048-byte
  receive buffer still cuts longer ones. Sixteen new unit tests (a huge listing and description, more
  than 10 000 entries and 50 000 elements, more than 32 attributes, 100 000 levels of nesting,
  truncated XML, missing `res`, `ftp:`/`file:`/`smb:`/`rtsp:`/`javascript:`/`data:` URLs, entities,
  invalid UTF-8, huge and odd discovery answers, bare `\n`, negative and huge durations): the seven
  that target a cap or the bare line feed fail with it removed (checked here), and the six with huge
  input finish within 2 s. TD-24 records the rules and the caps. The minidlna test (`tests/dlna.rs`) is
  unchanged and was not run here (`KINORA_TEST_DLNA` is not set).
- [x] ffprobe output (`crates/kinora-media/src/probe.rs`): table-driven tests with hand-written JSON
  for odd files (no streams, hundreds of streams, missing or negative durations, unknown codecs,
  absurd frame rates such as `0/0`, attached pictures, non-UTF-8 tags). Never panic; cap the
  number of streams kept and say so in a comment.
  Done: `parse` keeps at most 128 streams (`MAX_STREAMS`), 64 tags for the container and each
  stream (`MAX_TAGS`) and 32 side-data blocks (`MAX_SIDE_DATA`), all the first in document
  order, and counts chapters with `IgnoredAny` without keeping them; the fields after a cut list
  are still read. A duration that is negative, `N/A` or too large is ignored; a bitrate,
  width, height, channels, sample rate or bit depth that is negative or zero is ignored, and
  so is a frame rate that is zero, negative or not finite (`0/0`, `1e308/1e-8`). An answer
  that is not UTF-8 is read lossily, a stream without an `index` is skipped instead of
  failing the answer, an unknown codec is kept, and a `video` stream with `attached_pic` is
  an `attachment` (so it no longer supplies the file's width and height). Malformed JSON is
  `ProbeError::Parse` (a parsed deeply nested value is cut by serde_json's recursion limit,
  while a skipped one is walked without recursion); the parser never panics. Fourteen new tests
  in `probe.rs` cover all of it, including 20 000 streams, 100 000 real levels of nesting and
  100 000 chapters within 2 s, and `cover_art_is_not_the_main_video_stream` in `kinora-library`
  runs a parsed answer through the file record. TD-25 records the caps and the rules.
- [x] Provider answers (`crates/kinora-metadata/src/tmdb.rs`, `tvmaze.rs`, `musicbrainz.rs`): tests
  against the existing local API mocks with answers that have missing fields, wrong types, empty
  or huge arrays (10 000 cast members) and very long strings. Matching must not panic, must not
  store more than a documented number of credits or genres, and must leave the item `unmatched`
  (not `failed`) when an answer cannot be read.
  Done: `MAX_CREDITS` (100), `MAX_GENRES` (20), `MAX_CANDIDATES` (100) and `MAX_TEXT` (4 096
  characters, trimmed and cut before copying, HTML stripped for TVmaze summaries) bound what a
  provider answer can store; MusicBrainz's top five genres are chosen without holding the whole
  list. An answer that is not JSON, lacks a result list or a details id is `Parse`, and the
  matcher then leaves the item `unmatched` and un-attempted (`Database::mark_unreadable_answer`,
  a manual match kept), recording the error in the report; an HTTP 500 does the same. Missing or
  mistyped fields inside an entry drop that entry, and an empty list still marks the item
  `failed`. New tests: `hostile_answers_are_capped_and_never_panic` and
  `missing_fields_and_wrong_types_are_read_or_refused` in each provider,
  `long_text_is_cut_at_the_cap` in the crate, the matcher's
  `hostile_answers_do_not_panic_and_are_capped` (exactly the caps stored) and
  `an_answer_that_cannot_be_read_leaves_the_item_unmatched` against the local
  mock, and `match_targets_and_attempts` in `kinora-db`. TD-26 records the caps and the rules.
- [x] Local artwork (`crates/kinora-library/src/artwork.rs`): tests with hostile files beside the
  media (a 2 GB `poster.jpg`, an empty one, a folder named `poster.jpg`, a text file with an image
  name, thousands of `*-poster.jpg` files). Cap the size of an image that is copied and the number
  of files looked at per folder, document both in `TECHNICAL_DECISIONS.md`, never panic.
  Done: an image is used only when it is a regular file of 1 byte to 32 MiB
  (`MAX_ARTWORK_BYTES`) whose first 12 bytes are a JPEG, PNG or WebP header, so an empty
  file, a text file and a folder with an image's name are ignored and the next name looked
  for is used instead; the copy into the cache (`copy_capped`) reads one byte over the cap,
  writes under `.part` and renames only when it fits, so a file that grew after it was listed
  is refused without touching the image stored before. At most 5 000 entries of a folder are
  looked at (`MAX_FILES_PER_FOLDER`). Six new tests cover a 2 GB sparse image, the exact
  size cap and one byte over it, a 5 100-file folder indexed to 5 000, a refused copy with no
  partial file left, and a small image copied whole; each fails with its cap removed. TD-31
  records the rules and the caps.
- [x] Answers from a Kinora server (`crates/kinora-network/src/kinora.rs`, the desktop app as a
  client): tests against a local test server that returns huge lists, missing fields, wrong types,
  very long strings and invalid UTF-8. Cap what is read and kept, keep the error message readable,
  never panic. Do not change how the token or the sign-in works.
  Done: an answer is kept only when it holds at most 500 000 JSON values, no string or object key
  over 1 MiB, and no nesting deeper than 32 (`bounded`, with the depth guard bounding its own
  recursion); a larger one is refused with "the server's answer is too large". A server's error text
  becomes one line of at most 200 characters, and a sign-in answer's account name keeps at most 64
  characters (falling back to the typed name). Twelve tests in `tests/kinora_answers.rs` use a canned
  loopback server: a 500 001-value list, a 1 MiB + 1 byte string, 100 and 100 000 levels of nesting
  and invalid UTF-8 (refused or an error, never a panic), 500 items kept, missing fields and wrong
  types passed through, a health answer that is not Kinora and a login without a token (readable
  errors), the user-name cut, and a 60 000-character error shortened to one line (each of the three
  caps fails its test with the cap removed here). TD-32 records the caps.
- [x] Downloads from a Kinora server (`crates/kinora-db/src/downloads.rs` and the download code in
  `src-tauri`): tests against a local test server that sends a wrong `Content-Length`, a
  `Content-Range` that does not match the request, more bytes than announced, or stops halfway. The
  download is marked failed or paused (never complete), the partial file is kept so it can resume,
  and nothing panics.
  Done: `ServerClient::transfer` reads a `206` answer's `Content-Range` strictly (`content_range`:
  a first byte, a last byte and a total or `*`) and refuses a range that starts at another byte
  than the one asked for, or that is missing or malformed, with `the server sent part of the file
  without saying which part`/`instead of byte N`; `Transfer.expected` names the body's length. The
  download job stops at the announced size and never finishes a copy whose body is longer or
  shorter than its range or does not reach the announced total; the `.part` file keeps what
  arrived. Five tests in `src-tauri/src/downloads.rs` against a canned loopback server (a body cut
  off before its `Content-Length`, a chunked body without its last chunk, a body larger and one
  shorter than its `Content-Range`, and a range starting at byte 0 instead of 1000) show each
  download failed and never done, with its `.part` kept (the truncated one then resumes and
  finishes), and three tests in `crates/kinora-network/tests/kinora_answers.rs` cover the range
  checks. TD-32 records the rules. The real app and a real server were not run here (the existing
  real-server tests passed).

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
- [x] Search: matching that ignores diacritics and case for Swedish and other Latin letters
  (`Amélie` found by `amelie`, `Ålder` by `alder`), with tests, without slowing the 50 000-item
  test down. Document the behaviour in the user guide.
  Done: the letters `unicode61 remove_diacritics 2` keeps as letters of their own (`æ`, `œ`, `ø`,
  `ß`, `þ`, `ð`, `đ`, `ł`, `ħ`, `ı`) are folded to `ae`, `oe`, `o`, `ss`, `th`, `d`, `d`, `l`,
  `h`, `i` in both cases, on both sides of the index: migration `0014_search_folds.sql` adds
  virtual generated columns `search_title`, `search_original_title` and `search_overview` and
  rebuilds `media_items_fts` over them with the same tokenizer, weights and prefix rules, its
  triggers insert and delete the folded text, and `browse::fold` folds each query term in
  `fts_query`. The generated columns add no column data and rewrite no row; the index is rebuilt
  once on upgrade and the query plans are unchanged (`query_plans.rs` still passes). New tests in
  `kinora-db/tests/search.rs`: `finds_titles_without_their_accents_or_case` (14 titles, each found
  without the letters, with them and in upper case, as the only result),
  `folds_every_column_and_keeps_the_index_in_step_on_edit_and_delete` (title, original title and
  overview, an edit and a delete, with FTS5 `integrity-check` clean after each),
  `finds_a_title_with_a_capital_sharp_s` and `a_query_with_a_letter_finds_a_title_without_it`;
  `fold` and `fts_query` unit tests in `lib.rs`. Three of the fold tests fail with the migration
  removed and all four fail with the query fold removed (checked here). The 50 000-item test is
  unchanged and passes (4.6 s, first page 16 ms, last page 59 ms in a debug build here).
- [x] Keyset pagination for library grids (TD-19 "Not done yet"): deep pages continue after the
  last sort key and id instead of using `OFFSET`. Extend `crates/kinora-db/tests/large_library.rs`
  to show that every film is listed exactly once for each sort and that the last page of 50 000 is
  not slower than the first by more than a documented factor. Keep `OFFSET` working for callers
  that still use it.
  Done: `ItemQuery.after_id` starts a page after the last item of the page before it, comparing the
  sort's terms as one row value over `COALESCE` expressions (a missing value is ordered as the
  smallest one, where SQLite already puts `NULL`), so migration `0015` rebuilds the title, year,
  rating and number order indexes over those expressions and `query_plans.rs` shows such a page still
  reads off an index in both directions; `OFFSET` still serves a page asked for by number, and the
  app's library grid now asks with `afterId`. In `large_library.rs`, walking the pages with
  `after_id` lists each of the 50 000 films exactly once for all six sorts (ten pages of 5 000) and
  the last page is at most 5× the first, measured between 206 and 255 ms for both in a debug build
  here; with pages of 200 the first page took 35 ms and `OFFSET` 49 800 took 101 ms. A page that
  continues after an item follows the full order exactly (all six sorts, both directions, with missing
  years, ratings and play times), ignores an offset and is empty after an item that is gone
  (`a_page_after_an_item_continues_in_the_same_order` in `library_model.rs`). The real-app E2E run was
  not run (no display here).
- [x] Search results in pages: global search (`crates/kinora-db/src/search.rs`) returns a page and a
  total count per kind instead of one capped list, and the search page shows "Show more" per kind.
  Tests in `kinora-db` (counts, no duplicates across pages) and a Vitest test with the mock backend.
  Done: `Database::search` takes a `SearchQuery { text, kinds, limit, offset }` and returns
  `SearchResults { items, counts }`: each requested kind's matches from `offset` to `offset + limit`
  (at most 200 a page, at most 100 000 skipped), ordered by `bm25` rank, title and id, with the
  whole match's total per kind computed by a second full-text query. `search_page` is the new Tauri
  command; `search` stays for scripts that only want the list. The search page keeps the first 24 of
  each group and asks for the next page when "Show more" is pressed; when every match is loaded the
  button is gone. `crates/kinora-db/tests/search.rs` adds `pages_each_kind_and_counts_every_match`
  (30 films, 1 show and 3 episodes: the first page holds 10 + 1 + 3, every page reports 30/1/3,
  the pages of each kind list it exactly once, a page past the end is empty with the same counts,
  and an unknown kind or a punctuation-only text has no results); `query_plans.rs` also plans the
  count query and fails if it reads the whole `items` table. New Vitest tests in
  `src/pages/Search.test.tsx`: the mock backend's pages join to the count without duplicates;
  the page shows the full total and loads the rest of a group with "Show more", after which the
  button is gone; and a kind filter lists only that kind. The real-app E2E run was not run (no display
  here), and the protected `e2e/library.mjs` still expects the old "best 24" note.
- [x] Library folders with symbolic links (`crates/kinora-library/src/scan.rs`, which follows links):
  tests on Unix with a link loop, a link to a parent folder, a link to a file outside the library and
  a dangling link. A scan must finish, list each file once and report the skipped links; document
  the behaviour in the user guide. Skip the test on Windows.
  Done: `scan::walk` resolves links itself instead of `walkdir` with `follow_links(true)`. A link is
  followed only when its target canonicalises inside the library folder (others are reported
  `outside the library`), mapped back into the folder's own path form so a link and its target share
  one row, followed once (`loop` on the path that led to it, `already found` otherwise) and
  reported when it cannot be resolved (`dangling`). The walk enters at most 64 folders below the
  library folder (`too deep`) and lists the first 100 skipped paths (`MAX_SKIPPED`) in
  `ScanReport.skipped`; Settings adds "{n} paths skipped" to the summary and shows the paths and
  reasons in "details". Three Unix tests in `crates/kinora-library/tests/scan.rs`: the full link
  tree (two scans under a 30 s timeout, 2 files added once, every reason reported), 65 nested
  folders (`too deep`, nothing added) and 110 dangling links (100 listed). TD-28 and the user guide
  record the rules. The Windows build was not run here.
- [x] Merge, split and move (`crates/kinora-db/src/organise.rs`, tests in
  `crates/kinora-db/tests/organise.rs`): edge cases: merging an item into itself, merging a film
  into a show (refused), both items with locked fields, splitting the last file of an item, moving
  an episode onto a season and number that is taken, and a rescan after each. Each is refused with a
  clear error or has a documented result; nothing is lost.
  Done: merging and moving run in one transaction each, so a refused step changes nothing. Seasons
  merge only with a season of the same number, moving a two-episode file keeps its length, and the
  item that is kept keeps its own title, details, artwork and locked fields. Five new tests in
  `crates/kinora-db/tests/organise.rs`, each followed by a rescan that must change nothing. TD-33.
- [x] Deleting a library (`delete_library` in `crates/kinora-db/src/libraries.rs`): a test that
  it removes the library's items, files, watch state, list entries and artwork rows, and leaves
  other libraries, loose files in playlists and the history of other items alone. Fix what is
  left behind.
  Done: `delete_library` runs in a transaction and also removes every account's resume points for the
  library's files and the people and genres nothing else uses. Watch history stays as a log, with its
  links to the deleted items cleared. `crates/kinora-db/tests/delete_library.rs` compares two
  libraries, a playlist with a loose file and two accounts before and after. TD-33.
- [x] Settings files (`crates/kinora-core/src/settings.rs`): tests that loading settings with
  unknown keys, wrong types or values out of range (volume 1000, speed -1, an empty language)
  keeps every other setting and falls back to the default only for the bad field, and that the
  ranges are enforced in one place.
  Done: `AppSettings::load` reads field by field: a value of the wrong type or out of range takes its
  default and is logged, everything else is kept, unknown keys are ignored. `problems()` in
  `crates/kinora-core/src/settings.rs` is the only place with the ranges and is used for saving too.
  Two tests there and one in `kinora-db`. TD-34.

## Metadata

- [x] Phase 4 acceptance, measured: a fixture of at least 100 correctly named films (title and
  year, including remakes with the same title and different years, and titles with punctuation)
  matched against the local TMDB mock used by the `kinora-metadata` tests; assert an automatic
  match rate of at least 95 % and no wrong match. Record the measured rate in `ROADMAP.md` as
  measured against the mock, not the real service.
  Done: `crates/kinora-metadata/tests/acceptance.rs` reads a 115-film fixture with title, year and
  release name, identifies each name with `kinora_media::identify` exactly as a scan does, and matches
  the library against a local TMDB mock that returns every same-title result (remakes and sequels
  listed first), so the year scoring has to keep them apart. All 115 matched (100 %) with no wrong
  match: every item's stored `tmdb` id is its own film's. The run found that a release name without
  an apostrophe (`Schindlers.List`) did not match a title with one (`Schindler's List`), so
  `normalize` now drops an apostrophe instead of splitting the word, with unit tests. The test is
  local only; the real TMDB service was not run here (no network or key).
- [x] Matching with a provider that answers slowly or with errors: tests that a 429 or 5xx
  answer backs off through the shared rate limiter, that a timeout leaves the item `unmatched`
  (not `failed`) so a later run retries it, and that one bad provider does not stop the others.
  Done: `Http::get_text` retries a 429 or any 5xx answer at most twice, and the wait
  (`Retry-After` seconds clamped to 30, else 2 s) is set on the provider's shared
  `RateLimiter` (`back_off`), so every lookup of that service waits; `acquire` now takes its
  slot under the lock and sleeps outside it. A request that exceeds the 20 s timeout is
  `MetadataError::Timeout` (a refused connection is still `Network`): the item is marked
  `unmatched` and un-attempted by `Database::mark_unreadable_answer` and the run records the
  error and goes on, while an unreachable service or a rejected key still stops it.
  `Http::with_timeout` is for tests. Tests: `back_off_holds_every_lookup_of_that_service`
  (paused clock, waits 5 s), `a_429_or_5xx_answer_is_waited_for_and_retried` (429 with
  `Retry-After: 1`, then 500, then the answer: 3 requests and at least 3 s) and
  `a_timeout_leaves_the_item_unmatched_and_does_not_stop_the_run` (a never-answering TMDB
  and a song MusicBrainz matches in the same run; the film stays `unmatched` and the next
  run tries it again). TD-29 records it. The real services were not run here (no network).
- [x] Title normalisation (`crates/kinora-metadata/src/normalize.rs`): table-driven tests for
  `normalize`, `title_similarity` and `score` (leading articles in English, Swedish, German and
  French, `&` and `and`, Roman numerals and digits such as `Rocky II` and `Rocky 2`, subtitles after
  a colon, punctuation, diacritics). Fix what is wrong without lowering the 115-film acceptance test.
  Done: four table-driven tests, and fixes for what they found: accents written as separate characters
  (as macOS writes file names), `Matrix, The`, number words and Roman numerals, `och`/`et`/`und`,
  superscripts and spaces (`WALL·E` and `WALLE`). Titles with different numbers can no longer match on
  similarity alone. The 115-film test still matches all 115. TD-35.
- [x] TV acceptance, measured: like the film fixture in `crates/kinora-metadata/tests/acceptance.rs`,
  at least 60 correctly named shows (with remakes such as `Battlestar Galactica (1978)` and `(2004)`,
  country versions such as `The Office (US)` and `(UK)`) matched against the local TVmaze mock.
  Assert the rate and no wrong match, and record it in `ROADMAP.md` as measured against the mock.
  Done: 72 shows in `crates/kinora-metadata/tests/fixtures/acceptance/shows.json`; 71 matched (98.6 %)
  with no wrong match, against the local TVmaze mock only. The first run had wrong matches, from
  three bugs that are fixed: shows with one title and different years were merged into one item, the
  country in `The Office (US)` and the part after a dash in `Star Trek - Voyager` were lost, and the
  match ignored the show's country. TD-35 records it, with what it means for a library scanned
  before. The real TVmaze service was not measured.

## Media server

- [x] `docs/SERVER_API.md`: a reference for every route in `kinora-server` (method, path,
  authentication, request and response fields, error codes), written from the router, with a test
  that fails when a route exists in the router but not in the document.
  Done: `docs/SERVER_API.md` lists the 23 method-and-path pairs `router()` registers (with
  sign-in, limits and the answer or error of each) plus the shared error table, `Host` rules and
  the request and response types. `crates/kinora-server/tests/api_docs.rs` tokenises
  `src/lib.rs` (comments, strings and character literals are skipped), reads every
  `.route(path, get(…).post(…))`, reads the document's marked route table and fails in both
  directions: a route missing from the document and a documented route the router no longer has.
  The test fails with the `/api/health` row removed (checked here), and four parser tests cover
  commented-out and string route text, nested calls, a path that is not a string literal and the
  table markers. The doc content was written from the handlers; it is not checked field by field.
- [x] `kinora-server list-libraries` and `list-users`: a `--json` option for scripts, with tests,
  documented in `docs/RASPBERRY_PI.md`.
  Done: `list-users --json` prints the accounts as the API already serialises them (`id`, `name`,
  `isAdmin`, `createdAt`, `hasPassword`), and `list-libraries --json` prints `id`, `name`, `kind`,
  `folders` (the full paths) and `scannable` (false when a folder is on a share), both as one
  indented JSON array; any other command refuses `--json` instead of ignoring it. The text tables
  are unchanged. The new test `the_list_commands_speak_json_for_scripts` in
  `crates/kinora-server/tests/cli.rs` drives the binary (no ffmpeg needed) and reads back an
  empty array, an administrator and the local user, a library with a local folder and one with a
  folder on a share, and the refusal; `docs/RASPBERRY_PI.md` documents the fields and TD-20
  records the test.
- [x] Range requests (`crates/kinora-server`): tests in `tests/api.rs` for direct play of a local
  file and of a file on a share (`tests/shares.rs`): suffix ranges (`bytes=-500`), open ranges,
  a start past the end (416), several ranges, numbers that overflow, and a missing or malformed
  header. Both paths must answer the same way.
  Done: `crates/kinora-server/src/range.rs` reads the header once for both paths. One table of 26
  headers (`tests/ranges/mod.rs`) runs against a local file and against files on a Samba and a WebDAV
  share (run here; CI skips the shares, as before). Before, a share answered a malformed header with
  416 and several ranges with the first one, and left out `Accept-Ranges` in a 416. The rules are in
  `docs/SERVER_API.md` and TD-36.
- [x] Transcoding sessions are cleaned up (`crates/kinora-server`, HLS): tests that a session's
  ffmpeg process stops and its temporary folder is removed when the client stops, after the idle
  timeout and when the server shuts down, and that a client cannot exceed the number of sessions
  per account. Do not change authentication.
  Done: four tests with real ffmpeg processes in `tests/transcode.rs` look at the process and the folder
  after a stop, the idle timeout, a client that hangs up while it waits, five requests at once from
  one account (two start) and a server shutdown. Fixed: the server left its folders behind when it
  stopped, a session whose client hung up ran on until the idle timeout, and a refused session's
  folder was removed while ffmpeg still wrote to it. Authentication is unchanged. TD-36.
- [x] `docs/RASPBERRY_PI.md` in step with the server's command line: a test that every subcommand
  and option `kinora-server --help` lists is documented there (like the route test for
  `docs/SERVER_API.md`), and the missing ones documented.
  Done: a new section, "Every command and option", and `tests/cli_docs.rs`, which runs the binary's
  `--help` and fails when a command or option is only in one of the two.

## Interface

- [x] Every page has exactly one `h1`: a Vitest test that renders each page component with the
  mock backend and checks it, and fixes for pages that have none or more than one (page names are
  what screen readers announce on a page change, see `src/hooks/useRouteFocus.ts`).
  Done: `src/pages/headings.test.tsx` renders each page the router mounts (`App.tsx`) in the states
  it opens in against the in-memory mock (home, search with and without a query and with no match,
  the player idle and playing, each library section with a library and with none, an item and a
  person found and not found, the collection and playlist list and detail, the network list, a
  sourced folder, a folder that cannot be opened, a DLNA folder, a Kinora server added and not
  there, downloads, plugins and every settings tab), waits for the mock's answers, asserts exactly
  one `h1` named as expected, then lets a short settle pass and checks again. No page needed a fix:
  every page already draws exactly one. Not vacuous, checked here and restored: removing `h1` from
  `PageHeader` fails 11 of the 14 cases, adding a second `<h1>` to Downloads fails its case and
  dropping `page` from the player's empty state fails its case. TD-18 records the test.
- [x] Dates and durations in the interface: unit tests for `src/lib/format.ts` in both languages
  (English and Swedish) for edge cases (0 s, over 24 h, negative or NaN input, far-future dates),
  and fixes for what they find.
  Done: `src/lib/format.test.ts` now covers `formatTime` and `relativeTime` in English and Swedish
  (16 cases): 0 s, every unit and the second before its boundary, hours past 24, negative, NaN,
  infinite and far-future input, and that the clock is read in seconds. The only fix they needed
  was in `relativeTime`: a non-finite timestamp or clock printed "Infinity years ago", and it now
  says "just now" for a value that is not a number, as it already did for NaN and for a clock that
  is ahead. TD-17 records the rules.
- [x] Watch history export (`src-tauri/src/commands/app.rs`): unit tests for the CSV (titles with
  commas, quotes, newlines and leading `=`, `+`, `-` or `@`, which spreadsheets run as formulas and
  must be written so they are not) and for the JSON (a round trip through `serde_json`). Fix what
  the tests find and note the CSV rules in the user guide.
  Done: the CSV is RFC 4180 (CRLF, every title and location quoted, `"` doubled) and a value a
  spreadsheet would run as a formula gets a leading apostrophe — a leading `=`, `+`, `-` or `@`,
  one after spaces, and a leading tab or line break, which the earlier check missed (`" =1+1"` was
  written as a formula). `history_json` is the JSON export, tested by a round trip through
  `serde_json`. New tests: `csv_keeps_commas_quotes_and_line_breaks_in_their_field` (7 titles,
  every row 7 fields) and `a_value_a_spreadsheet_would_run_is_written_as_text` (9 dangerous
  values in the title and the location, 5 harmless ones unchanged), read back with a small RFC
  4180 reader, and `history_json_reads_back_with_serde_json`. TD-30 and the user guide record the
  columns and the rules. The file chooser was not run here (no display).
- [x] Settings page and user guide in step: a Vitest test that lists the tabs of
  `src/pages/Settings.tsx` and fails when `docs/USER_GUIDE.md` has no section for one of them; add
  the missing sections.
  Done: the guide has a "Settings" section with one part per tab, and `src/docs.test.ts` compares them
  with `SETTINGS_TABS`, in both languages.
- [x] Keyboard shortcuts: a Vitest test that the list shown under Settings → Shortcuts and the keys
  the app actually handles are the same set (read both from their source, not from a copy), and fixes
  for any difference.
  Done: `src/hooks/usePlayerShortcuts.test.tsx` reads the list from the page and presses every key, with
  and without Ctrl, in the running app. Search (`/`, Ctrl+K) was handled but not listed; it is now in
  the same table as the rest. Also fixed: the arrow keys on the seek bar seeked twice, and `[` and `]`
  typed with AltGr (Swedish and German keyboards) are read as such when Windows reports AltGr as
  Ctrl+Alt (unit test; not tried on Windows).
- [x] Smart list rules: tests that the backend refuses invalid rules (unknown fields, a year range
  that is reversed or absurdly wide, an empty rule set, a limit above the cap) with a clear message
  in both languages, and that the editor in the interface shows it.
  Done: the backend refuses unknown rules, no rule at all, a reversed or absurd year range and a limit
  above 1000 (`check_rules` in `crates/kinora-db/src/lists.rs`), and the dialog shows why in the
  interface's language. Tests in `crates/kinora-db/tests/lists.rs` and
  `src/components/Lists.test.tsx`; the second reads the messages from the Rust source, so a new one
  without a translation fails. TD-38.
- [x] Playlist export (`crates/kinora-core/src/m3u.rs`): tests that titles and paths with newlines,
  commas, `#` at the start and non-ASCII characters are written so that importing the file again
  gives the same entries; fix what the round trip shows is lost.
  Done: names with line breaks, surrounding spaces or a leading `#` are written so that they read back
  the same, and titles become one line. Files on network shares were lost on import; an address is now
  accepted when it is a file in the library (others are still refused). Four tests in
  `crates/kinora-core/src/m3u.rs` and one in `crates/kinora-db/tests/lists.rs`. TD-37.
- [x] Empty pages: a Vitest test with the mock backend returning nothing that each page (libraries,
  collections, playlists, search, downloads, history, people) shows an empty state that says what to
  do, in both languages, instead of a blank area. Add the missing ones.
  Done: `src/pages/empty.test.tsx` opens 27 empty pages in both languages and fails for a new address
  without a case. Added: a person without titles, a show, season, album or artist without contents,
  and what to do in an empty network folder, server or server library.
- [x] Errors on pages: a Vitest test where the mock backend fails each page's first command, and
  the page shows a readable message and a way to try again instead of a blank page or an uncaught
  error. Fix the pages that do not.
  Done: `src/pages/errors.test.tsx` fails 29 loads in both languages and checks the message, that trying
  again works and that the page still has one heading; a new address without a case fails. Most pages
  showed an empty list or nothing when loading failed, and the network folder's "Try again" did
  nothing. They now share `useLoad` and `ErrorState`. TD-39.

## Playback

- [x] Queue (`crates/kinora-playback/src/queue.rs`, no libmpv needed): a test that runs long random
  sequences of operations (replace, insert next, add, remove, reorder, jump, skip forward and back,
  end of file, shuffle, every repeat mode) with a fixed seed and checks after each step that the
  current index is valid or empty, no entry is lost or duplicated, and shuffle keeps the current
  entry. Fix what it finds.
  Done: `long_random_sequences_never_lose_or_double_an_entry` runs 200 sequences of 300 steps with a
  fixed seed against a simple model of the queue. It found no bug.

## Documentation

- [x] The user guide in Swedish: `docs/USER_GUIDE.sv.md`, translated from `docs/USER_GUIDE.md`
  with the interface's Swedish words (from `src/i18n/sv.ts`) for every button and menu, a link to
  it at the top of the English guide, and a test that both guides have the same headings in the same
  order, so they stay in step.
  Done: `docs/USER_GUIDE.sv.md`, linked from the English guide and the README. `src/docs.test.ts` checks
  that both have the same headings, lists, tables, pictures and commands, and that the Swedish one
  uses the interface's own words for buttons and menus.
