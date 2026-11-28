# GUI apps from the server in a panel (idea, not started)

Show a desktop program that runs on the server (LibreOffice, GIMP, a CAD or data tool, a Windows
program through Wine) in a panel next to the files and terminals, as terminals are shown today.
Parked on 2026-11-28; nothing is implemented. This is the analysis made then.

Legend: `[x]` done · `[~]` partly · `[ ]` to do

## Decision

- Linux servers only. On macOS and Windows the option is not offered at all (the Apps setting and
  button do not appear).
- Engine: **TigerVNC's `Xvnc` + noVNC**, one invisible screen per app, not Xpra (see below).

## Why Linux is the easy case

On Linux a program can run in an invisible virtual screen (an X server with no monitor), made
just for it: nobody at the server sees it, and several people can each have their own apps.

macOS and Windows have no such screens: apps draw only on the real desktop of a signed-in user.

- Someone must be signed in on the server (automatic sign-in, which weakens the machine), or at
  the login screen and after a restart there is nothing to show.
- The app appears on the server's real screen, sharing its mouse and keyboard with whoever is
  there.
- A background service cannot start window apps (Windows "Session 0", macOS daemons): it needs a
  helper running inside the signed-in user's session.
- A Mac or PC with no monitor needs a dummy HDMI plug or a virtual display driver, or the picture
  is tiny or black.

What would be possible there, if ever wanted:

| | Simple: the whole desktop | Hard: one app window |
|---|---|---|
| macOS | Built-in Screen Sharing (VNC), shown through noVNC | ScreenCaptureKit for one window + CGEvent input; Screen Recording and Accessibility permissions; much custom code |
| Windows | A VNC server (TightVNC, UltraVNC), or RDP (Pro editions) through a web gateway | Windows Graphics Capture + SendInput, and the user-session helper; much custom code |

## Engines compared (Linux)

| | What it gives | Availability (checked 2026-11-28) |
|---|---|---|
| Xpra | Each app window on its own, resizable, clipboard, file transfer, HTML5 client: the best fit on paper | **Not in Debian 13 (trixie)**; Ubuntu 24.04 has only 3.1.5. Current versions need Xpra's own apt repository: too fragile a requirement |
| **TigerVNC `Xvnc` + noVNC** (chosen) | A virtual screen per app, shown in the browser; remote resize to the panel's size | `tigervnc-standalone-server` 1.15 (Debian 13) / 1.13 (Ubuntu 24.04); `novnc` 1.6 / 1.3; `matchbox-window-manager` in both |
| KasmVNC, Selkies | Smoother video, even 3D | Heavier, best with a GPU |
| Apache Guacamole | Full remote-desktop gateway | Too heavy (Java, its own server) |
| GTK Broadway | GTK apps in the browser | GTK only |

Install line for the chosen engine:
`sudo apt install tigervnc-standalone-server novnc matchbox-window-manager`

## Design (Linux)

Server (a new `src/gui_apps.rs`, built everywhere, offered only `cfg!(target_os = "linux")`):

- [ ] Settings (in the database): turned on or off (off by default), and the apps an
  administrator defines: a name and the command to start it (run with `sh -c`, as the OwnNAS
  service account).
- [ ] Find the tools: `Xvnc` on PATH, noVNC's folder (`/usr/share/novnc`, with `core/rfb.js`), and
  the window manager (optional). Show what is missing, with the install line, in Settings and
  Health.
- [ ] Start an app: a free display number (no `/tmp/.X<n>-lock`), then
  `Xvnc :<n> -rfbport -1 -rfbunixpath <data>/apps/<id>.sock -rfbunixmode 0600 -SecurityTypes None -geometry 1280x800 -depth 24`,
  then `matchbox-window-manager -use_titlebar no` and the app, both with `DISPLAY=:<n>` (and
  `GDK_BACKEND=x11`, `QT_QPA_PLATFORM=xcb`).
  - A **Unix socket readable only by the OwnNAS account**, so no network port is opened and no
    VNC password is needed: other local users cannot connect. (`-rfbunixpath` needs TigerVNC 1.11
    or newer; both distributions above have it.)
  - The window manager makes the app fill the screen and handles its dialogs.
- [ ] Sessions kept in memory: id, app, user, display, the three processes, when started. Ends when
  the app exits (the window manager and `Xvnc` are stopped then), or with Stop. A limit on how
  many run at once (each LibreOffice takes a few hundred MB).
- [ ] Proxy: a WebSocket route (`/apps/ws?id=…`) that pipes bytes between the browser and the
  session's socket, as websockify does. Same checks as terminals: signed in, administrator,
  Origin header (no cross-site WebSockets), HTTPS and two-factor from outside the network.
- [ ] Serve noVNC's files from its folder at `/apps/novnc/…` (paths kept inside it), and an
  OwnNAS page (`/apps/view?id=…`) that imports `core/rfb.js` and connects with
  `resizeSession = true`, so the app's screen follows the panel's size. Keep the page's security
  policy strict (same-origin scripts and WebSocket only).
- [ ] API: `GET /api/apps` (supported, on, tools, apps, running sessions), `POST /api/apps/settings`
  (turning on asks for the account password, as terminals do), `POST /api/apps/start`,
  `POST /api/apps/stop`. On macOS and Windows, `supported: false` and nothing else.

Web:

- [ ] Settings: an "Apps on the server" section (next to Terminal), shown only when supported: turn
  on, add, rename and remove apps, and what is missing to install.
- [ ] An Apps button in the top bar (administrators, when on): start an app or return to a running
  one.
- [ ] Open apps as tiles in the terminal panel (`web/terminal-panel.js`): terminals are already
  iframes in tiles, so an app is another tile whose iframe is `/apps/view?id=…`. It keeps running
  when its tile is closed, so it can be reopened, from a phone too.
- [ ] Later: "Open with…" on a file starts an app with it; clipboard between the browser and the
  app (noVNC's clipboard API).

## Limits

- Video, games and 3D are sluggish without a GPU; office and work programs are fine.
- On a phone desktop apps work but are awkward on a small touch screen.
- Windows-only programs need Wine: many run, some do not. Check the program first (the Kinco HMI
  tool was the example in mind).
- Security: this is remote control of programs on the server. Off by default, administrators only,
  two-factor from outside, apps run as the OwnNAS account (never root).

## Effort

A first working version (start apps, the proxy, the page, a tile, settings, the checks) is about a
day or two. Testing needs a Linux machine: a Docker container on the Mac works
(`debian:trixie` with the packages above, the Linux build of OwnNAS inside, its port mapped).
