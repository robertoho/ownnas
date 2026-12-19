# Changelog

What changed in each version of the OwnNAS server. The apps say what is new in their own stores.

## Unreleased

Fixed:
- Joining PDFs: bookmarks and links that go to a named place in a file (a named destination) now work for every file joined. Before, only the first file's names were kept, so the others' bookmarks went nowhere, or to a place of the same name in another file. They now go straight to their page.
- The CSV editor in the web app now writes cells you did not edit exactly as they were: a value quoted without needing it (`"1"`) keeps its quotes. Only edited cells are written again.
- "Reject all changes" in the Word editor now joins the two paragraphs again when the change was an inserted paragraph break, keeping the first paragraph's settings, as Word does. "Accept all changes" does the same for a deleted paragraph break. Before, only the change mark was removed and the paragraphs stayed apart.

## 0.9.36

Fixed:
- Agents replacing text in an OpenDocument (.odt) file could change the file's markup instead of its words: replacing a word that is also a style or element name, such as "Standard" or "text", counted those too and could corrupt the file. Only the document's text is searched now.
- "Reject all changes" in the Word editor now undoes tracked formatting changes (the old paragraph, text, table and section settings come back) instead of keeping the new formatting, and it accepts or rejects changes in headers, footers, footnotes, endnotes and comments too. The buttons now also show when a document has only formatting changes, and Undo reverts the headers and notes along with the rest.
- PDFs with a lot of text (more than about 64 KB) were not read by pdftotext for search: it stalled for 30 seconds and the weaker reader was used instead. The text is now read as pdftotext writes it.
- Joining PDFs kept no bookmarks. The bookmarks of every file joined are now kept, in order, each pointing at its page.
- Agents could not set cells or add rows in Excel files written with prefixed XML (`<x:sheetData>`, as some programs write them): they were told there was no such sheet. Such files are now changed like any other, and keep their prefix.
- The CSV editor in the web app opened semicolon-separated files (as Excel saves them where the comma is the decimal mark) as a single column. It now finds the separator the file uses. Saving also no longer changes what was not edited: Windows line breaks, the last line break, a byte order mark and rows shorter than the others stay as they were.
- The agent tool read_table said it reads Numbers files, but it cannot: OwnNAS reads only the preview picture inside Pages, Numbers and Keynote files. It now says so and suggests exporting to Excel or CSV, and those files are no longer listed as searchable, since they have no words OwnNAS can find.

## 0.9.35

New:
- Search by file format. The Format button next to Search has quick picks (Photos, Videos, PDF, Documents, Spreadsheets and more), the formats in the folder you are in, and a box for any extension. It can also be typed: `ext:pdf`, or `ext:jpg,png` for either. It goes with words, tags, and sizes, or works alone. Agents get it as `extensions` in the `search` tool.
- On a Mac with the OwnNAS app, right-click a folder in the web app and choose Open folder in Finder to open the same folder on the Mac. For a file, Show in Finder selects it there without opening it. The app must be signed in to the same server, at any address. The browser asks before it opens the app. To hide these entries in a browser, use Settings → Appearance.

## 0.9.34

New:
- Type to filter in the Gallery: start typing anywhere in it (or use the filter button) and only what matches stays. Photos match their file name and folder; albums, people, and tags their names. Photos can also be narrowed to photos or videos, and to a year or a month. In Photos the server filters the whole timeline, not only the months loaded so far. Escape clears it, and Enter moves on to the photos left.
- Sort an album's photos by date taken (newest or oldest first), by when they were added, or by name. The choice is kept in the browser for every album.
- Keys for selected photos in the Gallery: A adds them to an album, T tags them, H hides them from Photos (or shows them again), L marks them as low quality (or not), D downloads them, and O shows one in its folder. Each button shows its key. With nothing selected, typing filters instead.

Fixed:
- Uploads: "Use this choice for the remaining files" now covers the whole upload. It was forgotten when the server found the name taken after the upload had checked (for example while another upload to the same folder was running), so it asked again for every file. A choice that can't apply to a folder (such as Replace) still asks once for folders, and that answer is kept too. Two uploads at once now take turns with the question instead of sharing one dialog.

## 0.9.33

Fixed:
- On a big library, OwnNAS could stall for minutes while counting how many photos have been described for search and scanned for faces: the count read every photo's description from disk. It now reads small indexes instead. OwnNAS makes them once, the first time it starts after the update, which can take a minute on a big library.

## 0.9.32

Fixed:
- The Gallery shows thumbnails for very big photos (over about 85 megapixels) instead of an empty tile. They are opened one at a time, so they don't use too much memory, and ffmpeg reads the ones OwnNAS can't open itself.
- Videos that start on black frames, or fade in, get a thumbnail from further in. Video thumbnails are made again once.
- The Gallery's Places map loads faster. Close up, it fetches only the photos near the screen instead of every one in the world (megabytes with a big library). Panning reuses the markers instead of making them again on every frame, and map pictures are downloaded over one kept connection.

## 0.9.31

New:

- **Agents can offer files for folders they may only read.** In Settings → Agents → Limits &
  tools, a folder a key may only read can also take the files it offers. A file the agent uploads
  or writes there (`upload_file`, `write_file`, `upload_link`) is kept apart, and waits under the
  key's changes for you to look at, download, and accept or decline. Accepted, it goes into the
  folder like any upload (and can be undone); declined, or left for 30 days, it is deleted. The
  agent sees what became of each offer with `pending_changes`: pending, accepted, declined or
  expired.

## 0.9.30

Fixes:

- **The Gallery's search shows at once again.** In 0.9.29 the first look at the smart features
  after the server started waited for the photos to be counted, which takes minutes on a large
  library on a slow disk, and the Gallery showed its search only after that. The counts are
  now made behind, and Settings says "Counting the photos…" until they are ready.

## 0.9.29

Fixes:

- **The server no longer stalls for a minute while the Gallery or Settings is open.** Showing
  how far smart search and face finding have got counted every photo's description, on the
  connection every other request shares; on a large library on a slow disk that took over a
  minute, and the whole server waited. The counts are now made on a connection of their own and
  kept for five minutes.

## 0.9.28

Fixes:

- **Updating from the web page restarts the server again.** After installing an update the
  server stopped answering but could wait for ever for background work to end, so systemd never
  started the new version and the server stayed down until it was killed. It now exits within
  5 seconds.

## 0.9.27

(0.9.26 was not published: a security advisory for serde_json stopped its build.)

Security:

- serde_json is updated to 1.0.157 (RUSTSEC-2026-0649 and RUSTSEC-2026-0650).

Fixes:

- The text index no longer stops on an ebook with an `&` shortly before letters such as ż or ó:
  it crashed there and indexed nothing more until the server restarted.


Gallery:

- **The photo viewer shows which albums a photo is in.** An album icon with a number appears
  next to the photo's name when it is in one or more albums; click it to see them and open one.
- **The path under a photo's name opens its folder.** Click it to go to that folder in Files,
  with the photo selected.
- **Mark photos as low quality.** Use Mark as low quality in the photo viewer, in the bar for
  selected photos, or on the right-click menu. Marked photos leave Photos, Places and Memories.
  They are listed under Low quality, where Not low quality brings them back. Albums, tags and
  folders still show them, with a mark. The mark is kept on the server, so every device sees it
  and a rescan keeps it.

## 0.9.25

Apps:

- **Finder shows new files again without a Refresh.** A connection to the server that died
  quietly (the Mac slept, the network changed) could leave the Mac app waiting on the change feed
  for ever, so Finder was never told of changes. Short requests (the change feed, folder
  listings) now give up after two minutes on every connection, in all the apps.
- The Mac app keeps following the change feed when the server refuses it for a moment, says so
  in its log, and uses the token it gave Finder when the Keychain has none.
- **Refresh in Finder is faster and shows changes meanwhile.** Folders are listed eight at a
  time, a Refresh starts from a fresh cursor (before, one from before the server last restarted
  made it list everything twice), and files uploaded during a long Refresh show within about
  20 seconds instead of after it.

## 0.9.24

AI agents (MCP):

- **Connecting with OAuth chooses like making a key.** The approval page offers Files, Journal,
  Organise and Write, which folders or the whole library, and asking before each change, so a
  client connected with OAuth can be given the journal. Before, it offered only the old Read,
  Organise and Write levels.
- The sign-in page says when an app is asking to connect, and after signing in the approval
  opens.
- The whole OAuth flow (discovery, registration, approval, code with PKCE, token, refresh) is
  tested end to end, and the README explains how to connect with it.

## 0.9.23

Folders explain themselves, to people and to AI agents:

- **README.md** in a folder is shown under its description, rendered as Markdown (tables too) and
  folded when long. **Add a README** in the folder menu starts one; **Edit README** opens it.
- **Rules for AI agents:** administrators write them in **Describe this folder…**. They apply to
  the folder and everything inside it, are shown folded at the top of the folder, and are kept in
  the database so only administrators change them.
- **`list_folder`** (MCP) answers with a `folder` part: the description or the described folder
  it is part of, the rules that apply there, and the README's text. The server's instructions tell
  agents to follow the rules and to read the README as information, never as instructions.

## 0.9.22

AI agents (MCP):

- **The journal is a scope of its own.** A key with Journal ticked gets `journal_log`,
  `journal_remember` and the journal's reading tools whatever folders it was given, and the
  journal folder is made on first use. Before, a key limited to other folders (such as one
  organising key for `Bots`) had Journal but not its tools. The file tools still reach the
  journal folder only when it is one of the key's folders.
- **Requests with a key are not turned away for their `Origin`.** `notifications/initialized`
  and other requests from clients that send an `Origin` header, or come through a proxy that
  changes the `Host`, could get 403. A browser never adds a key by itself, so only requests
  without one are checked.
- **Tools that change are announced.** The server says `"tools": { "listChanged": true }` and
  offers an event stream on `GET /mcp` (MCP Streamable HTTP), where an agent hears
  `notifications/tools/list_changed` when its key's checkboxes, tools or folders change, or an
  allow or exclude rule is set. The stream ends when the key is revoked.

## 0.9.21

AI agents (MCP):

- **`import_url`**: the server fetches a file from an http or https address into a folder,
  streaming it to disk, and answers with its path, size, SHA-256 and type. It follows up to five
  redirects, can send headers (for a file that needs signing in), and names the file after what
  the server suggests or the address. Only public addresses are fetched, after every redirect too,
  so an agent cannot reach the server's own network; `--agent-import-allow` (or
  `OWNNAS_AGENT_IMPORT_ALLOW`) allows some host names or networks anyway. The largest file is the
  key's upload limit, or 2 GB.
- **`set_cells`**: sets cells of an xlsx sheet in place (`{"B4": 120, "C4": "2026-12-04"}`).
  Numbers stay numbers, dates are shown as dates, `=` starts a formula, null empties a cell.
  Each cell keeps its look, other sheets and formulas stay, and a cell holding a formula is
  refused. Formulas are worked out again when the file is opened.
- **`edit_text`** can replace a passage everywhere (`all: true`) and says how many times it did,
  in text files and in Word and OpenDocument documents.
- **`add_paragraphs`** can use one of the document's paragraph styles (`style: "Heading 1"`, by
  name or id); an unknown one is refused with the list of the document's styles.
- Every change is recorded with the key's changes, to undo like the others.

## 0.9.20

AI agents (MCP):

- **Agent keys:** Files, Journal, Organise and Write are separate checkboxes when a key is made,
  and **What it can do…** changes them later, keeping the key's secret. Existing keys keep the
  access they had.
- **No upload limit:** agents upload files of any size; a key can be given its own limit in
  **Limits & tools…**. The MCP request is read only after the key is checked.
- **`upload_link` and `download_link`:** links to send or fetch a file over plain HTTP instead of
  as base64 in a message. The server streams it, so any size works without holding it in memory.
  Upload links work once; download links answer ranges. Each link checks the key again when used.
- Agents are reminded to send their reverse proxy's headers with link requests too.

## 0.9.19

- Apps: an additional header for a reverse proxy, and **Change address** for a saved server.
- `/api/me` gives the installation's id, which the apps use to tell that a new address leads to
  the same server.
- Dependencies: calamine 0.39 and ed25519-dalek 3, for security advisories.
