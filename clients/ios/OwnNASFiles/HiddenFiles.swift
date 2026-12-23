import Foundation

/// Files and folders whose names start with a dot (`.gitignore`, `.git`). The server leaves them
/// out of a listing unless asked. Looking one up, listing its folder and following the change
/// feed must all agree on which there are: an item the system was told of that is then missing
/// from its folder's listing counts as deleted, and is removed from the Mac too.
enum HiddenFiles {
    /// Whether they are asked for. On a Mac, programs make them, and Finder does not show them.
    /// On an iPhone the Files app would, so there they stay out, as they always were.
    #if os(macOS)
    static let synced = true
    #else
    static let synced = false
    #endif

    /// Names that stay where they are, on the Mac or on the server: Finder's own files, lock
    /// files, and what OwnNAS is still writing. The same as the sync clients leave out
    /// (`ownnas_core::local::ignored`), of the names that start with a dot. The server's Trash
    /// and archive folders are shown, as ever.
    static func leftOut(_ name: String) -> Bool {
        guard name.hasPrefix(".") else { return false }
        if name.hasPrefix(".ownnas-") { return !special.contains(name) }
        return name == ".DS_Store" || name == ".directory" || (name.hasPrefix(".~lock.") && name.hasSuffix("#"))
    }

    private static let special = [".ownnas-trash", ".ownnas-archive"]

    /// Whether the system is told of what is at `path`.
    static func shown(_ path: String, synced: Bool = synced) -> Bool {
        path.split(separator: "/").allSatisfy { part in
            let name = String(part)
            return !leftOut(name) && (synced || !name.hasPrefix(".") || special.contains(name))
        }
    }

    /// Whether `path` is hidden, or inside something that is.
    static func hidden(_ path: String) -> Bool {
        path.split(separator: "/").contains { $0.hasPrefix(".") }
    }

    /// What to do about something new here whose name the server already has.
    enum Taken { case same, replace, collision }

    /// A folder is the same one when the system was never told of the server's (it cannot settle
    /// a collision with something it does not know), or when it is hidden: `.git` renamed to
    /// `.git 2` is no use to anyone, and what is in both is compared file by file.
    static func folderTaken(_ path: String, known: Bool, mayAlreadyExist: Bool) -> Taken {
        mayAlreadyExist || !known || hidden(path) ? .same : .collision
    }

    /// A file is the same one when its size and date are: it was sent before, and only the
    /// answer was lost. A different one is never written over when it is hidden, since nobody
    /// would see that it happened.
    static func fileTaken(_ path: String, size: UInt64, modified: Int64?, there: (size: UInt64, modified: Int64), mayAlreadyExist: Bool) -> Taken {
        if size == there.size, modified == there.modified { return .same }
        return mayAlreadyExist && !hidden(path) ? .replace : .collision
    }
}
