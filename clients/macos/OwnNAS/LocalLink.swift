import Foundation

/// A link from the web app's "Open folder in Finder" (or "Show in Finder" for a file):
/// `ownnas://open?server=<server id>&address=<where the page is>&user=<account>&path=<path>`.
///
/// Any website can make one, so it only ever shows something in Finder. It never opens a file,
/// and it leads nowhere but inside a server already signed in to here.
struct LocalLink: Equatable {
    /// The server installation's own id, the same at any address.
    let serverId: String
    let address: String
    let user: String
    /// The path's parts, from the library's top; none is the top itself.
    let parts: [String]

    init?(_ url: URL) {
        guard url.scheme?.lowercased() == "ownnas", url.host?.lowercased() == "open",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems else { return nil }
        func value(_ name: String) -> String { items.first { $0.name == name }?.value ?? "" }
        let parts = value("path").split(separator: "/").map(String.init)
        // Nothing that could lead out of the server's folder.
        guard !parts.contains(where: { $0 == "." || $0 == ".." || $0.contains("\0") }) else { return nil }
        serverId = value("server")
        address = value("address")
        user = value("user")
        guard !serverId.isEmpty else { return nil }
        self.parts = parts
    }

    /// The server signed in to here that the link is about: the same installation, with the
    /// page's own account when several are signed in. One saved before servers had ids is
    /// matched by its address.
    func server(among servers: [SavedServer]) -> SavedServer? {
        var found = servers.filter { $0.serverId == serverId }
        if found.isEmpty { found = servers.filter { $0.serverId == nil && $0.address.lowercased() == address.lowercased() } }
        return found.first { $0.username == user } ?? found.first
    }

    /// Where the link leads under `top` (the server's folder in Finder), as far as it exists:
    /// looking inside a folder Finder has not shown yet makes macOS fetch what is in it, so this
    /// can take a moment. `complete` is false when something on the way is not there.
    func locate(under top: URL) -> (url: URL, isFolder: Bool, complete: Bool) {
        var at = top
        var isFolder = true
        for part in parts {
            let next = at.appendingPathComponent(part)
            var folder: ObjCBool = false
            guard FileManager.default.fileExists(atPath: next.path, isDirectory: &folder) else { return (at, isFolder, false) }
            at = next
            isFolder = folder.boolValue
        }
        return (at, isFolder, true)
    }
}
