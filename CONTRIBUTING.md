# Contributing to Kinora

Thanks for helping. This guide covers setting up, the layout of the code, and the rules every change has to follow.

## Setup

1. Install the dependencies listed in [README.md](README.md#1-install-the-dependencies): Rust 1.94 or newer, Node.js 20 or newer, libmpv, ffmpeg and the Tauri system libraries for your platform.
2. Then run:

   ```bash
   git clone https://github.com/felixarvid2/kinora && cd kinora
   npm install
   npm run tauri dev
   ```

3. For UI-only work you don't need Rust or libmpv. Run `npm run dev` and open http://localhost:1420. The in-browser mock backend (`src/services/mock.ts`, `mockLibrary.ts`) implements every command with sample data.

Use a separate data folder while developing so your real library is untouched:

```bash
KINORA_DATA_DIR=/tmp/kinora-dev npm run tauri dev
```

## Where things go

Read [ARCHITECTURE.md](ARCHITECTURE.md) first. In short:

| Change | Put it in |
| --- | --- |
| SQL, schema, read models | `crates/kinora-db` (new migration file; never edit an applied one) |
| Probing, identification, thumbnails | `crates/kinora-media` |
| Scanning, watching, local artwork | `crates/kinora-library` |
| Online metadata, providers, artwork downloads | `crates/kinora-metadata` |
| SMB, WebDAV and DLNA clients, keychain, stream proxy | `crates/kinora-network` |
| Media server: accounts, REST API, direct play | `crates/kinora-server` |
| Talking to mpv, the play queue | `crates/kinora-playback` |
| Settings, paths, shared types | `crates/kinora-core` |
| Exposing something to the UI | a command in `src-tauri/src/commands/` (keep it thin), the matching type in `src/types/api.ts`, a wrapper in `src/services/backend.ts` **and** a mock implementation in `src/services/mock.ts` |
| UI | `src/pages`, `src/components`, `src/stores`; pure helpers in `src/lib` with tests |

Only `src-tauri` may depend on Tauri. The other crates must stay usable from the future headless server.

## Rules

1. **Don't claim what isn't tested.** A feature counts as working when an automated test or a run in the real app shows it working. Say which in the PR. If something is too large for one change, add a documented interface and a plan (in ROADMAP.md). Never add a silent placeholder that pretends to work.
2. **Don't silently remove features.** If a change drops or downgrades behaviour, say so in the PR description and update the docs.
3. **Security:**
   - Bind every user value in SQL.
   - Never store secrets in SQLite or logs; use the OS keychain.
   - Plugins get no access without a granted permission.
   - Nothing listens on the network by default, and nothing is exposed beyond localhost without authentication.
4. **External services:** respect API terms, attribution and rate limits (see TECHNICAL_DECISIONS.md, TD-7). Every online feature must have an off switch, and the app must work without it.
5. **Keep the visual identity original.** Don't copy layouts, artwork or branding from other media centers.

## Code style

- **Rust:**
  - edition 2024, `cargo fmt`, and `cargo clippy --workspace --all-targets` with no warnings
  - errors through `thiserror` enums in libraries; `anyhow` only at the edges
  - no `unwrap()` outside tests unless a comment explains why it cannot fail
  - comments explain *why*, not *what*
- **TypeScript:**
  - strict mode (`noUncheckedIndexedAccess` on); no `any`
  - components are function components with hooks; state that is shared across pages lives in a zustand store
  - Tailwind classes use the design tokens (`bg-surface`, `text-muted`, `accent-gradient`, …), never raw colours, so themes keep working
- **Accessibility:** every interactive element is a real `button`, `a` or `input` with an accessible name. Icon-only buttons use `IconButton` with a `label`.

## Testing

```bash
cargo test --workspace     # unit + integration tests (needs libmpv and ffmpeg)
npm test                   # Vitest
npm run typecheck
npm run build              # production frontend build
```

- **Rust integration tests generate their media with ffmpeg** (`testsrc2` and `sine`), so no binary fixtures are committed. Use the same pattern for new tests.
- **Metadata tests never touch the network.** `crates/kinora-metadata/tests/matching.rs` runs a local HTTP server that imitates each provider; point the clients at it and set the rate-limit intervals to zero. The test against the real APIs is `#[ignore]` and runs only with `cargo test -p kinora-metadata --test matching -- --ignored`. The 130 films of `tests/acceptance.rs` are measured against the real TMDB with your own key in `KINORA_TMDB_KEY` and `cargo test -p kinora-metadata --test acceptance -- --ignored --nocapture`; run it after changing how names are read or matched.
- **Database tests** use `Database::open_in_memory()`. Tests about locking or concurrency must use a temporary file database, because an in-memory pool has a single connection.
- **Real-app end-to-end test:** see [e2e/README.md](e2e/README.md). Run it for changes that touch IPC, scanning, metadata, playback start, the queue or the asset protocol.
- **UI changes:** check them in the browser with the mock backend, in both themes, and attach screenshots to the PR.

## Commits and pull requests

- Small, focused commits with imperative subjects ("Add season pages", not "Added…").
- Each PR description says what changed, how it was tested (which tests, or which manual run), and anything not yet verified.
- Update the docs (README feature table, ROADMAP checkboxes, DATABASE_SCHEMA, TECHNICAL_DECISIONS) in the same PR as the change.

## Licence

By contributing you agree that your contribution is licensed under GPL-3.0-or-later, the project's licence.
