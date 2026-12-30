# Changelog

What changed in each version of the OwnNAS server. The apps say what is new in their own stores.

## Unreleased

### Added

- **Changes agents ask for show as a notification.** When an agent whose key asks first wants to change something, a card appears within seconds, wherever you are in the web app, with what it wants to do and **Approve** and **Decline**. It stays until you answer or hide it, and the browser tab's title counts what is waiting. Over HTTPS, OwnNAS can also show a system notification while its tab is open behind other windows.
- Settings → AI agents lists the changes waiting for you first, from every key, with the buttons to answer them.

### Fixed

- **Changes (1 waiting)** on a key opens the list. It had opened by itself, out of sight further down, so pressing the button closed it.
- Approving a change that could not be carried out says why.

## 0.9.50

### Fixed

- Agents whose app reads only the structured part of an answer (Claude's desktop app does) get the text of files, earlier versions, notes and journal pages, not just their details.

## 0.9.49

### Added

- **Rename wiki pages.** A page of the wiki has a **Rename** button, which also moves it to another area. The links to it follow, on other pages and in the log, and each changed page keeps its earlier version. Agents have `journal_move` for it, which can also put a page merged into another one in the Trash; both can be undone in Settings → Agents.
- **Worth tidying.** At the end of the wiki's home: links to pages not written yet, pages with the same name, and pages that are empty, long, not linked to any other, or active but not changed for 90 days. Agents see the same with `journal_check`.

### Fixed

- Renaming or moving a journal page, or a folder of them, in the file browser no longer breaks the `[[links]]` to it.

## 0.9.48

### Added

- **Better wiki tools for agents (MCP).** `journal_read` finds a page by its name alone, and says where its links lead, what links to it and which days of the log are about it. The new `journal_rewrite` writes a whole page anew, to tidy one that has grown or to merge two; it refuses when the page changed since the agent read it, and what the page held stays in its history. A new page with the name of one already there is refused unless the agent says it is about something else, and one with a similar name is pointed out. `journal_recall` also finds pages by meaning, where documents are read by meaning (Settings → Indexing → Ask).

### Fixed

- When two agents write to one journal page at the same moment, the second is told to try again instead of writing over the first.
- Documents are read by meaning as soon as Ask's model is downloaded, not up to two minutes later.
- A journal page's header keeps lists written over several lines when an agent adds to the page.

## 0.9.47

### Added

- **Wiki.** The book button at the top shows the journal your agents keep as pages to browse: a home with the areas, what changed lately and by whom, and the latest days of the log; each page with its links, what links to it, where the log mentions it and its contents; and a search over all of it that needs no accents. A link to a page not written yet is red, and starts it. The pages stay Markdown files in the Journal folder, with their history. An account limited to some folders sees only the pages in them.

### Fixed

- `[[Links]]` between journal pages open the page. Before, the web app looked for a note with that name and offered to make one.
- `journal_topics` gives what a page says as its summary, not the line with who wrote it.
- Text between underscores (`_like this_`) shows in italics.

## 0.9.46

### Fixed

- **Updating from the web page restarts the server when something is still connected.** Over plain HTTP, the old server waited without limit for open connections, such as an AI assistant listening over MCP. It no longer answered, but never exited, so the new version did not start until the service was restarted by hand. Open connections now get 5 seconds. The update that brings this fix is still installed by the old version, so it can need `sudo systemctl restart ownnas` one last time.

## 0.9.45

### Fixed

- Mac, iPhone and iPad apps: folders with more than 5,000 items show all of them in Finder and Files. Before, the rest were missing, their copies on the device could be removed as if deleted on the server, and a new file saved there reached the server but was sent again for ever. Update the server too: with an older one, the app still shows only the first 5,000, but takes nothing for deleted, and new files sync.

## 0.9.44

### Fixed

- Mac app: hidden files and folders saved in Finder (`.gitignore`, `.git`) reach the server. Before, a hidden folder was made there empty and what was in it stayed on the Mac, waiting for ever. Those already stuck are sent now. A different hidden file on the server is never written over, and `.DS_Store` stays on the Mac. (The server itself is unchanged.)

## 0.9.43

### Fixed

- Mac, iPhone and iPad apps: files that are only online open in Finder and Files while large folders are being listed. Listing many new files could hold up every download for minutes. Listing a folder now saves once, however many files are new in it, and downloads no longer wait for listings. What was chosen to stay downloaded is kept. (The server itself is unchanged.)

## 0.9.42

### New

- Folder history. **Keep history…** on a folder keeps snapshots of it as a whole, whatever changes it (a program writing its project files on the server, the apps, agents, or the page): after changes once the folder is quiet, hourly, or daily, kept for 3 months to ever, with names and patterns left out. **History…** shows each snapshot with what was new, changed or gone, opens and downloads files as they were, and puts a file, a folder, or the whole folder back, as a copy or in its place (what was there goes to the Trash). It needs restic 0.17 or newer, and keeps its store in OwnNAS's data folder. Agents get folder_history.

## 0.9.41

### Fixed

- Reindexing a folder's text forgets only that folder's rows, found from the index. Before, it read every file's words in the whole text index while holding the database (8 seconds on a large library), and everything else that writes waited.

## 0.9.40

### New

- Item counts, as in Finder and Explorer. Folders show how many items they hold ("12 items · 3.4 GB"; hover for how many are folders and files), and the status bar shows the folders and files in the open folder and, under "In all", the files, folders and size inside it at every level. Hidden items are not counted.

### Fixed

- Names are kept exactly as they are. OwnNAS takes every file and folder name the server's disk takes: colons, double spaces, spaces and dots at the ends, and names up to 255 bytes (200 before; about 127 Polish letters now) are no longer changed or refused when uploading, renaming, making folders, unpacking ZIP files or backing up phones. Files already there with such names open, too. Only `/`, `\`, control characters, and on a Windows server what Windows forbids, still cannot be used.
- Compressing works for items with two dots in a row in their names ("v1..2.txt").
- Windows app: a server name Windows cannot hold ("a:b.txt") no longer keeps its whole folder from opening; that item stays on the server and is left out, and the log says so.

## 0.9.39

Faster:
- Agents setting many cells in a big spreadsheet: the sheet is now read and written once instead of once per cell. Setting 10,000 cells in a 30,000-row sheet went from minutes to about a second.
- Agents reading a spreadsheet a page at a time with read_table: only the sheet asked for is read, and it is read once and remembered while the agent pages through it, instead of the whole workbook on every page.
- Agents reading a long document a part at a time with read_text: its words are read once and remembered while the agent reads on, instead of read from the whole file for every part. Reading an earlier version of a document no longer copies the version first: it is read through a link.
- Undo in the Word editor keeps only what each step changed, not a whole copy of the document. In a big document, undo now goes back through hundreds of steps, where it reached only the last few.

New:
- Kinds and records. Folders and Markdown files can say what kind of thing they are (a location, a contract, a machine, anything) and hold fields such as status, address or an expiry date, in plain front matter at the top of a README.md or Markdown file. A kind is described once in a Markdown file, with its fields and their types, the fields a record must have, and the folders it should hold. The web app shows a folder's kind and fields above its README. Agents get list_kinds, find_records (by kind and fields, with what is missing or wrong) and set_fields (checked against the kind, made in the folder's README.md, kept in its history); list_folder shows a folder's kind and fields too. See "Kinds and records" in the README.
- Due dates in records. A kind can mark date fields as deadlines (due: expires, next_service), with how many days ahead to tell of them and a value that means nothing is due (done when: status = cancelled). The web app's status bar says when some have passed or are coming up, with the list a click away, and agents get due_dates.
- Agents can ask where a new file goes (suggest_place). From the file's name and what it is about, OwnNAS suggests the folders it belongs in, best first: the folder of the record it names for its kind (a license about Rome goes in Rome's Licenses folder), where records of its kind are kept, folders whose descriptions fit, and folders holding files named alike. Each says why, with the folder's rules for agents and whether the key may put the file there or only offer it.
- Links between records. A field of type link, or any value in double brackets, links a record to a folder, a file, or another record by its title or name ([[Rome car wash]]). A folder's card in the web app lists the records that link to it, and links by name open the right place. Agents get related (what a record links to, and what links to it) and links_to in find_records; a link that leads nowhere counts as a problem. A record's title is now its README's first heading when it has no title field.
- Documents by meaning. With Ask's model on, Settings → Indexing → Ask can also have it read the words in documents, so a search lists the documents closest in meaning under "Close in meaning", even without the words searched for or in another language. It runs on the server, at the indexing speed. Agents get search_meaning.
- Rows and columns can now be inserted and deleted in the spreadsheet editor on sheets with pivot tables or threaded comments, which was refused before. A pivot table moves with its cells (rows and columns cannot cut through one, as in Excel), threaded comments move with their cells and go with them, and a pivot table's data range grows or shrinks when rows or columns change in its data; Excel reads that data again when the file is opened.
- Pages, Numbers and Keynote files are searched by the words in them, and agents read those words with read_text: a document's text, a presentation's slides and notes, a spreadsheet's sheet and table names and the text in its cells (not its numbers). Before, only their preview picture was read. Files already in the library are read after the update.
- A file open in an editor (text, Word, OpenDocument or Excel) that is changed somewhere else meanwhile, by an agent, another person or a program on the disk, now shows a warning at once, with a button to open the new version. Before, it showed nothing until saving.
- Editing text formatted in parts inside a spreadsheet cell (a word in bold, a word in red) keeps that formatting: characters kept keep theirs, and new ones take the formatting of the text they were typed into. Before, the whole cell became plain text. Find and replace keeps it too.

Fixed:
- The text editor saved over a file that had been changed somewhere else after it was opened, losing that change. Such a save is now refused, as the Word, OpenDocument and Excel editors already did, and the edits stay in the editor to copy.
- Joining PDFs kept only the last file's form: the fields of the others showed no longer worked. Every file's fields are kept now, in one form, and a field with the same name as one in an earlier file gets a number ("Name (2)"), so each keeps its own value.
- A PDF that needs a password to open was joined, split or rotated into a broken file. It is now refused with a message saying it is locked and how to unlock it. A PDF locked only against changes still opens, as before.
- Text files written by older Windows programs (a CSV saved by Excel on Windows, a Notepad file saved as "Unicode") showed as binary and could not be opened or edited. They are now shown, searched, read and changed by agents in their own character set (Windows-1252 or UTF-16), and saved back in it, so only what was edited changes. A character that character set cannot hold, such as an emoji, is refused with a message instead of being lost.
- RTF documents in other alphabets (Cyrillic, Greek, Central European, Japanese, Chinese, Korean…) showed accented gibberish: their text was always read as Western. Each font's character set and the document's code page are now followed. RTF files already read are read again after the update.
- Old Word documents (.doc) showed only their body text. Their headers and footers, footnotes, endnotes, comments and text boxes are now shown after it, each under its own heading, and found by search.
- Agents' changes to files are now written whole: to a new file beside the old one, then put in its place, as the editors do. A crash or a full disk while writing could before leave a file cut short. A change is also refused, with nothing changed, when the file was saved from somewhere else (an editor, another agent) after the agent read it, instead of writing over that save.
- set_cells now refuses cells hidden inside merged cells (only a merge's first cell shows) and cells filled by an array formula, which Excel would hide or complain about. It says which cell to set instead.
- Agents replacing text in a Word document with a text box: the paragraph around the text box was cut short where the text box's own paragraph ended, so text after the box could not be found or changed, and text in the box seemed to be part of the paragraph around it. Each text box is now a paragraph of its own. A text box's text is also counted once (Word keeps a second copy for older programs), and both copies are changed.
- Search found words a Word document had deleted with tracked changes, and words in text boxes twice. Deleted words are no longer found. Word documents already read are read again after the update.
- Search found only words in the first 2000 rows and 60 columns of each spreadsheet sheet. It now reads every row and column, up to the 1 MB of text search keeps for each file. Spreadsheets already read are read again after the update.
- read_table could read only the first 2000 rows of a spreadsheet sheet. It now reads every row, up to two million cells a sheet.
- read_table numbered rows and columns from the first cell used, so in a sheet starting at B3 its row 1 was the sheet's row 3 and its first column was B. An agent then setting cells by those numbers changed the wrong ones. Rows and columns now start at row 1 and column A, as the spreadsheet numbers them.
- Agents changing Word, OpenDocument and Excel files now read them as XML rather than looking for tags spelled one way, so files written by other programs work too: Word documents saved by Python scripts (which name Word's tags `ns0:p` instead of `w:p`), tags broken across lines, and attributes in single quotes. Characters written as references, such as `&#160;` for a no-break space, became visible text ("&#160;") when the passage around them was replaced; they now stay the characters they are. Only what changes is rewritten, so text the change does not touch is left exactly as it was.
- Rows an agent added to a sheet that LibreOffice had saved with empty formatted rows down to the sheet's very last row went past that last row, and Excel reported the file as damaged. New rows now go after the last row with something in it, filling in the empty formatted rows, whose cells keep their look.
- A date set with set_cells keeps the cell's alignment and protection. In workbooks whose list of cell formats has an empty entry, it could get another cell's look and show as a plain number.

## 0.9.37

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
