import FileProvider

/// Stable identifiers for the server's files and folders. Files needs an item to keep its
/// identifier when it is renamed or moved, and the server only knows paths, so each path gets an
/// id here, and renames and moves update the paths under the same ids. Also kept here: what was
/// chosen to stay downloaded, and which folders the system has the contents of.
///
/// An id is on disk before it is returned: one the system was given and this forgot (the
/// extension can be stopped at any moment) would make the item a different one. So what is made
/// together is saved together: listing a folder saves once, however many files are new in it.
///
/// Kept in SQLite, not in memory (iOS gives the extension little of it). Reading has its own
/// connection and lock, so it never waits for something being saved.
///
/// Everything here throws when the file cannot be read or saved. That is not the same as an
/// unknown item: the system would drop an item it is told does not exist.
final class ItemIds: @unchecked Sendable {
    private let folder: URL
    private let domain: String
    private let reading = NSLock()
    private var reader: Database?
    private let writing = NSLock()
    private var writer: Database?
    private var savedTimes = 0

    /// How many times something was saved.
    var saves: Int {
        writing.lock()
        defer { writing.unlock() }
        return savedTimes
    }

    /// The database is opened when it is first needed (and tried again if it could not be).
    init(domain: String, folder: URL = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]) {
        self.domain = domain
        self.folder = folder
    }

    /// The identifier a path already has, without making one (for changes to items never seen).
    func known(_ path: String) throws -> NSFileProviderItemIdentifier? {
        try read { try $0.known(path) }
    }

    /// Where an item is on the server, or nil for an unknown item or a place the server lacks.
    func path(_ identifier: NSFileProviderItemIdentifier) throws -> String? {
        switch identifier {
        case .rootContainer: return ""
        case .trashContainer, .workingSet: return nil
        default: return try read { try $0.path(identifier.rawValue) }
        }
    }

    /// What the system is told about each of these paths ("" is the top) besides what the server
    /// says. Identifiers are made for the ones not seen before, all saved at once.
    func marks(_ paths: [String]) throws -> [ItemMark] {
        let known = try read { records in
            var marker = Marker(records, making: false)
            return try paths.map { try marker.mark($0) }
        }
        let found = known.compactMap { $0 }
        if found.count == paths.count { return found }
        return try write { records in
            var marker = Marker(records, making: true)
            return try paths.compactMap { try marker.mark($0) }
        }
    }

    /// A rename or move: the item, and everything inside a folder, keep their ids.
    func moved(from old: String, to new: String) throws {
        guard old != new, !old.isEmpty, !new.isEmpty else { return }
        try write { try $0.move(from: old, to: new) }
    }

    /// Forgets a deleted item and what was inside it.
    func removed(_ path: String) throws {
        try write { try $0.remove(path) }
    }

    /// Records a choice for a path, replacing any made for what is inside it. Returns the paths
    /// whose own choice changed, which the system has to be told about again.
    func choose(_ path: String, keep choice: Bool) throws -> [String] {
        try write { try $0.choose(path, keep: choice) }
    }

    /// After listing a folder: remembers that the system has its contents, makes identifiers for
    /// what is new in it, and forgets what is no longer in it (changed outside Files). Returns
    /// the identifiers of what it forgot: nothing, unless the listing was `complete` (see
    /// `FolderContents`).
    @discardableResult
    func listed(_ folder: String, names: [String], complete: Bool) throws -> [NSFileProviderItemIdentifier] {
        try write { try $0.listed(folder, names: names, complete: complete) }
    }

    /// Whether something is known in a folder besides `names`.
    func knowsMore(in folder: String, than names: [String]) throws -> Bool {
        let names = Set(names.map(Records.key))
        return try read { try $0.keys(in: folder) }.contains { !names.contains($0) }
    }

    /// Whether the system has this folder's contents (it was listed).
    func visited(_ folder: String) throws -> Bool {
        try read { try $0.visited(folder) }
    }

    /// Every folder the system has the contents of, each above what is inside it.
    func visitedFolders() throws -> [String] {
        try read { try $0.visitedFolders() }.sorted()
    }

    // MARK: The database

    private func read<T>(_ work: (Records) throws -> T) throws -> T {
        reading.lock()
        defer { reading.unlock() }
        let database: Database
        if let reader {
            database = reader
        } else {
            try write { _ in }  // makes the file, the first time
            database = try Database(file)
            reader = database
        }
        return try work(Records(database: database))
    }

    /// Several changes saved as one: all of them, or none when `work` throws. Nothing slow (a
    /// server call) belongs in `work`: other changes wait for it.
    func write<T>(_ work: (Records) throws -> T) throws -> T {
        writing.lock()
        defer { writing.unlock() }
        let database = try writer ?? open()
        let before = database.changes
        let value = try database.transaction { try work(Records(database: database)) }
        if database.changes != before { savedTimes += 1 }
        return value
    }

    private var file: URL { folder.appendingPathComponent("items-\(domain).sqlite") }

    private func open() throws -> Database {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let database = try Database(file)
        // Readers do not wait for a writer, and what is saved is flushed to disk.
        try database.useWAL()
        try database.execute("PRAGMA synchronous = FULL")
        try database.transaction {
            var version: Int64 = 0
            try database.run("PRAGMA user_version") { version = $0.int(0) }
            guard version == 0 else { return }
            let records = Records(database: database)
            try records.create()
            try autoreleasepool { try importLists(records) }
            try database.execute("PRAGMA user_version = 1")
        }
        writer = database
        return database
    }

    /// What earlier versions kept in three property lists. In the same transaction that makes the
    /// tables, so stopped half way it starts over. The lists are left where they are.
    private func importLists(_ records: Records) throws {
        let ids = try list("ids", [String: String].self) ?? [:]
        for (path, id) in ids where !path.isEmpty { try records.add(path, id: id) }
        for (path, choice) in try list("keep", [String: Bool].self) ?? [:] { try records.setChoice(path, choice) }
        // Before folders were remembered: a folder with something known in it was listed.
        let folders = try list("folders", Set<String>.self) ?? Set(ids.keys.map { Records.split($0).folder })
        for folder in folders { try records.visit(folder) }
    }

    /// Nil when there is no such list (or it makes no sense). One that is there but cannot be
    /// read now (a locked iPhone) throws, for the import to be tried again later.
    private func list<T: Decodable>(_ name: String, _ type: T.Type) throws -> T? {
        let file = folder.appendingPathComponent("\(name)-\(domain).plist")
        let data: Data
        do {
            data = try Data(contentsOf: file)
        } catch CocoaError.fileReadNoSuchFile {
            return nil
        }
        return try? PropertyListDecoder().decode(type, from: data)
    }
}

/// What `ItemIds` knows about one item.
struct ItemMark: Equatable {
    let identifier: NSFileProviderItemIdentifier
    let parent: NSFileProviderItemIdentifier
    /// What was chosen for exactly this item: keep it downloaded (true), online only (false).
    let keepChoice: Bool?
    /// Whether it ends up kept downloaded: its own choice, or the nearest folder's.
    let keptDownloaded: Bool
}

/// The tables behind `ItemIds`. An item is its folder and its name in it, so a renamed folder is
/// one row changed for it and each folder inside, whatever number of files they hold, and what is
/// known in a folder is found without looking at the rest.
///
/// Names are compared as Swift compares strings (é is the same written as one character or as
/// two): by a `key` in one form. The path is kept as the server wrote it, to ask it with.
struct Records {
    let database: Database

    func create() throws {
        try database.execute("""
            CREATE TABLE folders (number INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, path TEXT NOT NULL, visited INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE items (id TEXT PRIMARY KEY, folder INTEGER NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL, UNIQUE (folder, key)) WITHOUT ROWID;
            CREATE TABLE keep (key TEXT PRIMARY KEY, path TEXT NOT NULL, choice INTEGER NOT NULL) WITHOUT ROWID;
            INSERT INTO folders (key, path, visited) VALUES ('', '', 1);
            """)
    }

    static func key(_ path: String) -> String {
        path.utf8.allSatisfy { $0 < 0x80 } ? path : path.precomposedStringWithCanonicalMapping
    }

    static func split(_ path: String) -> (folder: String, name: String) {
        guard let slash = path.utf8.lastIndex(of: UInt8(ascii: "/")) else { return ("", path) }
        return (String(path[..<slash]), String(path[path.utf8.index(after: slash)...]))
    }

    /// Selects a folder and everything inside it by `key`, with the values of `within`.
    private static let subtree = "(key = ?1 OR (key >= ?2 AND key < ?3))"
    private static func within(_ path: String) -> (Database.Value, Database.Value, Database.Value) {
        let key = key(path)
        return (.text(key), .text(key + "/"), .text(key + "0"))  // "0" comes right after "/"
    }

    // MARK: Folders

    func folder(_ path: String) throws -> Int64? {
        var number: Int64?
        try database.run("SELECT number FROM folders WHERE key = ?", .text(Self.key(path))) { number = $0.int(0) }
        return number
    }

    func makeFolder(_ path: String) throws -> Int64 {
        if let known = try folder(path) { return known }
        try database.run("INSERT INTO folders (key, path) VALUES (?, ?)", .text(Self.key(path)), .text(path))
        guard let made = try folder(path) else { throw DatabaseError(code: 0, reason: "a folder was not saved") }
        return made
    }

    func visit(_ path: String) throws {
        let number = try makeFolder(path)
        try database.run("UPDATE folders SET visited = 1 WHERE number = ? AND visited = 0", .int(number))
    }

    func visited(_ path: String) throws -> Bool {
        var visited = false
        try database.run("SELECT visited FROM folders WHERE key = ?", .text(Self.key(path))) { visited = $0.int(0) != 0 }
        return visited
    }

    func visitedFolders() throws -> [String] {
        var paths: [String] = []
        try database.run("SELECT path FROM folders WHERE visited = 1") { paths.append($0.text(0)) }
        return paths
    }

    // MARK: Items

    func known(_ path: String) throws -> NSFileProviderItemIdentifier? {
        if path.isEmpty { return .rootContainer }
        let (parent, name) = Self.split(path)
        guard let number = try folder(parent) else { return nil }
        return try id(in: number, Self.key(name)).map { NSFileProviderItemIdentifier($0) }
    }

    func path(_ id: String) throws -> String? {
        var path: String?
        try database.run("SELECT folders.path, items.name FROM items JOIN folders ON folders.number = items.folder WHERE items.id = ?", .text(id)) {
            path = Self.join($0.text(0), $0.text(1))
        }
        return path
    }

    fileprivate static func join(_ folder: String, _ name: String) -> String { folder.isEmpty ? name : "\(folder)/\(name)" }

    fileprivate func id(in folder: Int64, _ key: String) throws -> String? {
        var id: String?
        try database.run("SELECT id FROM items WHERE folder = ? AND key = ?", .int(folder), .text(key)) { id = $0.text(0) }
        return id
    }

    fileprivate func add(_ name: String, key: String, in folder: Int64, id: String = UUID().uuidString) throws -> String {
        try database.run("INSERT OR REPLACE INTO items (id, folder, key, name) VALUES (?, ?, ?, ?)", .text(id), .int(folder), .text(key), .text(name))
        return id
    }

    /// An item with the id it already has.
    func add(_ path: String, id: String) throws {
        let (parent, name) = Self.split(path)
        _ = try add(name, key: Self.key(name), in: makeFolder(parent), id: id)
    }

    func listed(_ path: String, names: [String], complete: Bool) throws -> [NSFileProviderItemIdentifier] {
        try visit(path)
        let number = try makeFolder(path)
        // The folder's own identifier is part of each item in it: made here too, not after.
        if try known(path) == nil {
            let (parent, name) = Self.split(path)
            _ = try add(name, key: Self.key(name), in: makeFolder(parent))
        }
        var missing: [String: String] = [:]
        for name in names { missing[Self.key(name)] = name }
        var gone: [(id: String, name: String)] = []
        try database.run("SELECT id, key, name FROM items WHERE folder = ?", .int(number)) { row in
            if missing.removeValue(forKey: row.text(1)) == nil, complete { gone.append((row.text(0), row.text(2))) }
        }
        for (_, name) in gone { try remove(Self.join(path, name)) }
        for (key, name) in missing { _ = try add(name, key: key, in: number) }
        return gone.map { NSFileProviderItemIdentifier($0.id) }
    }

    func keys(in path: String) throws -> [String] {
        guard let number = try folder(path) else { return [] }
        var keys: [String] = []
        try database.run("SELECT key FROM items WHERE folder = ?", .int(number)) { keys.append($0.text(0)) }
        return keys
    }

    func remove(_ path: String) throws {
        guard !path.isEmpty else { return }
        let (key, from, to) = Self.within(path)
        try database.run("DELETE FROM items WHERE folder IN (SELECT number FROM folders WHERE \(Self.subtree))", key, from, to)
        try database.run("DELETE FROM folders WHERE \(Self.subtree)", key, from, to)
        try database.run("DELETE FROM keep WHERE \(Self.subtree)", key, from, to)
        let (parent, name) = Self.split(path)
        if let number = try folder(parent) {
            try database.run("DELETE FROM items WHERE folder = ? AND key = ?", .int(number), .text(Self.key(name)))
        }
    }

    /// What was at `new` already (listed there before the move was heard of) gives way to what
    /// moves, which has the ids the system knows.
    func move(from old: String, to new: String) throws {
        let moved = { (path: String) in new + path.dropFirst(old.count) }
        if let id = try known(old)?.rawValue {
            let (parent, name) = Self.split(new)
            try database.run("UPDATE OR REPLACE items SET folder = ?, key = ?, name = ? WHERE id = ?", .int(makeFolder(parent)), .text(Self.key(name)), .text(name), .text(id))
        }
        let (key, from, to) = Self.within(old)
        var folders: [(number: Int64, path: String)] = []
        try database.run("SELECT number, path FROM folders WHERE \(Self.subtree)", key, from, to) { folders.append(($0.int(0), $0.text(1))) }
        for (number, path) in folders {
            let next = moved(path)
            if let other = try folder(next), other != number {
                try database.run("UPDATE OR IGNORE items SET folder = ? WHERE folder = ?", .int(number), .int(other))
                try database.run("DELETE FROM items WHERE folder = ?", .int(other))
                try database.run("UPDATE folders SET visited = 1 WHERE number = ? AND (SELECT visited FROM folders WHERE number = ?)", .int(number), .int(other))
                try database.run("DELETE FROM folders WHERE number = ?", .int(other))
            }
            try database.run("UPDATE folders SET key = ?, path = ? WHERE number = ?", .text(Self.key(next)), .text(next), .int(number))
        }
        var choices: [(path: String, choice: Bool)] = []
        try database.run("SELECT path, choice FROM keep WHERE \(Self.subtree)", key, from, to) { choices.append(($0.text(0), $0.int(1) != 0)) }
        try database.run("DELETE FROM keep WHERE \(Self.subtree)", key, from, to)
        for (path, choice) in choices { try setChoice(moved(path), choice) }
    }

    // MARK: Keeping downloaded

    func setChoice(_ path: String, _ choice: Bool) throws {
        try database.run("INSERT OR REPLACE INTO keep (key, path, choice) VALUES (?, ?, ?)", .text(Self.key(path)), .text(path), .int(choice ? 1 : 0))
    }

    func choice(_ path: String) throws -> Bool? {
        var choice: Bool?
        try database.run("SELECT choice FROM keep WHERE key = ?", .text(Self.key(path))) { choice = $0.int(0) != 0 }
        return choice
    }

    /// What is inside a folder follows the folder, unless chosen otherwise.
    func kept(_ path: String) throws -> Bool {
        var at = path
        while true {
            if let choice = try choice(at) { return choice }
            if at.isEmpty { return false }
            at = Self.split(at).folder
        }
    }

    func choose(_ path: String, keep choice: Bool) throws -> [String] {
        var replaced: [String] = []
        if path.isEmpty {
            try database.run("SELECT path FROM keep") { replaced.append($0.text(0)) }
            try database.run("DELETE FROM keep")
        } else {
            let (key, from, to) = Self.within(path)
            try database.run("SELECT path FROM keep WHERE \(Self.subtree)", key, from, to) { replaced.append($0.text(0)) }
            try database.run("DELETE FROM keep WHERE \(Self.subtree)", key, from, to)
        }
        // Only a choice that differs from the folder's needs saying.
        if try kept(path) != choice { try setChoice(path, choice) }
        return Array(Set(replaced + [path]))
    }
}

/// Marks items one after another, remembering the folder of the last one (most share it). Not to
/// be used further once something was removed or moved.
struct Marker {
    private let records: Records
    private let making: Bool
    private var last: (path: String, number: Int64, identifier: NSFileProviderItemIdentifier, kept: Bool)?

    /// With `making`, items not seen before get an identifier (inside `ItemIds.write`).
    init(_ records: Records, making: Bool) {
        self.records = records
        self.making = making
    }

    /// Nil for an item (or its folder) not seen before, when not `making`.
    mutating func mark(_ path: String) throws -> ItemMark? {
        let choice = try records.choice(path)
        if path.isEmpty { return ItemMark(identifier: .rootContainer, parent: .rootContainer, keepChoice: choice, keptDownloaded: choice ?? false) }
        let (parent, name) = Records.split(path)
        if last?.path != parent {
            guard let number = making ? try records.makeFolder(parent) : try records.folder(parent),
                  let identifier = try identifier(parent) else { return nil }
            last = (parent, number, identifier, try records.kept(parent))
        }
        guard let last else { return nil }
        let key = Records.key(name)
        guard let id = try records.id(in: last.number, key) ?? (making ? records.add(name, key: key, in: last.number) : nil) else { return nil }
        return ItemMark(identifier: NSFileProviderItemIdentifier(id), parent: last.identifier, keepChoice: choice, keptDownloaded: choice ?? last.kept)
    }

    private func identifier(_ path: String) throws -> NSFileProviderItemIdentifier? {
        if let known = try records.known(path) { return known }
        guard making else { return nil }
        let (parent, name) = Records.split(path)
        return NSFileProviderItemIdentifier(try records.add(name, key: Records.key(name), in: records.makeFolder(parent)))
    }
}
