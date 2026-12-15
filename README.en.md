# Tela Desktop

A desktop reader for [Tela](https://telaread.com) (Rust + [GPUI Kit](https://github.com/longbridge/gpui-kit)).

English | [简体中文](./README.md)

> **Current status (v0.5.0)**: **Chinese/English interface selected automatically, web updates followed, themed UI, on top of the real API v1 foundation** —
> the interface uses Chinese in Chinese locales and falls back to English elsewhere (override with `TELA_UI_LANG`),
> and the default translation language follows the locale; when a post changes on the web, the article
> that is open switches to the new `contentKey` after sync, and bookmarked pages re-check for updates
> when opened (or immediately with `Shift+R`).
> The interface has three built-in themes
> (Catppuccin Mocha / Latte, Paper) plus local TOML themes (icons, fonts, colors and borders all
> configurable), applied immediately and restored on next launch; underneath is the wired-up real
> API v1: OAuth 2.1 + PKCE login, refresh tokens stored in the OS credential store, full/incremental
> sync, an offline mutation queue, local-first reading of bodies/translations/images, one-click
> per-subscription offline caching, article recommendations and "My Recommendations", `Shift+B`
> bookmarking of any web page into "My Bookmarks", automatic pause of translation polling when
> offline, a terminal CLI, and an offline GUI demo.
> A local release build installs a desktop entry with one command
> (`packaging/linux/install-desktop-entry.sh`).
> The protocol follows the official [authorization.md](https://github.com/hutusi/tela/blob/main/docs/api/authorization.md)
> and [v1.md](https://github.com/hutusi/tela/blob/main/docs/api/v1.md) (read in full on 2026-10-28).
> See [`docs/real-api.md`](./docs/real-api.md) for implementation details.

## Quick start (real API)

Prerequisite: register a public native client with Tela and set its redirect URI to
`http://127.0.0.1/callback` (no port; any free port is used at runtime).

```bash
export TELA_CLIENT_ID=tela_app_…
# If you need the email: export TELA_SCOPES="write email"

cargo run -p tela-app -- login          # open the system browser, receive the auth code on a loopback port
cargo run -p tela-app -- sync           # push the offline queue, then pull the latest data
cargo run -p tela-app -- list           # subscriptions + unread counts
cargo run -p tela-app -- list --feed 1  # articles under one subscription
cargo run -p tela-app -- read 101       # read (marks as read on open; --no-mark-read disables it)
cargo run -p tela-app -- mark-read 101  # mark as read (queued offline and pushed immediately)
cargo run -p tela-app -- mark-unread 101
cargo run -p tela-app -- like 101       # like; --unlike removes it
cargo run -p tela-app -- status         # cursor, row counts, pending queue, cache counts, today's quota
cargo run -p tela-app -- logout         # revoke this device's token and clear local account data
```

The offline demo runs without any environment variables:

```bash
cargo run -p tela-app                    # opens the in-process mock side-by-side reader by default
cargo run -p tela-app -- demo --chapter mock-long
```

`tela-app --help` lists every subcommand; `status --offline` never touches the network.

### Environment variables

| Variable | Default | Description |
|---|---|---|
| `TELA_CLIENT_ID` | Built in at build time | Release packages already embed the public client id; local builds/debugging can override it |
| `TELA_SCOPES` | `write` | `read` / `write`, optionally with `email`; a `read` token cannot mark as read or like |
| `TELA_API_BASE_URL` | `https://api.telaread.com` | API base URL |
| `TELA_AUTH_BASE_URL` | `https://telaread.com` | Authorization site |
| `TELA_DB` | See below | SQLite path |
| `TELA_UI_LANG` | Follows the system locale | Interface language override: `en` / `zh` / `zh-Hans` / `zh_CN` …; `auto` restores automatic selection |
| `TELA_LANG` | Follows the system locale | Default translation language for the GUI: `zh-Hans` in Chinese locales (`zh-Hant` for traditional Chinese regions), `en` everywhere else; an explicit value wins. The CLI still uses its global `--lang` (default `zh-Hans`) |
| `TELA_TOKEN_STORE` | `keyring` | `memory` / `ephemeral` are only for tests or temporary sessions; they expire on exit |
| `TELA_DEMO` | (unset) | The GUI uses the real API (login mode) by default; `1`/`true`/`yes`/`on` enters demo mode |
| `TELA_DEV_SEED` | (unset) | Whether demo wiring seeds demo data when the DB is empty; `0` disables it |

The default `TELA_DB` path is platform-specific: `$XDG_DATA_HOME/tela/tela.db` (when
`XDG_DATA_HOME` is set); `%APPDATA%\tela\tela.db` on Windows; otherwise
`$HOME/.local/share/tela/tela.db`.

#### Interface language

The GUI chooses its interface language from the system locale, in this order:
`LC_ALL` → `LC_MESSAGES` → `LANG` → `LANGUAGE`:

- `zh*` locales (for example `zh_CN.UTF-8`, `zh_TW.UTF-8`): Chinese interface
  (Simplified Chinese strings); the default translation language is `zh-Hans`,
  or `zh-Hant` for traditional Chinese regions;
- any other language, `C` / `POSIX`, or none of these variables set: English
  interface, with `en` as the default translation language.

Set `TELA_UI_LANG` to force the interface language (`en`, `zh`, `zh-Hans`, `zh_CN`, …;
`auto` restores automatic selection). `TELA_LANG` controls the translation language
independently. The AppImage and macOS app follow the same rule.
The terminal CLI (`tela-app`) still prints Chinese messages, though `--lang` selects
the translation language.

## Terminal CLI

`tela-app --help` is the authoritative usage reference; every subcommand accepts three global options:

| Option | Default | Description |
|---|---|---|
| `--lang` | `zh-Hans` | Translation language: `zh-Hans` / `zh-Hant` / `en` / `fr` |
| `--view` | `compare` | Reading view: `original` / `compare` / `translation` |
| `--page-size` | `20` | Paragraphs per page |

| Subcommand | Common options | Description |
|---|---|---|
| `login` | `--no-browser` / `--ephemeral` | Browser authorization; do not auto-open the browser, or keep the refresh token in memory only |
| `logout` | — | Revoke the device token and clear local account data (body/translation/image caches are kept) |
| `sync` | `--full` / `--types articles,states` | Push the offline queue, then pull; `--full` drops the cursor and starts over |
| `list` | `--feed <id>` / `--unread` | List subscriptions; or list one subscription's articles, unread only |
| `read <id>` | `--translate` / `--no-mark-read` | Read an article; optionally request translation first, or disable mark-as-read on open |
| `mark-read <id>` | — | Mark as read (queued and pushed immediately) |
| `mark-unread <id>` | — | Mark as unread |
| `like <id>` | `--unlike` | Like / unlike |
| `status` | `--offline` | Local cursor, row counts, pending queue, body/translation/image cache counts; adds quota when online |
| `meta` | — | Read server capabilities and limits anonymously |
| `demo` | `--chapter <key>` | Offline demo reader; needs no account or network |

Running without a subcommand is equivalent to `demo`. The interactive reader supports: `n`/`next`
next page, `p`/`prev` previous page, `r`/`retry` retry, `o`/`original` original text, `c`/`compare`
side-by-side, `t`/`translation` translation, `q` quit.

`demo --chapter` accepts a body key as well as scenario aliases:

- `mock` / `normal` / `mock-normal`
- `mock-long` / `long`
- `mock-empty` / `empty`
- `mock-partial` / `partial`
- `mock-no-translation` / `no-translation` / `untranslated`

## Build and test

Prerequisites: Rust stable ≥ 1.100 (gpui-kit 1.0's macros use `str::trim_prefix`, stable only since
1.100; verified locally with `rustc 1.100.1` / `cargo 1.100.1`; the workspace declares
`rust-version = "1.100"`). `reqwest` uses rustls (aws-lc-rs), so the first build needs
`cmake` and a C compiler; Linux also needs `pkg-config`.

```bash
cargo build --workspace --locked                          # build
cargo test --workspace --locked                           # all tests (including real API fixture contracts)
cargo run -p tela-app -- --version                        # tela-app 0.5.0
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

These 5 commands map one-to-one to CI ([`.github/workflows/ci.yml`](./.github/workflows/ci.yml)).

Online smoke test of the real API (no token needed):

```bash
TELA_TOKEN_STORE=memory TELA_DB=tmp/smoke.db cargo run -p tela-app -- meta
```

## GUI

GUI dependencies are **not compiled by default**: `tela-gui` requires an explicit `--features gui`,
so machines without Wayland/Vulkan system libraries can still run the default checks above.

```bash
# Default: real API (login mode). When logged out the sidebar shows "Sign in to Tela"; after
# signing in it syncs automatically
cargo run -p tela-app --features gui --bin tela-gui --locked

# Demo data (no account needed): --demo; an empty DB is seeded with 2 subscriptions / 4 articles
TELA_DB=target/tela-gui.db \
  cargo run -p tela-app --features gui --bin tela-gui --locked -- --demo

# Local debugging against the real API: temporarily override client id / DB path
source tmp/tela.env                 # local client id / DB path (not committed)
cargo run -p tela-app --features gui --bin tela-gui --locked
scripts/tela-gui-real.sh --check    # headless data smoke test (reads tmp/tela.env + real wiring)
```

Release builds compile the public client id into the binary (`.github/workflows/release.yml`
injects it from the `TELA_CLIENT_ID` repository variable), so unpacked users start in login mode by
default; the `TELA_CLIENT_ID` environment variable can still override it.

### Window and layout

- Default window 1100×720, minimum 880×560; titled `Tela Desktop`, and closing the last window quits the app.
- Three columns: subscription list on the left (260 px), the current subscription's articles, "My Recommendations" or "My Bookmarks" in the middle (340–360 px), and the reading panel on the right (responsive).
- The top-left is the "TelaRead" brand; clicking it opens <https://telaread.com> in the system browser. Below it is the current subscription status.
- Above the subscription list are the "My Recommendations" and "My Bookmarks" entries, each showing its item count; clicking one switches to that list.
- Each subscription row shows its title, unread count, feed URL and a "Cache" button; the selected row is highlighted, and clicking anywhere on the row switches subscription.
- The middle list header shows the current subscription title and article count; each article shows its title, unread marker, publish date and summary.
- The bottom of the sidebar shows the subscription count, total unread count and the account panel.
- Empty subscriptions and list load failures show the corresponding empty/error state; failing to open the TelaRead homepage also shows a notice in the sidebar.
- In real login mode, selecting an article or switching subscriptions (which automatically shows the first article) marks it as read immediately: local state changes first, then the change is pushed in the background; controlled by `reader.mark_on_open`.

### Reading panel

- With no article selected it shows "Select an article to start reading"; empty chapters, loading and load failures each have their own state page.
- The `↗` next to the title opens the original article in the system browser; a failure is shown below the title.
- The top shows the translation status (ready / translating / partially missing / no translation yet) and the total paragraph count, with three view buttons on the right: `Original | Compare | Translation`; there are no page numbers and no "Previous / Next" buttons.
- The compare view aligns original and translation block by block side by side; blocks without a translation fall back to the original text, and the status reports the number of missing paragraphs.
- The body renders block-level HTML (headings, quotes, lists, tables, links, code blocks, images); text is selectable.
- The whole article is rendered at once and scrolls continuously: hold `PgDn` or `↓` to read all the way to the end, which is marked with "— End of article —"; `PgUp` / `↑` scroll back up without jumping at page boundaries or resetting the position.
- Without a translation it automatically requests one from the server and polls; once available it is written back to the local cache and later opens no longer request it. When today's quota is exhausted or the author has disabled translation, a notice appears below the title and the original text keeps showing.
- Article bodies are cached by `contentKey`: when a post is updated on the web and Tela re-extracts it, the `contentKey` changes, and after the next sync (startup, marking read, `Shift+R`, …) the article that is open switches to the new body automatically — no restart or re-selection needed.
- Switching views keeps the current reading position; load failures show error details and a "Retry" button, and the `r` shortcut does the same.

### Recommendations

- The "Recommend" button next to the reading panel title opens a modal: optionally write a note (up to 500 characters) and submit; for an already recommended article the button shows "Recommended", and reopening it lets you edit the note or "Remove recommendation".
- A recommendation is first written to the local DB and entered into the offline queue, so the UI updates immediately; a sync is then attempted automatically, and the queue is kept if the network fails.
- "My Recommendations" lists all non-withdrawn recommendations in reverse chronological order, showing article title, blog, date and note; clicking an entry opens the article, and "Remove" on the right can also withdraw the recommendation.
- Recommending and withdrawing both require the `write` scope; with a read-only token the modal stays open with a clear error and never pretends to succeed.
- Real recommendation rows come from `/v1/sync`; changes made on the web or another device appear in the list after the next sync.

### Bookmarking a web page (Shift+B)

- Press `Shift+B` anywhere to open the "Bookmark web page" modal: enter a URL (a bare `example.com/post` works — `https://` is added, and a URL already in the clipboard is prefilled), then press Enter or click "Bookmark".
- The download runs on a background thread and produces **Markdown + images**:
  1. `dom_smoothie` (a Readability.js port) extracts the body, title, site and language;
  2. the body is cleaned locally (hidden nodes, lazy images, whitelisted tags, absolute URLs) and converted to Markdown with `htmd` (a turndown.js port);
  3. body images are downloaded into `cached_images` under their original absolute URLs, and the Markdown keeps those links;
  4. the Markdown body is written to the local `documents` table. Offline browsing renders it back into block HTML with `pulldown-cmark` and reads images from the local cache.
- "My Bookmarks" lists entries newest first with title, site, date, image count and URL (the list header also has a "＋ 收藏" / "+ Bookmark" entry); clicking one opens it in the reading panel, "Refresh" on the row re-fetches the page, and "Remove" deletes it (together with its Markdown body). Bookmarking the same URL twice keeps a single entry and refreshes its content.
- **Web updates reach the local cache**: opening a bookmark shows the local Markdown immediately and re-fetches the page in the background (at most once every 60 seconds per bookmark); if the body or title changed, the old copy in `documents` is replaced and the reading panel refreshes, otherwise nothing changes. When offline or when the fetch fails the old body is kept, so offline reading still works. Press `Shift+R` (anywhere in the reading panel) or click "Refresh" on the bookmark row to check right away.
- Bookmarks are **local data**: they are not part of `/v1/sync`, survive sign-out and account switches, and work without being signed in.
- The modal shows download progress and the failure reason (invalid URL, non-HTML response, timeout, …); on failure it stays open so the URL can be fixed and retried. Body extraction is heuristic: video pages and login-gated pages may yield nothing, in which case the modal reports that no readable body was found.
- **Per-site fetching**: `mp.weixin.qq.com` redirects desktop user agents to a "环境异常 / complete the verification" page, so WeChat articles are fetched with the in-app WeChat browser user agent and only the `#js_content` body container is used. If a site still returns a verification page or login wall, the modal reports "this page requires human verification" instead of **saving the verification page as an article**.
- Body images also honour `data-src` / `data-original` / `data-lazy-src` (lazy-loaded images on WeChat, Zhihu, …); invisible nodes (`display:none` / `hidden`) are skipped entirely, so WeChat's hidden `unset` markers around subheadings no longer leak into the text.
- **X (Twitter) posts** are extracted structurally: the full long-post text (`note_tweet`) comes from the page's SSR data, the title is the first line of the post (truncated when long), and the body is split into paragraphs; a quoted post is appended as a blockquote. UI chrome such as "Post / Log in / Sign up" or an "Author on X" title never leaks into the article.
- Bookmarked pages have no translation, so the reading panel shows the original only (no `Original | Compare | Translation` switcher); the `↗` next to the title still opens the original URL.

### Themes

- The bottom of the sidebar has a "Theme · current name" entry that opens the theme picker: built-in **Catppuccin Mocha** (dark), **Catppuccin Latte** (light) and **Paper** (warm paper, serif body text and book icons).
- A theme is one set of three kinds of configuration: **icons** (feed, bookmark, article, recommendation, buttons, open-original, cache, add, remove, refresh, theme entry), **fonts and colors** (UI/body/heading/mono fonts, body size, line height, paragraph gap, and heading/link/code/quote/selection colors), and **border decorations** (borders, dividers, focus).
- Selecting a theme applies immediately and writes `<data dir>/ui.toml`; the next launch starts with that theme on the first frame (no flash of the default palette). Themes are local settings and are never synced to the account.
- To create one, drop a TOML file at `<data dir>/themes/<id>.toml`; the file name is the theme id, and the same id overrides the built-in theme. "Rescan" in the picker reloads files without a restart; a broken file is reported at the bottom of the picker and never prevents startup.
- The full format (icon names, fonts, colors, border fields and ranges) is in [docs/themes.md](./docs/themes.md) (Chinese).

### Offline cache and loading strategy

- **Local first**: bodies, translations and images are written to SQLite after the first successful fetch; opening the same article later reads the cached body, translation and images directly, without calling `/v1/bodies`, `/v1/translations` or `/img/…` again.
- There is a "Cache" button to the right of each blog name: one click caches all uncached bodies, translations and images for that subscription in the background. The button shows `3/12`, `Cached`, `N pending` (translations still being generated) or `Retry` (failure / images incomplete); caching runs in the background without blocking reading, does not switch subscriptions as a side effect, and start/finish/failure notices appear at the top of the sidebar.
- Batch caching skips articles that are already complete; even if an article's body/translation are cached, it still fills in any missing images.
- **Automatic offline detection**: after a network-layer request fails (`TelaError::Net`) the app marks itself offline and the reading panel pauses translation polling, no longer repeatedly requesting `/v1/translations/...`; while waiting for a translation it only performs a lightweight `GET /meta` liveness check about every 10 seconds, and resumes automatically when the network returns.
- Offline, cached bodies, translations and images remain readable as usual; uncached images are filled in the next time the article is opened online or "Cache" is clicked again. Clicking "Cache" while offline first checks liveness, and if it still fails it reports failure quickly instead of timing out per article.
- The cache is not tied to the current account: signing out or switching accounts never deletes body/translation/image caches.

### Account and login

- In real mode when logged out, the bottom of the sidebar shows "Sign in to Tela"; clicking it opens a browser to complete OAuth authorization.
- While waiting for authorization it shows the authorization URL with "Open authorization page / Copy link / Cancel"; if authorization fails you can "Retry sign-in".
- When logged in it shows `@handle` and the scope, plus the local DB path, and offers "Sign out".
- With a read-only (`read` scope) token the GUI never attempts mark-as-read or write operations; the CLI's write commands require the `write` scope and work again after re-authorization.
- After a successful sign-in it syncs and refreshes the list automatically; when already logged in at startup it also syncs once first (if the network fails it keeps reading the local DB).
- If the credential store is unavailable (Keychain / Secret Service locked, etc.) the reason is shown in the sidebar and reading local caches is unaffected.
- If `TELA_CLIENT_ID` is missing, the sidebar says so and the startup sync is skipped; set it and restart to sign in.

### Keyboard shortcuts and mouse

- Global: `j` / `k` next / previous article; `Shift+J` / `Shift+K` next / previous blog; `Shift+B` bookmark a URL (opens the "Bookmark web page" modal); `Shift+R` refresh the current content (re-fetch a bookmark, re-sync an article; a web update then reaches the local cache).
- Reading: `Ctrl+R` toggle reading mode (collapse the subscription and article lists; the article column becomes 70% of the window width and stays centred); `o` original, `c` compare, `t` translation, `↑` / `↓` scroll line by line, `PgUp` / `PgDn` scroll by viewport (one continuous article, no page switching), `r` retry (read the local cache), `Shift+R` refresh from the source.
- Mouse: click a subscription/article to switch, scroll wheel to scroll, body text selectable; the "Theme" entry at the bottom of the sidebar opens the theme picker.

### Demo mode

- `--demo` or `TELA_DEMO=1` uses the in-process mock, requiring no account or network.
- An empty DB is seeded with 2 subscriptions and 4 articles (normal / long chapter / no translation / already read), covering the three views, long-article continuous scrolling, fallback without translation and the read state; `TELA_DEV_SEED=0` disables seeding.
- The demo data also includes 1 recommendation so you can inspect the "My Recommendations" list directly; demo mode has no account, so recommending/withdrawing shows that sign-in is required (write operations never hit the DB).
- The demo data has no bookmarks (bookmarks come from URLs the user submits); pressing `Shift+B` and bookmarking a real URL still works (network required) and is stored in the same local DB.

### Current limitations

- Themes are selectable (built-in dark/light/paper plus local theme files), but there is no font-size / line-width slider settings page; size and line height are currently edited in the theme file.
- Only per-subscription article lists exist; there are no cross-subscription Unread / Today / Liked views.
- There is no periodic background sync; currently it syncs once at startup and again after sign-in, mark-as-read and similar actions.
- There is no search, Discover, folders, highlights/notes, OPML or auto-update entry point.
- Recommendations are only managed in "My Recommendations"; there is no member profile or public recommendations page.
- Bookmark body extraction is heuristic: it does not parse `srcset` / `<picture>` and does not run page scripts, so login-gated, client-rendered or human-verification pages may yield no body text (a clear error is shown instead of saving an empty article). An X post saves the root post plus its quoted post, not the whole thread.
- Markdown is already the canonical stored format for bookmarks, but there is no "Export Markdown" UI yet; non-HTML files (PDF/DOCX/PPTX) are not supported yet (a later `markitdown-core` step). Bookmarks have no cloud sync.
- The cache has no size limit, usage statistics or cleanup entry point; for now you can only delete the local DB file manually.
- Images only parse `<img src>`, not `srcset` / `<picture>`.

```bash
# GUI tests (headless; no DISPLAY/WAYLAND_DISPLAY needed)
env -u DISPLAY -u WAYLAND_DISPLAY \
  cargo test -p tela-ui --features gui-test --locked

# Headless data-path smoke test (used by CI)
TELA_DB=target/ci-gui.db TELA_DEV_SEED=1 \
  cargo run -p tela-app --features gui --bin tela-gui --locked -- --check
# → tela-gui check: mode=demo feeds=2 articles=4 unread=3 recommendations=1 bookmarks=0
```

![S3 three-column layout + side-by-side reading](docs/images/gui-s3-reader.png)

![S8 My Bookmarks + reading a bookmarked page](docs/images/gui-s8-bookmarks.png)

![S8 Shift+B bookmark modal](docs/images/gui-s8-bookmark-dialog.png)

More screenshots and per-item acceptance commands are in [`docs/gui_acceptance.md`](./docs/gui_acceptance.md).

## Local cache and offline data

SQLite uses schema v6 (opening an older DB only adds tables and never loses existing data):

| Table | Contents |
|---|---|
| `meta` | Schema version, sync cursor, language, row types, account handle |
| `sync_rows` | Sync rows for subscriptions/articles/titles/states, stored as wire JSON by `(entity, row_key)` |
| `pending_mutations` | Offline write queue: `mid` + `at` + mutation JSON |
| `bodies` | `contentKey` → immutable body object JSON |
| `cached_translations` | `(contentKey, lang)` → translation status + readable translation object JSON (including pending/none snapshots) |
| `cached_images` | Image URL → raw bytes BLOB |
| `bookmarks` | Pages bookmarked with `Shift+B`: URL, title, site, excerpt, body key, image count, bookmarked-at |
| `documents` | Markdown body of bookmarked pages (`content_key` → markdown + language + updated-at) |

- Opening an article reads local data first; only requests `/v1/bodies` when the body is missing, and checks translation status only when there is no translation snapshot.
- Without a translation it sends `POST /v1/translations` on demand and polls in the background; once complete it writes to the cache.
- A bookmarked page's Markdown body lives in `documents` (key prefixed with `web-`) and its images in `cached_images`; the reader renders the Markdown into blocks and resolves images from the local cache. Such bodies have no remote translation, so the reading panel shows the original directly without querying translation state. Legacy block bodies stored in `bodies` by older versions are still readable.
- Images are downloaded with authentication via `ContentApi::load_image`, and the bytes are written to `cached_images`; the reading panel only caches decoded `Image` objects in memory, relying on SQLite across processes.
- Signing out / switching accounts clears sync rows and the pending queue but keeps `bodies` / `cached_translations` / `cached_images` and `bookmarks` (their content contains no account-private data); the snapshot reset from `sync --full` also leaves these caches untouched.
- There is currently no cache size limit, usage statistics or cleanup command; delete the DB file that `TELA_DB` points to when needed.

See [`docs/real-api.md`](./docs/real-api.md) for detailed fields and migration notes.

## Architecture

Dependencies flow in one direction: `tela-app → {tela-ui, tela-sync} → {tela-store, tela-content, tela-net} → tela-proto`.

| Path | Responsibility |
|---|---|
| `crates/tela-proto` | v1 wire types (14 sync tables, 17 mutation kinds, me/usage/meta), errors, read rules |
| `crates/tela-store` | SQLite schema v6: rows, opaque cursor, offline queue, body/translation/image caches, web bookmarks and Markdown bodies |
| `crates/tela-sync` | Pull orchestration (reset/more/retry), push queue, state snapshots |
| `crates/tela-net` | OAuth PKCE, loopback callback, OS credential store, Bearer client, error mapping |
| `crates/tela-content` | Body/translation models, `/v1/bodies`, translation status and objects, image byte interface, page fetching and body extraction (`webpage`) |
| `crates/tela-ui` | Pure view models (`shell`/`reader/*`) + GPUI views (`gui/*`) |
| `crates/tela-app` | Wiring (`services.rs`), local cache layer (`content_cache.rs`), terminal CLI, GPUI entry point |
| `tests/fixtures/api/` | Official v1 sample response bodies (sync/mutations/me/usage/meta/translation) |
| `tests/fixtures/content/` | Body and translation object fixtures (including image URLs) |
| `packaging/` | Packaging assets for releases: `macos/` (`Info.plist` + icon), `linux/` (AppRun + `.desktop` + icon + local desktop-entry installer) |

### Key semantics

- **The cursor is opaque**: it is persisted in the same transaction as the rows; when changing language or row type the client deliberately starts over from a snapshot.
- **Offline queue**: `pending_mutations` persists `mid` and `at` across processes; failures are resent as-is, and the whole batch is dropped once there is a response.
- **Read state**: determined by the documented 5-level priority (`readAt` → `markedUnread` → watermark → 30 days → unread).
- **Tokens**: the access token lives only in memory; the refresh token goes only into Keychain / Credential Manager / Secret Service.
- **Bodies**: immutable objects cached by `contentKey` in the `bodies` table, re-readable offline.
- **Translations and images**: cached by `(contentKey, lang)` and image URL respectively; readable offline after the first load, and the batch cache button prefetches translations and images together.
- **Offline detection**: a failed request marks the app offline; offline it pauses translation polling and only does a low-frequency `/meta` liveness check, resuming automatically when the network returns, with no manual switch.

See [`docs/real-api.md`](./docs/real-api.md) for a fuller interface mapping, error codes and security notes.

## Local release build and desktop entry (Linux / Omarchy)

To run a release build locally instead of publishing, one command is enough:

```bash
./packaging/linux/install-desktop-entry.sh             # build release + install desktop entry
./packaging/linux/install-desktop-entry.sh --no-build  # reinstall entry only (reuse binaries)
./packaging/linux/install-desktop-entry.sh --uninstall # remove entry (keeps target/ and DB)
```

Then on Omarchy press `SUPER + SPACE` (launcher) → type `tela` → Enter; the menu also gains a
"Tela Desktop" item. The script produces four things:

| Artifact | Purpose |
|---|---|
| `target/release/tela-gui` + `tela-app` | the actual binaries (`--features gui --bin tela-gui`) |
| `~/.local/bin/tela-desktop` | launcher: probes local proxy, sources `tmp/tela.env`, logs output, builds on demand |
| `~/.local/share/applications/tela-desktop.desktop` | desktop entry (`StartupWMClass=tela-desktop`, matching GPUI's `app_id`) |
| `~/.local/share/icons/hicolor/512x512/apps/tela-desktop.png` | icon |

- Log: `~/.local/state/tela-desktop.log` (the launcher has no terminal, so failures only show up there).
- Debug build: `TELA_PROFILE=debug tela-desktop`; different repo path: `TELA_PROJECT_ROOT=/path/to/repo tela-desktop`.
- Manual equivalent: `cargo build --release -p tela-app --features gui --bin tela-gui --locked`.
- To make `SUPER + SPACE` launch Tela **directly** (instead of opening the launcher), add
  `o.bind("SUPER + SPACE", "Tela", "tela-desktop")` to `~/.config/hypr/bindings.lua`
  (either that or the default `omarchy-menu toggle`; binding both conflicts).

## Release

Releases are automated by [`release.yml`](./.github/workflows/release.yml):

```bash
# after removing the v prefix, the tag must equal tela-app's version in Cargo.toml
# the TELA_CLIENT_ID repository variable must be configured before building (release packages embed it)
git tag -a v0.5.0 -m "Tela Desktop v0.5.0"
git push origin v0.5.0
```

After pushing the tag:

1. Validate the tag/version and run the full test suite on Linux;
2. Build `tela-app` and `tela-gui` natively on `ubuntu-24.04`, `windows-latest`, `macos-15` (Apple Silicon) and `macos-15-intel` (Intel);
3. Produce the following artifacts (each with a `.sha256`):
   - Linux: `tela-desktop-<tag>-x86_64-unknown-linux-gnu.tar.gz` and
     `tela-desktop-<tag>-x86_64-unknown-linux-gnu.AppImage`;
   - Windows: `tela-desktop-<tag>-x86_64-pc-windows-msvc.zip`;
   - macOS: `tela-desktop-<tag>-aarch64-apple-darwin.zip` and
     `tela-desktop-<tag>-x86_64-apple-darwin.zip` (containing `Tela.app`);
4. Create the GitHub Release (with auto-generated release notes).

Pre-releases use a hyphenated tag and are automatically marked as prerelease:

```bash
git tag -a v0.5.0-rc.1 -m "Tela Desktop v0.5.0-rc.1"
git push origin v0.5.0-rc.1
```

### Linux packages: tar.gz and AppImage

Both ship the same binaries (`tela-gui` + `tela-app`). System libraries (Wayland / Vulkan /
fonts / X11 keyboard) come from the distribution; the AppImage additionally bundles a few
libraries that desktops do not necessarily have (`libxkbcommon-x11` and friends). Both are
built on Ubuntu 22.04 and therefore require glibc ≥ 2.35.

```bash
# tar.gz: unpack and run
mkdir -p ~/.local/tela
tar -xzf tela-desktop-v0.5.0-x86_64-unknown-linux-gnu.tar.gz -C ~/.local/tela
~/.local/tela/tela-gui

# AppImage: a single file, just make it executable
chmod +x tela-desktop-v0.5.0-x86_64-unknown-linux-gnu.AppImage
./tela-desktop-v0.5.0-x86_64-unknown-linux-gnu.AppImage
```

- AppImages need FUSE2 to mount: `sudo pacman -S fuse2` on Arch,
  `sudo apt install libfuse2t64` on Debian/Ubuntu.
- The AppImage bundles `libxkbcommon-x11`, `libxkbcommon` and `libxcb-xkb`; the tar.gz uses
  the system copies, so it needs `libxkbcommon-x11` installed
  (Debian/Ubuntu: `sudo apt install libxkbcommon-x11-0`).
- Without FUSE (containers, minimal systems) you can extract and run:
  `APPIMAGE_EXTRACT_AND_RUN=1 ./tela-desktop-….AppImage`, or
  `./tela-desktop-….AppImage --appimage-extract` followed by `squashfs-root/AppRun`.
- Packaging lives in `packaging/linux/` (`AppRun` + `.desktop` + icon); before packaging,
  `release.yml` smoke-tests the artifact with `--check --demo`.

### The Windows package is "unpack and run"

The Windows exe statically links the MSVC/C runtime (see `crt-static` in
[`.cargo/config.toml`](./.cargo/config.toml)), so after unpacking you can just double-click
`tela-gui.exe`; there is **no need** to install the Visual C++ Redistributable separately.
Before packaging, `release.yml` scans both exes' import tables and fails the build if
`VCRUNTIME140.dll` / `MSVCP140.dll` are reintroduced.

Double-clicking starts in **login mode** (the release package embeds the public client id): click
"Sign in to Tela" at the bottom of the sidebar, complete authorization in the browser, and the token
goes into Windows Credential Manager while data lands in `%APPDATA%\tela\tela.db`.
To browse demo data offline, use `tela-gui.exe --demo`.

> A failed startup has no console output; the reason is written to `%APPDATA%\tela\tela-gui-error.log`.

> **The v0.2.0 Windows package did not use a static CRT**: double-clicking it reports
> `VCRUNTIME140.dll was not found`. Use v0.2.1 or later instead.

### macOS package: Tela.app with an ad-hoc signature

The zip contains a real app bundle (`Tela.app`, with an icon, Dock icon and menu bar) plus the
`tela-app` command-line binary. It is signed ad-hoc (`codesign -s -`) — **no Apple Developer
certificate and no notarization** — so Gatekeeper still blocks the first launch:

1. Unzip and drag `Tela.app` into Applications;
2. Double-clicking shows "cannot be opened"; click Done;
3. Open System Settings → Privacy & Security, find the Tela entry near the bottom, click
   "Open Anyway" and confirm. After that, double-clicking works normally.

> Since macOS 15 (Sequoia) the old "right-click → Open" bypass no longer works; step 3 is required.
> You can also drop the quarantine attribute directly:
> `xattr -dr com.apple.quarantine /Applications/Tela.app`.

Removing that step entirely requires Developer ID signing plus notarization (an Apple Developer
Program membership, $99/year); the current pipeline does not do it. `release.yml` only signs
ad-hoc and runs `codesign --verify` on the artifact — an `spctl` verdict of rejected is expected.

There is no console output on startup; failures are logged to
`~/.local/share/tela/tela-gui-error.log` (next to the database). For demo data:
`open -a Tela --args --demo`.

## Documentation

| Document | Contents |
|---|---|
| [Changelog](./CHANGELOG.md) | Notable desktop changes by version |
| [Themes](./docs/themes.md) | Theme file format, built-in themes, icon/font/color/border fields and where they are stored (Chinese) |
| [Real API integration](./docs/real-api.md) | OAuth, sync/push, bodies/translation, exit codes, tests and next steps |
| [Remaining work inventory](./docs/remaining-work.md) | Per-item status against M0–M5 and P0/P1, estimates and the next batch of slices |
| [API proposal (historical)](./docs/api-proposal.md) | Research and proposal before the public server API; the official v1 docs are authoritative |
| [Architecture design](./docs/architecture.md) | Processes/threads, crate layout, SQLite, sync/reducer, rendering pipeline |
| [Product design](./docs/product-design.md) | Target users, feature scope, key screens, roadmap |
| [Development plan](./docs/development_plan.md) | Phases/slices, interface contracts, acceptance commands |
| [GUI acceptance](./docs/gui_acceptance.md) | S0–S8 deliverables, verified commands, screenshots |

## Research baseline

- `hutusi/tela` @ `f57fa6f` (2026-10-25); API docs read in full on 2026-10-28
- `longbridge/gpui-kit` @ `9c586e3` (`gpui-kit 1.0.0`, official GPUI `0.3.0`)

## Next steps

1. Periodic sync and automatic list refresh in the GUI (a sync round already runs before the window opens; `AppServices::sync_once` is reusable);
2. Unread / Today / Liked lists and "mark all read + undo";
3. UI for highlights, folders, following and OPML;
4. Discover / sites / profiles / search (public read-only; `lang` is mandatory);
5. Cache management (size limit, usage statistics, cleanup entry point), a reading settings page (font-size/line-width sliders) and auto-update.

## Disclaimer

This is a personal/community project and is not affiliated with Tela. Use of the name, icons and
content requires the author's permission.

## License

The code is released under the dual **MIT OR Apache-2.0** license, see `LICENSE-MIT` and
`LICENSE-APACHE`. Tela's name, icons and content are not covered by this license and require the
author's permission to use.
