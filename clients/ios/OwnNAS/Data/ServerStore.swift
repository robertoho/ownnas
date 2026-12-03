import Foundation
import Security

/// A server signed in from this device. The token lives in the Keychain, not here.
struct SavedServer: Codable, Identifiable, Hashable {
    var id: String
    var address: String
    var username: String
    /// The name of the server's shared folder, shown as its title.
    var name: String
    /// A private CA to trust (the `ca.crt` from `ownnas tls generate`), PEM.
    var caPem: String?
    /// Certificate fingerprints the user accepted.
    var pinned: [String]
    /// A header sent with every request, for a reverse proxy in front of the server that asks
    /// for one (an access key, a client id). Saved here with the list, not in the Keychain.
    var headerName: String? = nil
    var headerValue: String? = nil
    /// The server installation's own id (`serverId` from the server), the same at any address:
    /// how a new address is known to lead to the same server. `nil` for servers before 0.9.19.
    var serverId: String? = nil

    /// The extra headers to send, for `Server` and `signIn`.
    var headers: [Header] {
        guard let name = headerName?.trimmingCharacters(in: .whitespaces), !name.isEmpty else { return [] }
        return [Header(name: name, value: headerValue?.trimmingCharacters(in: .whitespaces) ?? "")]
    }

    /// Checks that `account`, signed in at a new address for this server, is the same account
    /// on the same server, so the move keeps everything kept here for it (its place in Files or
    /// Finder, photo backup, scans waiting). The error says why not.
    func checkMove(to account: Account, at address: String, among servers: [SavedServer]) throws {
        guard account.username == username else {
            throw ClientError.Failed(reason: "That address signs in as “\(account.username)”, not “\(username)”. Sign in with the same account, or add it as a new server.")
        }
        if let serverId, let other = account.serverId, other != serverId {
            throw ClientError.Failed(reason: "That address leads to a different OwnNAS server. Add it as a new server instead.")
        }
        if servers.contains(where: { $0.id != id && $0.address == address && $0.username == account.username }) {
            throw ClientError.Failed(reason: "This account at that address is already in the list.")
        }
    }

    /// Whether `account` was confirmed to be on this same installation (both say which).
    func sameInstallation(as account: Account) -> Bool {
        serverId != nil && serverId == account.serverId
    }

    var host: String {
        address.replacingOccurrences(of: "https://", with: "").replacingOccurrences(of: "http://", with: "")
    }
}

extension Server {
    /// A connection with these settings, or `nil` when they cannot make one.
    static func made(address: String, token: String, caPem: String?, pinned: [String], headers: [Header]) -> Server? {
        try? Server(address: address, token: token, caPem: caPem.map { Data($0.utf8) }, pinned: pinned, headers: headers)
    }
}

/// The saved servers (in UserDefaults) and their tokens (in the Keychain, this device only).
/// Both are shared with the Files app extension: the list through the App Group, the tokens
/// through the first Keychain group in the entitlements, where items go by default.
final class ServerStore {
    /// The App Group shared with the extension (`OwnNASAppGroup` in Info.plist).
    static let appGroup = Bundle.main.object(forInfoDictionaryKey: "OwnNASAppGroup") as? String
    private let defaults = ServerStore.appGroup.flatMap { UserDefaults(suiteName: $0) } ?? .standard
    private let listKey = "servers"
    /// Tokens the Keychain refused (an unsigned build): kept for this run only.
    private var unsaved: [String: String] = [:]

    func load() -> [SavedServer] {
        guard let data = defaults.data(forKey: listKey) else { return [] }
        return (try? JSONDecoder().decode([SavedServer].self, from: data)) ?? []
    }

    func save(_ servers: [SavedServer]) {
        defaults.set(try? JSONEncoder().encode(servers), forKey: listKey)
    }

    /// The app asks the extension to list every folder of a server's location again (Refresh in
    /// Finder in the Mac menu bar); the extension takes the request when it next hears of changes.
    func requestRefresh(_ id: String) {
        defaults.set(true, forKey: "refresh.\(id)")
    }

    func takeRefreshRequest(_ id: String) -> Bool {
        guard defaults.bool(forKey: "refresh.\(id)") else { return false }
        defaults.removeObject(forKey: "refresh.\(id)")
        return true
    }

    /// Moves what the app saved before it shared with the extension: the server list into the
    /// App Group, and the tokens into the shared Keychain group. Once.
    func shareWithExtension() {
        guard defaults != .standard, !defaults.bool(forKey: "shared.v1") else { return }
        let old = UserDefaults.standard
        for key in old.dictionaryRepresentation().keys where key == listKey || key.hasPrefix("gallery.workspace.") {
            if defaults.object(forKey: key) == nil { defaults.set(old.object(forKey: key), forKey: key) }
        }
        for server in load() {
            // Saved again without a group, it lands in the default (shared) one.
            if let token = token(server.id) { setToken(server.id, token) }
        }
        defaults.set(true, forKey: "shared.v1")
    }

    func token(_ id: String) -> String? {
        if let token = unsaved[id] { return token }
        var query = keychainQuery(id)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var found: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess, let data = found as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    func setToken(_ id: String, _ token: String?) {
        SecItemDelete(keychainQuery(id) as CFDictionary)
        unsaved[id] = nil
        guard let token else { return }
        var item = keychainQuery(id)
        item[kSecValueData as String] = Data(token.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        if SecItemAdd(item as CFDictionary, nil) != errSecSuccess { unsaved[id] = token }
    }

    private func keychainQuery(_ id: String) -> [String: Any] {
        var query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "app.ownnas.token", kSecAttrAccount as String: id]
        // On the Mac the token stays in the app's own (login) Keychain item; its Finder extension
        // gets it with the place in Finder (the domain's userInfo), as a Developer ID app may not
        // share Keychain items without a provisioning profile.
        return query
    }

    /// The Gallery workspace last shown for a server (`nil`: every photo).
    func galleryWorkspace(_ id: String) -> Int64? {
        (defaults.object(forKey: "gallery.workspace.\(id)") as? NSNumber)?.int64Value
    }

    func setGalleryWorkspace(_ id: String, _ workspace: Int64?) {
        if let workspace { defaults.set(NSNumber(value: workspace), forKey: "gallery.workspace.\(id)") } else { defaults.removeObject(forKey: "gallery.workspace.\(id)") }
    }
}
