# OwnNAS for the Mac

A menu bar app that puts each OwnNAS server you sign in to in Finder's sidebar, as Dropbox and
OneDrive do. Files show without being downloaded ("online-only") and download when you open
them. In Finder's menu, **Keep Downloaded** downloads a file or folder and keeps new versions
coming, and **Keep Online Only** frees the space and stops that. What you add, change, rename or
delete there goes back to the server (deleting moves to the server's Trash).

For an account with two-factor sign-in, a code field appears after the password (the
authenticator app's six digits, or a recovery code). The app keeps the session token, so the
code is not asked for again until it expires or you sign out.

**Additional header** (on the sign-in window) is a name and value sent with every request, Finder's
included, for a reverse proxy in front of the server that asks for its own key or identification.

**Change address…** (in the menu bar, under the server) moves a server to a new address: a new
IP or domain, or `https://` now. Its place in Finder and the files downloaded there stay. The
app checks that the new address leads to the same account on the same server (servers since
0.9.19 say which installation they are) and refuses otherwise.

The Finder part is a File Provider extension, the same code as the iPhone app's Files location
(`../ios/OwnNASFiles`). Changes made on the server, whether through OwnNAS or on its disk
directly, reach Finder within seconds: the app follows the server's change feed
(`/api/sync/changes`) and tells Finder, and the extension reads what changed. This needs the
app running (**Open at login**). Finder does not look for changes in a folder it has already
shown, not even when you open it again, so when the feed cannot say what changed (the server
restarted or missed changes) the extension lists every folder Finder has shown again, adding
what is new and removing what is gone. A server that cannot watch its folder, or is from before
the change feed, is looked at that way every minute. A server that cannot watch its folder but
finds changes by looking through it (`"scanning"` in the feed) sends them as usual: those made
through OwnNAS arrive within seconds, those made on its disk within five minutes.

**Refresh** in Finder's menu lists the selected folder (or the folder a selected file is in) again
from the server, with what Finder has inside it; **Refresh in Finder** in the menu bar does it
for every folder of that server. What the app hears from the change feed and tells Finder is
logged: `log stream --predicate 'subsystem == "app.ownnas.mac" OR subsystem == "app.ownnas.files"'`.

**Open folder in Finder** and **Show in Finder** in the web app's right-click menu open an
`ownnas://open?server=…&address=…&user=…&path=…` link, which this app takes (`LocalLink.swift`).
It finds the server by its installation id, so the page and the app may use different addresses.
Any website can make such a link, so it only shows places in Finder, inside servers signed in to
here, and never opens a file.

**About OwnNAS** in the menu shows the app's version and build, and the address and version of
each server it is signed in to (asked for each time the window opens). **Copy Details** puts it
all on the clipboard, for a bug report.

## Building

Needs Xcode, XcodeGen (`brew install xcodegen`) and Rust (rustup).

```bash
cd clients/macos
xcodegen
xcodebuild -project OwnNAS.xcodeproj -scheme OwnNAS -configuration Release -derivedDataPath build/dd build
```

Xcode runs `build-rust.sh`, which builds the shared Rust library for Apple silicon and Intel
Macs and its Swift bindings. The app needs macOS 15 or later.

It is signed with the Developer ID of team K27HXR2Q62 (see `project.yml`). Its App Group starts
with the team ID, so no provisioning profile is needed. To build under another team, change
`DEVELOPMENT_TEAM` and `OWNNAS_APP_GROUP`.

### A release

`./release.sh` builds `build/dist/OwnNAS-<version>-mac.dmg`, a disk image for the releases page.
It holds the app for Apple silicon and Intel, notarized and stapled, so it opens on any Mac
without warnings.

The version is not set in `project.yml`: after each build, `../apple-version.sh` writes the
release version from `[workspace.package]` in the top `Cargo.toml` into the app's and the
extension's Info.plist, with the number of commits as the build and the commit itself
(`OwnNASCommit`, ending in `+` when there were changes not committed). So bumping the release
version there is all a release needs; the disk image is named after it too.

Notarizing needs the team's Apple credentials in this Mac's keychain. Store them once:

```bash
xcrun notarytool store-credentials ownnas-notary --apple-id <Apple ID> --team-id K27HXR2Q62
```

This asks for an app-specific password, made at account.apple.com.

The icon is drawn in `icon/AppIcon.svg`. `icon/AppIcon-small.svg` is the same with heavier
lines, for the 16 and 32 pixel sizes. To change the icon, render the PNGs in
`OwnNAS/Assets.xcassets/AppIcon.appiconset` from them, for example with `rsvg-convert -w 512`.

## The first time

1. Open OwnNAS: its icon is in the menu bar, and a window asks for the server, username and
   password.
2. macOS keeps a new app's place in Finder off until you allow it. If the menu says so, choose
   **Allow in System Settings…** and turn OwnNAS on under File Providers. If you cannot find it
   there, run `pluginkit -e use -i app.ownnas.mac.files` in Terminal.
3. **Open at login** in the menu keeps it running, so changes on the server keep coming.

## Notes

- The extension keeps the identifiers the system knows files by in
  `items-<server>.sqlite`, in its container's Application Support. Versions up to 0.9.42 kept
  them in `ids-`, `keep-` and `folders-<server>.plist`, which are read once and left there.
  Deleting the database makes every file a new one to the system.
- Hidden files (names that start with a dot, such as `.gitignore` and `.git`) are synced both
  ways; Finder does not show them. `.DS_Store`, lock files, and OwnNAS's own temporary files stay
  where they are (`HiddenFiles.swift`). A hidden file that differs from one the server already
  has is never written over it. On iPhone and iPad hidden files are left out of Files.
- Debug builds open About at launch when `OWNNAS_TEST_ABOUT` is set, and log what it shows
  (`log show --predicate 'subsystem == "app.ownnas.mac" AND category == "about"'`).
- The sign-in token stays in your login Keychain. The extension gets it from the app with the
  place in Finder, because Developer ID apps cannot share Keychain items without a provisioning
  profile.
- Debug builds can sign in without the window, for tests: launch with `OWNNAS_TEST_ADDRESS`,
  `OWNNAS_TEST_USER` and `OWNNAS_TEST_PASSWORD` set (`open --env …`), and `OWNNAS_TEST_CODE`
  for an account with two-factor sign-in.
