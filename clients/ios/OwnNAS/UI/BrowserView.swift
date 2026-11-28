import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// One folder on a server: open, share, upload, rename, and move to the Trash.
struct BrowserView: View {
    @EnvironmentObject private var hub: Hub
    @EnvironmentObject private var outbox: ScanOutbox
    let server: String
    /// The folder shown. Columns change it in place, as the web app does, instead of opening a
    /// new view per folder; `trail` is where Back goes, folder by folder.
    @State private var path: String
    @State private var trail: [String] = []

    init(server: String, path: String) {
        self.server = server
        _path = State(initialValue: path)
    }

    @State private var folder: Folder?
    @State private var problem: Error?
    @State private var account: Account?
    @State private var terminals: [TerminalInfo] = []
    @StateObject private var opener = Opener()
    @StateObject private var uploader = Uploader()
    @State private var prompt: NamePrompt?
    @State private var trashing: [Entry]?
    @State private var editMode: EditMode = .inactive
    @State private var selection = Set<String>()
    @StateObject private var runner = BulkRunner()
    @State private var picking: Picking?
    @State private var sharingFiles: SharedFiles?
    @State private var choosing: Choosing?
    @State private var resizing: Items?
    @State private var versionsOf: Entry?
    @State private var albumFor: Items?
    @State private var pagesOf: Entry?
    @State private var rotating: Entry?
    @State private var pagesText = ""
    @State private var emptyingTrash = false
    @State private var videosFor: Items?
    @State private var usage: Usage?
    @State private var bookmarked: Bool?
    @State private var showingBookmarks = false
    @AppStorage("showHidden") private var showHidden = false
    /// Layouts remembered apart for narrow windows (portrait, folded) and wide ones (landscape,
    /// unfolded, iPad), so turning or unfolding switches by itself.
    @AppStorage("layout.narrow") private var narrowLayout = BrowserLayout.list.rawValue
    @AppStorage("layout.wide") private var wideLayout = BrowserLayout.columns.rawValue
    @AppStorage("layout.tile") private var tile = 1
    @State private var width: CGFloat = 0
    /// Coding agents an administrator enabled, offered as "Open … here".
    @State private var agents: [AgentLauncher] = []
    @State private var pickedPhotos: [PhotosPickerItem] = []
    @State private var choosingPhotos = false
    @State private var choosingFiles = false
    @State private var scanning = false
    @State private var scanned: ScannedPages?
    @State private var scanReady: ScannedPages?
    @State private var message: String?

    /// Choosing where to move or copy.
    struct Picking: Identifiable {
        let id = UUID()
        let entries: [Entry]
        let copy: Bool
    }

    /// Items for a sheet.
    struct Items: Identifiable {
        let id = UUID()
        let entries: [Entry]
    }

    /// A choice asked for before an action: an archive or image format, or how to protect.
    struct Choosing {
        enum Kind { case compress, convert, protect }
        let kind: Kind
        let entries: [Entry]
    }

    /// How much a folder holds; `usage` is nil while it is counted.
    struct Usage {
        let path: String
        var usage: FolderUsage?
        var problem: String?
    }

    struct SharedFiles: Identifiable {
        let id = UUID()
        let urls: [URL]
    }

    private var saved: SavedServer? { hub.server(server) }
    private var selecting: Bool { editMode.isEditing }
    private var selectedEntries: [Entry] { (folder?.entries ?? []).filter { selection.contains($0.path) } }
    private var writable: Bool { account?.readonly == false }
    private var title: String { specialFolderLabel((path as NSString).lastPathComponent).isEmpty ? (saved?.name ?? "") : specialFolderLabel((path as NSString).lastPathComponent) }

    var body: some View {
        content
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar }
            .navigationBarBackButtonHidden(selecting || !trail.isEmpty)
            .refreshable { await load() }
            .task(id: "\(hub.revision) \(showHidden) \(path)") { await load() }
            .onChange(of: path) { selection = [] }
            .task(id: path) { bookmarked = try? await hub.call(server) { [path] in try $0.bookmarks().contains(path) } }
            .task(id: account?.terminal) { await followTerminals() }
            .task(id: account?.terminal) {
                agents = account?.terminal == true ? ((try? await hub.call(server) { try $0.agentLaunchers() }) ?? []) : []
            }
            .opener(opener)
            .uploads(uploader)
            .namePrompt($prompt)
            .photosPicker(isPresented: $choosingPhotos, selection: $pickedPhotos, matching: .any(of: [.images, .videos]), preferredItemEncoding: .current)
            .onChange(of: pickedPhotos) { uploadPhotos() }
            .fileImporter(isPresented: $choosingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                guard case let .success(urls) = result else { return }
                uploader.upload(hub, server: server, dir: path, files: urls.map { .init(name: $0.lastPathComponent, file: $0, temporary: false) })
            }
            .fullScreenCover(isPresented: $scanning, onDismiss: { scanned = scanReady; scanReady = nil }) {
                DocumentScanner { pages in
                    if !pages.isEmpty { scanReady = ScannedPages(pages: pages) }
                    scanning = false
                }
                .ignoresSafeArea()
            }
            .sheet(item: $scanned) { scan in
                // Kept on the phone until the server confirms it has it (ScanOutbox).
                ScanSheet(scan: scan) { files in try outbox.add(files, server: server, dir: path, taken: scan.taken) }
            }
            .confirmationDialog(trashTitle, isPresented: Binding(get: { trashing != nil }, set: { if !$0 { trashing = nil } }), titleVisibility: .visible) {
                let items = trashing ?? []
                let forever = items.allSatisfy { inTrash($0.path) }
                Button(forever ? "Delete forever" : "Move to Trash", role: .destructive) {
                    trashing = nil
                    endSelection()
                    runner.run(forever ? "Deleting" : "Moving to the Trash", finished: forever ? "Deleted" : "Moved to the Trash:", items: items, hub: hub) { [server] entry in
                        try await hub.call(server) { try $0.trash(path: entry.path) }
                    }
                }
            } message: {
                Text((trashing ?? []).allSatisfy { inTrash($0.path) } ? "They are already in the Trash, so they are deleted for good." : "You can restore them from the Trash.")
            }
            .bulkRunner(runner)
            .sheet(item: $picking) { pick in
                FolderPicker(
                    server: server,
                    serverName: saved?.name ?? "",
                    start: path,
                    title: (pick.copy ? "Copy " : "Move ") + describe(pick.entries),
                    confirm: pick.copy ? "Copy here" : "Move here",
                    moving: pick.entries,
                    unavailable: pick.copy ? nil : path
                ) { dest in
                    moveOrCopy(pick.entries, to: dest, copy: pick.copy)
                }
            }
            .sheet(item: $sharingFiles) { shared in
                ShareSheet(items: shared.urls).presentationDetents([.medium, .large])
            }
            .confirmationDialog(choosingTitle, isPresented: Binding(get: { choosing != nil }, set: { if !$0 { choosing = nil } }), titleVisibility: .visible) {
                if let choice = choosing {
                    switch choice.kind {
                    case .compress:
                        ForEach([("zip", "ZIP"), ("tar.gz", "TAR.GZ"), ("tar.xz", "TAR.XZ"), ("tar", "TAR")], id: \.0) { format, label in
                            Button(label) { compress(choice.entries, format: format) }
                        }
                    case .convert:
                        ForEach([("jpeg", "JPEG"), ("png", "PNG"), ("webp", "WebP"), ("gif", "GIF"), ("bmp", "BMP"), ("tiff", "TIFF")], id: \.0) { format, label in
                            Button(label) {
                                runner.run("Converting to \(label)", finished: "Converted", items: choice.entries, hub: hub) { [server] entry in
                                    _ = try await hub.call(server) { try $0.convertImage(path: entry.path, format: format) }
                                }
                            }
                        }
                    case .protect:
                        Button("Only the folder itself") { protect(choice.entries, contents: false) }
                        Button("The folder and everything in it") { protect(choice.entries, contents: true) }
                    }
                }
            }
            .sheet(item: $resizing) { items in
                ResizeSheet(count: items.entries.count) { choice in
                    runner.run("Resizing", finished: choice.replace ? "Resized" : "Made smaller copies of", items: items.entries, hub: hub) { [server] entry in
                        _ = try await hub.call(server) { try $0.resizeImage(path: entry.path, percent: choice.percent, longest: choice.longest, replace: choice.replace) }
                    }
                }
            }
            .sheet(item: Binding(get: { versionsOf.map { Items(entries: [$0]) } }, set: { if $0 == nil { versionsOf = nil } })) { items in
                VersionsSheet(server: server, entry: items.entries[0], writable: writable) { done in runner.summary = done }
            }
            .sheet(item: $albumFor) { items in
                AlbumPicker(server: server, title: "Add \(describe(items.entries)) to…") { albumId in
                    let paths = items.entries.map(\.path)
                    runner.once("Adding to the album", hub: hub) { [server] in
                        _ = try await hub.call(server) { try $0.changeAlbum(albumId: albumId, paths: paths, add: true) }
                        return "Added \(describe(items.entries)) to the album"
                    }
                }
            }
            .alert("Extract pages", isPresented: Binding(get: { pagesOf != nil }, set: { if !$0 { pagesOf = nil } })) {
                TextField("Pages, such as 1,3,5-8", text: $pagesText).keyboardType(.numbersAndPunctuation)
                Button("One PDF") { extractPages(separate: false) }
                Button("One PDF per page") { extractPages(separate: true) }
                Button("Cancel", role: .cancel) { pagesOf = nil }
            } message: { Text(pagesOf?.name ?? "") }
            .alert("Rotate pages", isPresented: Binding(get: { rotating != nil }, set: { if !$0 { rotating = nil } })) {
                TextField("Pages (empty for all)", text: $pagesText).keyboardType(.numbersAndPunctuation)
                Button("Right") { rotate(90) }
                Button("Upside down") { rotate(180) }
                Button("Left") { rotate(270) }
                Button("Cancel", role: .cancel) { rotating = nil }
            } message: { Text("\(rotating?.name ?? "") is saved as a new PDF beside it.") }
            .confirmationDialog("Empty the Trash?", isPresented: $emptyingTrash, titleVisibility: .visible) {
                Button("Empty Trash", role: .destructive) {
                    runner.once("Emptying the Trash", hub: hub) { [server] in
                        try await hub.call(server) { try $0.emptyTrash() }
                        return "The Trash is empty"
                    }
                }
            } message: { Text("Everything in it is deleted for good. This cannot be undone.") }
            .sheet(item: $videosFor) { items in
                VideoSheet(count: items.entries.count) { choice in
                    runner.convertVideos(items.entries, choice: choice, server: server, hub: hub)
                }
            }
            .sheet(isPresented: $showingBookmarks) { BookmarksSheet(server: server, serverName: saved?.name ?? "") }
            .alert(usageTitle, isPresented: Binding(get: { usage != nil }, set: { if !$0 { usage = nil } })) {
                Button("OK", role: .cancel) {}
            } message: { Text(usageText) }
            .safeAreaInset(edge: .bottom) {
                if let clip = hub.clipboard, clip.server == server, writable, !selecting {
                    HStack(spacing: 12) {
                        Image(systemName: "doc.on.clipboard")
                        Text((clip.cut ? "Move " : "Copy ") + describe(clip.entries)).lineLimit(1)
                        Spacer()
                        Button("Cancel") { hub.clipboard = nil }
                        Button("Paste here") { paste(clip) }.buttonStyle(.borderedProminent)
                    }
                    .padding().background(.bar)
                }
            }
            .environment(\.editMode, $editMode)
            .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { width = $0 }
            .onChange(of: folder?.entries.map(\.path)) {
                let present = Set(folder?.entries.map(\.path) ?? [])
                selection.formIntersection(present)
            }
            .alert(message ?? "", isPresented: Binding(get: { message != nil }, set: { if !$0 { message = nil } })) { Button("OK", role: .cancel) {} }
    }

    private var wide: Bool { width >= wideScreenWidth }
    private var chosenLayout: BrowserLayout { BrowserLayout(rawValue: wide ? wideLayout : narrowLayout) ?? .list }
    /// Columns fall back to the list while the window is narrow.
    private var shownLayout: BrowserLayout { chosenLayout == .columns && !wide ? .list : chosenLayout }

    private func chooseLayout(_ layout: BrowserLayout) {
        if wide { wideLayout = layout.rawValue } else { narrowLayout = layout.rawValue }
    }

    /// The listing of the folder shown, once it has arrived (not the one before it).
    private var current: Folder? { folder.flatMap { $0.path.trimmingCharacters(in: CharacterSet(charactersIn: "/")) == path.trimmingCharacters(in: CharacterSet(charactersIn: "/")) ? $0 : nil } }

    @ViewBuilder private var content: some View {
        if shownLayout == .columns && problem == nil {
            // The columns stay while a folder tapped in them loads.
            columnsView(current)
        } else if let folder = current {
            switch shownLayout {
            case .list, .columns: listView(folder)
            case .grid: tilesView(folder, masonry: false)
            case .masonry: tilesView(folder, masonry: true)
            }
        } else if let problem {
            ContentUnavailableView {
                Label(userMessage(problem), systemImage: "exclamationmark.triangle")
            } actions: {
                if case ClientError.Unauthorized = problem {
                    Button("Sign in") { hub.path = [] }
                } else {
                    Button("Try again") { Task { await load() } }
                }
            }
        } else {
            ProgressView()
        }
    }

    private var emptyText: String { writable ? "This folder is empty. Tap + to add files." : "This folder is empty" }

    private func truncatedText(_ folder: Folder) -> String {
        "Showing the first \(folder.entries.count) items. Open this folder in the browser to see the rest."
    }

    /// `compact`: the Columns layout's current column, with smaller icons and rows.
    private func listView(_ folder: Folder, compact: Bool = false) -> some View {
        List(selection: $selection) {
            if folder.entries.isEmpty {
                Text(emptyText).foregroundStyle(.secondary).frame(maxWidth: .infinity).listRowBackground(Color.clear)
            }
            ForEach(sorted(folder.entries), id: \.path) { entry in
                row(entry, compact: compact)
                    .themedRow()
                    .listRowInsets(compact ? EdgeInsets(top: 5, leading: 12, bottom: 5, trailing: 12) : nil)
            }
            if folder.truncated {
                Text(truncatedText(folder)).font(.footnote).foregroundStyle(.secondary)
            }
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, compact ? 36 : 44)
    }

    /// Icons (square tiles) or Masonry (photos keep their shape), more per row on wide screens.
    private func tilesView(_ folder: Folder, masonry: Bool) -> some View {
        let entries = sorted(folder.entries)
        let size = tileWidths[min(max(tile, 0), tileWidths.count - 1)]
        return ScrollView {
            if entries.isEmpty {
                Text(emptyText).foregroundStyle(.secondary).padding(32)
            }
            if masonry {
                let count = max(1, Int((width - 8) / (size + 8)))
                HStack(alignment: .top, spacing: 8) {
                    ForEach(Array(masonryColumns(entries, count: count).enumerated()), id: \.offset) { _, column in
                        LazyVStack(spacing: 8) {
                            ForEach(column, id: \.path) { tile($0, natural: true) }
                        }
                    }
                }
                .padding(8)
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: size), spacing: 8)], spacing: 8) {
                    ForEach(entries, id: \.path) { tile($0, natural: false) }
                }
                .padding(8)
            }
            if folder.truncated {
                Text(truncatedText(folder)).font(.footnote).foregroundStyle(.secondary).padding()
            }
        }
    }

    private func tile(_ entry: Entry, natural: Bool) -> some View {
        let here = entry.dir ? terminals.filter { $0.path == entry.path } : []
        let mark: Color? = here.isEmpty ? nil : (here.contains { $0.agent.attention != nil } ? .orange : .accentColor)
        return EntryTile(
            server: server,
            entry: entry,
            natural: natural,
            chosen: selection.contains(entry.path),
            selecting: selecting,
            details: details(entry, terminals: here),
            terminalMark: mark
        )
        .onTapGesture { activate(entry) }
        .contextMenu { if !selecting { menu(entry) } }
    }

    /// A tap: opens, or while selecting, ticks or unticks.
    private func activate(_ entry: Entry) {
        if selecting {
            if selection.contains(entry.path) { selection.remove(entry.path) } else { selection.insert(entry.path) }
        } else {
            open(entry)
        }
    }

    private func open(_ entry: Entry) {
        if entry.dir && shownLayout == .columns {
            goTo(entry.path)
        } else if entry.dir {
            hub.path.append(.browse(server: server, path: entry.path))
        } else {
            opener.open(hub, server: server, entry: entry)
        }
    }

    /// Shows `target` in place: the columns stay, and only the new one loads.
    private func goTo(_ target: String) {
        guard target != path else { return }
        trail.append(path)
        path = target
        problem = nil
    }

    private func goBack() {
        guard let previous = trail.popLast() else { return }
        path = previous
        problem = nil
    }

    /// Miller columns, as the web app's column view: the folders above, narrow, then this
    /// folder as the list (selection, swipes, and menus as usual).
    private func columnsView(_ folder: Folder?) -> some View {
        let chain = ancestorPaths(path)
        return GeometryReader { geometry in
            let narrow: CGFloat = geometry.size.width < 900 ? 190 : 230
            let current = max(300, geometry.size.width - narrow * CGFloat(min(chain.count, 2)))
            ScrollViewReader { scroller in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 0) {
                        ForEach(Array(chain.enumerated()), id: \.element) { index, above in
                            AboveColumn(
                                server: server,
                                serverName: saved?.name ?? "",
                                path: above,
                                next: index + 1 < chain.count ? chain[index + 1] : path,
                                open: { open($0) }
                            )
                            .frame(width: narrow)
                            Divider()
                        }
                        Group {
                            if let folder {
                                listView(folder, compact: true)
                            } else {
                                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                            }
                        }
                        .frame(width: current)
                        .id("current")
                    }
                    .frame(height: geometry.size.height)
                }
                .onAppear { scroller.scrollTo("current", anchor: .trailing) }
                .onChange(of: path) { withAnimation { scroller.scrollTo("current", anchor: .trailing) } }
            }
        }
        // In landscape the side away from the Dynamic Island has only a rounded corner:
        // use it for columns instead of leaving a blank margin.
        .ignoresSafeArea(.container, edges: openSide)
    }

    /// The landscape edge without the Dynamic Island, or none in portrait.
    private var openSide: Edge.Set {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        switch scene?.interfaceOrientation {
        case .landscapeRight: return .trailing
        case .landscapeLeft: return .leading
        default: return []
        }
    }

    private func row(_ entry: Entry, compact: Bool = false) -> some View {
        let here = entry.dir ? terminals.filter { $0.path == entry.path } : []
        return Button {
            open(entry)
        } label: {
            HStack(spacing: compact ? 10 : 12) {
                EntryIcon(server: server, entry: entry, size: compact ? 32 : 44)
                    .overlay(alignment: .bottomTrailing) {
                        if !here.isEmpty {
                            Image(systemName: "terminal.fill").font(.system(size: 10)).padding(3)
                                .background(Circle().fill(here.contains { $0.agent.attention != nil } ? Color.orange : Color.accentColor))
                                .foregroundStyle(.white).offset(x: 4, y: 4)
                        }
                    }
                VStack(alignment: .leading, spacing: compact ? 0 : 2) {
                    Text(specialFolderLabel(entry.name)).font(compact ? .subheadline : .body).foregroundStyle(.primary).lineLimit(1)
                    Text(details(entry, terminals: here)).font(compact ? .caption2 : .caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
        }
        .contextMenu { if !selecting { menu(entry) } }
        .swipeActions {
            if writable && !selecting && !isTrashFolder(entry) {
                Button("Trash", systemImage: "trash", role: .destructive) { trashing = [entry] }
                Button("Rename", systemImage: "pencil") { rename(entry) }.tint(.blue)
            }
        }
    }

    @ViewBuilder private func menu(_ entry: Entry) -> some View {
        Button("Select", systemImage: "checkmark.circle") {
            withAnimation { editMode = .active }
            // The list clears its selection as editing starts, so choose the row just after.
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(350))
                selection = [entry.path]
            }
        }
        if entry.dir, writable, !inTrash(entry.path), let clip = waiting {
            Button("Paste \(describe(clip.entries)) into it", systemImage: "doc.on.clipboard") { paste(clip, into: entry.path) }
        }
        if entry.dir, account?.terminal == true, !inTrash(entry.path) {
            Button("Open terminal here", systemImage: "terminal") { openTerminal(entry.path) }
            ForEach(agents, id: \.id) { agent in
                Button("Open \(agent.label) here", systemImage: "sparkles") { openTerminal(entry.path, agent: agent.id) }
            }
        }
        ForEach(bulkActions([entry], writable: writable), id: \.self) { action in
            Button(action.label([entry]), systemImage: action.systemImage, role: action.destructive ? .destructive : nil) { perform(action, on: [entry]) }
        }
    }

    private var trashTitle: String {
        let items = trashing ?? []
        let what = items.count == 1 ? "“\(items[0].name)”" : "\(items.count) items"
        return items.allSatisfy { inTrash($0.path) } ? "Delete \(what) forever?" : "Move \(what) to the Trash?"
    }

    private func endSelection() {
        selection = []
        withAnimation { editMode = .inactive }
    }

    private func perform(_ action: BulkAction, on items: [Entry]) {
        switch action {
        case .share:
            if items.count == 1, let one = items.first, !one.dir {
                opener.open(hub, server: server, entry: one, share: true)
            } else {
                Task {
                    let urls = await runner.fetch(items, server: server, hub: hub)
                    if !urls.isEmpty { sharingFiles = SharedFiles(urls: urls) }
                }
            }
        case .cut, .copy:
            hub.clipboard = Clip(server: server, entries: items, cut: action == .cut)
            endSelection()
        case .protect:
            if items.contains(where: \.dir) {
                choosing = Choosing(kind: .protect, entries: items)
            } else {
                protect(items, contents: false)
            }
        case .unprotect:
            endSelection()
            let paths = items.map(\.path)
            runner.once("Allowing deletion", hub: hub) { [server] in
                try await hub.call(server) { try $0.setProtection(paths: paths, protect: false, contents: false) }
                return "\(describe(items)) can be deleted again"
            }
        case .versions:
            if let one = items.first { endSelection(); versionsOf = one }
        case .convertImage: choosing = Choosing(kind: .convert, entries: items)
        case .convertVideo: videosFor = Items(entries: items)
        case .folderSize:
            if let one = items.first { endSelection(); showUsage(one.path) }
        case .resize: resizing = Items(entries: items)
        case .joinPdfs:
            endSelection()
            let paths = items.map(\.path)
            runner.once("Joining \(items.count) PDFs", hub: hub) { [server] in
                let made = try await hub.call(server) { try $0.pdfMerge(paths: paths) }
                return "Made \((made as NSString).lastPathComponent)"
            }
        case .pdfExtract:
            if let one = items.first { endSelection(); pagesText = ""; pagesOf = one }
        case .pdfSplit:
            if let one = items.first {
                endSelection()
                runner.once("Splitting \(one.name)", hub: hub) { [server] in
                    let made = try await hub.call(server) { try $0.pdfSplit(path: one.path) }
                    return "Made \(made.count) PDFs"
                }
            }
        case .pdfRotate:
            if let one = items.first { endSelection(); pagesText = ""; rotating = one }
        case .addToAlbum: albumFor = Items(entries: items)
        case .extractHere:
            endSelection()
            runner.run("Extracting", finished: "Extracted", items: items, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.extract(path: entry.path, here: true) }
            }
        case .moveTo: picking = Picking(entries: items, copy: false)
        case .copyTo: picking = Picking(entries: items, copy: true)
        case .rename:
            if let one = items.first { endSelection(); rename(one) }
        case .duplicate:
            endSelection()
            runner.run("Duplicating", finished: "Duplicated", items: items, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.duplicate(path: entry.path) }
            }
        case .tag:
            prompt = NamePrompt(title: items.count == 1 ? "Tag" : "Tag \(items.count) items", confirm: "Add tag") { text in
                let tag = text.hasPrefix("#") ? String(text.dropFirst()) : text
                guard !tag.isEmpty else { return }
                endSelection()
                runner.run("Tagging #\(tag)", finished: "Tagged #\(tag):", items: items, hub: hub) { [server] entry in
                    _ = try await hub.call(server) { try $0.addTag(path: entry.path, tag: tag) }
                }
            }
        case .compress: choosing = Choosing(kind: .compress, entries: items)
        case .extract:
            endSelection()
            runner.run("Extracting", finished: "Extracted", items: items, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.extract(path: entry.path, here: false) }
            }
        case .newFolderWith:
            prompt = NamePrompt(title: "New folder with \(describe(items))", confirm: "Create") { name in
                endSelection()
                Task {
                    do {
                        let parent = path
                        let made = try await hub.call(server) { try $0.createFolder(parent: parent, name: name) }
                        moveOrCopy(items, to: made, copy: false, label: name)
                    } catch {
                        message = userMessage(error)
                    }
                }
            }
        case .restore:
            endSelection()
            runner.run("Restoring", finished: "Restored", items: items, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.restore(path: entry.path) }
            }
        case .trash:
            trashing = items
        }
    }

    private var usageTitle: String {
        guard let usage else { return "" }
        return usage.path.isEmpty ? (saved?.name ?? "") : specialFolderLabel((usage.path as NSString).lastPathComponent)
    }

    private var usageText: String {
        guard let usage else { return "" }
        if let problem = usage.problem { return problem }
        guard let found = usage.usage else { return "Counting…" }
        return (found.truncated ? "At least " : "") + "\(bytes(found.bytes)) in \(found.files.formatted()) \(found.files == 1 ? "file" : "files")"
    }

    private func showUsage(_ target: String) {
        usage = Usage(path: target)
        Task {
            do {
                let found = try await hub.call(server) { try $0.folderUsage(path: target) }
                if usage?.path == target { usage?.usage = found }
            } catch {
                if usage?.path == target { usage?.problem = userMessage(error) }
            }
        }
    }

    private func shareZip() {
        let name = path.isEmpty ? (saved?.name ?? "Library") : specialFolderLabel((path as NSString).lastPathComponent)
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        let file = caches.appendingPathComponent("opened/\(server)/zips/\(name).zip")
        try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        runner.once("Making \(name).zip", hub: hub) { [server, path] in
            let tracker = Tracker { _ in }
            runner.onStop = { tracker.cancel() }
            defer { runner.onStop = nil }
            _ = try await hub.call(server) { try $0.downloadZip(path: path, destination: file.path, transfer: tracker) }
            sharingFiles = SharedFiles(urls: [file])
            return ""
        }
    }

    private func newFile(kind: String, label: String) {
        prompt = NamePrompt(title: "New \(label.lowercased())", confirm: "Create") { name in
            runner.once("Making \(name)", hub: hub) { [server, path] in
                let made = try await hub.call(server) { try $0.createFile(parent: path, name: name, kind: kind) }
                return "Made \((made as NSString).lastPathComponent)"
            }
        }
    }

    private var choosingTitle: String {
        guard let choice = choosing else { return "" }
        switch choice.kind {
        case .compress: return "Compress \(describe(choice.entries)) to"
        case .convert: return "Convert \(describe(choice.entries)) to"
        case .protect: return "Protect from deletion"
        }
    }

    private func compress(_ items: [Entry], format: String) {
        endSelection()
        let paths = items.map(\.path)
        runner.once("Compressing \(describe(items))", hub: hub) { [server] in
            let made = try await hub.call(server) { try $0.compress(paths: paths, format: format) }
            return "Made \((made as NSString).lastPathComponent)"
        }
    }

    private func protect(_ items: [Entry], contents: Bool) {
        endSelection()
        let paths = items.map(\.path)
        runner.once("Protecting \(describe(items))", hub: hub) { [server] in
            try await hub.call(server) { try $0.setProtection(paths: paths, protect: true, contents: contents) }
            return "\(describe(items)) protected from deletion"
        }
    }

    private func extractPages(separate: Bool) {
        guard let entry = pagesOf else { return }
        pagesOf = nil
        let pages = pagesText.replacingOccurrences(of: " ", with: "")
        guard !pages.isEmpty else { return }
        runner.once("Extracting pages", hub: hub) { [server] in
            let made = try await hub.call(server) { try $0.pdfExtract(path: entry.path, pages: pages, separate: separate) }
            return made.count == 1 ? "Made \((made[0] as NSString).lastPathComponent)" : "Made \(made.count) PDFs"
        }
    }

    private func rotate(_ degrees: Int64) {
        guard let entry = rotating else { return }
        rotating = nil
        let pages = pagesText.replacingOccurrences(of: " ", with: "")
        runner.once("Rotating pages", hub: hub) { [server] in
            let made = try await hub.call(server) { try $0.pdfRotate(path: entry.path, pages: pages, degrees: degrees) }
            return "Made \((made as NSString).lastPathComponent)"
        }
    }

    /// What can be pasted on this server, if anything.
    private var waiting: Clip? { hub.clipboard.flatMap { $0.server == server ? $0 : nil } }

    /// Pastes what was cut (moves it) or copied (copies it) into `target`, this folder by default.
    private func paste(_ clip: Clip, into target: String? = nil) {
        if clip.cut { hub.clipboard = nil }
        let dest = target ?? path
        let place = dest == path ? "here" : "into \(dest.isEmpty ? (saved?.name ?? "") : specialFolderLabel((dest as NSString).lastPathComponent))"
        // A folder cannot go into itself or a folder inside it.
        let fitting = clip.entries.filter { !($0.dir && (dest == $0.path || dest.hasPrefix($0.path + "/"))) }
        if fitting.count < clip.entries.count { message = "A folder cannot go inside itself" }
        if clip.cut {
            runner.run("Moving \(place)", finished: "Moved \(place):", items: fitting, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.moveTo(path: entry.path, dest: dest) }
            }
        } else {
            runner.run("Copying \(place)", finished: "Copied \(place):", items: fitting, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.copyTo(path: entry.path, dest: dest) }
            }
        }
    }

    /// What was copied in other apps: photos and files are uploaded here, text saved as a file.
    private func pasteFromPhone() {
        let board = UIPasteboard.general
        let providers = board.itemProviders
        Task {
            var files: [Uploader.Pending] = []
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("uploads/\(UUID().uuidString)")
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            for (index, provider) in providers.enumerated() {
                // Text is saved below; everything else as the file it is.
                guard let type = provider.registeredTypeIdentifiers.first(where: { id in
                    guard let kind = UTType(id) else { return false }
                    return !kind.conforms(to: .text) && (kind.conforms(to: .data) || kind.conforms(to: .image))
                }) else { continue }
                if let url = await copyOut(provider, type: type, into: folder, fallback: "Pasted \(index + 1)") {
                    files.append(.init(name: url.lastPathComponent, file: url, temporary: true))
                }
            }
            if files.isEmpty, let text = board.string, !text.isEmpty {
                let stamp = Date().formatted(.verbatim("\(year: .defaultDigits)-\(month: .twoDigits)-\(day: .twoDigits) \(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)).\(minute: .twoDigits).\(second: .twoDigits)", timeZone: .current, calendar: .current))
                let url = folder.appendingPathComponent("Pasted text \(stamp).txt")
                if (try? text.write(to: url, atomically: true, encoding: .utf8)) != nil {
                    files.append(.init(name: url.lastPathComponent, file: url, temporary: true))
                }
            }
            if files.isEmpty {
                message = "Nothing to paste: copy a photo, a file, or some text first"
            } else {
                uploader.upload(hub, server: server, dir: path, files: files)
            }
        }
    }

    /// One pasted item, written to a file in `folder` with its own name when it has one.
    private func copyOut(_ provider: NSItemProvider, type: String, into folder: URL, fallback: String) async -> URL? {
        await withCheckedContinuation { continuation in
            provider.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                guard let url else { continuation.resume(returning: nil); return }
                let ext = UTType(type)?.preferredFilenameExtension ?? url.pathExtension
                var name = provider.suggestedName ?? fallback
                if !ext.isEmpty, (name as NSString).pathExtension.isEmpty { name += ".\(ext)" }
                let copy = folder.appendingPathComponent(name)
                try? FileManager.default.removeItem(at: copy)
                continuation.resume(returning: (try? FileManager.default.copyItem(at: url, to: copy)) != nil ? copy : nil)
            }
        }
    }

    private func moveOrCopy(_ items: [Entry], to dest: String, copy: Bool, label: String? = nil) {
        endSelection()
        let place = label ?? (dest.isEmpty ? (saved?.name ?? "") : specialFolderLabel((dest as NSString).lastPathComponent))
        if copy {
            runner.run("Copying to \(place)", finished: "Copied to \(place):", items: items, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.copyTo(path: entry.path, dest: dest) }
            }
        } else {
            runner.run("Moving to \(place)", finished: "Moved to \(place):", items: items, hub: hub) { [server] entry in
                _ = try await hub.call(server) { try $0.moveTo(path: entry.path, dest: dest) }
            }
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        if selecting {
            ToolbarItem(placement: .topBarLeading) {
                let all = folder?.entries.map(\.path) ?? []
                if selection.count < all.count {
                    Button("Select All") { selection = Set(all) }
                } else {
                    Button("Deselect All") { selection = [] }
                }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button("Done") { endSelection() }
            }
            ToolbarItemGroup(placement: .bottomBar) {
                let items = selectedEntries
                let actions = bulkActions(items, writable: writable)
                let primary = [BulkAction.share, .cut, .copy, .restore, .trash].filter { actions.contains($0) }.prefix(4)
                ForEach(Array(primary), id: \.self) { action in
                    Button(action.label(items), systemImage: action.systemImage, role: action.destructive ? .destructive : nil) { perform(action, on: items) }
                        .disabled(items.isEmpty)
                }
                let more = actions.filter { !primary.contains($0) }
                if !more.isEmpty {
                    Menu {
                        ForEach(more, id: \.self) { action in
                            Button(action.label(items), systemImage: action.systemImage, role: action.destructive ? .destructive : nil) { perform(action, on: items) }
                        }
                    } label: {
                        Label("More", systemImage: "ellipsis.circle")
                    }
                    .disabled(items.isEmpty)
                }
            }
        } else {
            normalToolbar
        }
    }

    @ToolbarContentBuilder private var normalToolbar: some ToolbarContent {
        if !trail.isEmpty {
            ToolbarItem(placement: .topBarLeading) {
                Button { goBack() } label: { Image(systemName: "chevron.backward") }
                    .accessibilityLabel("Back")
            }
        }
        ToolbarItemGroup(placement: .primaryAction) {
            LayoutMenu(chosen: chosenLayout, wide: wide, tile: $tile, choose: chooseLayout)
            if writable {
                Menu {
                    Button("Photos and videos", systemImage: "photo.on.rectangle") { choosingPhotos = true }
                    Button("Files", systemImage: "doc") { choosingFiles = true }
                    if DocumentScanner.available {
                        Button("Scan documents", systemImage: "doc.viewfinder") { scanning = true }
                    }
                    Button("New folder", systemImage: "folder.badge.plus") {
                        prompt = NamePrompt(title: "New folder", confirm: "Create") { name in
                            act { _ = try await hub.call(server) { try $0.createFolder(parent: path, name: name) } }
                        }
                    }
                } label: { Image(systemName: "plus") }
            }
            Menu {
                if !(folder?.entries.isEmpty ?? true) {
                    Button("Select", systemImage: "checkmark.circle") { withAnimation { editMode = .active } }
                }
                if writable, !inTrash(path), let clip = waiting {
                    Button("Paste \(describe(clip.entries)) here", systemImage: "doc.on.clipboard") { paste(clip) }
                }
                if writable, !inTrash(path) {
                    Button("Paste from the clipboard", systemImage: "doc.on.clipboard.fill") { pasteFromPhone() }
                }
                if writable, !inTrash(path) {
                    Menu {
                        ForEach(newFileKinds, id: \.kind) { item in
                            Button(item.label) { newFile(kind: item.kind, label: item.label) }
                        }
                    } label: { Label("New file", systemImage: "doc.badge.plus") }
                }
                Button("Folder size", systemImage: "chart.pie") { showUsage(path) }
                Button("Download as ZIP", systemImage: "doc.zipper") { shareZip() }
                if writable, let marked = bookmarked {
                    Button(marked ? "Remove bookmark" : "Bookmark this folder", systemImage: marked ? "bookmark.slash" : "bookmark") {
                        Task {
                            do {
                                try await hub.call(server) { [path] in try $0.setBookmark(path: path, marked: !marked) }
                                bookmarked = !marked
                            } catch {
                                message = userMessage(error)
                            }
                        }
                    }
                }
                Button("Bookmarks…", systemImage: "books.vertical") { showingBookmarks = true }
                Button("Find duplicates…", systemImage: "doc.on.doc") { hub.path.append(.duplicates(server: server, path: path)) }
                if writable, !inTrash(path) {
                    Button("Sort into folders…", systemImage: "folder.badge.gearshape") { hub.path.append(.sortFolder(server: server, path: path)) }
                }
                Button("Activity", systemImage: "clock.arrow.circlepath") { hub.path.append(.activity(server: server)) }
                Button(showHidden ? "Hide hidden files" : "Show hidden files", systemImage: showHidden ? "eye.slash" : "eye") { showHidden.toggle() }
                if writable, path == ".ownnas-trash" || path == "Trash" {
                    Button("Empty Trash", systemImage: "trash.slash", role: .destructive) { emptyingTrash = true }
                }
                Button("Search", systemImage: "magnifyingglass") { hub.path.append(.search(server: server, path: path)) }
                Button("Gallery", systemImage: "photo.on.rectangle.angled") { hub.path.append(.gallery(server: server)) }
                Button("Photo backup", systemImage: "photo.badge.arrow.down") { hub.path.append(.backup) }
                if account?.terminal == true, !inTrash(path) {
                    Button("Open terminal here", systemImage: "terminal") { openTerminal(path) }
                    ForEach(agents, id: \.id) { agent in
                        Button("Open \(agent.label) here", systemImage: "sparkles") { openTerminal(path, agent: agent.id) }
                    }
                }
                if account?.terminal == true {
                    let attention = terminals.filter { $0.agent.attention != nil || !$0.running }.count
                    Button(attention > 0 ? "Terminals (\(attention) need you)" : "Terminals", systemImage: "terminal") {
                        hub.path.append(.terminals(server: server, path: path))
                    }
                }
            } label: { Image(systemName: "ellipsis.circle") }
        }
    }

    private func load() async {
        let target = path
        do {
            if account == nil { account = try? await hub.account(server) }
            let listed = try await hub.call(server) { [showHidden] in try $0.listWithHidden(path: target, hidden: showHidden) }
            // A tap on another folder while this one loaded wins.
            guard target == path else { return }
            folder = listed
            problem = nil
        } catch {
            if target == path { problem = error }
        }
    }

    /// Badges for folders with open terminals, as the web app shows them.
    private func followTerminals() async {
        guard account?.terminal == true else { return }
        while !Task.isCancelled {
            if let found = try? await hub.call(server, { try $0.terminals() }) { terminals = found }
            try? await Task.sleep(for: .seconds(3))
        }
    }

    private func rename(_ entry: Entry) {
        prompt = NamePrompt(title: "Rename", initial: entry.name, confirm: "Rename") { name in
            guard name != entry.name else { return }
            act { _ = try await hub.call(server) { try $0.rename(path: entry.path, name: name) } }
        }
    }

    /// Opens a terminal in `folder`, starting the enabled agent `agent` (such as "claude") in it.
    private func openTerminal(_ folder: String, agent: String? = nil) {
        Task {
            do {
                let info = try await hub.call(server) { server in
                    if let agent { return try server.openTerminalWithAgent(path: folder, rows: 40, cols: 80, agent: agent) }
                    return try server.openTerminal(path: folder, rows: 40, cols: 80)
                }
                hub.path.append(.terminal(server: server, id: info.id))
            } catch ClientError.Locked {
                hub.path.append(.terminals(server: server, path: folder))
            } catch {
                message = userMessage(error)
            }
        }
    }

    private func act(_ action: @escaping () async throws -> Void) {
        Task {
            do {
                try await action()
                hub.changed()
            } catch {
                message = userMessage(error)
            }
        }
    }

    private func uploadPhotos() {
        let items = pickedPhotos
        guard !items.isEmpty else { return }
        pickedPhotos = []
        Task {
            var files: [Uploader.Pending] = []
            for item in items {
                if let picked = try? await item.loadTransferable(type: PickedFile.self) {
                    files.append(.init(name: picked.url.lastPathComponent, file: picked.url, temporary: true))
                }
            }
            if files.count < items.count { message = "\(items.count - files.count) could not be read and were skipped" }
            uploader.upload(hub, server: server, dir: path, files: files)
        }
    }

    private func sorted(_ entries: [Entry]) -> [Entry] {
        entries.sorted { a, b in
            if a.dir != b.dir { return a.dir }
            return a.name.localizedStandardCompare(b.name) == .orderedAscending
        }
    }

    private func details(_ entry: Entry, terminals: [TerminalInfo]) -> String {
        let modified = Date(timeIntervalSince1970: Double(entry.modified) / 1000).formatted(.relative(presentation: .named))
        var text = entry.dir ? "Folder · \(modified)" : "\(bytes(entry.size)) · \(modified)"
        let running = terminals.filter(\.running)
        if let status = running.compactMap({ agentStatus($0) }).first { text += " · \(status)" }
        else if running.count == 1 { text += " · terminal open" }
        else if running.count > 1 { text += " · \(running.count) terminals open" }
        return text
    }
}

/// Files and folders in `path` and below whose name, tags, or contents match.
struct SearchView: View {
    @EnvironmentObject private var hub: Hub
    let server: String
    let path: String
    @State private var words = ""
    @State private var hits: [SearchHit]?
    @State private var searching = false
    @State private var problem: String?
    @StateObject private var opener = Opener()

    var body: some View {
        List {
            if searching {
                ProgressView().frame(maxWidth: .infinity)
            } else if let problem {
                Text(problem).foregroundStyle(.red)
            } else if let hits, hits.isEmpty {
                Text("Nothing matches “\(words)”.").foregroundStyle(.secondary)
            } else if hits == nil {
                Text("Names, tags, and the words inside documents, PDFs, and pictures. Type tag:name for one tag.")
                    .foregroundStyle(.secondary)
            }
            ForEach(hits ?? [], id: \.path) { hit in
                let entry = hit.entry
                Button {
                    if hit.dir { hub.path.append(.browse(server: server, path: hit.path)) } else { opener.open(hub, server: server, entry: entry) }
                } label: {
                    HStack(spacing: 12) {
                        EntryIcon(server: server, entry: entry)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(specialFolderLabel(hit.name)).foregroundStyle(.primary).lineLimit(1)
                            Text((hit.path as NSString).deletingLastPathComponent.isEmpty ? (hub.server(server)?.name ?? "") : (hit.path as NSString).deletingLastPathComponent)
                                .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                            if let why = hit.matchedContent.map({ "…\($0.trimmingCharacters(in: .whitespacesAndNewlines))…" }) ?? hit.matchedTag.map({ "Tagged \($0)" }) {
                                Text(why).font(.caption).foregroundStyle(.tint).lineLimit(2)
                            }
                        }
                    }
                }
            }
        }
        .listStyle(.plain)
        .navigationTitle(path.isEmpty ? "Search" : "Search \((path as NSString).lastPathComponent)")
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: $words, placement: .navigationBarDrawer(displayMode: .always), prompt: "Names, tags, or words inside")
        .onSubmit(of: .search) { search() }
        .opener(opener)
    }

    private func search() {
        let typed = words.trimmingCharacters(in: .whitespaces)
        guard !typed.isEmpty else { return }
        searching = true
        problem = nil
        Task {
            defer { searching = false }
            do { hits = try await hub.call(server) { [path] in try $0.search(path: path, words: typed) } } catch { problem = userMessage(error) }
        }
    }
}

extension SearchHit {
    /// As a folder entry, to show and open it like one.
    var entry: Entry {
        Entry(name: name, path: path, dir: dir, size: size, modified: modified * 1000, kind: kind, thumb: kind == "image" || kind == "video" || kind == "pdf")
    }
}
