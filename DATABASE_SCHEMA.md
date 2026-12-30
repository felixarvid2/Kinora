# Database schema

Kinora keeps everything it knows in one SQLite file, `library.db`, in the data folder. The schema is created by `crates/kinora-db/migrations/0001_initial.sql`, which is embedded in the binary and applied at start-up. This document explains the design. The SQL file is the authoritative definition.

## Conventions

- **Timestamps** are Unix epoch seconds (`INTEGER`, UTC). **Durations** are milliseconds.
- **Booleans** are `INTEGER` 0/1.
- **JSON columns** (`settings.value`, `probe_json`, `locked_fields`, `filter_json`, `rules_json`, `manifest`, `granted_permissions`) carry `CHECK (json_valid(...))`.
- **Enumerations** are `TEXT` with a `CHECK (... IN (...))` constraint, so invalid values are rejected by the database and not only by the application.
- **Foreign keys** are enforced (`PRAGMA foreign_keys = ON` on every connection). Deleting a library cascades to its folders, files and items. Deleting a file unlinks it from history and resume points (`SET NULL`) instead of erasing them.
- **Per-user data** is keyed by `user_id` from the start. A local user with `id = 1` is created by the migration, so adding accounts for the media server will not need a data migration.
- **Paths** are stored canonicalised and absolute. The artwork columns are the exception: they store paths relative to the data folder (see below).

## Entity overview

```
libraries ─┬─< library_folders ─< media_files ─┬─< media_streams
           │                                   ├─< external_subtitles
           │                                   └─< media_item_files >─┐
           └─< media_items (parent_id tree) ────────────────────────────┘
                   ├─< external_ids, item_aliases  ├─< artwork
                   ├─< item_genres >─ genres ├─< credits >─ people
                   ├─< collection_items >─ collections
                   ├─< playlist_entries >─ playlists
                   └─< user_item_data >─ users ─< playback_positions
                                                ─< watch_history
settings · metadata_cache · network_sources · plugins · media_items_fts
```

## Files and items are separate

The central design choice is to keep **what is on disk** (`media_files`) apart from **what it is** (`media_items`):

- A file can be renamed, moved, re-encoded or temporarily missing without losing the item's watch state, edits or artwork.
- One movie can have several files (versions: 1080p and 4K), and one file can hold several episodes (`S01E01E02`). The many-to-many table `media_item_files` models both.
- Rescans touch only `media_files`. A file is placed in the item tree only when it is first seen, so manual corrections are never undone by a scan.

## Tables

### Users and settings

| Table | Purpose |
| --- | --- |
| `users` | Accounts. `password_hash` is NULL for the local user (who therefore cannot sign in to the media server); media server accounts have an Argon2id PHC string. `is_admin` gates account management on the server. The desktop app reads and writes per-user state as the local user; the server uses `Database::for_user` with the signed-in account. |
| `sessions` | Media server sign-ins (migration 0006): the SHA-256 hash of the token (never the token), the account, an optional client name, creation, last use (updated at most once a minute) and expiry. Deleting a user deletes their sessions; changing a password deletes them too. |
| `remote_servers` | Kinora servers the desktop app is signed in to (migration 0007): a name, the address (`http(s)://host[:port]`, unique), the account's user name and the name of the keychain entry that holds the sign-in token, and the streaming quality (`stream_max_height`, migration 0010; `NULL` plays the original file). The token itself is never in the database. |
| `downloads` | Offline copies of server items (migration 0008): server (deleted with it), item id, title, subtitle, kind, the copied poster and file path (relative to the data folder), total and received bytes, status (`queued`, `downloading`, `paused`, `done`, `failed`), the last error, when it was added and finished, and for a smaller copy its height and progress (0..1; migration 0009). One copy per server item. Catalogue downloads belong to a user and have a unique stream location per user, a source kind, filename and optional permanent link. Temporary links stay in memory. |
| `settings` | Key/value pairs, each value a JSON document. Application settings use one key per section (`app.interface`, `app.playback`, `app.library`, `app.metadata`, `app.subtitles`), so a corrupt or outdated section falls back to its defaults without affecting the others. Plugins will store their settings under their own keys. |

### Libraries and files

| Table | Purpose |
| --- | --- |
| `libraries` | `kind` (`movies`, `tv`, `anime`, `music`, `home_videos`, `other`) decides which extensions are indexed and how files are identified. `position` orders the libraries in the UI. |
| `library_folders` | Folders (absolute paths, or `smb://` or `http(s)://` addresses inside a saved network location) belonging to a library. Files in a network folder are stored by address (`media_files.path`). `last_scanned_at` is shown in Settings. `UNIQUE (library_id, path)` |
| `media_files` | One row per indexed file. `size_bytes` and `modified_at` drive incremental scans: a file is re-probed only when either changes. `width`/`height` of the main video stream are denormalised for resolution filters. `probe_json` keeps the full ffprobe result for later use without re-probing. `missing_since` is set when a scan no longer finds the file and cleared when it reappears. Missing files keep their items and watch state. |
| `media_streams` | Video, audio, subtitle and attachment streams of a file, with codec, language, resolution, HDR format, channel layout and default/forced flags. Replaced as a whole when a file is re-probed. At most 128 streams per file (the first in file order, [TD-25](TECHNICAL_DECISIONS.md#td-25-ffprobe-answers)). |
| `external_subtitles` | Sidecar subtitle files found next to a media file, with the language and forced flag parsed from the file name. A file keeps at most 32 (the first in path order, from the first 1 000 subtitle files looked at). |

### Items and metadata

| Table | Purpose |
| --- | --- |
| `media_items` | Everything that can be browsed: `movie`, `show`, `season`, `episode`, `artist`, `album`, `track`, `video`. Hierarchies use `parent_id` (episode → season → show; track → album → artist), and a delete cascades down the tree. Numbers (`season_number`, `episode_number`, `episode_number_end`, `track_number`, `disc_number`) give the natural order. `sort_title` strips leading articles ("The", "A", "An") so that *The Cartographer* sorts under C. |
| `media_items.match_status` | `unmatched` (named from the file only), `matched` (from a provider), `manual` (the user picked the match with "Fix match"; automatic runs leave it alone) or `failed` (a provider answered and nothing matched). An answer that cannot be read leaves the item `unmatched`, so the next run tries it again. |
| `media_items.match_attempted_at` | When matching last ran for the item (migration 0002), so an item that found no match is not looked up again on every scan. "Match unmatched items" in Settings and "Refresh metadata" still retry. |
| `item_aliases` | Names an item was known by before a provider or the user renamed it (migration 0002). Scans compare new files with these too, so a show renamed by TVmaze keeps collecting its episodes instead of growing a duplicate. |
| `media_items.locked_fields` | A JSON array of the fields the user edited, e.g. `["title","year"]`. Metadata refreshes must skip these fields, so a manual correction is never overwritten. Fields taken from an NFO file are locked the same way. |
| `media_items.nfo_signature` | `mtime-size` of the NFO file last applied to the item (migration 0004). A scan re-applies the NFO only when this changes, so an edit made in the app afterwards stays until the NFO itself is edited. |
| `media_item_files` | Many-to-many link between items and files (see above). Playback picks the present file with the highest resolution. |
| `external_ids` | Provider ids (`tmdb`, `tvmaze`, `imdb`, `musicbrainz`, …), one per provider per item, indexed for reverse lookup. |
| `genres`, `item_genres` | Case-insensitive unique genre names. Music genres currently come from file tags. A provider answer adds at most 20 genres to one item ([TD-26](TECHNICAL_DECISIONS.md#td-26-provider-answers)). |
| `people`, `credits` | Cast and crew. `credits.role` is `actor`, `director`, `writer`, `producer`, `composer`, `creator` or `artist`, and `position` gives the billing order. Filled from TMDB credits, at most 100 for one item ([TD-26](TECHNICAL_DECISIONS.md#td-26-provider-answers)); shown on item pages. |
| `artwork` | Candidate images per item and kind (`poster`, `backdrop`, `thumb`, `logo`, `banner`, `cover`). `source` is the provider name, `local` (an image next to the media, copied into `cache/artwork/local`; `remote_url` then holds `file://<path>#<mtime>-<size>` so it is copied again only when it changes), `user` or `generated`. Downloads never replace `local` or `user` images. `is_selected` marks the image in use; a partial unique index allows at most one selected image per item and kind. `local_path` is relative to the **data folder** (e.g. `cache/thumbnails/42.jpg`), so the data folder can be moved. The comment in the migration says "artwork cache directory"; the data folder is what the code uses. |

### Per-user state

| Table | Purpose |
| --- | --- |
| `user_item_data` | Watched flag, play count, last played time, favourite, watch later and user rating per user and item. `preferred_file_id` (migration 0003) is the version the user chose to play; it is set to NULL when that file row is deleted, and a missing file is skipped. Marking a show or season watched writes rows for the whole subtree with one recursive CTE. |
| `playback_positions` | Resume points, keyed by `(user_id, location)`, where location is a canonical path or URL, **not** an item. Files opened directly, without a library, can therefore resume too. `file_id` links the point to a library file when there is one. The selected audio and subtitle tracks and the delays are stored and restored on resume. |
| `stream_subtitles` | Manually chosen local subtitle paths for a stream, scoped to the current profile and episode. |
| `downloaded_subtitles` | Subtitle files a subtitle plugin downloaded (in `cache/subtitles`), keyed by `(location, path)` with the same location as `playback_positions`, so they are loaded again whenever that plays. Not per user. |
| `watch_history` | One row per playback session: start and end, final position, duration, `completed`, and the `file_id`/`item_id` when known. When a library file finishes past the watched threshold, its items are marked watched. |

### Organisation

| Table | Purpose |
| --- | --- |
| `collections`, `collection_items` | `manual` lists and `smart` collections. A smart collection stores the same `ItemQuery` the library grids use as `filter_json` and is evaluated when read, so it follows the library without bookkeeping. `provider` collections are film series: `provider` (`tmdb` or `nfo`) and `external_id` identify the series (unique together), items are added when metadata is applied and ordered by year (`position`). Deleting one sets `hidden = 1` instead, so a refresh does not create it again; the list shows a series once two of its items are in the library. |
| `playlists`, `playlist_entries` | Ordered per-user playlists. An entry references a library item **or** a bare location (a stream URL, a file outside the library); a `CHECK` constraint requires at least one of the two. Adding a show or album adds its episodes or tracks in play order. Smart playlists keep their rules in `rules_json`, are evaluated when read (at most 1,000 entries) and have no stored entries. M3U import turns paths inside a library into item entries. |

### Infrastructure

| Table | Purpose |
| --- | --- |
| `metadata_cache` | Raw provider responses keyed by `(provider, request_key)` with an expiry (7 days for searches, 14 for details). Cleanup keeps up to 4,096 of the newest responses within 64 MiB after the first write and then about every 4 MiB or 128 small replies. Empty searches and replies over 4 MiB are skipped. Matched library data survives eviction. "Refresh metadata" bypasses the cache. The request key never contains an API key. |
| `network_sources` | Saved SMB, NFS, HTTP, FTP, WebDAV and DLNA locations. **No secrets**: `credential_ref` names an entry in the OS keychain. |
| `plugins` | Installed plugins: manifest (as JSON), version, enabled flag and the JSON array of permissions the user granted (`["network:api.example.org"]`). The plugin host lets a plugin reach only the granted hosts; an update replaces the grants. The plugin's files are in `plugins/<id>/` below the data folder. |
| `artwork.source = 'user'` | An image the user chose in the artwork picker or from a file. Automatic matching and local artwork never replace it; "Use automatic" deletes these rows and selects the newest earlier image whose file still exists. |
| `media_items_fts` | An FTS5 external-content index over `search_title`, `search_original_title` and `search_overview`, with the `unicode61 remove_diacritics 2` tokenizer. Those are virtual generated columns (migration 0014) holding `title`, `original_title` and `overview` with the letters the tokenizer keeps folded (`æ`→`ae`, `œ`→`oe`, `ø`→`o`, `ß`→`ss`, `þ`→`th`, `ð`/`đ`→`d`, `ł`→`l`, `ħ`→`h`, `ı`→`i`, both cases), so `soren` finds *Søren* ([TD-27](TECHNICAL_DECISIONS.md#td-27-search-folds-the-letters-the-tokenizer-keeps)). Triggers insert and delete the folded columns, so every write keeps the index in step. Searches use prefix queries, so "nor lig" finds "Northern Lights". Global search ranks with `bm25` and weights title 10, original title 6, overview 1. |

## How the UI reads data

The UI does not query tables directly. `kinora-db/src/browse.rs` builds `ItemSummary` rows with one SELECT. It joins the per-user state and computes:

- the poster (the item's own, else its parent's, else its show's)
- the child count and the number of unwatched episodes or tracks below a show or season
- the best available resolution, a missing flag and the resume position

Filters (library, kinds, parent, unwatched, favourites, genre, year range, minimum height, search) are added with sqlx's `QueryBuilder`, and every value is bound.

A page of one library's grid is read in the sort's order straight off an index, in both directions: `media_items_title_order` and `media_items_year_order` (0011), and `media_items_added_order`, `media_items_rating_order` and `media_items_number_order` (0013, whose last one uses the same `COALESCE(disc_number, 1)` expression as the sort). The tie-breakers a sort adds follow the sort's direction, so one index serves ascending and descending pages. "All libraries", the movies view (movie and video), the home rows and the last-played order merge or join several sources and are sorted; `crates/kinora-db/src/query_plans.rs` checks both with `EXPLAIN QUERY PLAN`.

A deep page does not skip the rows before it. `ItemQuery.after_id` is the id of the last item of the page before it, and `list_items` reads that item's sort terms and starts after them, comparing `(term, …, i.id)` as one row value; `OFFSET` still serves a page asked for by number (`ItemQuery.offset`). A term that can be missing (`year`, `rating`, `season_number`, `episode_number`, `track_number`, a play time) is compared as the smallest value, the place where SQLite already orders `NULL` (first ascending, last descending), so the order does not change; `0015` recreates the title, year, rating and number order indexes over the same expressions, or the page would be sorted.

## Migrations

- `0005_provider_collections.sql` adds `collections.provider`, `external_id` and `hidden`.
- `0006_sessions.sql` adds `sessions` for media server sign-ins.
- `0007_remote_servers.sql` adds `remote_servers` for the desktop app's saved Kinora servers.
- `0008_downloads.sql` adds `downloads` for offline copies.
- `0009_download_quality.sql` adds `max_height` and `progress` to `downloads` for smaller copies.
- `0010_stream_quality.sql` adds `stream_max_height` to `remote_servers`.
- `0011_grid_order_indexes.sql` adds indexes for the library grid's sort orders.
- `0012_downloaded_subtitles.sql` adds `downloaded_subtitles`.
- `0013_grid_sort_indexes.sql` adds indexes for the grid's date added, rating and number sort orders.
- `0014_search_folds.sql` adds the virtual generated columns `search_title`, `search_original_title` and `search_overview`, rebuilds `media_items_fts` over them and recreates its triggers over the folded columns ([TD-27](TECHNICAL_DECISIONS.md#td-27-search-folds-the-letters-the-tokenizer-keeps)).
- `0015_keyset_order_indexes.sql` recreates the title, year, rating and number order indexes over the `COALESCE` expressions a page after a key compares ([TD-19](TECHNICAL_DECISIONS.md#td-19-large-libraries)); it adds no column and rewrites no row.
- `0016_saved_streams.sql` adds per-user library bookmarks. Each film or episode has one preferred source. Removing the bookmark leaves playback history and resume points intact.
- `0017_stream_downloads.sql` keeps existing downloads and adds a per-user offline copy keyed by catalogue location. Stream downloads have no server ID.
- `0018_stream_titles.sql` stores per-user links to film and series detail pages in `saved_stream_titles`. Episode progress comes from `playback_positions` and completed sessions in `watch_history`.
- `0001_initial.sql` holds the full schema; `0002_aliases_and_queue.sql` adds `item_aliases` and `match_attempted_at`; `0003_preferred_version.sql` adds `user_item_data.preferred_file_id`; `0004_nfo.sql` adds `media_items.nfo_signature`.
- `0019_stream_replay.sql` adds the last playable source identity to each stream checkpoint. It stores a torrent info hash and filename, a Real-Debrid torrent and file ID, or a stable public HTTPS URL.
- `0020_stream_catalogue.sql` keeps episode lists and artwork for titles in progress.
- `0021_subtitle_choice.sql` stores subtitle metadata alongside each user’s resume point so a different encode can be matched after reopening. An external subtitle’s local path distinguishes files with the same name. The player matches it against already loaded tracks and never opens a path from the checkpoint.
- `0022_catalogue_base.sql` keeps the last shared position for each account and portable catalogue key so offline changes can be compared.
- `0023_profile_sync.sql` adds generations for explicit watched and unwatched choices, the `catalogue_events` view and per-user `profile_entries` for the queue, track preferences and episode guides. Removing a queue item keeps its revision to prevent older devices from adding it back.
- New schema changes go into new files (`0024_*.sql`, and so on). **Applied migrations are never edited**, because sqlx verifies checksums and refuses to start against a database whose recorded migration differs.
- `Database::schema_version()` reports the latest applied version (shown in Settings → About).
- Before a migration that rewrites data, the app should write a backup with `VACUUM INTO`. This is planned for the first such migration.

## Backups

Settings → Data → **Back up library** writes a consistent copy with `VACUUM INTO`. This is safe while the app runs and gives a compact file. The copy is then opened read-only and checked with `PRAGMA integrity_check` and a schema-version read. The cache folder is not part of backups; it can be regenerated.
