# OwnNAS for Android

A native Android app (Kotlin, Jetpack Compose, Material 3) for OwnNAS servers. The networking
and, later, sync run in Rust: `crates/ownnas-core` is the client library shared with the
`ownnas-sync` CLI, and `crates/ownnas-ffi` exposes it to Kotlin through
[UniFFI](https://mozilla.github.io/uniffi-rs/).

What works now:

- Several servers, each signed in with a token encrypted by an Android Keystore key. For an
  account with two-factor sign-in, a code field appears after the password (the authenticator
  app's six digits, or a recovery code); the token keeps the phone signed in, so the code is not
  asked for again until it expires.
- Folders with thumbnails and pull to refresh, shown as the web app's layouts (the view button
  in the top bar): List, Icons (square tiles, small to large), Masonry (photos keep their shape),
  and Columns (the folders above as columns beside this one), which needs a wide window: the
  phone on its side or a foldable unfolded. The layout is remembered separately for narrow and
  wide windows, so unfolding or turning the phone switches to the wide one by itself, and tiles
  fill the extra width. Selecting, the ⋮ menus, and every action work in each layout.
- Themes: the web app's 25 themes (the palette button on the server list), or the phone's own
  Material You colours from the wallpaper. The choice is remembered on the phone.
- Search (the magnifier in a folder): names, tags, and the words inside documents, PDFs, and
  pictures in that folder and below, as the web app's search box finds them.
- Open a file in the app that handles its type, or share it, with download progress.
- Upload photos and videos (the system photo picker) or any files (the system file picker).
  Uploads use the web app's endpoint (`POST /api/upload`): when a name is taken the app asks
  with the same choices (overwrite, keep both, archive older, archive existing, ignore), and
  the activity log records them the same way. Files stream from the picker, show progress,
  and can be cancelled.
- Scan documents (the + button): Google's document scanner (ML Kit, run by Google Play
  services, which downloads it the first time) finds the page's edges, takes the photo when the
  page is steady, straightens it, and offers crop and rotate, filters (colour, greyscale, black
  and white), removing stains and fingers, more pages, and importing photos from the gallery.
  The scan is then named ("Scan 2026-11-12 14.30" by default) and uploaded as one PDF or a JPEG
  per page. Phones without Google Play services cannot scan. A scan is never lost on the way:
  Upload copies it into the app's own storage (an outbox, not the cache) and keeps it until the
  server confirms it holds the whole file (its size is checked), and only then deletes it here.
  A name already taken gets a new one rather than replacing anything. When it cannot go, a bar
  says how many scans wait and why; a background job sends them as soon as there is a network,
  even with the app closed, trying again later after each failure. Tap the bar to send now,
  share a scan elsewhere meanwhile, or delete it.
- New folder, rename, and move to the server's Trash (restorable from the web app).
- Select several files and folders: long-press a row (or "Select" in its ⋮ menu), tap more,
  or select all. The bar below offers Share, Move to…, Copy to…, and Trash (Restore and
  Delete in the Trash), and More has Rename, Duplicate, Tag…, Compress to ZIP, Extract (an
  archive), and New folder with the selection. Move and copy choose the destination in a
  folder picker that can make new folders; when a name is taken there the server keeps both.
  Each row's ⋮ menu has the same actions for that item alone.
- Copy, cut and paste: Cut and Copy are in the selection bar; then "Paste … here" in the
  folder's ⋮ menu, or "Paste … into it" in a folder's own ⋮ menu. "Paste from the phone's
  clipboard" uploads files copied in another app, or saves copied text as a .txt file.
- More actions on selections, as in the web app: Protect from deletion (for folders: the
  folder itself, or everything in it) and Allow deletion; Compress to ZIP, TAR.GZ, TAR.XZ, or
  TAR, and Extract here; photos: Convert to (JPEG, PNG, WebP, GIF, BMP, TIFF) and Resize
  (Small to 4K, half, quarter; as copies or in
  place); PDFs: Join, Extract pages, Split into pages, Rotate pages; Versions (restore or
  delete an earlier version); Add to album. Inside the Trash, the folder menu empties it.
- Convert video (format, size, speed, sound), followed on the server with progress and Stop.
- The folder's ⋮ menu: New file (text, Markdown, Word, spreadsheet, and more), Folder size,
  Download as ZIP (to share), Bookmark this folder and Bookmarks…, and Show hidden files.
- Folder tools: Find duplicates (keeps the oldest copy of each by default; untick to keep
  more, then move the rest to the Trash), Sort into folders (by date taken, modified, or in
  the name; kind; extension; first letter; or your own pattern, with a preview and Undo), and
  Activity (what people did on the server lately).
  Servers started with `--readonly` show no write actions.

- Each signed-in server appears in the system file picker and the Files app, so any app can
  open, attach, save into, rename, and delete files there (`data/OwnNasDocuments.kt`).

- Terminals, for administrators when the server has them turned on: the list shows each
  terminal's coding-agent status, and a terminal opens in a native view with the web app's
  extra keys (Esc, Tab, Ctrl, Alt, arrows, …). Drag to scroll back, pinch to resize the text.
  Pasting a copied image or file, inserting one from the keyboard, or attaching one uploads
  it to the terminal's temporary folder and pastes its path, as the web terminal does.
  "File on the server…" in the same 📎 menu picks files (or a folder) already on the server
  and types their paths as the shell sees them (relative to the folder it is in now), to point
  an agent at them.
  Folder menus (a row's ⋮ and the folder's own ⋮) also offer "Open terminal here" and "Open
  Claude Code here" (and other agents an administrator allowed in the web app's Settings →
  Terminal → Agents), which start the agent in a new terminal in that folder. The
  terminal button shows how many terminals want attention, and folders with open terminals
  carry a badge in their agent's status color.
  The emulator and the WebSocket run in Rust (`crates/ownnas-core/src/terminal.rs`, using
  the `vt100` crate), so the iOS app can share them.

- Shortcuts tab: terminal shortcuts open a terminal in a server folder and run a command
  there (such as `tmux new -A -s main`), going back to the same terminal while it runs; and
  snippets, saved commands to run from the ⚡ button in any terminal.
- HTTPS with a private certificate: when a server's certificate is not publicly trusted, the
  app shows its SHA-256 fingerprint to compare with the one `ownnas serve` prints, and pins it
  once you confirm, or trusts the `ca.crt` from `ownnas tls generate` (which survives
  certificate renewals). Trust is stored per server and also covers terminals and the
  file picker.
- **Additional header** (on the sign-in screen): a name and value sent with every request, for a
  reverse proxy that asks for its own key or identification. The value is sealed with the
  Android Keystore, as tokens are.
- **Change address** (a server's ⋮ menu): when the server moves (a new IP or domain, or
  `https://` now), sign in at its new address. It stays the same server here, so photo backup,
  folder sync, shortcuts and scans waiting are kept. The app checks the new address leads to the
  same account on the same server (servers since 0.9.19 say which installation they are) and
  refuses otherwise.

- Two-way folder sync: from a server folder's menu, “Sync with this phone…” pairs it with a
  folder on the phone (DCIM, Documents, an SD card…). It runs the same Rust engine as
  `ownnas-sync`: deletions go to the server's Trash or to `.ownnas-sync/deleted` on the phone
  for 30 days, and edits on both sides keep both copies. Syncs run every 15 minutes with
  WorkManager while there is a network, and on demand from the Sync screen. Sync needs
  “All files access”, which the app asks for when you set one up.

Uploads from the + button run while the app is open.

## Build

Needs:

- Rust from rustup with the Android targets, and cargo-ndk:
  ```bash
  rustup target add aarch64-linux-android x86_64-linux-android
  cargo install cargo-ndk
  ```
- The Android SDK with NDK `29.0.14206865` (Android Studio → SDK Manager → SDK Tools).
- JDK 17 or 21 for Gradle. Android Studio's bundled JDK works:
  `export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"` on a Mac.

Then, from this folder:

```bash
./gradlew assembleDebug     # app/build/outputs/apk/debug/app-debug.apk
./gradlew installDebug      # onto the connected phone or emulator
```

Or open this folder in Android Studio and press Run.

Each build runs two tasks before compiling Kotlin:

- `cargoNdk<Variant>` builds `libownnas_ffi.so` for `arm64-v8a` and `x86_64` with cargo-ndk
  (`--release` for release builds). Cargo skips the work when nothing changed.
- `uniffiBindgen<Variant>` generates the Kotlin bindings (package `app.ownnas.core`) into
  `app/build/generated/uniffi/`.

Gradle finds `cargo` in `rust.bin` from `local.properties` if set, then in
`/opt/homebrew/opt/rustup/bin`, `/usr/local/opt/rustup/bin`, `~/.cargo/bin`, and `PATH`.
Android Studio started from the Dock does not see your shell's PATH, so set `rust.bin` if
cargo lives somewhere else.

## Trying it against a local server

The emulator reaches your computer at `10.0.2.2`, so a server started with
`--addr 127.0.0.1:8787` is `10.0.2.2:8787` in the app. For a phone on USB, forward the port
and use `localhost:8787`:

```bash
adb reverse tcp:8787 tcp:8787
```

On your own network, use the server's LAN or VPN address. Use `https://` for anything
reachable from outside it.

## Gallery

Each server has a Gallery (the picture button in a folder, or Gallery in a server's menu):
photos and videos by the day they were taken with a year scrubber on the right and "On this
day" above them, nested albums, people (when the server has faces switched on), places (photos
by the town they were taken in, named by the phone's geocoder), tags, and search in words or
"Find similar" (when smart search is on). The title chooses a workspace (Family, Work…) when
the server has some; the app remembers the one shown for each server. Long-press photos to add them to an album, tag them, hide them from
Photos, or (in a person) say they are not that person. Photos open full screen: swipe between
them, pinch or double-tap to zoom; videos open in the phone's player.

## Phone backups

"Back up this phone" (the cloud button on the main screen, or in the Gallery's menu) copies new
photos and videos to a server's media upload folder, which an administrator sets in the web app
(Settings → Gallery → Phone backups). Each phone gets its own folder, by year and month, and
photos keep their original dates. It runs hourly and soon after new photos appear (on Wi-Fi only,
unless switched off), never deletes anything, and skips what is already on the server.
