# Kinora server API

This is the reference for the HTTP API of `kinora-server`, the optional media
server. It is written from `router()` in
[`crates/kinora-server/src/lib.rs`](../crates/kinora-server/src/lib.rs), and
`crates/kinora-server/tests/api_docs.rs` fails when a route in that router has
no row in the [route table](#routes) below, or when a row names a route the
router no longer has. The server uses the same `library.db` format as the
desktop app. See [TD-14](../TECHNICAL_DECISIONS.md#td-14-media-server-phase-6-first-part-built)
for the security model and [RASPBERRY_PI.md](RASPBERRY_PI.md) for running
the server without a desktop.

The server speaks plain HTTP, never HTTPS. It listens on `127.0.0.1:8686` by
default; another address needs `--allow-lan` and an administrator with a
password. It is meant for a home network only and must never be reachable from
the internet.

```bash
kinora-server add-user Ada --admin    # asks for a password (8+ characters)
kinora-server                          # http://127.0.0.1:8686
```

## Reaching the server

Every request must name the server with a `Host` header the server accepts: an
IP address, `localhost`, a name without dots, a name under `.localhost`,
`.local`, `.home.arpa`, `.lan` or `.internal`, or a name given with
`--allow-host NAME`. Another name gets `421 Misdirected Request` and a request
without a host gets `400 Bad Request`. This stops DNS rebinding (a web page
pointing a name it controls at the server).

Limits that apply to every request:

- The body limit is 64 KiB by default. The limits are 4 KiB for
  `POST /api/me/handoff`, 192 KiB for
  `POST /api/me/catalogue/exchange`, 8 MiB for the profile exchange,
  6 MiB for `POST /api/cast/streams` and 16 MiB for `POST /api/me/cast`.
  Larger requests get `413 Payload Too Large`.
- A request must be complete within 60 seconds (`408 Request Timeout`); a
  streamed response body may then take as long as it needs. A client has 15
  seconds to send a request's headers (including on an idle kept-alive
  connection); past that the connection is closed without an answer.
- Only the receiver media route allows cross-origin requests. Its CORS
  preflight provides no access to the rest of the API.
- Every answer carries `X-Content-Type-Options: nosniff` and
  `Referrer-Policy: no-referrer`; `Cache-Control: no-store` is added unless
  the route sets its own cache header.

An unknown path is `404 Not Found` (the router's fallback). A known path with
a method it does not serve is `405 Method Not Allowed`, with an `Allow`
header naming the methods it does serve.

## Signing in

All routes except the static pages `GET /` and `GET /web/{file}`,
`GET /api/health`, `POST /api/auth/login`, `POST /api/auth/pair`,
receiver media under `/api/cast/{key}/{file}` and browser media under
`/web-play/{play}/{file}` require this header.

```
Authorization: Bearer <token>
```

The token is returned by sign-in and lasts 30 days; a session that is not used
for 14 days ends sooner. Tokens are only accepted in the header, never in a
query string, a path or a cookie, so they do not end up in logs or browser
history. `POST /api/auth/logout` ends the current session.

A request without a valid token gets `401 Unauthorized` with
`WWW-Authenticate: Bearer`. A valid token for an account that is not an
administrator gets `403 Forbidden` on an administrator-only route.

Sign-in runs Argon2id, at most as many checks at once as the machine has cores
(1 to 8); a request waits up to 5 seconds for its turn and then gets `503
Service Unavailable`. Five failures in 15 minutes for one user name, or ten from one
address (IPv6: one `/64`), block that name or address for the rest of the
window: `429 Too Many Requests` with `Retry-After` in seconds. A name longer
than 64 characters is refused without any work. An unknown name and a wrong
password get the same answer. Changing a password is throttled by account name
the same way.

## Errors

An error a handler returns is JSON with one field:

```json
{ "error": "why" }
```

`401` answers carry `WWW-Authenticate: Bearer`, `429` answers carry
`Retry-After` and `405` answers carry `Allow`. The framework's own answers
around the handlers have no body or a short plain-text one: the `400`, `415`
and `422` rejections of a malformed request (bad JSON syntax, the wrong media
type, fields of the wrong type, a path value that does not parse), the `408`
request timeout, the `413` body limit and the `405` wrong method.

| Status | Meaning |
| --- | --- |
| `400 Bad Request` | The body or a value is not valid (also a JSON body whose fields do not fit). |
| `401 Unauthorized` | No valid session token, or (on sign-in) a wrong name or password. |
| `403 Forbidden` | The account is not an administrator. |
| `404 Not Found` | No such item, user, image, file, transcode or endpoint. |
| `408 Request Timeout` | The request did not arrive within 60 seconds. |
| `413 Payload Too Large` | The body is over 64 KiB. |
| `415 Unsupported Media Type` | A request body is not `application/json`. |
| `421 Misdirected Request` | The `Host` header names a host the server does not accept. |
| `422 Unprocessable Entity` | The JSON body does not have the expected fields. |
| `429 Too Many Requests` | Too many failed sign-ins; wait for `Retry-After` seconds. |
| `500 Internal Server Error` | The server's own failure; the answer only says `internal error` and the reason goes to its log. |
| `502 Bad Gateway` | A saved network location holding the file could not be read. |
| `503 Service Unavailable` | Busy: no Argon2 turn, too many sign-in attempts, or no free transcode slot. |

## Routes

Every `GET` route also answers `HEAD` (with the same headers and no body).

<!-- routes:start -->
| Method | Path | Sign-in |
| --- | --- | --- |
| `GET` | `/api/health` | none |
| `GET` | `/` | none |
| `GET` | `/web/{file}` | none |
| `GET` | `/api/admin/status` | administrator |
| `GET` | `/api/me/debrid` | account |
| `PUT` | `/api/me/debrid` | account, local console or trusted HTTPS proxy |
| `DELETE` | `/api/me/debrid` | account |
| `PUT` | `/api/admin/users/{id}/role` | administrator |
| `DELETE` | `/api/admin/sessions/{id}` | administrator |
| `DELETE` | `/api/admin/cast/{id}` | administrator |
| `POST` | `/api/admin/backups` | administrator |
| `POST` | `/api/admin/encoder` | administrator |
| `POST` | `/api/auth/login` | none |
| `POST` | `/api/auth/pair` | one-time code |
| `POST` | `/api/me/invite` | account |
| `DELETE` | `/api/me/invite` | account |
| `GET` | `/api/me/devices` | account |
| `DELETE` | `/api/me/devices/{id}` | account |
| `POST` | `/api/me/catalogue` | account |
| `GET` | `/api/me/catalogue/changes/{revision}` | account |
| `POST` | `/api/me/catalogue/exchange` | account |
| `POST` | `/api/me/catalogue/profile` | account |
| `POST` | `/api/me/handoff` | account |
| `GET` | `/api/me/cast` | account |
| `POST` | `/api/me/cast` | account |
| `POST` | `/api/me/cast/{id}` | account |
| `POST` | `/api/items/{id}/cast` | account |
| `POST` | `/api/cast/streams` | account |
| `DELETE` | `/api/cast/{key}` | issuing session |
| `GET` | `/api/cast/{key}/{file}` | receiver key and address |
| `OPTIONS` | `/api/cast/{key}/{file}` | CORS preflight |
| `POST` | `/api/auth/logout` | account |
| `GET` | `/api/me` | account |
| `POST` | `/api/me/password` | account |
| `GET` | `/api/users` | administrator |
| `POST` | `/api/users` | administrator |
| `DELETE` | `/api/users/{id}` | administrator |
| `GET` | `/api/playing` | administrator |
| `GET` | `/api/libraries` | account |
| `POST` | `/api/items/query` | account |
| `POST` | `/api/items/count` | account |
| `GET` | `/api/items/continue` | account |
| `GET` | `/api/items/next-up` | account |
| `GET` | `/api/items/{id}` | account |
| `PUT` | `/api/items/{id}/watched` | account |
| `PUT` | `/api/items/{id}/favorite` | account |
| `POST` | `/api/items/{id}/progress` | account |
| `GET` | `/api/items/{id}/image/{kind}` | account |
| `GET` | `/api/items/{id}/stream` | account |
| `POST` | `/api/items/{id}/web` | account |
| `DELETE` | `/api/web/{play}` | account |
| `GET` | `/web-play/{play}/{file}` | file cookie |
| `POST` | `/api/me/room` | account |
| `POST` | `/api/items/{id}/transcode` | account |
| `DELETE` | `/api/transcode/{session}` | account |
| `GET` | `/api/transcode/{session}/{file}` | account |
<!-- routes:end -->

## Route reference

### Server administration

Open `/` in a browser to sign in. The page loads its own scripts, styles and
icon from the allowlist under `/web/`. It holds the bearer in memory for the
current page. Use HTTPS on a network. The admin endpoints check the user's
current role on every call.

* `GET /api/admin/status` returns the version, active sign-ins (public id,
  userId, client, createdAt, lastUsedAt, expiresAt and current), Cast state,
  number of transcodes, active encoder, backup schedule and server metrics.
  Login times are Unix seconds. Backup times are Unix milliseconds. On Linux
  hostCpuPercent measures the whole host and residentBytes measures this
  server process. sentBytes counts response bodies as they stream, excluding
  HTTP headers. bytesPerSecond and CPU need two samples at least 750 ms
  apart. Missing measurements are null.
* `PUT /api/admin/users/{id}/role` accepts `{"isAdmin":true}` or false. A
  change ends existing logins of that account. The local user and your own
  role cannot be changed through this endpoint.
* `DELETE /api/admin/sessions/{id}?userId=3&createdAt=1700000000` ends a
  different sign-in. Use the values from the same status entry.
  `DELETE /api/admin/cast/{id}` stops an active server-owned cast.
* `POST /api/admin/backups` queues one verified SQLite backup and replies
  with 202. The status includes running, failed, count, last, keep and hours.
  The operator sets the folder and schedule at startup.
* `POST /api/admin/encoder` accepts e.g. `{"encoder":"qsv","apply":false}`.
  The choices are qsv, nvenc, vaapi and cpu. A real FFmpeg trial must succeed
  before apply can change the encoder for new streams. The response includes
  tested, available and active. Restarting restores the command-line choice.

### `GET /api/health`

Sign-in: none. Answers whether the address is a Kinora server, so the desktop
app checks it before sending a password.

```json
{ "name": "Kinora", "version": "0.1.0" }
```

### `POST /api/auth/login`

Sign-in: none. Body:

| Field | Type | Meaning |
| --- | --- | --- |
| `name` | string | The account's user name, compared without case. |
| `password` | string | Its password. |
| `client` | string, optional | The device's name, shown to administrators in "Playing now" (kept for at most 200 characters). |

`200 OK`:

```json
{
  "token": "…",
  "user": { "id": 2, "name": "Ada", "isAdmin": true, "createdAt": 1767225600, "hasPassword": true },
  "expiresIn": 2592000
}
```

`expiresIn` is the session's lifetime in seconds. `401` for an unknown name,
a wrong password, a name over 64 characters or the password-less local user;
all of them get the same answer. `429` while the name or address is throttled,
`503` when no Argon2 check can run or the throttle table is full.

### `POST /api/auth/logout`

Sign-in: any account. No body. Deletes the session the token belongs to.
`204 No Content`. A token that is already invalid is `401`.

### `GET /api/me`

Sign-in: any account. Answers the signed-in [user](#user). `401` without a
valid token.

### Device pairing and catalogue sync

`POST /api/me/invite` returns a JSON object with a `code` string. Keep it
private. Only the latest code per issuing session is valid. It expires
after 120 seconds or when the issuer signs out, cancels with
`DELETE /api/me/invite` or the server restarts. Exchange the code once at
`POST /api/auth/pair` in a JSON object with the same field to receive the
normal login reply. Treat the new token as a full account session.

`GET /api/me/devices` lists other active sessions for this account as
`[id, client, lastUsedAt]` tuples (Unix seconds). Revoke one with
`DELETE /api/me/devices/{id}`. Revocation and cancellation return 204.

The legacy `POST /api/me/catalogue` merges up to 150 progress records and returns up
to 150 recent records. An empty array pulls without uploading. Each record
has a `location` (built-in Open Streams movie or episode key with IMDb
or Internet Archive identifier), `positionMs`, nullable `durationMs`,
`updatedAt` (Unix seconds) and `completed` (boolean). A completed record has
a zero position. A later timestamp wins, then completion, then the greater
position. Other fields, playback URLs and unknown providers are rejected.

Since 4.0, GET `/api/me/catalogue/changes/0` returns the signed-in account's
current revision as a JSON integer. First obtain a revision and exchange
progress. Then pass the last revision to the same endpoint. A matching
revision waits for a committed change or returns unchanged after 20 seconds.
Exchange again when the number differs. Treat the number as opaque and
start at zero on reconnect. A notification contains no media information.
Older servers support periodic exchanges without notifications.

New clients use `POST /api/me/catalogue/exchange` with `points` and `base`
arrays of up to 150 records each. Each base record is the last server
snapshot acknowledged for that key. The server inserts missing items and
only replaces an existing record when its snapshot still matches the base.
It returns the current records for submitted keys plus up to 150 recent
records, deduplicated. A changed local and remote position requires an
explicit choice. To keep the local position send the displayed server
snapshot as its base. To keep the server position check both snapshots
again before applying it locally. A concurrent change requires a new choice.

### Profile exchange

`POST /api/me/catalogue/profile` accepts a `progress` batch with `points` and
`base`, an explicit `extended` boolean and an `entries` array. The 8 MiB
request limit applies. A basic sync sends no entries, returns none and
shares at most 150 current positions. Extended sync covers up to 4096
positions and 4096 entries per account. The reply contains `points` and
`entries`. Each entry has a positive revision and a typed value for
`queue`, `guide`, `languages`, `audio` or `subtitle`. A null queue rank
removes an item. Guides include a public title, year and episode numbers.
Track choices include language, role, forced and SDH flags. Provider keys,
file paths, source addresses, posters and track IDs have no wire fields.

Manual watched and unwatched actions advance the progress generation
(`mark`). An earlier offline checkpoint cannot undo them. Independent
playhead edits in the same generation still require a choice. Profile
entries and progress are applied in a single transaction on each end.

### `POST /api/me/handoff`

A signed-in device can transfer playback to another session of the same
account. Requests use the shared [handoff format](../crates/kinora-db/src/handoff.rs).
Send `{"action":"poll","device":"androidTv","available":true,"catalogue":true}`
to announce availability and receive `screens` and `incoming`. Presence expires
after 18 seconds. The server keeps this state in memory.

The sender uses `offer` with the target ticket and a `media` object identifying
one server item or portable catalogue key, the edition, position, duration,
pause state and track preferences. Keep file paths, source links, credentials
and local track numbers on the originating device. The recipient prepares its
own source and sends `ready`. The sender can check `status` and then `commit`
the final `positionMs` and `paused` flag. Only the recipient's successful
`take` grants permission to start, once. It then sends `finish`. Both sides can
`cancel` before the take. These actions use the transfer `id`. Offers expire
after 90 seconds and a committed transfer has 20 seconds to complete.

### Server-owned Cast playback

`POST /api/me/cast` starts a session on the paired server. Use the same
`target` as below, with optional `audioDelayMs` (±10 seconds), `positionMs`,
`paused` and either a server `item` or a `source` as in the stream endpoint.
The optional `queue` holds up to 100 further item IDs from this server.
`audioLanguage` and `language` identify audio and subtitle languages when
tracks are reordered. For a sidecar, send UTF-8 `externalVtt` cues (up to
8 MiB) instead of an embedded subtitle index. The server applies `delayMs`
once. For a stream, an optional portable catalogue key in `location`
lets the server save progress without retaining the source address.

```json
{"item":7,"queue":[8,9],"positionMs":720000,"paused":false,"audioLanguage":"en","language":"sv","target":{"receiver":"192.168.1.55","durationMs":3600000,"audio":1,"subtitle":2,"audioDelayMs":500}}
```

The response and `GET /api/me/cast` expose the session ID, title, receiver,
queue count, controls and playhead to the same account. Wait for phase
`playing` before closing the original player. The server retains the Cast
connection, renews the grant while the original login stays valid, and
replaces it when moving to the next file. A second login can use
`POST /api/me/cast/{id}` with an `action` of `play`, `pause`, `stop`,
`seek` (with `positionMs`), `volume` (with `volume` from 0 to 100) or
`mute` (with `muted`). `needs_phone` asks the client to select a fresh RD+
source at the saved position. The server only renews a provider link with
the separate permission below. A session with `autoNext` or `canStopAfter`
accepts `stopAfterCurrent` to discard the remaining queue. A `track`
command includes the current `revision`, boolean `audio` and an opaque
track `id` from the session or null to turn subtitles off.

### Real-Debrid permissions

`GET /api/me/debrid` reports `renew`, `next` and seconds remaining.
Both permissions default to false. The console sends
`PUT /api/me/debrid` with `token` and both booleans. A same-origin loopback
browser or a local reverse proxy with an authoritative HTTPS header is
required. Kinora verifies the provider login and holds the token in memory
for at most four hours. The permission belongs to this user and issuing
sign-in. Logout on that browser, session revocation, a new grant, restarting
the server or `DELETE /api/me/debrid` invalidates it. A Cast session with
active rights also accepts `revokeDebrid` for account-wide revocation.

Ask `GET /api/me/cast?capabilities=true` before sending a handoff. Older
servers return a list or lack `delegation`. With consent in both places,
the body of `POST /api/me/cast` can include a separate `delegation` object.
It has booleans `renew` and `next`, plus `identity` with `size` in bytes
and `header` holding the lowercase SHA-256 digest of the first 1,024 bytes
(or the complete file if shorter). Set both `transfer` and `file` for an
exact cloud torrent and file ID. Without those fields a renewal requires
the identical download URL and size among the last 100 downloads. A new
CDN response has to match size and header before the server resumes.
Never include credentials in a Cast request.

The `next` permission requires a portable series key. It is limited to
12 further episodes in the same season, using playable selections already
in the account. Kinora looks in the current pack and checks up to four
matching ready transfers. Ambiguous files, missing requested languages,
expiry and revocation interrupt automatic progression. No new transfer is
created. The current temporary link can still finish after revocation.

### Cast from the home server

`POST /api/items/{id}/cast` accepts a local library item, the receiver's
private IPv4 address and the duration in milliseconds. Optional `audio`
and `subtitle` are FFmpeg stream indices. `delayMs` adjusts WebVTT timing.

```json
{"receiver":"192.168.1.55","durationMs":3600000,"audio":1,"subtitle":2,"delayMs":250}
```

The response contains a random `key`. Give the receiver only the URL
`/api/cast/{key}/master.m3u8` and, for selected embedded text,
`/api/cast/{key}/captions.vtt`. Treat these URLs as private. Avoid logging
them in reverse proxies. The receiver chooses between `low.m3u8` and
`high.m3u8`. Both playlists use aligned four-second MPEG-TS segments.
A request can start at any segment. FFmpeg reads only the server's own
file. The receiver must reach the server directly from the selected address.

The key expires after five minutes without a media request, on session
revocation, replacement for the same receiver, server restart or
`DELETE /api/cast/{key}` by the issuing session. Invalid grants return 404.

### `POST /api/cast/streams`

A signed-in sender can request a receiver key for the stream it is
playing. The body contains `target` (same fields as a library Cast
request), `height`, `positionMs`, optional `language` and one `source`.
Use a trusted network. Do not log request bodies or receiver paths.

- For both Cast endpoints, RD+ requires HTTPS through a trusted local
  reverse proxy that sets `X-Forwarded-Proto: https` and connects over
  loopback. Requests from other hosts cannot assert this header.
- `kind: "rd"` accepts `link` only for a final HTTPS Real-Debrid CDN
  download under `/d/`. Redirects, credentials, query strings, custom
  ports and private DNS results are blocked. The server validates media
  through its own seekable reader. The client keeps its RD API key.
- `kind: "torrent"` accepts a `torrent` object containing `hash`, a
  zero-based `index` and `info` (standard Base64 of the public v1 info
  dictionary, up to 4 MiB decoded). Requires `--allow-torrent-cast`.
  Kinora verifies the hash and file selection before discovery. It
  accepts no tracker addresses, seed URLs or client-specified peers.
  Each grant uses a separate temporary directory. Limits are 4,096
  files, 512 GiB per torrent and 128 GiB for the video.

The response and key restrictions match library Cast. With a selected
text stream the receiver gets `text.m3u8` and `text-{index}.vtt` from
the master playlist. FFmpeg reads only from the server's loopback
range readers. Expiration and revocation also retire idle readers.
The sender can fall back to the same source at the last confirmed time.

### `POST /api/me/password`

Sign-in: any account. Body:

| Field | Type | Meaning |
| --- | --- | --- |
| `current` | string | The account's password now. |
| `new` | string | The new password: at least 8 characters, at most 1 024 bytes. |

`204 No Content`; every session of the account, including this one, ends.
`400` when the new password is too short or too long, or when `current` is
wrong. `429` while the name is throttled, `503` when no Argon2 check can run.

### `GET /api/users`

Sign-in: administrator. Answers every [user](#user), ordered by name without
case. `403` for another account.

### `POST /api/users`

Sign-in: administrator. Body:

| Field | Type | Meaning |
| --- | --- | --- |
| `name` | string | 1 to 64 printable characters, unique without case. |
| `password` | string | At least 8 characters, at most 1 024 bytes. |
| `isAdmin` | bool, optional | Defaults to `false`. |

`201 Created` with the new [user](#user). `400` for an invalid name, a name
that is taken or an invalid password. `403` for another account, `503` when no
Argon2 check can run.

### `DELETE /api/users/{id}`

Sign-in: administrator. `204 No Content`. `400` for the caller's own account,
for the desktop app's local user and for the last administrator who can sign
in. `404` for an unknown user. `403` for another account.

### `GET /api/playing`

Sign-in: administrator. What every signed-in device last reported playing, at
most 90 seconds old, ordered by account and title:

| Field | Type | Meaning |
| --- | --- | --- |
| `user` | string | The account's name. |
| `client` | string, absent | The name the device signed in with. |
| `itemId` | number | The item. |
| `title` | string | The item's title. |
| `positionMs` | number | Where it is, in milliseconds. |
| `durationMs` | number, absent | The item's length, in milliseconds. |
| `transcoding` | bool | The server is transcoding it for that account. |
| `secondsAgo` | number | Seconds since the device's last report. |

Kept in memory, so a restart clears the list. `403` for another account.

### `GET /api/libraries`

Sign-in: any account. Every library:

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | number | |
| `name` | string | |
| `kind` | string | `movies`, `tv`, `anime`, `music`, `home_videos` or `other`. |
| `folders` | array of strings, absent | Absolute folders on the server; **administrators only**. |

### `POST /api/items/query`

Sign-in: any account. Body: an [item query](#item-query). Answers a page of
[item summaries](#item-summary).

`limit` defaults to 100 and is clamped to 1–500. `offset` defaults to 0 and
is ignored when `afterId` is given. An `afterId` that is not a row of the
same query gives an empty page.

### `POST /api/items/count`

Sign-in: any account. Body: an [item query](#item-query); `limit`, `offset`
and `afterId` do not matter. Answers the number of items the query matches
over all pages, as a bare JSON number.

### `GET /api/items/continue`

Sign-in: any account. Query: `limit` (default 20, clamped to 1–100). The
items this account has a resume point in, most recently played first, as
[item summaries](#item-summary).

### `GET /api/items/next-up`

Sign-in: any account. Query: `limit` (default 20, clamped to 1–100). For
each show this account has watched an episode of, the first unwatched episode
after the last watched one, most recently played show first, as
[item summaries](#item-summary).

### `GET /api/items/{id}`

Sign-in: any account. An [item detail](#item-detail). `404` for an unknown
item.

### `PUT /api/items/{id}/watched`

Sign-in: any account. Body: `{ "value": true }` or `{ "value": false }`.
Sets the account's watched flag. `204 No Content`. `404` for an unknown item.

### `PUT /api/items/{id}/favorite`

Sign-in: any account. Body: `{ "value": true }` or `{ "value": false }`.
Sets the account's favourite flag. `204 No Content`. `404` for an unknown
item.

### `POST /api/items/{id}/progress`

Sign-in: any account. Body:

| Field | Type | Meaning |
| --- | --- | --- |
| `positionMs` | number | Where playback is, in milliseconds; a negative value counts as 0. |
| `durationMs` | number, optional | The item's length; a missing or non-positive value is ignored. |
| `finished` | bool, optional | Playback reached the end (or far enough to count as watched). Defaults to `false`. |

`204 No Content`. Without `finished`, the account's resume point is saved.
With `finished`, the resume point is cleared and the item is marked watched.
`404` when the item has no playable file for this account.

### `GET /api/items/{id}/image/{kind}`

Sign-in: any account. `kind` is `poster` or `backdrop`. Answers the selected
image with HTTP ranges (`206 Partial Content` for a range). Images are served
from the data folder's `cache/` only; a database path that resolves elsewhere
is not served. `404` for an unknown item, another kind, an item without that
image, or a missing file.

### `GET /api/items/{id}/stream`

Sign-in: any account. Answers the item's file (the account's chosen version,
else the best present one) with HTTP ranges and `206 Partial Content` for a
range. `404` for an unknown item, no playable file, or a file that is gone.

One range is answered: `bytes=100-199`, `bytes=100-` or `bytes=-500` (the last
500 bytes). An end past the file is cut to it; a range that starts past the
end, or `bytes=-0`, gives `416` with `Content-Range: bytes */SIZE`. A header
that is not a byte range, or that has several ranges, is ignored: the whole
file with `200`.

A file on a saved SMB or WebDAV location is read through the desktop app's
local stream proxy; its status and `Content-Type`, `Content-Length`,
`Content-Range`, `Accept-Ranges` and `Last-Modified` are passed back.
`502 Bad Gateway` when the location, its saved password or the file cannot be
read; the answer does not name the location or its address.

### Browser playback

`POST /api/items/{id}/web` requires a bearer. An empty object selects the
default audio and no subtitles. Optional `audio` and `subtitle` are integer
indices from the previous response for this item. The server checks them
against the selected library file. The reply contains `item`, `durationMs`,
`positionMs`, `type`, `video`, `audio`, `subtitles`, `burn`, `convert`, `captionWindowMs` and
`play`. Use same-origin credentials so the browser stores the response's
HttpOnly, SameSite=Strict cookie. The cookie has a unique path and an
eight-hour upper bound. An HTTPS origin receives a Secure cookie.

`GET /web-play/{play}/{file}` needs that cookie and a live sign-in. The
selector alone conveys no authority. The endpoint checks the same file is
still selected and does not grant cross-origin access. `original` supports
byte ranges. When `convert` is true, `master.m3u8`, `low.m3u8` and
`high.m3u8` use the same four-second, on-demand segments and limits as
server Cast. For a selected text track with a positive `captionWindowMs`,
request `captions-N.vtt` where N is the zero-based window number at
`floor(positionMs / captionWindowMs)`. Each window uses the video's clock.
Fetch the next window before the current one ends. A cue that spans the
boundary appears in both windows and should only be displayed once. With
a null `captionWindowMs`, `captions.vtt` supplies a short embedded track
or a supported file alongside the video. Picture subtitles require conversion. Close via
`DELETE /api/web/{play}` with the original bearer. The browser keeps no
login in local storage and sends progress on its own account.

### Watch together

`POST /api/me/room` accepts a bearer and one action per call. The owner
publishes a clock. Membership grants no media or sign-in permissions.

* `{"action":"open","item":42,"positionMs":3000,"playing":true,"rate":1}`
  creates a room and returns its state including an invitation code.
* `{"action":"join","code":"ABCDE FGHJK"}` joins from another signed-in
  session that can play the same file. Up to eight viewers participate.
* `{"action":"observe","tag":"…"}` reads the clock for a participant. The
  reply includes `tag`, `item`, `host`, `viewers`, `positionMs`, `playing`,
  `rate`, `waiting` and `sequence`. Only the host receives the code.
* `{"action":"tick","tag":"…","sequence":1,"positionMs":4000,"playing":false,"rate":1}`
  is host-only. A later sequence wins. The clock stops advancing after
  six seconds without an update. Rooms close after 90 seconds of host
  inactivity, eight hours total, host sign-out or a server restart.
* `{"action":"leave","tag":"…"}` removes the caller. The host ends the room
  for all participants. This action returns `true`.

### `POST /api/items/{id}/transcode`

Sign-in: any account. Starts an HLS session. Body:

| Field | Type | Meaning |
| --- | --- | --- |
| `maxHeight` | number, optional | Largest picture height wanted, 144–4320. |
| `maxVideoKbps` | number, optional | Largest video bitrate wanted in kbit/s, 100–200 000; it forces encoding. |
| `start` | number, optional | Where to start, in seconds; a missing, negative or non-finite value means 0. |

`200 OK`:

```json
{
  "session": "…",
  "playlist": "/api/transcode/…/index.m3u8",
  "plan": { "copyVideo": true, "copyAudio": false, "scaleTo": null },
  "start": 0.0
}
```

`plan` says what the server does with each stream: `copyVideo` and `copyAudio`
copy it as it is, otherwise it is encoded; `scaleTo` is the height it encodes
to, or absent when it keeps the source's. The playlist is opened with the same
`Authorization` header. `400` for `maxHeight` or `maxVideoKbps` outside its
range, `404` when the item has no playable file or the file is missing. `502`
when a file on a network location cannot be read. `503` when every transcode
slot is in use, or when this account already holds its share (two, and never
all of them unless the server has only one slot).

### `DELETE /api/transcode/{session}`

Sign-in: any account. Stops a session the account owns, deletes its files and
answers `204 No Content`. `404` for another account's session or an unknown
one.

### `GET /api/transcode/{session}/{file}`

Sign-in: any account. Serves a session's `index.m3u8` (as
`application/vnd.apple.mpegurl`) or one of its `segNNNNN.ts` segments, with
HTTP ranges. Only the account that started the session may read it. `404` for
an unknown session, another account's session, or any other file name.

## Data types

### User

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | number | |
| `name` | string | |
| `isAdmin` | bool | May manage accounts and see what is playing. |
| `createdAt` | number | Unix time in seconds. |
| `hasPassword` | bool | `false` for the desktop app's local user, who cannot sign in. |

### Item query

Every field is optional.

| Field | Type | Meaning |
| --- | --- | --- |
| `libraryId` | number | One library. |
| `libraryIds` | array of numbers | Several libraries (with `libraryId`, both apply). |
| `kinds` | array of strings | `movie`, `video`, `show`, `season`, `episode`, `artist`, `album` or `track`. |
| `parentId` | number | Only this item's children. |
| `sort` | string | `title` (default), `added`, `year`, `rating`, `number` or `last_played`. |
| `descending` | bool | Reverse the order. Defaults to `false`. |
| `unwatchedOnly` | bool | Only items this account has not watched. |
| `favoritesOnly` | bool | Only this account's favourites. |
| `genre` | string | Only items in this genre, without case. |
| `minYear`, `maxYear` | number | Year range, inclusive. |
| `minHeight` | number | Only items with a file at least this tall. |
| `search` | string | Words to match in the title, original title and overview. |
| `includeSeries` | boolean | Also match episodes when `search` matches their series. Defaults to false. The other filters still apply to each episode. |
| `ids` | array of numbers | Only these items (collections, playlists). |
| `personId` | number | Only items this person is credited on. |
| `limit` | number | Page size; see each route for the default and the cap. |
| `offset` | number | Rows to skip; ignored when `afterId` is set. |
| `afterId` | number | Start the page after this item in the sort's order (keyset paging). |

### Item summary

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | number | |
| `libraryId` | number | |
| `kind` | string | `movie`, `video`, `show`, `season`, `episode`, `artist`, `album` or `track`. |
| `title` | string | |
| `year` | number, absent | |
| `parentId` | number, absent | |
| `parentTitle` | string, absent | Show for seasons and episodes, artist for albums and tracks. |
| `seasonNumber`, `episodeNumber`, `episodeNumberEnd`, `trackNumber`, `discNumber` | number, absent | |
| `runtimeMs` | number, absent | |
| `rating` | number, absent | |
| `overview` | string, absent | |
| `poster`, `backdrop` | string, absent | Image path relative to the data folder. |
| `addedAt` | number | Unix time in seconds. |
| `watched` | bool | This account's flag. |
| `favorite` | bool | This account's flag. |
| `playCount` | number | This account's play count. |
| `positionMs` | number, absent | This account's resume point. |
| `childCount` | number | Playable items below this one. |
| `unwatchedCount` | number | Unwatched playable items below this one. |
| `height` | number, absent | The main video stream's height. |
| `missing` | bool | Every file of this item is currently missing. |

### Item detail

An item summary with these fields added:

| Field | Type | Meaning |
| --- | --- | --- |
| `originalTitle` | string, absent | |
| `tagline` | string, absent | |
| `releaseDate` | string, absent | |
| `contentRating` | string, absent | |
| `matchStatus` | string | `unmatched`, `matched`, `manual` or `failed`. |
| `lockedFields` | array of strings | Fields a manual edit or an NFO file locks against metadata refreshes. |
| `genres` | array of strings | |
| `credits` | array of objects | `personId`, `name`, `role`, `character` (absent) and `photoPath` (absent). |
| `externalIds` | array of objects | `provider` and `externalId`. |
| `ancestors` | array of objects | `id`, `kind` and `title`, from the top (show → season). |
| `files` | array of objects | The item's files, each with `id`, `path`, `sizeBytes`, `container`, `durationMs`, `bitrate`, `width`, `height`, `missing`, `preferred`, plus `streams` and `subtitles`. |

For an account that is not an administrator, every `path` in `files` and in
their `subtitles` is only the file's name, never the server's path.

A stream has `streamIndex`, `kind`, `codec`, `profile`, `language`, `title`,
`width`, `height`, `frameRate`, `hdr`, `channels`, `channelLayout`,
`sampleRate`, `bitDepth`, `isDefault` and `isForced`, each optional except
`streamIndex`, `kind`, `isDefault` and `isForced`. A subtitle has `path`,
`format`, `language` and `isForced`.
