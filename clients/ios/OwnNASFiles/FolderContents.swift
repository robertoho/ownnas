import FileProvider

/// What the server said is in a folder. A server lists only so many items (5,000) unless asked
/// for all of them, and an older one does not know how to be asked. What is missing from such a
/// listing may well be on the server: the system must not hear that it does not exist, or it
/// removes its copy.
struct FolderContents<Item> {
    var items: [Item]
    /// Whether that is all there is: only then is what is missing here not there.
    var complete: Bool

    /// The item that `matches`. Throws `.noSuchItem` when there is none, and when the server
    /// could not tell, an error that leaves the item as the system has it.
    func first(where matches: (Item) -> Bool) throws -> Item {
        if let found = items.first(where: matches) { return found }
        throw NSFileProviderError(complete ? .noSuchItem : .cannotSynchronize)
    }
}
