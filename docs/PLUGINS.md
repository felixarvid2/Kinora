# Writing a Kinora plugin

A plugin is a folder with two files:

- `kinora-plugin.toml`, the manifest: who the plugin is and what it asks to
  be allowed;
- a **component** named in the manifest: a WebAssembly component (usually
  `plugin.wasm`) that implements one of the worlds in
  [`crates/kinora-plugins/wit/plugin.wit`](../crates/kinora-plugins/wit/plugin.wit),
  or for a `stream-provider`, a JavaScript bundle (`plugin.js`).

Users install it from the Plugins page by choosing the folder. Kinora shows
the manifest and the permissions it asks for; nothing is allowed until the
user ticks it. Kinora copies the two files into `plugins/<id>/` in its data
folder, compiles the component and checks that it loads before anything is
recorded.

Open Streams is the exception: the app has it inside
([`plugins/open-streams`](../plugins/open-streams/README.md)), and the Streams
page installs it with one button and everything it asks for.

There are four kinds of plugin: **metadata providers** (asked for matches
when the user uses "Fix match" on an item), **subtitle providers**,
**item actions**, and **stream providers** (catalogs and streams in the
Streams page, without a separate server).

## What a plugin can do

Nothing, except what the `host` interface offers:

- `log(level, message)`: write to Kinora's log, tagged with the plugin's id.
- `http-get(url)`: fetch an `http` or `https` URL **whose host the user
  granted** (`api.example.org`, or `host:port` for a port other than 80 and
  443). URLs with a user name or password are refused, redirects are not
  followed (you get the 3xx response), bodies are limited to 4 MiB, a call
  may make at most 20 requests (refused ones count), and each request times
  out after 15 s. A host name must resolve to a public address; requests
  never go through a proxy.

There is no WASI: no files, no clock, no environment variables, no random
numbers, no sockets. A component that imports anything Kinora does not
offer (a build for `wasm32-wasip2` that uses `std::fs`, for instance) is
refused when it is installed.

Each call runs in a new instance, so nothing is kept between calls. A call
has a fuel budget (roughly two billion WebAssembly instructions), one linear
memory of at most 64 MiB and 30 s of wall-clock time. It may write 500 log
lines (256 KiB in all) and pass the host at most 1 MiB at a time. Going past
any of these, or panicking, ends that call with an error and nothing else.
Item actions get at most 15 s.
"Fix match" waits at most 30 s for a plugin.

## Subtitle plugins

A plugin with `kind = "subtitle-provider"` targets the `subtitle-provider`
world and exports two functions:

- `search(query)`: the query says what plays. For a film it holds the title
  and year; for an episode, the show's title with season and episode. It
  also holds the user's preferred subtitle languages (ISO 639 codes, maybe
  empty) and the file's name without its folder. Return what you find, best
  first: an `id` of your own, the language, a name to show (the release it
  was made for, say), the format (`srt`, `vtt` or `ass`) and whether it is
  for the hard of hearing.
- `download(id)`: return the file itself, fetched with `http-get`.

The user starts a search from "Find subtitles…" in the player's subtitle
menu, can edit the title, and picks one result. Kinora keeps at most 100
results and drops those in other formats. It loads a downloaded file only
when it is at most 4 MiB and looks like its format; text that is not UTF-8
is read as Windows-1252. A loaded subtitle is remembered for that file and
loaded again whenever it plays, without asking the plugin again.

## Item action plugins

A plugin with `kind = "item-actions"` targets the `item-actions` world and
exports `actions`:

- `actions(item)`: the actions you offer for an item, shown in the
  **Plugin actions** menu on its page. The item has its kind, title, year,
  the show's or artist's title, season and episode numbers, and its ids at
  metadata sources as `(source, id)` pairs, e.g. `("imdb", "tt0113277")`.
  Return an empty list when you have nothing for it. Kinora shows at most
  10 actions per plugin and drops those without an id or a label; labels
  are cut to 80 characters.
- `run(id, item)`: carry one out. Return `message(text)` to show the user a
  short text (at most 2000 characters, control characters removed), or
  `open-url(url)` to suggest a web page.

Kinora never opens a page on its own: it shows the full address and opens
it in the browser only when the user chooses **Open link**. The address
must be `http` or `https` with no user name or password in it (which can
make one site's address look like another's); anything else ends the call
with an error. Kinora runs only an action the plugin offered for that item,
and opens only a link an action has just returned, once. An action plugin
needs no permissions to offer links; ask for network hosts only if `run`
itself must fetch something.

## Stream plugins

A plugin with `kind = "stream-provider"` names a JavaScript file as its
`component`, for example `component = "plugin.js"`. The script is bundled
with its dependencies and exposes `KinoraOpenStreamsPlugin.create(host)`,
which returns an object with:

- `manifest()`: catalogs and item id prefixes, in Stremio's manifest shape;
- `catalog(type, id, search, skip)`, `meta(type, id)` and `streams(type, id)`;
- `subtitles(query)` for "Find subtitles…" in the player;
- `listSources`, `addSource`, `updateSource`, `deleteSource`,
  `previewSource` for the Streams page's "Pages you add".

`host.fetch(url, { headers })` sends a GET through Kinora, following up to
five redirects with every hop checked against the plugin's granted hosts
(4 MiB body limit; `accept`, `accept-language`, `user-agent`, `cookie`,
`referer` and `origin` headers pass through). `host.storage` is a small
per-plugin string store backed by the app's storage.

When a stream plugin is installed and turned on, the Streams page loads its
script, serves its Stremio routes in-process instead of asking an HTTP
add-on, and opens its torrent streams (magnet links and `.torrent` URLs)
through Kinora's built-in BitTorrent client (`librqbit`), which serves the
chosen video file over loopback with HTTP range requests. Only that file of the
torrent is downloaded. Direct HTTPS streams play as they are.

The page loads the script from `kinora-plugin://localhost/<id>` (on Windows and
Android `http://kinora-plugin.localhost/<id>`), which the app answers only for a
stream plugin that is running. The content security policy lets scripts in from
there and from the app itself, and still refuses `eval` and `new Function`, also
in a plugin's own code.

Stream scripts are **not sandboxed**. They run in Kinora's page, so a script
can call the same commands as Kinora's own interface, also those that read
files, and share its web storage. The host list is checked for every request
made with `host.fetch`, but a script could send others past it. The install
dialog says so, and only plugins from someone the user trusts should be
installed. A stream plugin usually asks for `network = ["*"]`.
Its torrent cache lives under `cache/torrents/` in Kinora's data folder.

## What Kinora does with results

Kinora tidies what a metadata plugin returns: at most 50 candidates, text cut to a
reasonable length and stripped of control characters, years outside
1800–3000 dropped, and a poster URL kept only when it is on a host granted
to the plugin. Kinora downloads the poster of a match with the plugin's own
permissions: from a granted host, no redirects, at most 20 MiB, and it must
be an image.

## The manifest

```toml
id = "org.example.films"        # reverse-DNS: lowercase letters, digits, hyphens
name = "Example films"          # up to 64 characters
version = "0.1.0"
description = "Finds films on example.org."   # up to 500 characters
author = "You"                  # up to 100 characters
api = "0.1"                     # the WIT package version this targets
kind = "metadata-provider"     # or "subtitle-provider", "item-actions", "stream-provider"
component = "plugin.wasm"       # a .wasm file name; a stream plugin uses "plugin.js"

[permissions]
# Exact host names (or host:port), or "*" for any http(s) host.
network = ["api.example.org", "images.example.org"]
```

Ask only for what the plugin needs; users see every entry and may allow
none of them. If the plugin needs a host to work at all, say so in the
description and return a clear error from `search` when the request is
refused.

## Building one in Rust

The example in [`plugins/tvmaze-example`](../plugins/tvmaze-example) is a
complete plugin that searches TVmaze for TV shows. Start from a copy of it.

1. A `cdylib` crate depending on `wit-bindgen`, generating bindings for the
   world:

   ```rust
   wit_bindgen::generate!({
       path: "path/to/kinora/crates/kinora-plugins/wit",
       world: "metadata-provider",
   });

   use exports::kinora::plugin::metadata::Guest;
   use kinora::plugin::host;
   use kinora::plugin::types::{Candidate, SearchQuery};

   struct Plugin;

   impl Guest for Plugin {
       fn search(query: SearchQuery) -> Result<Vec<Candidate>, String> {
           let response = host::http_get("https://api.example.org/search?q=...")?;
           // parse response.body ...
           Ok(Vec::new())
       }
   }

   export!(Plugin);
   ```

2. Build it for `wasm32-unknown-unknown` (not WASI):

   ```sh
   rustup target add wasm32-unknown-unknown
   cargo build --release --target wasm32-unknown-unknown
   ```

3. Wrap the module as a component. From a Kinora checkout:

   ```sh
   cargo run -p kinora-plugins --example pack -- \
       target/wasm32-unknown-unknown/release/my_plugin.wasm plugin.wasm
   ```

   (`wasm-tools component new` does the same.)

4. Put `plugin.wasm` beside `kinora-plugin.toml` and install the folder from
   the Plugins page.

Other languages work as long as they produce a component for the world
without WASI imports.

## Respecting the services you use

A plugin speaks for Kinora to someone else's service. Follow its terms:
send at most the requests it allows (each "Fix match" search is one call to
`search`), show the attribution it asks for in your description, and do not
ship API keys that are not yours to share.

## Testing

`crates/kinora-plugins/tests/host.rs` builds a test plugin and the example
for wasm32 and runs them through the host; it is a good model for testing a
plugin of your own against the real host. `cargo test -p kinora-plugins --
--ignored` also runs the example against the real TVmaze.
