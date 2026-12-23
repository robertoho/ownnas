import Foundation

/// Where the extension's work runs. Server calls and saving block their thread until they are
/// done, so they do not run as Swift tasks: those share a few threads (one per core), and a
/// dozen folders being listed took them all, leaving downloads waiting for as long as the
/// listing went on. Each kind of work has its own queue instead, so none can hold up another,
/// with a limit to how much runs at the same time. Each server has its own, so one that does not
/// answer does not hold up another.
final class Work: Sendable {
    /// Downloads, for files being opened.
    let downloads = Work.queue("downloads", 8, .userInitiated)
    /// What was created, changed or deleted here, on its way to the server.
    let uploads = Work.queue("uploads", 4, .userInitiated)
    /// Short questions: single items, and where the change feed is now.
    let items = Work.queue("items", 4, .userInitiated)
    /// Folders being opened, and what changed in one.
    let folders = Work.queue("folders", 4, .userInitiated)
    /// What changed everywhere, and listing again every folder the system has (which takes
    /// minutes).
    let changes = Work.queue("changes", 2, .default)
    let thumbnails = Work.queue("thumbnails", 2, .utility)

    private static func queue(_ name: String, _ limit: Int, _ quality: QualityOfService) -> OperationQueue {
        let queue = OperationQueue()
        queue.name = "app.ownnas.files.\(name)"
        queue.maxConcurrentOperationCount = limit
        queue.qualityOfService = quality
        return queue
    }
}
