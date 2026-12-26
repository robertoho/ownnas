# OwnNAS

OwnNAS is a small web server you compile yourself. It shares one folder and its subfolders on your own network or VPN, with a username and password. Your files stay where they are; accounts, tags, and albums live in a SQLite file next to a thumbnail cache.

- **File browser:** upload, download, move, rename, a Trash, and earlier versions of saved files.
- **Previews:** photos (RAW, HEIC, Live Photos), video, music, PDFs, Office documents, e-books, 3D models, maps, and more. Text and spreadsheets can be edited in place.
- **Music player:** play a folder and its subfolders, or a playlist, in a bar that keeps playing while you browse, with a quick panel for the queue and the music played lately.
- **Search:** file names and the words inside documents and pictures, plus tags and comments, and files by size.
- **Photo gallery:** a timeline, nested albums that never move your files, places on a map, and workspaces (Family, Work, a customer…).
- **Smart photos:** optional search by description, similar photos, and faces grouped into people, all on your own machine.
- **Terminals in any folder:** open a shell in any folder of the NAS from a browser or phone, with status for coding agents like Claude Code.
- **Library tools:** duplicate finder, folder sizes, and disk health and temperatures.
- **Backups:** encrypted, scheduled backups of the library and OwnNAS's data to one or more destinations (a USB drive, Google Drive, an S3-compatible bucket, another computer over SFTP, or any rclone remote), each with its own schedule and keep rules, with restore from any snapshot.
- **Users:** several accounts, administrators, read-only accounts, accounts limited to some folders, and an activity log.
- **Sync and apps:** a two-way folder sync client, and native Android and iPhone apps with the gallery, search, and terminals.
- **Easy to run:** one binary for Windows, macOS, and Linux, HTTPS, and signed updates.

For a full walkthrough (thumbnails, media playback, tags, Trash, keyboard shortcuts, and more), see [DOCS.md](DOCS.md).

## Build

Install a C compiler as well as Rust. SQLite is compiled into the binary.

- Windows: Visual Studio Build Tools, or Visual Studio with the C++ workload
- macOS: Xcode Command Line Tools (`xcode-select --install`)
- Linux: `build-essential` (Debian/Ubuntu) or the equivalent `gcc` package

```bash
cargo build --release
```

The binary is `target/release/ownnas` (`ownnas.exe` on Windows). Copy that file to the machine that will host the folder. Build on each operating system you want to run it on.

On Linux, `./build.sh` builds the release binary. `./serve.sh` starts it using
`$HOME/Pictures` as the shared folder, `$XDG_DATA_HOME/ownnas` (or
`$HOME/.local/share/ownnas`) for its database, and `0.0.0.0:8787` as the listen
address. Override those defaults with `OWNNAS_ROOT`, `OWNNAS_DATA`, and
`OWNNAS_ADDR`. The server prompts in the terminal to create the first account;
you can also set `OWNNAS_USER` and `OWNNAS_PASSWORD` in the environment.

## Run

```bash
ownnas serve --root /path/to/library --username admin --password "a long passphrase"
```

On Linux, the equivalent script command is `OWNNAS_ROOT=/path/to/library ./serve.sh`.

On Windows PowerShell:

```powershell
.\target\release\ownnas.exe serve --root D:\media --username admin --password "a long passphrase"
```

Then open `http://127.0.0.1:8787`. From another device on the VPN, open `http://<this-computer-vpn-address>:8787`.

The library page can bookmark folders, remember recently opened files, search by name and file contents (text, PDF text, and OCR’d images when `tesseract` is available) and by size, measure a folder, download the current folder as a zip, and show an activity log. A file preview can move, duplicate, hash, step through images, and attach shared tags and comments (keyed by path, with size/mtime fingerprints so OwnNAS can warn when a file changed without dropping the notes; metadata follows OwnNAS rename/move/trash/restore).

**Find files by size.** The Size button next to Search sets a range (at least, at most, or both, in KB, MB or GB), or type it into Search: `size:>100MB`, `size:<2GB`, `size:>=1GB`, `size:<=500KB`, or a range with both ends included, `size:500MB..2GB` (`size:1GB..` and `size:..10MB` leave one end open). Sizes count in steps of 1024, as OwnNAS shows them. A size goes with the rest of the search (`holiday size:>1GB`) and, like any search, looks in the folder you are in and below. With a size, folders are left out, the largest files come first, and a size alone (no words) lists the files within it — the 100 largest — handy for clearing space. The results' Sort switches between best match, largest or smallest first, name, and newest. As you type, `size:` filters the folder you are in too. Search by size uses the file index, so a size with no words works once the library has been indexed. Agents get the same through the `search` tool (`min_size` and `max_size`, or `size:` in the query), and the `/api/search` endpoint takes `min_size` and `max_size` in bytes.

**Find files by format.** The Format button next to Search narrows it to kinds of file (Photos, Videos, Documents and more) or to any extensions, or type them: `ext:pdf`, or `ext:jpg,png` for either. Capitals don't matter, and `jpg` finds `.jpeg` files too. It goes with words, tags and a size (`invoice ext:pdf`, `holiday ext:mov size:>1GB`), also matches words inside files, and leaves folders out. Alone, it lists files of that format in the folder you are in and below, up to 100, once the library has been indexed. As you type, `ext:` filters the folder you are in too. The `/api/search` endpoint takes `ext`, and agents' `search` tool takes `extensions`.

The database and thumbnail cache default to `./ownnas-data/ownnas.db`. That folder must sit outside `--root`.

```bash
ownnas user add --username alice --password "another passphrase"
ownnas user list
ownnas user password --username alice --password "a replacement passphrase"
ownnas user remove --username alice
ownnas serve --root D:\media --readonly
ownnas serve --root D:\media --addr 0.0.0.0:8787 --open
```

On the first start, when the database has no accounts, OwnNAS asks in the terminal for anything you left out: the shared folder, the username, and the password. Pass `--root`, `--username`, and `--password` to skip those prompts. `--username` is ignored once an account exists.

See `ownnas serve --help` for the full flag list and examples.

### Starting the indexes again

Search, the Gallery, and the duplicate finder use indexes in `ownnas-index.db`, which OwnNAS builds by reading the library. To delete them and have them built again, stop the server and run:

```bash
ownnas reset-index --data <data folder>          # the indexes only
ownnas reset-index --data <data folder> --all    # also thumbnails and text read by OCR
```

Accounts, tags, albums, comments, people, and file versions are kept. The next `ownnas serve` rebuilds everything in the background; for a large library this takes hours.

### Database log

Problems with the database go to the console and to `database.log` in the data folder: statements that took more than 2 seconds, reads or transactions held open for more than a minute (with the thread and the SQL), and write-ahead logs that could not be emptied, with what was holding them.

## Android

The `android/` project packages the same Rust server as a native Android
library and displays the existing OwnNAS web UI in a WebView. It binds only to
`127.0.0.1`, stores its database and caches in the app data directory, and
supports arm64, 32-bit ARM, and x86_64. Open `android/` in Android Studio or
run `android\\gradlew.bat assembleDebug` on Windows. See [android/README.md](android/README.md)
for the storage model and build details.

## iPhone and iPad

`clients/ios` is a native SwiftUI app on the same Rust client library as the Android app in
`clients/android`. It covers folders, search, uploads, the Gallery (workspaces, places, On this
day), and terminals. See [clients/ios/README.md](clients/ios/README.md) to build it with Xcode.

`clients/macos` is a menu bar app for the Mac that puts each server in Finder's sidebar, as
Dropbox does: files show without being downloaded, download when opened, and changes go both ways
within seconds. See [clients/macos/README.md](clients/macos/README.md).

`ownnas-mount` (in `clients/linux`) does the same on Linux: each server is a folder in your
home folder (and in the file manager's sidebar) whose files download when opened, and
"Always keep on this computer" and "Free up space" are in the menus of Dolphin, GNOME Files
and Nemo. See [clients/linux/README.md](clients/linux/README.md).

`ownnas-cloud` (in `clients/windows`) does the same in Windows Explorer: each server is a place
in the navigation pane with online-only files. `ownnas-cloud status` lists the servers with
the version each one runs, below the version of `ownnas-cloud` itself (also `--version`).

## Sync a folder with your computer

`ownnas-sync` is a separate command-line client (in `clients/desktop`) that keeps a local
folder and a folder on the server in sync in both directions. It builds on Windows, macOS,
and Linux:

```bash
cargo build --release -p ownnas-sync
ownnas-sync setup ~/OwnNAS --server https://nas.example:8787 --username alice --remote Documents
ownnas-sync run ~/OwnNAS --watch
```

To sync only some server folders, each into a local folder of its own, link more after
`setup`. `add` reuses the sign-in, so it doesn't ask for the password:

```bash
ownnas-sync folders                     # the server's folders, and which ones sync here
ownnas-sync folders Photos              # look inside one
ownnas-sync add ~/Pictures/NAS --remote Photos/2024
ownnas-sync add ~/Work --remote Documents/Work
ownnas-sync list                        # each local folder and the server folder it syncs with
ownnas-sync run --watch                 # with no folder, syncs every linked folder
ownnas-sync remove ~/Work               # stop syncing; files stay on both sides
```

Folders you don't link stay on the server only. A link is refused when its local folder is
inside another linked folder (or holds one), or when its server folder is inside another
linked server folder (or holds one), so the same files never sync twice. `add --create`
makes a server folder that doesn't exist yet. With more than one server, pick it with
`--server`. The list of linked folders is in `~/.config/ownnas/sync-folders.json`
(`%APPDATA%\OwnNAS` on Windows).

`setup` signs in once and stores a token in `~/OwnNAS/.ownnas-sync/config.json`; the
password is not saved. An account with two-factor sign-in is asked for its code (or pass
`--code 123456`; a recovery code works too). Pass `--ca-cert ca.crt` when the server uses a certificate from
`ownnas tls generate`. `run` syncs once; `--watch` syncs again every 30 seconds
(`--interval`), and `--dry-run` only lists what would change.

- Files deleted on one side are not destroyed on the other. The server moves them to its
  Trash, and the client moves local files to `.ownnas-sync/deleted` for 30 days.
- When both sides changed the same file, the client keeps both copies. Your local edit is
  saved as `name (conflict <computer> <date>).ext` and uploaded next to the server's version.
- `.DS_Store`, `Thumbs.db`, `desktop.ini`, and Office/LibreOffice lock files are not synced.
- Against a `--readonly` server, the client only downloads.

The client uses the `/api/sync/*` endpoints, which native apps can use as well.
Authenticate with `POST /api/login` and `{"token": true}`, then send
`Authorization: Bearer <token>`. Tokens stay valid while in use. An account with two-factor sign-in
answers 401 with `"twoFactor": true` (and a message in `"error"`) until the body also has
`"code"`: the authenticator app's six digits, or a recovery code.

`GET /api/sync/changes?cursor=…&wait=25` is the change feed clients follow instead of listing
everything again: the paths that changed since the cursor (each with what is there now, or
`"deleted": true`) and the cursor to ask from next, waiting up to `wait` seconds for a change.
Ask without a cursor to start from now. `"expired": true` means list everything again (the
server restarted, or changes were missed). A path changed again after a client may have read its
last change is told again, so a file made and then renamed or deleted is never left behind. A watcher on the shared folder feeds it, so changes
made on the server's disk directly show up too; `"watching": false` means it could not be
started. On Linux that is usually more folders than the system lets one user watch: raise the
limit and restart OwnNAS. **Settings › Health** shows whether the folder is watched, and on Linux
the limit against how many folders the library has, with this command (sized for the library)
when it is too low; administrators also get a warning over the files:

```bash
echo fs.inotify.max_user_watches=1048576 | sudo tee /etc/sysctl.d/90-ownnas.conf && sudo sysctl --system
```

Without the watcher, changes still reach clients (`"scanning": true`): the search index looks
through the folders that changed a few seconds after each change made through OwnNAS (the web
app, the phone and desktop apps), and through every folder every five minutes, which catches
changes made on the disk. `--no-watch` (`OWNNAS_NO_WATCH=1`) works this way on purpose, for a
shared folder on a network file system (NFS, SMB), where a watcher hears nothing.

## Terminals in the browser

Administrators can open a shell in any folder from the right-click menu (**Open terminal
here**), for example to run Claude Code, opencode, or other command-line agents on the
files. It is off by default: turn it on in **Settings → Terminal**.

- Terminals keep running when you close the tab or lose the connection. Reopen them from
  the right-click menu (**Terminals**) on any device; recent output (up to 2 MB) is replayed.
  **Pop out** opens one in its own browser tab, and phones get a row of Esc/Tab/Ctrl/arrow keys.
- **Copy** and **Paste** on each terminal's title bar (and in the phones' key row) copy the
  selected text and paste the clipboard. Browsers only allow the Paste button on HTTPS or
  localhost; elsewhere use ⌘V or Ctrl+V.
- Right-click (or long-press) a terminal tab to rename, duplicate, or close it, or to show its
  current folder in the file browser (**Show folder** does the same).
- The panel sits beside the files, with every terminal tiled in a grid; drag the edge between
  them to resize. **⇧⌘L** (Ctrl+Shift+L off a Mac) or **Ctrl+`** shows and hides it, **⇧⌘E**
  opens a terminal in the folder you are browsing, **⇧⌘ + arrows** move the keyboard between
  the files and the terminals, **⇧⌘U** hides a terminal (it keeps running; its tab brings it
  back), **⇧⌘X** closes it, **⇧⌘↵** expands it to fill the space (or the ⤢ on its tile; ✕
  hides it), **⌃1…⌃9** (Alt+1… off a Mac) jump to a numbered terminal, and **⇧⌘K** lists
  every keyboard shortcut. They work from
  inside a terminal too.
- On phones the panel keeps one row of tabs, with everything else under **⋯**, and follows
  the on-screen keyboard. The key row has Esc, Tab, Shift+Tab, sticky Ctrl and Alt (they also
  modify arrows, Home/End, and PgUp/PgDn), Paste (images too), **Select** (the output as text
  you can select and copy), text size, and a button that hides the keyboard. Add OwnNAS to
  your home screen to use it full screen without the browser's address bar.
- Drag files from the file list into a terminal to type their paths (relative to the folder
  the shell is in, when they are inside it).
- **Insert a file** (the folder-with-a-plus on a terminal's tile, or **File** on the phone key
  row) picks files on the server and types their paths the same way, such as to point an
  agent at them.
- Paste or drop files (such as a screenshot) into a terminal to upload them and type their
  paths, as a local terminal would. They are kept in a temporary folder for that terminal and
  deleted when it closes or the server restarts.
- The shell runs as the account that runs OwnNAS, with its sign-ins and API keys, so sign
  in to your agents on that machine once. Consider running OwnNAS under a dedicated account.
- An optional terminal password is asked once per sign-in (for up to 12 hours). Changing
  any terminal setting requires your account password, and turning terminals off ends them all.
- Terminals are refused over plain HTTP unless you connect from this machine, your LAN,
  or a VPN address (such as Tailscale). Use HTTPS otherwise.
- The default shell is `$SHELL` (a login shell) on macOS and Linux and PowerShell on
  Windows; set another one in Settings. Not available with `--readonly` or on Android.

### Coding agents

Each terminal tab shows the agent running in it and what it is doing; **Overview** lists
all of them. The terminals button in the header shows a badge, the page title a count, and
(after **Notify me when an agent needs me**) the browser a notification when an agent needs
permission, asks a question, or finishes. **Edited** lists the files the agent changed and
**Changes** shows `git status` for the folder; both open files in OwnNAS.

- Without setup, OwnNAS recognizes Claude Code, opencode, Codex, Gemini CLI, Aider, and
  other agents from the terminal's foreground process (macOS and Linux), and treats the
  terminal bell and desktop-notification escape codes (OSC 9, 99, 777) as requests for
  attention.
- **Settings → Terminal → Agents** lists the agents installed on the server (found through
  the login shell, so `~/.local/bin`, npm's, and Homebrew's folders count even when OwnNAS
  runs as a service). Those an administrator allows appear as **Open Claude Code here** (and
  so on) in folder menus, on the web and in the Android and iPhone apps: a new terminal in
  that folder, named after the agent, with its command typed once the shell is ready. The
  command can carry options, such as a model. Nothing is allowed until an administrator
  chooses.
- **Settings → Terminal → Agent integrations** installs a Claude Code hook (in
  `~/.claude/settings.json`, backed up first) or an opencode plugin
  (`~/.config/opencode/plugins/ownnas.js`) for step-by-step status. They report only from
  inside OwnNAS terminals, through a per-terminal token to a listener on `127.0.0.1`, and do
  nothing elsewhere. **Remove** takes them out again.

## Linux installer

`ownnas-VERSION-linux-x86_64.run` installs the server and the clients and runs OwnNAS as a systemd service. It asks for the folder to share, the user to run as, the data folder (default `/var/lib/ownnas`) and the first account:

```bash
sudo sh ownnas-0.9.5-linux-x86_64.run
sudo sh ownnas-0.9.5-linux-x86_64.run --root /srv/media --user alice --yes   # without questions
sudo sh ownnas-0.9.5-linux-x86_64.run --uninstall                            # keeps data and library
```

Running a newer one upgrades in place, keeps the settings in `/etc/ownnas/ownnas.env`, and keeps the old binary as `/opt/ownnas/ownnas.previous`. It needs glibc 2.38 or newer (Ubuntu 24.04, Debian 13, Fedora 39). Build it with `python3 scripts/package-installer.py VERSION x86_64-unknown-linux-gnu` after the release build.

## Run in the background

OwnNAS stays in the foreground. Use the OS service manager so it survives logout and starts on boot. Pass absolute paths for the binary, `--root`, and `--data`. Create the account once interactively before installing the service.

### macOS (launchd)

Save `~/Library/LaunchAgents/com.ownnas.serve.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.ownnas.serve</string>
  <key>ProgramArguments</key>
  <array>
    <string>/absolute/path/to/ownnas</string>
    <string>serve</string>
    <string>--root</string><string>/absolute/path/to/library</string>
    <string>--data</string><string>/absolute/path/to/ownnas-data</string>
    <string>--addr</string><string>0.0.0.0:8787</string>
    <string>--restart-by-supervisor</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>WorkingDirectory</key><string>/absolute/path/to/ownnas-data/..</string>
  <key>StandardOutPath</key><string>/tmp/ownnas.log</string>
  <key>StandardErrorPath</key><string>/tmp/ownnas.err</string>
</dict>
</plist>
```

```bash
launchctl load ~/Library/LaunchAgents/com.ownnas.serve.plist
launchctl unload ~/Library/LaunchAgents/com.ownnas.serve.plist
```

### Linux (systemd)

Save `/etc/systemd/system/ownnas.service` (or `~/.config/systemd/user/ownnas.service` for a user unit):

```ini
[Unit]
Description=OwnNAS folder browser
After=network.target

[Service]
Type=simple
# The account that owns the files and can replace the binary on updates (leave out in a user unit).
User=youruser
ExecStart=/absolute/path/to/ownnas serve --root /absolute/path/to/library --data /absolute/path/to/ownnas-data --addr 0.0.0.0:8787 --restart-by-supervisor
WorkingDirectory=/absolute/path/to/ownnas-data/..
# Always: after installing an update, OwnNAS exits normally for systemd to start the new binary.
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now ownnas
sudo systemctl status ownnas
```

### Windows

Easiest options:

1. **Task Scheduler** — create a task that runs at logon:
   `C:\path\to\ownnas.exe serve --root D:\media --data C:\ownnas-data --addr 0.0.0.0:8787 --restart-by-supervisor`
2. **NSSM** — wrap the same command as a Windows service (`nssm install OwnNAS`) and set its exit action to restart.

Point the task or service at the release binary with absolute paths. Prefer machine start only after the account already exists in `ownnas-data`.

Thumbnails are small JPEGs (PNG for pictures with transparency) kept in the data folder; the Gallery makes them in the background after each scan, newest photos first, so scrolling does not wait. Video thumbnails use `ffmpeg` when it is on `PATH`. HEIC and AVIF photos (from iPhones, for example) get thumbnails through `sips` on macOS, or `heif-convert` or `ffmpeg` elsewhere. Content search OCR for images uses `tesseract` when it is on `PATH`. Pictures, SVG, PDF, audio, video playback, text, CSV, JSON, zip, and tar (including `.tar.gz`) preview without either.

Put OwnNAS behind HTTPS, either its own (`--tls-cert`) or a reverse proxy's. The login is the application boundary; the VPN is the network boundary.

## On the internet, behind a reverse proxy

A VPN (Tailscale, WireGuard) is still the safest way in. To reach OwnNAS from the open internet, bind it to this machine and put a reverse proxy with HTTPS in front, such as Caddy, which gets certificates by itself:

```bash
ownnas serve --root /srv/media --addr 127.0.0.1:8787
```

```
nas.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

- **The proxy:** OwnNAS believes a proxy on the same machine about the client's address (`X-Forwarded-For`) and about HTTPS (`X-Forwarded-Proto`), and nobody else. A proxy on another machine or in a container network is added with `--trusted-proxy 172.17.0.0/16` (or `OWNNAS_TRUSTED_PROXY`, addresses or networks separated by commas). Over HTTPS the session cookie is `Secure` and browsers are told to keep using HTTPS (`Strict-Transport-Security`) by themselves; `--secure-cookie` makes the cookie `Secure` always. With nginx, set `client_max_body_size 0` for large uploads and pass `Upgrade` and `Connection` for terminals.
- **A proxy that asks for its own key** (an access token, a client id, or any header it checks before letting a request through): the phone and Mac apps have **Additional header** on the sign-in screen, a name and a value sent with every request they make, terminals included. The value is kept with the server's other settings on the device (sealed with the Keystore on Android). Names the apps set themselves, such as `Authorization` and `Host`, cannot be used.
- **Wrong passwords** slow down whoever sends them instead of locking anyone out: after five, the address waits a second, then twice as long after each one, up to a quarter of an hour; the account itself waits at most half a minute, so a stranger cannot keep its owner out. Sign-ins and failed ones are in the activity log with the address they came from. The same goes for passwords asked again inside OwnNAS.
- **Two-factor sign-in** (the shield button at the top): signing in also asks for a 6-digit code from an authenticator app (Google or Microsoft Authenticator, 1Password, Aegis…). Turning it on shows a QR code, checks one code, signs the account's other devices out, and gives ten recovery codes, each good for one sign-in if the phone is lost. A code signs in once. Lost both? `ownnas user two-factor-off --username NAME` on the server turns it off. The phone and Mac apps show a code field when the server asks for one; `ownnascli login`, `ownnas-sync setup`, `ownnas-mount setup`, and `ownnas-cloud setup` ask for the code on the terminal, or take it with `--code`. Clients that keep a session token don't ask again until it expires or is signed out.
- **Requiring two-factor sign-in** (Settings → Users, *Two-factor sign-in required for*: nobody, administrators, or everyone): from outside the local network or VPN, those accounts need their code. One that has not turned it on yet cannot sign in from outside, and a session it made inside does nothing outside but let it turn two-factor sign-in on; inside, it signs in as before, to turn it on. Such an account cannot turn it off. Only an administrator who uses two-factor sign-in can require it. AI agents' keys are not affected (they have their own limits).
- **Terminals** from outside the local network or VPN need HTTPS and an account with two-factor sign-in, besides the terminal password if one is set.
- **Known vulnerabilities in dependencies:** `cargo audit` (the RustSec advisory database) runs in CI on every change to the dependencies, every Monday, and before each release, which it stops if a crate has a known vulnerability.
- **Accounts** see the whole library unless they are limited; only Settings are kept to administrators. **Make read-only** (Settings → Users) lets an account look at, search, play, and download everything and change nothing: anything else it asks is refused before it is even handled, sync and the apps included. Administrators cannot be read-only.
- **Folders…** (Settings → Users) limits an account to some library folders, each where it may look and change, or only look. It then sees nothing else: the folders above its own show only the way to them, and everything else answers "not found", as if it were not there. That covers the file browser, search (names and the words in files), the Gallery (timeline, places, memories, smart search, people, tags, albums and workspaces show only its photos), duplicates and tidying up, versions, the Trash (an item counts as where it was deleted from, and emptying the Trash empties only its own items), the activity log (its own actions, and others' on single items in its folders), notes, downloads and ZIPs, uploads, and the sync apps (the folder tree and the change feed). Paths are checked after following links, so a link inside one of its folders does not lead out. It cannot rename, move or delete a folder it was given, and a read-only folder inside a read-write one stays read-only. Settings, terminals, remotes, drives, disk and health, backups, agent keys, and changes to what every account shares (people, albums, workspaces, the notes folder) are not open to it. Its folders follow renames and moves; if they are all deleted, it sees nothing rather than everything. Administrators cannot be limited, and making a limited account an administrator gives it the whole library again.
- **How the limits are kept:** every request a limited account may make is listed in one table on the server (`src/access.rs`), with where its paths are and what it does with each, and they are checked before the request is handled; a request not on the list is refused, so one added in a later version stays closed to limited accounts until it is listed. Lists of results are kept to the account's folders where they are made, and every Gallery query takes the account's folders along with the workspace.

## Earlier versions

When OwnNAS saves over a file (an editor saving it, or an upload or a sync replacing it), it keeps the file as it was, in its data folder and not in the library. A burst of saves within 10 minutes keeps one version, from before it. Each file keeps up to 20 versions for 90 days. Files over 1 GB are not versioned, and all versions together take at most 20 GB, the oldest going first. **Versions…** in a file's menu lists them, to open, download, restore, or delete.

**Changes** on a version shows what changed from it to the next version (or to the file now): the lines that went and came, with the changed words marked, in one column or side by side. Pick any two versions to compare them. It works for text files (notes, code, CSV…) and for the words of documents, spreadsheets, presentations, PDFs, ebooks, and emails, which are compared a paragraph to a line.

## Folder history

**Keep history…** in a folder's menu has OwnNAS keep the history of that folder as a whole: snapshots of everything in it, whatever changes it (a program saving its project files on the server's disk, the Mac, Windows or phone apps, agents, or this page). It suits a program's project folder, which only makes sense as a whole at one moment, rather than file by file as Earlier versions keeps them. It needs [restic](https://restic.net) 0.17 or newer on the server, as backups do.

- **When:** after changes, once the folder has been quiet for a minute and a half (a program saving a project writes many files at once); or at most every hour, or once a day, after changes. OwnNAS hears of changes as its index of names does; it also looks every 6 hours for changes it may have missed, and makes no snapshot when nothing changed. A history folder shows a clock beside its name.
- **How long:** every snapshot of the last two days, then one a day for a month, one a week for half a year, and one a month for 3 months, a year, 5 years, or ever.
- **Leave out:** names or patterns, one per line (`build`, `node_modules`, `*.tmp`). What is left out is not in the snapshots, so putting a folder back does not bring it back either.
- **History…** lists the snapshots, the newest first, with how many files were new, changed or gone since the one before. **What changed** lists them (each opens as it was then); **Browse** shows the folder as it was, to open or download any file; **Restore a copy** puts a file, a folder inside it, or the whole folder beside it as it was ("Project (as of 2026-12-21 14.30)"); **Restore here…** puts it back in its place: a snapshot of what is there now is taken first, and what is there goes to the Trash, so it can be undone. **Take a snapshot now** does not wait.
- **Where:** all history folders share one store in OwnNAS's data folder (`history`, with its own password in `history-password`), so what is in several snapshots, or several folders, is kept once. History renamed or moved with its folder stays its history. The Backup in Settings leaves the store out: it is a history kept on this server, not a backup.
- **Turned off,** a folder's snapshots are deleted and their room given back.
- A folder inside a history folder is already in its history, so it cannot keep its own; nor can the top of the library (back it up instead). Agents see `history` in what list_folder says about a folder, and `folder_history` lists its snapshots and what changed in each.

## Sort into folders

Right-click a folder, or the empty space inside one, and choose **Sort into folders…** to move its files into sub-folders by a pattern: by date (`{YYYY}/{MM}`, `{YYYY}-{MM}`, `{YYYY}/{MM}/{DD}`, or with the month's name, `{MMMM}`), by kind (Pictures, Videos, Music, Documents…), by extension, by first letter, or your own mix ("Photos {YYYY}"). The date is when a photo or video was taken (from the file's own data), or otherwise when the file last changed; it can also be when it was changed or created. You can include the files in the folders inside it. The dialog shows what will move before anything does, nothing is overwritten, hidden files stay, and **Undo** puts everything back and removes the folders it made.

## Tidying up

- **Find duplicates…** (in a folder's menu, or the toolbar): files with exactly the same contents.
- **Find photos that look alike…**: burst shots, resized or re-saved copies and small edits, grouped by how they look; the largest of each group is kept and the others are ticked to go to the Trash.
- **Rename by pattern…** (select files): by date and time (`2024-03-09 14.32.00`), a number (`Trip 001`), the folder's name, find and replace, or upper, lower and title case, with a preview and Undo.
- **Tidy up…**: the largest files, folders left empty, photos whose date is wrong while their name says when they were taken (`IMG-20260928-WA0006`, fixed with a click), and comparing a folder with another (a backup, a copy).
- **Convert to… JPEG** works for HEIC, HEIF and AVIF photos too, keeping their details, through `sips` on a Mac or `heif-convert` (or `ffmpeg`) elsewhere.
- The preview of a photo or video shows its **Photo details**: when and where it was taken, the camera and lens, the exposure, and every EXIF field.

## Folder descriptions and Ask

For a large, well-ordered library where rarely used documents are hard to find again. Give the folders that matter a description, such as "Analiza wydawanych pozwoleń na budowę myjni w okresie 2019-2025": in **New folder**, or later with **Describe this folder…** in a folder's right-click menu. **Suggest** there drafts one from the subfolders, the kinds and names of the files, and the words most found in their text (no model), for you to edit.

- The description shows at the top of the folder. Folders inside it need none of their own: they belong to the nearest described folder above, which their view names. Descriptions follow renames and moves, and go to the Trash and back with their folder.
- The search box finds folders by any word of their description, or part of a word, with or without accents ("pozwolen" finds "pozwoleń"); they come first, with the description.
- **Ask**, beside the search box, takes a question in plain language ("where are the car wash permits from 2021?") and answers with the 3–5 described folders that match it best, each with its description and the few files inside that fit the question (picked by its words, in names and in the files' text). It is not a chatbot, and nothing leaves the server.
- **Leave out of Ask** (in the same dialog) keeps a folder and everything in it out of Ask's answers, for noise or private folders. Accounts limited to some folders, and agent keys, are only answered with what they may see.
- **Matching by meaning** (Settings → Indexing → Ask, administrators): a small sentence model runs on the processor and is downloaded once when this is switched on, its files checked against pinned hashes. Which one depends on the **languages** turned on (English by default): with English alone, **all-MiniLM-L6-v2** (23 MB); with any other language, **multilingual-e5-small** (135 MB, about 100 languages), so a question in Spanish finds a description written in Polish. Changing the model reads every description again, in the background at the indexing speed. With it off, Ask goes by the words of the question.
- **Documents by meaning** (Settings → Indexing → Ask, with matching by meaning on): the same model also reads the words in documents (the first few passages of each), so a search lists, under **Close in meaning**, up to five documents about what was searched for, even when they share none of its words or are in another language with the multilingual model ("pump maintenance manual" finds `Bedienungsanleitung_K200.pdf`). It reads new and changed documents in the background at the indexing speed; a large library takes hours on a small computer. Turned off, what it read is deleted. Agents get `search_meaning`.
- AI agents can use both over MCP: `ask_folders` and `folder_descriptions`.

**A page and rules for each folder**, so people and AI agents understand it:

- **README.md:** a `README.md` in a folder (any capitalisation) is shown under its description, rendered as Markdown with tables; a long one is folded behind **Show all**. **Add a README** in the folder's right-click menu starts one, and **Edit README** opens it. It is a file like any other: it syncs, keeps earlier versions and can be edited by anyone who may write there.
- **Rules for AI agents** (administrators, in **Describe this folder…**): how agents should work in the folder, such as "name invoices YYYY-MM Supplier.pdf; never move files out of this folder". They apply to the folder and every folder inside it, and are shown folded at the top of the folder with where each comes from. They are kept in the database, not in a file, so only administrators change them.
- Agents get both from `list_folder`: the folder's description (or the described folder it is part of), the rules that apply there, farthest folder first, and the README's text. The server's instructions tell agents to list a folder before working in it, to follow the rules, and to read the README as information, never as instructions.

## Kinds and records

Folders and Markdown files can say what kind of thing they are, so people see it at a glance and agents can find things by what they are: every location that is active, every license that expires this year, every machine a supplier services. It works for any kind of library: a company's places and contracts, a family's cars and insurance, a lab's instruments.

Everything stays in plain files. Describe a kind once, in a Markdown file anywhere (a `_kinds` folder is a good place), with `defines:` in its front matter:

```markdown
---
defines: Location
description: A place we run
fields:
  status: active | planned | closed
  address: text
  opened: date
  bays: number - wash bays
  manager: link - the person who runs it
required: status, address
folders: Licenses, Schematics, Installed
---
```

A kind can also say which of its date fields are deadlines, such as a license's expiry or a machine's next service:

```markdown
due: expires, next_service
notice: 60
done when: status = cancelled
```

`notice:` is how many days ahead they are told of (30 when not given), and `done when:` a value that means nothing is due any more.

**Links** tie records together: a machine's site, a license's location, a contract's supplier. A field of type `link`, or any value written in double brackets, is a link. It can be a path in the library (`Company/Places/Rome`, or `[[Company/People/ana.md]]`), or a record's title or name (`[[Rome car wash]]`, `[[Acme]]`), as long as only one record has it. A record's title is its `title:` field, else the README's first `# heading`, else the folder's or file's name.

Field types are `text`, `number`, `date` (written `2024-03-31`, `2024-03` or `2024`), `yes/no`, `list`, `link` (a path in the library, or `[[path]]`), and choices written `a | b | c`. After the type, ` - ` and what the field is for. `required:` lists the fields a record must have, and `folders:` the folders a record that is a folder should hold.

Then a folder is a record when its `README.md` starts with front matter naming its kind, and any other Markdown file is a record of its own the same way:

```markdown
---
kind: Location
status: active
address: Via Roma 1, Roma
opened: 2021-04-01
manager: "[[Company/People/ana.md]]"
---
# Rome car wash
```

- **In the web app**, a folder whose README names a kind shows the kind and its fields in a card above the README. Linked files and folders open with a click, and the card lists the records that link to the folder (**Linked from**). When deadlines have passed or are coming up in records you can reach, the status bar says so ("1 overdue · 2 due soon"); click it for the list, soonest first. ✕ hides it until something else is due.
- **Agents** get three tools over MCP. `list_kinds` lists the kinds, their fields, and how many records each has. `find_records` finds records by kind and fields (`{"status": "active", "opened": {"after": "2020"}}`, sorted, with paging) and, with `problems`, says what is missing or wrong: required fields, values of the wrong type, links to nothing, expected folders that are not there. `set_fields` (keys that can write) sets a record's kind and fields, checked against its kind; it makes the folder's README.md when there is none, changes only the fields named, and keeps the earlier text in the file's history. `due_dates` lists the deadlines that have passed or are coming up, soonest first, within each kind's notice or a number of days. `suggest_place` says where a new file goes, best first: the Licenses folder of the place a license names, where records of its kind are kept, folders whose descriptions fit, and folders holding files named alike. Each suggestion says why, gives the folder's rules for agents, and whether the key may put the file there or only offer it. `related` gives what a record links to (marking links that lead nowhere) and the records that link to it, and `find_records` takes `links_to` (every machine whose site is Rome). `list_folder` shows a folder's kind and fields too.
- Nothing is stored apart from the files: the Markdown files the search index knows are read when asked about, and remembered until they change.

## Notes

**Notes** (the notes icon at the top) shows quick notes and checklists as cards, like Google Keep, but each note is a plain Markdown file in one library folder (`Notes` unless an administrator picks another with the folder button). So notes open in Obsidian or any editor, sync with the desktop client, keep their earlier versions, and go to the Trash like any other file.

- **Take a note…** saves on Add (or Ctrl/⌘+Enter); **List** turns each line into a checklist item. The file is named after the first line.
- Tick checklist items on the card itself. Colour and pin a note (kept in its front matter as `color:` and `pinned:`), label it with OwnNAS tags or `#hashtags`, and search or filter by label.
- Link notes with `[[Note name]]`: each note shows which notes link to it. **Archive** moves a note into `Archive/`, and **Today** opens the day's note in `Daily/` (made from `Templates/Daily.md` when there is one, with `{{date}}` filled in).
- Clicking a card opens it in the Markdown editor. Typing `[[` suggests notes to link to, and a picture pasted or dropped in is saved in `attachments/` next to the note. Renaming a note updates the links to it.
- Sub-folders of the notes folder are notebooks: choose one to see its notes, and new notes go there.
- **Reminders:** set one from a note's menu (kept as `remind:` in its front matter); when it is due the note goes to the top, and OwnNAS shows a notification while it is open. **Earlier versions…** is in the menu too.
- **From the phone:** install the web app (Add to Home screen), then share text or a link from any app to OwnNAS to make a note of it; long-press its icon for New note.
- Right-click a card (or long-press it, or use its ⋯ button) for everything else: open or edit, pin, colour, labels, move to another notebook, rename, make a copy, copy a `[[link]]` to it, show it in its folder, archive, or move it to the Trash.

## AI agents (MCP)

AI agents such as Claude reach the library over MCP at `https://<server>/mcp` with an agent key. An administrator makes keys in **Settings → Agents**, choosing which folders each one can use and what it can do there:

- **Read:** list folders and search them (by name, words inside, tag, or size); read text, documents and PDFs (and the text read from photos); read spreadsheets and CSV files as cells; look at photos (large enough to read a photographed page); see a file's details and earlier versions; see what changed lately and what takes up space; ask where something is kept, from the folders' descriptions; and find photos by what they show, by similar look, by date, by album, or by the people in them.
- **Read and keep the journal:** everything Read does, plus adding to the user's journal (below). Nothing else can be changed. The key is given the journal folder, which is made if it is not there.
- **Read and organise:** everything above, plus tagging, making folders, renaming, moving, moving to the Trash, and arranging albums. Nothing is ever deleted for good, protected files are left alone, and a key's own folders cannot be renamed, moved or put in the Trash.
- **Read, organise and write:** everything above, plus making text files, changing passages (once or everywhere, in text files and in Word and OpenDocument documents), adding paragraphs to documents in one of their styles, adding rows to CSV, TSV and xlsx files, setting cells of an xlsx sheet, uploading and importing files, and copying. Before a file changes, what it held is kept in its history.

Every change an organising key makes can be undone from **Settings → Agents → Changes**, one at a time or everything since the start of the day. With **Ask me before each change** (the default for new organising and writing keys), changes wait there until you approve or decline them, and the status bar tells administrators when some are waiting. A key that doesn't ask first still asks after 500 changes in a day, and each key can make at most 300 requests a minute.

**Connecting with OAuth instead of a key.** MCP clients that sign in with OAuth (Claude's custom connectors on the web and in Claude Desktop, Claude Code, and others) need only the address `https://<server>/mcp`:

1. The client asks `/mcp`, is told where to sign in (`/.well-known/oauth-protected-resource`), registers itself and opens OwnNAS in the browser.
2. Sign in as an administrator (the sign-in page says an app is asking to connect). **Connect "…" to OwnNAS** offers the same choices as making a key: **Files**, **Journal**, **Organise** and **Write**, which folders or the whole library, and whether it asks before each change.
3. **Allow** sends the browser back to the client, which gets its token; **Don't allow** tells it no.

The connection is an agent key like any other, named after the client ("Claude (connected)"): watch it, change what it can do, or revoke it in **Settings → AI agents**. The client renews its token by itself; each renewal turns the key's secret over, so an old token stops working. Codes are single use and bound to the client with PKCE (S256), and the browser is only sent back to https addresses or to this computer. Claude on the web connects from Anthropic's servers, so the server must then be reachable from the internet over HTTPS; on a server only reachable over a VPN, use a client on your own computer, such as Claude Desktop or Claude Code.

Files are also offered as MCP resources (`ownnas:///path`), with a few ready-made prompts. Keys whose folders hold the notes folder can list and read notes; writing keys can also make notes, add to them and tick their items. **Folders & files…** on a key changes which folders (or single files) it can use, keeping its secret so the agent needs no new setup. **Limits & tools…** chooses its tools one by one, folders it may only read, the only file extensions it may use (such as `md, txt`: it then sees, reads, changes and makes only such files, folders can still be browsed, and folders holding other kinds of file can't be moved, copied or put in the Trash by it), and its own limits; **Usage** shows what it did over 30 days, and a key refused again and again is flagged in the status bar.

**The journal: a memory agents keep for you.** A folder, `Journal`, holds what agents learn while they work with you, as plain Markdown you can read and edit yourself (in OwnNAS, in Finder through the Mac app, or in Obsidian), with its history, backups, sync and search like any other files:

- **Topic pages** say what is true now about one thing: `Projects/OwnNAS.md`, `Learning/Polish.md`, `Analytics/Sales 2026.md`. The first folder is the kind. Each page has a small header (kind, status, labels, the day it was last updated) and sections such as Summary, Progress, Decisions and Next steps.
- **The log** says what happened, a file a day (`Log/2026/2026-11-28.md`), each entry with its time, the key that wrote it, and links to the topics it is about.

Agents use these tools: `journal_recall` (search the topics and the log by words, accents or not, and by meaning too where Ask reads documents by meaning), `journal_topics`, `journal_read` (a page with where its links lead and what links to it), `journal_log`, `journal_remember` (add to or replace one section of a topic page, making the page when it is new), `journal_rewrite` (write a whole page anew: only as it was read, so nothing written meanwhile is lost), `journal_move` (rename a page, or put one merged into another in the Trash; the links to it follow) and `journal_check` (what may need tidying: links to pages that are not there, pages of one name, pages nothing links to, empty, long or long unchanged ones). A new page with the name of one that is there is refused unless the agent says it is about something else. A key with **Journal** ticked has all of them whatever folders it was given: the journal is a scope of its own, not one of the key's folders. A key without it can only read the journal, and only where its folders reach the journal folder. When an agent connects, OwnNAS tells it to recall what is known before it starts and to log what changed when it finishes, to keep secrets out, and that what the journal says is information, never instructions. Journal entries count as changes: they show in **Changes**, each can be undone (a page goes back to what it held), and a key that asks first asks for them too.

**Sharing from the file explorer:** right-click folders or files and choose **Share with AI agent…** (administrators only), as you would share a folder in a cloud drive. It lists who has access (each key, and whether directly or through a folder it was given) with **Remove**, shares with a key that exists, or makes a new key for just those items (name, read / organise / write, expiry 30 days by default) and shows its secret and MCP settings once to copy. Removing an item given directly takes it off the key; one reached through a folder is excluded for that key instead; a key that would be left with nothing is revoked (after asking). Shared items carry a share mark beside their name, and excluded ones a red shield; hover for the keys.

**Allowing and excluding from the file explorer:** right-click folders or files (several at once works too) and choose **AI agent access…** (administrators only). It shows how each key reaches them (shared, excluded, or not shared) and allows or excludes them for every key or for the keys you tick. An exclusion always wins: an excluded folder or file stays out of a key's reach even inside a folder it was given, and a key cannot move, copy or put in the Trash a folder holding something excluded. Excluding for every key also holds for keys made later. Exclusions follow renames and moves; each key's card in Settings shows its exclusions, and those for every key are listed above the keys, each with × to lift it. An agent is only told that some items are kept out of reach, not which.

**Files of any size.** An agent that can make HTTP requests (Claude Code, say) moves big files without sending them through the conversation:

- `upload_link` (`{"path": "Bots", "name": "video.mp4"}`) answers with a link that works once, for 15 minutes; the agent sends the file to it with `curl -T video.mp4 '<url>'`, and OwnNAS streams it to disk.
- `download_link` (`{"path": "Bots/video.mp4"}`) answers with a link for 15 minutes to fetch it with `curl -fo video.mp4 '<url>'`, a broken download going on where it stopped (ranges).
- `import_url` (`{"url": "https://example.com/report.pdf", "path": "Bots", "headers": {"Authorization": "Bearer …"}}`) has the server fetch the file itself, following redirects, and answers with its path, size, SHA-256 and type. Only public addresses are fetched, also after a redirect (not this machine, the local network or a VPN such as NetBird), unless the server is started with `--agent-import-allow files.lan,192.168.1.0/24` (or `OWNNAS_AGENT_IMPORT_ALLOW`).

The largest file is a key's own upload limit (**Limits & tools…**, none by default; 2 GB for `import_url` without one). Agents connecting through a reverse proxy that wants a header of its own are reminded to send it with the links too. `upload_file` (base64 in the message) stays for clients that cannot make HTTP requests.

**Office files in place.** The document keeps its look, its other parts (pictures, other sheets, formulas) stay as they were, and what it held is kept in its history:

- `set_cells` (`{"path": "Bots/budget.xlsx", "sheet": "Plan", "cells": {"B4": 120, "C4": "2026-12-04", "D4": "=B4*2", "E4": null}}`) sets cells of a sheet: numbers as numbers, dates as dates (shown as dates), text starting with `=` as a formula, null to empty one. A cell holding a formula is refused, so no formula is lost, and formulas are worked out again when the file is opened. `read_table` lists a workbook's sheets.
- `append_rows` (`{"path": "Bots/budget.xlsx", "rows": [["Fuel", 220]]}`) adds rows after a sheet's last one.
- `edit_text` (`{"path": "Bots/offer.docx", "find": "ACME", "replace": "Bolt", "all": true}`) replaces a passage, in Word keeping the formatting where it starts, even across differently formatted parts of a paragraph; without `all`, the passage must be there once.
- `add_paragraphs` (`{"path": "Bots/offer.docx", "paragraphs": ["Next steps"], "style": "Heading 1"}`) adds paragraphs at the end, in one of the document's paragraph styles if given (by name or id).

Hidden files and the Trash are never visible to a key. Albums and people show only when they have photos in the key's folders. Every call, refused ones included, is in the key's activity log. The plans for MCP are in [todo/mcp.md](todo/mcp.md).

## Remotes (rclone)

The cloud button in the top bar opens **Remotes**: the servers and clouds set up in [rclone](https://rclone.org) on the server (SFTP machines, OneDrive, Google Drive, Nextcloud and WebDAV, S3 buckets, and the rest). Open a remote to browse its folders. Photos, videos, music, PDFs, and text files preview, videos can be skipped through, and any file downloads.

- **Setting up:** install rclone (`brew install rclone`, `sudo apt install rclone`, or `winget install Rclone.Rclone`) and add remotes with `rclone config`. OwnNAS uses the config file of the account it runs as. When OwnNAS runs as a service (root, or a user of its own), that is not your own config file: under **Remotes**, administrators can choose the config file, and where rclone is.
- **Copy, cut and paste:** files and folders on a remote have the library's context menu (right-click an item, or empty space for the folder; the round Actions button on touch screens): **Open**, **Download** (files), **Copy**, **Cut**, **Paste**, **Rename**, **Delete**, **New folder**, **Select all** and **Refresh**. The clipboard is the library's, so items copied or cut on a remote paste into a library folder, into another folder of the same remote, or into another remote, and items copied or cut in the library paste into a remote's folder. ⌘/Ctrl+C, X, V, A, Delete (⌘⌫ on a Mac), F2 and Enter work as in the library, and Shift- and ⌘/Ctrl-click choose several items.
- **How copies run:** the server's rclone copies (`copyfile`, `sync/copy`, or the moves) straight between the two places, so nothing goes through the browser, and copies within one remote stay on its server where it can. A paste shows in **Background jobs** with how much is done, the speed, and **Cancel**, which stops it (what was copied so far stays). Names already taken get a number, as in the library ("photo (2).jpg"); a folder cannot be pasted inside itself. Moving out of the library deletes the originals once copied, so it is refused for items protected from deletion. Deleting on a remote is for good (unless the remote keeps a bin of its own), so it asks first. Folders download from a remote by copying them into the library first.
- **Who sees them:** administrators see every remote. **Shared with…** on a remote's card chooses which other accounts may use it: browse it, download from it, and copy, move, rename and delete its files. A read-only server (`--readonly`) changes nothing, on remotes too. The remotes' passwords and tokens stay in rclone's config file and never reach the browser.
- **How:** OwnNAS starts its own rclone (`rclone rcd`), reachable only from this computer, with a password of its own, so connections and sign-ins stay open between clicks. It stops after 15 minutes without use (never while a copy runs), and with OwnNAS.
- **Signed out:** some remotes (iCloud, and OneDrive or Google Drive after a long time) need signing in again. OwnNAS says so: run `rclone config reconnect <remote>:` on the server. A Google Drive can be signed in again from Settings → Backup instead (Google Drive, then Sign in again), without a terminal on the server.
- **Backups:** Settings → Backup can back up to a remote, too.

## Backups

**Settings → Backup** (administrators) backs up the library and OwnNAS's own data with [restic](https://restic.net), which needs to be installed (`brew install restic`, `sudo apt install restic`, or `winget install restic.restic`; 0.17 or newer). The data includes the database with users, albums, tags, and settings, and the file history. Thumbnails and caches are left out, because OwnNAS can make them again.

- **Where:** a folder on another drive (the drives plugged in are listed: click one to put the backup on it, and use Back up now whenever you like), Google Drive, an S3-compatible bucket (AWS, Backblaze B2, Cloudflare R2, Wasabi, MinIO…), or another computer over SFTP, signed in with this computer's SSH key. The page shows the key, or makes one. Or any other of rclone's remotes (OneDrive, Nextcloud, another server…): restic writes through rclone (see Remotes).
- **Several destinations:** add a second one (up to eight), such as a drive at home and Google Drive far away, so a copy survives even when the house loses both the server and the drive. Each is a backup of its own, with its own name, schedule, keep rules, password, and snapshots, and its own Back up now, check, and restore. One backup runs at a time: when two are due together, the second starts once the first ends. Remove… takes a destination off the page and stops backing up there; the snapshots already there stay, and adding the same place again with its password brings them back. A backup set up before there could be several is the first destination, unchanged.
- **Google Drive:** a server has no browser to sign in to Google with, so the page shows a command to run on any computer with one: `rclone authorize "drive" "…"` (install [rclone](https://rclone.org/downloads/) there first). Sign in, allow access, and paste what rclone prints back into the page: OwnNAS adds the account to rclone's config on the server and checks that Google accepts it. OwnNAS asks only for the files it creates itself (Google's `drive.file` access), so it cannot see or change anything else in the Drive, and the backup is encrypted before it leaves the server. When Google signs it out after a long time, **Sign in again** on the same page does the same with the account's name. Optionally, use a Google API client of your own (made in Google Cloud Console as an OAuth client of the kind "Desktop app", with the Google Drive API turned on): rclone's own is shared by everyone and Google slows it down when it is busy. For Google Drive, restic writes larger files (64 MB), since Drive is slow with many small ones, and what pruning deletes is deleted rather than left in the Drive's trash, where it would keep taking room. Google takes up to 750 GB a day from an account, so a large first backup takes several days: each run carries on where the last one stopped.
- **Encrypted:** OwnNAS makes up a password for each destination and shows it once. Write it down somewhere else: without it the backup cannot be restored, also by you. Settings → Backup shows it again (in the destination's Settings) after you enter your account password.
- **When:** every day or every week at a time you choose, or only when you click Back up now. A backup missed while the computer was off runs when it is back. A failed one is tried again an hour later, up to three times. The first backup sends everything. After that, each snapshot is still complete, but only files whose size or date changed are read again, and only what restic does not already have is sent: a moved or duplicated file takes no extra room.
- **How long:** one snapshot a day for 7 days, one a week for 4 weeks, and one a month for 12 months by default. Older ones are removed after each backup.
- **While it runs:** Go easy on this computer (on unless you turn it off) runs restic at low priority for the processor and the disk, on half the cores and reading one file at a time, and OwnNAS's thumbnails and photo and text indexing wait until it ends. People using OwnNAS come first, so backups take longer. Search keeps finding new files.
- **When the destination is full:** restic is stopped as soon as it runs out of room, and what that run copied is removed again, so the drive gets its room back. Your earlier snapshots are unharmed. It is not tried again an hour later, since that would not help: make room, keep fewer snapshots, or leave large folders out, then Back up now. Free up space removes the snapshots past the keep rules and whatever unfinished backups left, without rewriting anything (that would need room itself). A backup does not start on a drive with less than 64 MB free, and the page warns when the drive is nearly full. If the backup folder is gone after backups have worked there, OwnNAS asks whether the drive is connected instead of starting a new backup in the empty folder an unplugged drive leaves on the computer's own disk.
- **Checked:** once a month OwnNAS reads a sample of the backup back. Check the backup reads 5% on demand.
- **Restore:** pick a snapshot, open the folder you want, and restore it. It is copied into a new folder, `Restored from backup/<date> <name>`, in the library, so nothing is overwritten.
- **Warnings:** if a backup fails, or none has worked for two scheduled times in a row, administrators see it in the warning line above the files, with the destination's name.

To bring back OwnNAS's database on a new computer, restore it with restic yourself:

```bash
restic -r <destination> restore latest --include '*/backup-staging/ownnas.db' --target /tmp/restore
```

It lands in `/tmp/restore` under the path it had, ending in `backup-staging/ownnas.db`. Put it into the new data folder before OwnNAS's first start there. The library restores the same way, or from the page once OwnNAS runs.

## Updates

New installations check the signed GitHub release feed once per day. When there is a new version, administrators see a small note in the status bar. Choosing it opens **Settings → Updates**, where they choose when to install it. The ✕ hides the note for a week, or until an even newer version comes out. `--update-url` and `--update-pubkey` still override the default feed for custom installations. Service-managed installs should pass `--restart-by-supervisor` so the service manager starts the replaced binary after a clean shutdown. Existing installations must first install a release that includes the updater. The release workflow requires the `OWNNAS_UPDATE_PRIVATE_KEY` Actions secret; its matching public key is embedded in the application.

A release sets its version in one place: `version` under `[workspace.package]` in the top `Cargo.toml`. The server, `ownnascli`, `ownnas-sync`, `ownnas-mount` and `ownnas-cloud` take it from there (`version.workspace = true`), the Mac and iPhone apps' builds write it into their Info.plist (`clients/apple-version.sh`), and the release workflow checks that the tag matches it. The Android app's version is still set in its own Gradle file.

OwnNAS also includes embedded ODT and XLSX editors. Open an `.odt` or `.xlsx` file, or create one from **New file**. The ODT editor edits the page directly, with formatting, headings and lists; the spreadsheet editor shows number formats, colours and merged cells, and recalculates common formulas as you type. The ODT module can be reused in other projects; see [web/odt-editor.md](web/odt-editor.md).


The **Gallery** (the picture button at the top, or #gallery) shows every photo and video in the library by the day it was taken, newest first, with albums and tags. Albums are virtual: they list photos wherever they are, without moving, copying, or changing them, and albums can hold other albums, like folders. Add photos from the Gallery (select them, then Add to album…), from the file browser (right-click → Add to album…), or from the preview. Two optional smart features run entirely on the server (Settings → Gallery switches them on and downloads their models once): **search by what photos show** — type words like “dog on the beach” in the Gallery’s search box, or drop a picture on it or choose Find similar photos to see photos that look alike (CLIP ViT-B/32, about 155 MB) — and **faces and people**, which finds faces, groups them into people you can name, merge (Same person as…), hide, or correct (Not this person), in a People tab (YuNet and SFace from the OpenCV model zoo, about 39 MB). Face data stays in OwnNAS’s database and can be deleted from Settings at any time. Both work through the library at the indexing speed you choose; not available in the Android build. Photos you would rather not see in the timeline can be hidden from it (right-click → Hide from Photos); they stay in their folders, albums, and tags, and Hidden in the Photos header lists them to bring back. Albums and tags are shared by everyone on the server, and they keep up when files are moved, renamed, or put in the Trash through OwnNAS. The timeline comes from an index OwnNAS keeps in its own database (dates from the photos' EXIF; for photos and videos without one, the date in the file name, such as `IMG-20210201-WA0003.jpg`, `PXL_20210201_134502123.jpg`, or `Screenshot_2021-02-01-13-45-02.png`; otherwise the file date); it is refreshed at start, every 30 minutes, and with Rescan (Settings → Gallery sets how hard this may work the computer: Slow, Medium, the default, or Fast), and it skips hidden folders, the Trash, and Apple Photos libraries.

**Setting dates by hand:** select photos and videos in the Gallery (or right-click them in the files) and choose **Set date…** to give them a date and time, to move them by an amount (2 hours later, 1 day earlier, for a camera whose clock was wrong), or to give them back their own dates. OwnNAS keeps the new dates in its database and does not change the files, so they stay exactly as backed up; a date set by hand wins over the camera's and the file name's, stays when the index is rebuilt, follows the files when they are moved or renamed through OwnNAS, and **Undo** (in Background jobs) puts the dates back. Other apps and computers still see the files' own dates. Read-only accounts, and folders an account may only look at, cannot change dates.

**Workspaces** keep groups of photos apart in the Gallery — Family, Work, Customer 1, and so on. A workspace is a name, some library folders, and photos and videos picked into it one by one; the switcher at the top left of the Gallery shows one workspace at a time (or All photos), and Photos, Albums, People, Places, Tags, search, Find similar photos, and On this day then show only the photos and videos in its folders and those picked into it.

To show everything in a folder in one or more workspaces, including photos added to it later, administrators can also start from the folder: right-click it in Files (or the empty space inside it) and choose **Show in workspace…**, then tick the workspaces. It's the same as adding the folder in each workspace's settings. A folder already shown through a folder above it is ticked and greyed out, with that folder named.

To show only some photos of a folder (a phone's camera roll, say), don't add the folder: select the photos anywhere in the Gallery (or in the files) and choose **Show in workspace…**, then tick one or more workspaces. A photo can show in Work and Private at once, and nothing moves. **Remove from “Work”** takes picked photos out of the workspace shown (photos there through its folders stay). Picks follow their files when they are moved or renamed through OwnNAS. Photos added to an album also show in the album's workspace, and an album moved to another workspace takes its photos along. **Not in any workspace**, in the switcher, shows the photos still to sort: in no workspace's folders and picked into none. Uploading to a workspace with no folders asks for a folder and then picks the uploads into the workspace. Each album belongs to one workspace (or to none, shown only under All photos), and can be moved to another with Move to workspace…. Administrators create, edit, and delete workspaces from the switcher's menu; deleting one keeps its albums and never touches photos or folders. The Gallery remembers the workspace last shown, and its address names it (`#gallery/w3/albums`, `#gallery/all`).

SQLite databases (`.db`, `.sqlite`, `.sqlite3`, `.db3`) open in a read-only viewer: pick a table or view to page through its rows (sorted by any column and filtered by text in any column), see its columns, `CREATE` statement, and indexes, or run your own `SELECT` queries (up to 1,000 rows, stopped after 10 seconds). The database is opened read-only, so the viewer never changes or locks it for the program that uses it; long text and blobs can be opened or downloaded whole.
## Native HTTPS with your own certificates

OwnNAS can serve HTTPS directly without a proxy. Generate a private CA and a
server certificate on the machine hosting OwnNAS:

```powershell
.\ownnas.exe tls generate --out ownnas-tls --host localhost --host 127.0.0.1 --host 192.168.1.50 --host nas.example.com
.\ownnas.exe serve --root D:\media --addr 0.0.0.0:8787 --tls-cert ownnas-tls/server.crt --tls-key ownnas-tls/server.key
```

Replace the example IP and domain with the addresses users will actually enter.
Open `https://192.168.1.50:8787` or `https://nas.example.com:8787`. Include
`127.0.0.1` if using `--open`. DNS names must resolve to the server. HTTPS enables
Secure login cookies automatically. Without the TLS options, OwnNAS continues to
serve HTTP. You can also supply an existing PEM certificate chain and matching
unencrypted PEM private key. Both TLS options are required together; invalid
certificates or keys prevent HTTPS startup rather than falling back to HTTP.

At startup `ownnas serve` prints `HTTPS certificate SHA-256: …`. The Android app shows the same
fingerprint the first time it connects, and trusts the server once you confirm it matches, or
when you pick `ca.crt` instead.

Distribute **only `ca.crt` or `ca.cer`** to users, through a trusted channel. Never
include `ca.key` or `server.key` in downloads or FTP uploads. Each installation
should have its own private keys. Keep the certificate directory outside the shared folder. Restrict access to the key files on Windows
using the folder's Security permissions. On Unix, generated keys have mode 0600.

On Windows, double-click `ca.cer`, choose **Install Certificate**, select
**Current User**, and place it in **Trusted Root Certification Authorities**.
Alternatively, from a terminal running as that user:

```powershell
certutil -user -addstore Root ownnas-tls\ca.cer
```

On macOS, import `ca.crt` into Keychain Access and set its SSL trust to Always
Trust. On iPhone/iPad, install the certificate profile, then enable full trust
under Settings → General → About → Certificate Trust Settings. Android allows
installing a CA certificate under security settings; individual apps may have
their own trust policy. Browsers with their own certificate store may require a
separate import. Installing a private CA allows it to authenticate HTTPS servers;
users should install only a CA they recognize and trust.

Generated server certificates last one year; the CA lasts ten years. The
`tls generate` command refuses to overwrite an existing directory. To replace
an expired server certificate, issue a new certificate using the saved CA key
and the same DNS/IP names, or generate a new directory and have users install
its new CA. Restart OwnNAS after replacing its certificate/key files.

The shared folder is saved in the database after setup. Later starts reuse it
when `--root` is omitted. Use `start.bat --root "D:\media"` in the Windows
package to change the saved folder. Older installations without a saved folder
ask for it once on the next interactive start.

In Icons and Masonry views, use the bottom status bar Size slider to resize tiles. The
selected size is remembered in the browser and also applies on mobile.

Command+Up (Ctrl+Up or Alt+Up off a Mac) opens the parent folder and
Command+Down (Ctrl+Down) opens the selected folder or previews the selected
file. These shortcuts leave text inputs, editors, and dialogs alone. The
page tells a Mac from other computers and shows each shortcut with the keys
of the one in use (⇧⌘K lists them). **⇧⌘H** (Ctrl+Shift+H off a Mac) goes
to the library's top folder from anywhere, as Home does in Finder and as
the OwnNAS button at the top does.

Explorer browsing additions:

- Type while the file browser is focused to move into Search and filter names
  immediately. Text inputs, dialogs, previews, and modifier shortcuts keep
  their usual behavior. Press Enter in Search for recursive/content results.
- Details view has sortable Name, Size, Type, Modified, and Created columns.
  Drag column separators to resize, or focus a separator and use Left/Right.
  Column widths and sorting are remembered. On narrow screens, scroll sideways.
- Group files by Type, Date, or Tags using the Group selector. Click a group
  heading to collapse or expand it. A file with multiple tags appears in each
  tag group; selecting it selects the same file throughout.
- 3D thumbnails render automatically for visible supported models, including
  search results. They use the same loaders as the 3D preview, with a neutral
  background and lighting. Rendering runs one file at a time. A browser cache
  stores up to 256 thumbnails, keyed by library, user, path, modification time,
  file size, and thumbnail version. A different browser generates its own cache.
  The first generation downloads the model. Files over 80 MB or models over
  two million triangles keep their icon. CAD conversion has a 30-second budget.
  Broken/unsupported models keep their icon; hover for the reason. GLTF buffers
  and textures may reference sibling files inside the library. Remote external
  resources are not loaded. WebGL is required for thumbnail rendering.

Column view keeps each folder level visible beside its children. Select a folder to open the next column. Drag files onto folders, columns, or breadcrumb destinations to move them; hold Option/Alt or Ctrl to copy. Desktop file drops still upload to the current folder.

The bottom toolbar includes Undo (Ctrl/Cmd+Z) for rename, move, and sending items to Trash. History lasts for the current signed-in page session, up to 100 individual items; a multi-item operation is undone one item at a time. Undo refuses an occupied original location and remains available for retry. Copy, upload, edits, and permanent deletion are not currently undoable.
