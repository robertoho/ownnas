import FileProvider
import OSLog
import UniformTypeIdentifiers

/// The server in the Files app: one location per signed-in server (a file provider domain whose
/// identifier is the server's id). Folders are listed from the server when they are opened,
/// files are downloaded when opened, and what is created, changed, renamed, moved, or deleted in
/// Files goes to the server (deleting moves to the server's Trash).
final class FileProviderExtension: NSObject, NSFileProviderReplicatedExtension, NSFileProviderThumbnailing {
    let domain: NSFileProviderDomain
    let ids: ItemIds
    let work = Work()
    private let store = ServerStore()
    private let lock = NSLock()
    private var connection: Server?
    /// What `connection` was made from (address, token, trust), to make it again when they change.
    private var connectionMadeFrom = ""
    private var account: Account?
    private var policyChanges: Set<String> = []
    /// Folders to list again (Refresh in Finder's menu), "" for every folder.
    private var refreshes: Set<String> = []

    required init(domain: NSFileProviderDomain) {
        self.domain = domain
        ids = ItemIds(domain: domain.identifier.rawValue)
        super.init()
    }

    func invalidate() {}

    /// The server, signed in with the app's token.
    func server() throws -> Server {
        lock.lock()
        defer { lock.unlock() }
        let id = domain.identifier.rawValue
        var token = store.token(id)
        #if os(macOS)
        // On the Mac the app hands the token over with the domain.
        if token == nil { token = domain.userInfo?["token"] as? String }
        #endif
        guard let saved = store.load().first(where: { $0.id == id }), let token, !token.isEmpty else {
            connection = nil
            throw NSFileProviderError(.notAuthenticated)
        }
        // The app may have moved the server to a new address, or signed in again, since.
        let made = "\(saved.address)\n\(token)\n\(saved.caPem ?? "")\n\(saved.pinned)\n\(saved.headers.map { "\($0.name)=\($0.value)" })"
        if let connection, connectionMadeFrom == made { return connection }
        let fresh = try Server(address: saved.address, token: token, caPem: saved.caPem.map { Data($0.utf8) }, pinned: saved.pinned, headers: saved.headers)
        connection = fresh
        connectionMadeFrom = made
        account = nil
        return fresh
    }

    /// Whether the server takes changes (it may run with `--readonly`).
    func writable() -> Bool {
        lock.lock()
        let known = account
        lock.unlock()
        if let known { return !known.readonly }
        guard let fetched = try? server().account() else { return true }
        lock.lock()
        account = fetched
        lock.unlock()
        return !fetched.readonly
    }

    func addPolicyChanges(_ paths: [String]) {
        lock.lock()
        defer { lock.unlock() }
        policyChanges.formUnion(paths)
    }

    /// The items whose keep choice changed since this was last asked.
    func takePolicyChanges() -> [String] {
        lock.lock()
        defer { lock.unlock() }
        defer { policyChanges = [] }
        return Array(policyChanges)
    }

    func addRefreshes(_ folders: [String]) {
        lock.lock()
        defer { lock.unlock() }
        refreshes.formUnion(folders)
    }

    /// Folders to list again: asked for in Finder's menu, or (all of them, as `[""]`) by the app.
    func takeRefreshes() -> [String] {
        lock.lock()
        var taken = refreshes
        refreshes = []
        lock.unlock()
        if store.takeRefreshRequest(domain.identifier.rawValue) { taken.insert("") }
        return Array(taken)
    }

    var rootName: String { store.load().first { $0.id == domain.identifier.rawValue }?.name ?? domain.displayName }

    // MARK: Items

    func item(for identifier: NSFileProviderItemIdentifier, request: NSFileProviderRequest, completionHandler: @escaping (NSFileProviderItem?, Error?) -> Void) -> Progress {
        run(completionHandler) { [self] in
            if identifier == .rootContainer { return try FileItem.root(name: rootName, writable: writable(), ids: ids) }
            guard let path = try ids.path(identifier) else { throw NSFileProviderError(.noSuchItem) }
            return try lookUp(path)
        }
    }

    /// What the server has in a folder, without what stays out of the system's sight. Everything
    /// that asks what is in a folder asks here (see `HiddenFiles`).
    func contents(of folder: String) throws -> FolderContents<Entry> {
        contents(try call { try server().listAll(path: folder, hidden: HiddenFiles.synced) })
    }

    private func contents(_ folder: Folder) -> FolderContents<Entry> {
        FolderContents(items: folder.entries.filter { !HiddenFiles.leftOut($0.name) }, complete: !folder.truncated)
    }

    /// One file or folder, as its folder's listing has it.
    func lookUp(_ path: String) throws -> FileItem {
        let (parent, name) = Records.split(path)
        let entry = try contents(try call { try server().listOne(folder: parent, name: name, hidden: HiddenFiles.synced) }).first { $0.path == path }
        return try FileItem.items([entry], writable: writable(), ids: ids)[0]
    }

    func fetchContents(for itemIdentifier: NSFileProviderItemIdentifier, version requestedVersion: NSFileProviderItemVersion?, request: NSFileProviderRequest, completionHandler: @escaping (URL?, NSFileProviderItem?, Error?) -> Void) -> Progress {
        let progress = Progress(totalUnitCount: 100)
        let tracker = Cancel(progress)
        work.downloads.addOperation { [self] in
            do {
                // Cancelled while it waited for its turn.
                if progress.isCancelled { throw CocoaError(.userCancelled) }
                guard let path = try ids.path(itemIdentifier) else { throw NSFileProviderError(.noSuchItem) }
                let item = try lookUp(path)
                let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
                let size = max(item.size, 1)
                let watch = Watch(tracker) { done in progress.completedUnitCount = Int64(min(100, done * 100 / size)) }
                _ = try call { try server().download(path: path, destination: file.path, transfer: watch) }
                completionHandler(file, item, nil)
            } catch {
                completionHandler(nil, nil, Self.fileError(error))
            }
        }
        return progress
    }

    func createItem(basedOn itemTemplate: NSFileProviderItem, fields: NSFileProviderItemFields, contents url: URL?, options: NSFileProviderCreateItemOptions = [], request: NSFileProviderRequest, completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void) -> Progress {
        let progress = Progress(totalUnitCount: 100)
        let tracker = Cancel(progress)
        work.uploads.addOperation { [self] in
            do {
                guard let parent = try ids.path(itemTemplate.parentItemIdentifier) else { throw NSFileProviderError(.noSuchItem) }
                let name = itemTemplate.filename
                // Stays on the Mac, and the system does not ask again.
                if HiddenFiles.synced, HiddenFiles.leftOut(name) { throw NSFileProviderError(.excludedFromSync) }
                let path = parent.isEmpty ? name : "\(parent)/\(name)"
                let mayAlreadyExist = options.contains(.mayAlreadyExist)
                if itemTemplate.contentType == .folder || itemTemplate.contentType?.conforms(to: .folder) == true {
                    let known = try ids.known(path) != nil
                    do {
                        _ = try call { try server().createFolder(parent: parent, name: name) }
                    } catch ClientError.Conflict where HiddenFiles.folderTaken(path, known: known, mayAlreadyExist: mayAlreadyExist) == .same {
                        // A file by that name is not this folder.
                        guard try lookUp(path).isFolder else { throw ClientError.Conflict }
                    }
                } else {
                    try create(url, at: path, in: parent, name: name, modified: itemTemplate.contentModificationDate ?? nil, mayAlreadyExist: mayAlreadyExist, tracker: tracker, progress: progress)
                }
                completionHandler(try lookUp(path), [], false, nil)
            } catch {
                completionHandler(nil, [], false, Self.fileError(error))
            }
        }
        return progress
    }

    func modifyItem(_ item: NSFileProviderItem, baseVersion version: NSFileProviderItemVersion, changedFields: NSFileProviderItemFields, contents newContents: URL?, options: NSFileProviderModifyItemOptions = [], request: NSFileProviderRequest, completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void) -> Progress {
        let progress = Progress(totalUnitCount: 100)
        let tracker = Cancel(progress)
        work.uploads.addOperation { [self] in
            do {
                guard var path = try ids.path(item.itemIdentifier) else { throw NSFileProviderError(.noSuchItem) }
                if changedFields.contains(.parentItemIdentifier), let destination = try ids.path(item.parentItemIdentifier) {
                    let current = (path as NSString).deletingLastPathComponent
                    if destination != current {
                        let moved = path
                        path = try call { try server().moveTo(path: moved, dest: destination) }
                        try ids.moved(from: moved, to: path)
                    }
                }
                if changedFields.contains(.filename), (path as NSString).lastPathComponent != item.filename {
                    let renamed = path
                    path = try call { try server().rename(path: renamed, name: item.filename) }
                    try ids.moved(from: renamed, to: path)
                }
                var serverWon = false
                if changedFields.contains(.contents), let newContents {
                    let modified = item.contentModificationDate ?? nil
                    do {
                        // Only over the version this edit started from: never over an edit made
                        // on the server (or another device) meanwhile.
                        try save(newContents, at: path, modified: modified, base: FileItem.stamp(version), tracker: tracker, progress: progress)
                    } catch ClientError.Conflict {
                        // Both changed: this edit is kept next to it as a copy, and the file
                        // takes the server's version (as the sync client does).
                        let parent = (path as NSString).deletingLastPathComponent
                        try upload(newContents, to: parent, name: Self.conflictName((path as NSString).lastPathComponent), modified: modified, conflict: .keepBoth, tracker: tracker, progress: progress)
                        serverWon = true
                    }
                }
                completionHandler(try lookUp(path), [], serverWon, nil)
            } catch {
                completionHandler(nil, [], false, Self.fileError(error))
            }
        }
        return progress
    }

    func deleteItem(identifier: NSFileProviderItemIdentifier, baseVersion version: NSFileProviderItemVersion, options: NSFileProviderDeleteItemOptions = [], request: NSFileProviderRequest, completionHandler: @escaping (Error?) -> Void) -> Progress {
        let progress = Progress(totalUnitCount: 1)
        work.uploads.addOperation { [self] in
            do {
                guard let path = try ids.path(identifier), !path.isEmpty else { throw NSFileProviderError(.noSuchItem) }
                // To the server's Trash, where it can be restored from the web app.
                try call { try server().trash(path: path) }
                try ids.removed(path)
                progress.completedUnitCount = 1
                completionHandler(nil)
            } catch {
                completionHandler(Self.fileError(error))
            }
        }
        return progress
    }

    /// Sends a new file, unless the server has that very file already.
    private func create(_ url: URL?, at path: String, in parent: String, name: String, modified: Date?, mayAlreadyExist: Bool, tracker: Cancel, progress: Progress) throws {
        do {
            try upload(url, to: parent, name: name, modified: modified, conflict: nil, tracker: tracker, progress: progress)
        } catch let error as NSFileProviderError where error.code == .filenameCollision {
            let there = try lookUp(path)
            guard let url, !there.isFolder else { throw error }
            let size = (try FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?.uint64Value ?? 0
            switch HiddenFiles.fileTaken(path, size: size, modified: modified.map(Self.milliseconds), there: (there.size, there.modified), mayAlreadyExist: mayAlreadyExist) {
            case .same: return
            case .replace: try upload(url, to: parent, name: name, modified: modified, conflict: .overwrite, tracker: tracker, progress: progress)
            // The system asks again under another name ("name 2").
            case .collision: throw error
            }
        }
    }

    private static func milliseconds(_ date: Date) -> Int64 { Int64((date.timeIntervalSince1970 * 1000).rounded()) }

    /// Saves a file's new contents if the server still has `base` there.
    private func save(_ url: URL, at path: String, modified: Date?, base: (size: UInt64, modified: Int64)?, tracker: Cancel, progress: Progress) throws {
        let size = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?.uint64Value ?? 0
        let fd = open(url.path, O_RDONLY)
        guard fd >= 0 else { throw NSFileProviderError(.noSuchItem) }
        let mtime = Self.milliseconds(modified ?? Date())
        let watch = Watch(tracker) { done in progress.completedUnitCount = Int64(min(100, done * 100 / max(size, 1))) }
        _ = try call { try server().uploadIfUnchanged(path: path, fd: fd, size: size, mtimeMs: mtime, baseSize: base?.size, baseMtimeMs: base?.modified, transfer: watch) }
    }

    /// "Report (conflict Ana's Mac 2026-10-30 09.15).xlsx": the name a conflicting edit is kept under.
    static func conflictName(_ name: String) -> String {
        #if os(macOS)
        let device = Host.current().localizedName ?? "Mac"
        #else
        let device = ProcessInfo.processInfo.hostName
        #endif
        let stamp = DateFormatter()
        stamp.dateFormat = "yyyy-MM-dd HH.mm"
        let ext = (name as NSString).pathExtension
        let stem = (name as NSString).deletingPathExtension
        let suffix = " (conflict \(device) \(stamp.string(from: Date())))"
        return ext.isEmpty ? stem + suffix : "\(stem)\(suffix).\(ext)"
    }

    private func upload(_ url: URL?, to parent: String, name: String, modified: Date?, conflict: Conflict?, tracker: Cancel, progress: Progress) throws {
        guard let url else { throw NSFileProviderError(.noSuchItem) }
        let size = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?.uint64Value ?? 0
        let fd = open(url.path, O_RDONLY)
        guard fd >= 0 else { throw NSFileProviderError(.noSuchItem) }
        let mtime = modified.map(Self.milliseconds)
        let watch = Watch(tracker) { done in progress.completedUnitCount = Int64(min(100, done * 100 / max(size, 1))) }
        let result = try call { try server().uploadFd(dir: parent, name: name, fd: fd, size: size, mtimeMs: mtime, conflict: conflict, transfer: watch) }
        if case .exists = result { throw NSFileProviderError(.filenameCollision) }
    }

    // MARK: Folders

    func enumerator(for containerItemIdentifier: NSFileProviderItemIdentifier, request: NSFileProviderRequest) throws -> NSFileProviderEnumerator {
        if containerItemIdentifier == .workingSet { return WorkingSet(provider: self) }
        guard let path = try ids.path(containerItemIdentifier) else { throw NSFileProviderError(.noSuchItem) }
        return FolderEnumerator(path: path, provider: self)
    }

    // MARK: Thumbnails

    func fetchThumbnails(for itemIdentifiers: [NSFileProviderItemIdentifier], requestedSize size: CGSize, perThumbnailCompletionHandler: @escaping (NSFileProviderItemIdentifier, Data?, Error?) -> Void, completionHandler: @escaping (Error?) -> Void) -> Progress {
        let progress = Progress(totalUnitCount: Int64(itemIdentifiers.count))
        work.thumbnails.addOperation { [self] in
            for identifier in itemIdentifiers {
                if progress.isCancelled { break }
                let data = (try? ids.path(identifier)).flatMap { path in try? call { try server().thumbnail(path: path) } }
                perThumbnailCompletionHandler(identifier, data, nil)
                progress.completedUnitCount += 1
            }
            completionHandler(nil)
        }
        return progress
    }

    // MARK: Helpers

    /// A server call; a rejected sign-in drops the connection so the next call signs in again.
    func call<T>(_ block: () throws -> T) throws -> T {
        do {
            return try block()
        } catch ClientError.Unauthorized {
            lock.lock()
            connection = nil
            lock.unlock()
            throw NSFileProviderError(.notAuthenticated)
        }
    }

    private func run<T>(_ completion: @escaping (T?, Error?) -> Void, _ answer: @escaping () throws -> T) -> Progress {
        let progress = Progress(totalUnitCount: 1)
        work.items.addOperation {
            do {
                if progress.isCancelled { throw CocoaError(.userCancelled) }
                let value = try answer()
                progress.completedUnitCount = 1
                completion(value, nil)
            } catch {
                completion(nil, Self.fileError(error))
            }
        }
        return progress
    }

    /// The error Files understands for a failed server call.
    static func fileError(_ error: Error) -> Error {
        if error is NSFileProviderError || (error as? CocoaError)?.code == .userCancelled { return error }
        if error is DatabaseError {
            changeLog.error("\(error.localizedDescription, privacy: .public)")
            return NSFileProviderError(.cannotSynchronize)
        }
        switch error {
        case ClientError.NotFound: return NSFileProviderError(.noSuchItem)
        case ClientError.Unauthorized: return NSFileProviderError(.notAuthenticated)
        case ClientError.Conflict: return NSFileProviderError(.filenameCollision)
        case ClientError.Cancelled: return CocoaError(.userCancelled)
        case ClientError.Failed(let reason):
            let lower = reason.lowercased()
            if lower.contains("connect") || lower.contains("timed out") || lower.contains("network") || lower.contains("resolve") {
                return NSFileProviderError(.serverUnreachable)
            }
            return NSError(domain: NSCocoaErrorDomain, code: CocoaError.fileWriteUnknown.rawValue, userInfo: [NSLocalizedDescriptionKey: reason])
        default: return NSFileProviderError(.serverUnreachable)
        }
    }
}

/// A file or folder on the server, as Files shows it.
final class FileItem: NSObject, NSFileProviderItem {
    let path: String
    let name: String
    let isFolder: Bool
    let size: UInt64
    /// Milliseconds since 1970.
    let modified: Int64
    let writable: Bool
    let itemIdentifier: NSFileProviderItemIdentifier
    let parentItemIdentifier: NSFileProviderItemIdentifier
    /// Keep downloaded (true), online only (false), or as its folder (nil).
    let keepChoice: Bool?
    let keptDownloaded: Bool

    init(path: String, name: String, isFolder: Bool, size: UInt64, modified: Int64, writable: Bool, mark: ItemMark) {
        self.path = path
        itemIdentifier = mark.identifier
        parentItemIdentifier = mark.parent
        self.name = name
        self.isFolder = isFolder
        self.size = size
        self.modified = modified
        self.writable = writable
        keepChoice = mark.keepChoice
        keptDownloaded = mark.keptDownloaded
    }

    /// What a folder's listing says, with identifiers for all of it at once.
    static func items(_ entries: some Collection<Entry>, writable: Bool, ids: ItemIds) throws -> [FileItem] {
        zip(entries, try ids.marks(entries.map(\.path))).map { entry, mark in
            FileItem(path: entry.path, name: entry.name, isFolder: entry.dir, size: entry.size, modified: entry.modified, writable: writable, mark: mark)
        }
    }

    static func root(name: String, writable: Bool, ids: ItemIds) throws -> FileItem {
        FileItem(path: "", name: name, isFolder: true, size: 0, modified: 0, writable: writable, mark: try ids.marks([""])[0])
    }

    var filename: String { name }

    var contentType: UTType {
        if isFolder { return .folder }
        return UTType(filenameExtension: (name as NSString).pathExtension) ?? .data
    }

    var documentSize: NSNumber? { isFolder ? nil : NSNumber(value: size) }

    var contentModificationDate: Date? { modified > 0 ? Date(timeIntervalSince1970: Double(modified) / 1000) : nil }

    var capabilities: NSFileProviderItemCapabilities {
        var can: NSFileProviderItemCapabilities = isFolder ? [.allowsReading, .allowsContentEnumerating] : [.allowsReading]
        #if os(macOS)
        // "Remove Download" in Finder: the file stays on the server, and comes back when opened.
        can.insert(.allowsEvicting)
        #endif
        if writable {
            can.formUnion(isFolder ? [.allowsAddingSubItems] : [.allowsWriting])
            if !path.isEmpty { can.formUnion([.allowsRenaming, .allowsReparenting, .allowsDeleting]) }
        }
        return can
    }

    /// The server's version (size and modified time) a version given back by the system stands for.
    static func stamp(_ version: NSFileProviderItemVersion) -> (size: UInt64, modified: Int64)? {
        guard let text = String(data: version.contentVersion, encoding: .utf8) else { return nil }
        let parts = text.split(separator: "-")
        guard parts.count == 2, let modified = Int64(parts[0]), let size = UInt64(parts[1]) else { return nil }
        return (size, modified)
    }

    var itemVersion: NSFileProviderItemVersion {
        let content = Data("\(modified)-\(size)".utf8)
        // The choice is part of the metadata version, or the system would ignore a change of it.
        let choice = keepChoice.map { $0 ? "keep" : "online" } ?? ""
        return NSFileProviderItemVersion(contentVersion: content, metadataVersion: Data("\(modified)-\(size)-\(name)-\(choice)".utf8))
    }

    #if os(macOS)
    var contentPolicy: NSFileProviderContentPolicy {
        switch keepChoice {
        case true?: return .downloadEagerlyAndKeepDownloaded
        case false?: return .downloadLazily
        case nil: return .inherited
        }
    }

    /// What the Finder menu's rules look at (`NSExtensionFileProviderActions`).
    var userInfo: [AnyHashable: Any]? { ["keptDownloaded": keptDownloaded] }
    #endif
}

/// A folder's files and folders, listed from the server each time Files looks.
final class FolderEnumerator: NSObject, NSFileProviderEnumerator {
    let path: String
    weak var provider: FileProviderExtension?

    init(path: String, provider: FileProviderExtension) {
        self.path = path
        self.provider = provider
    }

    func invalidate() {}

    func enumerateItems(for observer: NSFileProviderEnumerationObserver, startingAt page: NSFileProviderPage) {
        guard let provider else {
            observer.finishEnumeratingWithError(NSFileProviderError(.serverUnreachable))
            return
        }
        provider.work.folders.addOperation { [path] in
            do {
                // In pages: the system takes at most 20,000 items at a time, and a folder of
                // photos can hold more. A page is how many of its items were told before it.
                let start = String(data: page.rawValue, encoding: .utf8).flatMap { Int($0) } ?? 0
                let contents = try provider.contents(of: path)
                let entries = contents.items.sorted { $0.name < $1.name }
                let writable = provider.writable()
                if start == 0 {
                    // To the system this is everything in the folder. When it knows of more, the
                    // rest would look deleted: it keeps what it has, and the change feed goes on.
                    if !contents.complete, try provider.ids.knowsMore(in: path, than: entries.map(\.name)) { throw NSFileProviderError(.cannotSynchronize) }
                    try provider.ids.listed(path, names: entries.map(\.name), complete: contents.complete)
                }
                let end = min(entries.count, start + ChangeFeed.batch)
                if start < end { observer.didEnumerate(try FileItem.items(entries[start..<end], writable: writable, ids: provider.ids)) }
                observer.finishEnumerating(upTo: end < entries.count ? NSFileProviderPage(Data("\(end)".utf8)) : nil)
            } catch {
                observer.finishEnumeratingWithError(FileProviderExtension.fileError(error))
            }
        }
    }

    /// What changed in this folder since the anchor, from the server's change feed.
    func enumerateChanges(for observer: NSFileProviderChangeObserver, from anchor: NSFileProviderSyncAnchor) {
        ChangeFeed.report(provider, from: anchor, to: observer, folder: path)
    }

    func currentSyncAnchor(completionHandler: @escaping (NSFileProviderSyncAnchor?) -> Void) {
        ChangeFeed.anchor(provider, completionHandler)
    }
}

/// What the system watches for changes everywhere: everything it has seen (what is in each
/// folder it listed), kept up to date from the server's change feed (the app tells the system
/// when there is something new). On the Mac this is the only place changes come from: the system
/// does not ask a folder it already has what changed in it, not even when it is opened.
final class WorkingSet: NSObject, NSFileProviderEnumerator {
    weak var provider: FileProviderExtension?

    init(provider: FileProviderExtension) {
        self.provider = provider
    }

    func invalidate() {}

    /// Everything in the folders the system has, listed again (the system asks when it starts
    /// over, as after a change feed cursor expired).
    func enumerateItems(for observer: NSFileProviderEnumerationObserver, startingAt page: NSFileProviderPage) {
        guard let provider else {
            observer.finishEnumeratingWithError(NSFileProviderError(.serverUnreachable))
            return
        }
        provider.work.changes.addOperation {
            do {
                let from = try? JSONDecoder().decode(ChangeFeed.Place.self, from: page.rawValue)
                let next = try ChangeFeed.relist(provider, from: from) { items, _ in observer.didEnumerate(items) }
                observer.finishEnumerating(upTo: try next.map { NSFileProviderPage(try JSONEncoder().encode($0)) })
            } catch {
                observer.finishEnumeratingWithError(FileProviderExtension.fileError(error))
            }
        }
    }

    func enumerateChanges(for observer: NSFileProviderChangeObserver, from anchor: NSFileProviderSyncAnchor) {
        ChangeFeed.report(provider, from: anchor, to: observer, folder: nil)
    }

    func currentSyncAnchor(completionHandler: @escaping (NSFileProviderSyncAnchor?) -> Void) {
        ChangeFeed.anchor(provider, completionHandler)
    }
}

/// What the extension heard from the change feed and told the system
/// (`log stream --predicate 'subsystem == "app.ownnas.files"'`).
let changeLog = Logger(subsystem: "app.ownnas.files", category: "changes")

/// The server's change feed (`/api/sync/changes`): an anchor is the server's cursor, and the
/// changes after it are told to the system as items updated or deleted.
///
/// The system takes at most 20,000 items between one anchor and the next, and stops the extension
/// when it is given more (a folder of photos can hold that many). So what is told goes in batches
/// of `batch`: when the folders are listed again, the anchor also says where that got to, and the
/// system asks again from there (`moreComing`) until it is done.
enum ChangeFeed {
    /// The most items told to the system at a time.
    static let batch = 10_000

    /// Where listing folders again got to: the folder, and how many of its items were told.
    struct Place: Codable, Equatable {
        var folder: String
        var told: Int
    }

    /// What an anchor says: the feed's cursor, and folders being listed again (`tops` and what
    /// is inside them, from `from`) before the changes after the cursor are told. An anchor with
    /// nothing being listed is the cursor alone, as it always was.
    struct Anchor: Codable {
        var cursor: String
        var tops: [String]? = nil
        var from: Place? = nil

        init(cursor: String, tops: [String]? = nil, from: Place? = nil) {
            self.cursor = cursor
            self.tops = tops
            self.from = from
        }

        init(_ anchor: NSFileProviderSyncAnchor) {
            if anchor.rawValue.first == UInt8(ascii: "{"), let decoded = try? JSONDecoder().decode(Anchor.self, from: anchor.rawValue) {
                self = decoded
            } else {
                self.init(cursor: String(data: anchor.rawValue, encoding: .utf8) ?? "")
            }
        }

        var encoded: NSFileProviderSyncAnchor {
            if tops == nil { return NSFileProviderSyncAnchor(Data(cursor.utf8)) }
            return NSFileProviderSyncAnchor((try? JSONEncoder().encode(self)) ?? Data(cursor.utf8))
        }
    }

    static func anchor(_ provider: FileProviderExtension?, _ completion: @escaping (NSFileProviderSyncAnchor?) -> Void) {
        guard let provider else { return completion(nil) }
        provider.work.items.addOperation {
            let cursor = try? provider.call { try provider.server().changes(cursor: "", waitSeconds: 0) }.cursor
            completion(NSFileProviderSyncAnchor(Data((cursor ?? "\(Date().timeIntervalSince1970)").utf8)))
        }
    }

    /// Changes after `anchor`: everywhere, or (with `folder`) just in that folder.
    static func report(_ provider: FileProviderExtension?, from anchor: NSFileProviderSyncAnchor, to observer: NSFileProviderChangeObserver, folder: String?) {
        guard let provider else {
            observer.finishEnumeratingWithError(NSFileProviderError(.serverUnreachable))
            return
        }
        (folder == nil ? provider.work.changes : provider.work.folders).addOperation {
            do {
                var state = Anchor(anchor)
                #if os(macOS)
                // Told first: the rest can end early, and a choice should not wait for a change.
                if folder == nil, state.tops == nil {
                    let chosen = provider.takePolicyChanges().compactMap { path in
                        path.isEmpty ? try? FileItem.root(name: provider.rootName, writable: provider.writable(), ids: provider.ids) : try? provider.lookUp(path)
                    }
                    if !chosen.isEmpty { observer.didUpdate(chosen) }
                    // Refresh: those folders (and what the system has inside them) listed again.
                    let refreshes = provider.takeRefreshes()
                    if !refreshes.isEmpty { state = Anchor(cursor: state.cursor, tops: refreshes) }
                }
                #endif
                if folder == nil, state.tops != nil {
                    try relistChanges(provider, state, to: observer)
                    return
                }
                let cursor = state.cursor
                let feed: Changes
                do {
                    feed = try provider.call { try provider.server().changes(cursor: cursor, waitSeconds: 0) }
                } catch ClientError.NotFound {
                    // A server from before the change feed: what the system has is listed again.
                    if folder != nil { observer.finishEnumeratingWithError(NSFileProviderError(.syncAnchorExpired)) }
                    else { try relistChanges(provider, Anchor(cursor: cursor, tops: [""]), to: observer) }
                    return
                }
                changeLog.notice("changes\(folder.map { " in \"\($0)\"" } ?? "", privacy: .public) from \(cursor, privacy: .public): \(feed.changes.count) to \(feed.cursor, privacy: .public)\(feed.expired ? ", expired" : "", privacy: .public)\(feed.watching ? "" : feed.scanning ? ", found by looking" : ", not watching", privacy: .public)")
                // A server that cannot watch its folder may still find changes by looking through
                // it (`scanning`): they come in the feed as usual. More changes than one batch
                // holds are told by listing the folders again, a batch at a time.
                if feed.expired || (!feed.watching && !feed.scanning) || feed.changes.count > batch {
                    // The feed cannot say what changed: the server restarted or missed changes
                    // (the cursor expired), or it cannot watch its folder. A folder starts over;
                    // everything the system has is listed again. (Only asking the system to start
                    // over would not do on the Mac: it lists only the working set again, never
                    // the folders it already has.)
                    if folder != nil { observer.finishEnumeratingWithError(NSFileProviderError(.syncAnchorExpired)) }
                    else { try relistChanges(provider, Anchor(cursor: feed.cursor, tops: [""]), to: observer) }
                    return
                }
                try tell(provider, feed.changes, in: folder, to: observer)
                observer.finishEnumeratingChanges(upTo: NSFileProviderSyncAnchor(Data(feed.cursor.utf8)), moreComing: false)
            } catch {
                changeLog.error("changes failed: \(String(describing: error), privacy: .public)")
                observer.finishEnumeratingWithError(FileProviderExtension.fileError(error))
            }
        }
    }

    /// Tells the system about `changes` from the feed: everywhere, or (with `folder`) just in
    /// that folder.
    private static func tell(_ provider: FileProviderExtension, _ changes: [Change], in folder: String?, to observer: NSFileProviderChangeObserver) throws {
        let writable = provider.writable()
        var updated: [NSFileProviderItem] = []
        var deleted: [NSFileProviderItemIdentifier] = []
        var skipped = 0
        // Saved as one, however many changes there are, before the system hears of any.
        try provider.ids.write { records in
            var marker = Marker(records, making: true)
            for change in changes {
                let parent = Records.split(change.path).folder
                if let folder, parent != folder { continue }
                // As the folder's listing has it, or this would come and go.
                if !change.deleted, !HiddenFiles.shown(change.path) { continue }
                // Only what is in a folder the system has: the rest it lists when opened.
                if folder == nil, !change.deleted, try !records.visited(parent) {
                    skipped += 1
                    continue
                }
                if change.deleted {
                    // Only items the system knows; what was inside a folder goes with it.
                    if let id = try records.known(change.path) {
                        deleted.append(id)
                        try records.remove(change.path)
                        marker = Marker(records, making: true)
                    }
                } else if let mark = try marker.mark(change.path) {
                    updated.append(FileItem(path: change.path, name: Records.split(change.path).name, isFolder: change.dir, size: change.size, modified: change.modified, writable: writable, mark: mark))
                }
            }
        }
        changeLog.notice("told: \(updated.count) updated, \(deleted.count) deleted, \(skipped) in folders not shown yet")
        if !deleted.isEmpty { observer.didDeleteItems(withIdentifiers: deleted) }
        if !updated.isEmpty { observer.didUpdate(updated) }
    }

    /// The most feed changes told between two batches of folders listed again (with a batch,
    /// well under the 20,000 items the system takes at a time).
    static let feedBetweenBatches = 2_000

    /// Tells the system the next batch of what is in the folders `state` lists again, and what it
    /// has there that is gone. Until all are told, the anchor says where that got to and the system
    /// asks again at once; then it moves to the cursor (taken before listing, so a change made
    /// meanwhile comes again next time).
    ///
    /// Listing thousands of folders takes minutes, so between batches what the feed says changed
    /// since the cursor is told too, and the cursor moves on: a file uploaded meanwhile shows
    /// without waiting for the whole listing.
    private static func relistChanges(_ provider: FileProviderExtension, _ state: Anchor, to observer: NSFileProviderChangeObserver) throws {
        var cursor = state.cursor
        if state.from == nil {
            // Starting: the cursor is taken now, so the feed says what changes while listing.
            // (A Refresh kept the old one, which may be from before the server last restarted:
            // it then expired once the listing was done, and everything was listed again.)
            if let fresh = try? provider.call({ try provider.server().changes(cursor: "", waitSeconds: 0) }).cursor { cursor = fresh }
        } else if let feed = try? provider.call({ try provider.server().changes(cursor: cursor, waitSeconds: 0) }), !feed.expired, feed.watching || feed.scanning, feed.changes.count <= feedBetweenBatches {
            changeLog.notice("changes while listing again, from \(cursor, privacy: .public): \(feed.changes.count) to \(feed.cursor, privacy: .public)")
            if !feed.changes.isEmpty { try tell(provider, feed.changes, in: nil, to: observer) }
            cursor = feed.cursor
        }
        let next = try relist(provider, under: state.tops ?? [""], from: state.from) { items, gone in
            if !gone.isEmpty { observer.didDeleteItems(withIdentifiers: gone) }
            if !items.isEmpty { observer.didUpdate(items) }
        }
        if let next {
            observer.finishEnumeratingChanges(upTo: Anchor(cursor: cursor, tops: state.tops, from: next).encoded, moreComing: true)
        } else {
            // Done: what changed after the cursor comes next.
            observer.finishEnumeratingChanges(upTo: Anchor(cursor: cursor).encoded, moreComing: true)
        }
    }

    /// Folders listed at the same time.
    static let listedTogether = 8
    /// The longest a batch of folders listed again takes before it ends (and the feed is read).
    static let batchSeconds: TimeInterval = 20

    /// Lists every folder the system has under `tops` again, from `from` on (several folders at a
    /// time): what is in it now, and the identifiers of what the system has that is no longer
    /// there (a folder gone takes what was inside it along). Stops after about `batch` items or
    /// `batchSeconds` and returns where it got to, or nil when it is done.
    static func relist(_ provider: FileProviderExtension, under tops: [String] = [""], from: Place? = nil, report: ([NSFileProviderItem], [NSFileProviderItemIdentifier]) -> Void) throws -> Place? {
        let writable = provider.writable()
        let started = Date()
        var listed = 0
        var told = 0
        let inside = { (folder: String) in tops.contains { $0.isEmpty || folder == $0 || folder.hasPrefix($0 + "/") } }
        // Folders before where the last batch ended were told then (the list is sorted).
        let folders = try provider.ids.visitedFolders().filter { folder in inside(folder) && (from.map { folder >= $0.folder } ?? true) }
        var start = 0
        while start < folders.count {
            let group = Array(folders[start..<min(start + listedTogether, folders.count)])
            start += group.count
            // Listed together; told in order, below.
            var answers = [Result<FolderContents<Entry>, Error>?](repeating: nil, count: group.count)
            let answersLock = NSLock()
            DispatchQueue.concurrentPerform(iterations: group.count) { index in
                // Inside a folder found gone a moment ago: not asked for.
                guard (try? provider.ids.visited(group[index])) != false else { return }
                let answer = Result { try provider.contents(of: group[index]) }
                answersLock.lock()
                answers[index] = answer
                answersLock.unlock()
            }
            for (index, folder) in group.enumerated() {
                // Inside a folder found gone a moment ago.
                guard try provider.ids.visited(folder), let answer = answers[index] else { continue }
                let skip = from?.folder == folder ? from?.told ?? 0 : 0
                if told >= batch || (told > 0 && Date().timeIntervalSince(started) > batchSeconds) {
                    changeLog.notice("Listed \(listed) folders again in \(Date().timeIntervalSince(started), format: .fixed(precision: 1)) s, more to come")
                    return Place(folder: folder, told: skip)
                }
                let contents: FolderContents<Entry>
                do {
                    contents = try answer.get()
                } catch ClientError.NotFound where !folder.isEmpty {
                    let id = try provider.ids.known(folder)
                    try provider.ids.removed(folder)
                    report([], id.map { [$0] } ?? [])
                    told += 1
                    continue
                }
                let entries = contents.items.sorted { $0.name < $1.name }
                // What is gone is found once, with the folder's first batch.
                let gone = skip == 0 ? try provider.ids.listed(folder, names: entries.map(\.name), complete: contents.complete) : []
                let end = min(entries.count, skip + max(batch - told - gone.count, 0))
                let items = skip < end ? try FileItem.items(entries[skip..<end], writable: writable, ids: provider.ids) : []
                report(items, gone)
                told += gone.count + items.count
                listed += 1
                if end < entries.count {
                    changeLog.notice("Listed \(listed) folders again in \(Date().timeIntervalSince(started), format: .fixed(precision: 1)) s, more to come")
                    return Place(folder: folder, told: end)
                }
            }
        }
        changeLog.notice("Listed \(listed) folders again in \(Date().timeIntervalSince(started), format: .fixed(precision: 1)) s")
        return nil
    }
}

/// Cancelling in Files stops the transfer.
final class Cancel: @unchecked Sendable {
    private let progress: Progress
    init(_ progress: Progress) { self.progress = progress }
    var cancelled: Bool { progress.isCancelled }
}

/// A transfer's progress for Files.
final class Watch: Transfer, @unchecked Sendable {
    private let cancel: Cancel
    private let report: (UInt64) -> Void

    init(_ cancel: Cancel, report: @escaping (UInt64) -> Void) {
        self.cancel = cancel
        self.report = report
    }

    func keepGoing(done: UInt64) -> Bool {
        report(done)
        return !cancel.cancelled
    }
}
