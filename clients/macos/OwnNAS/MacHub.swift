import AppKit
import OSLog
import FileProvider
import ServiceManagement
import SwiftUI

/// The Mac app's state: the servers signed in, their places in Finder's sidebar (one File
/// Provider domain each), and a watch on each server's change feed that tells Finder when
/// something changed there, so it shows new and changed files without being asked.
@MainActor
final class MacHub: ObservableObject {
    @Published private(set) var servers: [SavedServer] = []
    /// What each server is doing, for the menu ("Up to date", or what went wrong).
    @Published private(set) var status: [String: String] = [:]
    @Published private(set) var opensAtLogin = SMAppService.mainApp.status == .enabled
    /// Servers whose Finder location macOS keeps off until the person allows it in System Settings.
    @Published private(set) var needsAllowing: Set<String> = []

    /// The one hub: the menu shows it, and links from the web app come to it.
    static let shared = MacHub()

    let store = ServerStore()
    private var watches: [String: Task<Void, Never>] = [:]
    private var signInWindow: NSWindow?

    init() {
        servers = store.load()
        Task {
            #if DEBUG
            // Tests open About at launch with OWNNAS_TEST_ABOUT set (it logs what it shows).
            if ProcessInfo.processInfo.environment["OWNNAS_TEST_ABOUT"] != nil { AboutWindow.show(self) }
            #endif
            await syncDomains()
            await checkAllowed()
            for server in servers {
                var token = store.token(server.id)
                if token == nil { token = await domainToken(server.id) }
                if token?.isEmpty == false { watch(server) }
                else { feedLog.error("\(server.id, privacy: .public): no token, so the change feed is not followed") }
            }
            #if DEBUG
            // Tests sign in without the window: OWNNAS_TEST_ADDRESS, _USER and _PASSWORD (and
            // _CODE for an account with two-factor sign-in).
            let env = ProcessInfo.processInfo.environment
            // And sign out of a test server again: OWNNAS_TEST_SIGN_OUT is its address.
            if let address = env["OWNNAS_TEST_SIGN_OUT"] {
                for server in servers where server.address == address { signOut(server.id) }
                return
            }
            if let address = env["OWNNAS_TEST_ADDRESS"], let user = env["OWNNAS_TEST_USER"], let password = env["OWNNAS_TEST_PASSWORD"] {
                do { try await signIn(address: address, username: user, password: password, caPem: nil, pinned: [], code: env["OWNNAS_TEST_CODE"]) }
                catch { NSLog("OwnNAS test sign-in failed: %@", userMessage(error)) }
                return
            }
            #endif
            if servers.isEmpty { showSignIn() }
        }
    }

    // MARK: Servers

    /// Signs in and remembers the server (or signs it in again), and puts it in Finder. `code` is
    /// the two-factor code, once the server asked for one (`ClientError.TwoFactor`).
    /// `header` is a name and value sent with every request, for a reverse proxy that asks for it.
    /// `moving` is a saved server to move to this new address (Change address): it keeps its id,
    /// and with it its place in Finder and the files downloaded there, once the address is
    /// checked to lead to the same account on the same server.
    func signIn(address: String, username: String, password: String, caPem: String?, pinned: [String], header: (name: String, value: String)? = nil, code: String? = nil, moving: SavedServer? = nil) async throws {
        let proxy = SavedServer(id: "", address: "", username: "", name: "", caPem: nil, pinned: [], headerName: header?.name, headerValue: header?.value)
        let headers = proxy.headers
        let (normalized, token, account) = try await Task.detached(priority: .userInitiated) { () throws -> (String, String, Account) in
            let normalized = try normalizeAddress(input: address)
            let ca = caPem.map { Data($0.utf8) }
            let code = code?.trimmingCharacters(in: .whitespaces)
            let token = try OwnNAS.signIn(address: normalized, username: username.trimmingCharacters(in: .whitespaces), password: password, caPem: ca, pinned: pinned, code: code?.isEmpty == false ? code : nil, headers: headers)
            let account = try Server(address: normalized, token: token, caPem: ca, pinned: pinned, headers: headers).account()
            return (normalized, token, account)
        }.value
        let fresh = Server.made(address: normalized, token: token, caPem: caPem, pinned: pinned, headers: headers)
        if let moving {
            do {
                try moving.checkMove(to: account, at: normalized, among: servers)
            } catch {
                // The session just made there is not kept.
                Task.detached { try? fresh?.signOut() }
                throw error
            }
        }
        let existing = moving ?? servers.first { $0.address == normalized && $0.username == account.username }
        let oldToken = moving.flatMap { store.token($0.id) }
        let saved = SavedServer(id: existing?.id ?? UUID().uuidString, address: normalized, username: account.username, name: account.rootName, caPem: caPem, pinned: pinned, headerName: headers.first?.name, headerValue: headers.first?.value, serverId: account.serverId ?? existing?.serverId)
        if let index = servers.firstIndex(where: { $0.id == saved.id }) { servers[index] = saved } else { servers.append(saved) }
        store.save(servers)
        store.setToken(saved.id, token)
        // The session made at the old address ends, through the new one, once the server is
        // known to be the same installation (its token is never sent anywhere else).
        if let moving, let oldToken, oldToken != token, moving.sameInstallation(as: account) {
            let old = Server.made(address: normalized, token: oldToken, caPem: caPem, pinned: pinned, headers: headers)
            Task.detached { try? old?.signOut() }
        }
        await syncDomains()
        watch(saved)
        openInFinder(saved.id)
    }

    /// Forgets a server here, takes it out of Finder, and ends its session there.
    func signOut(_ id: String) {
        guard let saved = servers.first(where: { $0.id == id }) else { return }
        watches.removeValue(forKey: id)?.cancel()
        let token = store.token(id)
        servers.removeAll { $0.id == id }
        store.save(servers)
        store.setToken(id, nil)
        status[id] = nil
        Task { await syncDomains() }
        if let token {
            Task.detached { try? Server(address: saved.address, token: token, caPem: saved.caPem.map { Data($0.utf8) }, pinned: saved.pinned, headers: saved.headers).signOut() }
        }
    }

    /// One place in Finder's sidebar for each signed-in server, named after its shared folder.
    private func syncDomains() async {
        let existing = (try? await NSFileProviderManager.domains()) ?? []
        let wanted = servers.filter { store.token($0.id) != nil }
        for domain in existing where !wanted.contains(where: { $0.id == domain.identifier.rawValue }) {
            try? await NSFileProviderManager.remove(domain)
        }
        for server in wanted {
            // Two servers may share a folder name; the host tells them apart.
            let twin = wanted.contains { $0.id != server.id && $0.name == server.name }
            let name = twin ? "\(server.name) (\(server.host))" : server.name
            let token = store.token(server.id)
            if let domain = existing.first(where: { $0.identifier.rawValue == server.id }), domain.displayName == name, domain.userInfo?["token"] as? String == token {
                if domain.userEnabled { needsAllowing.remove(server.id) } else { needsAllowing.insert(server.id) }
                continue
            }
            do {
                // The extension signs in with the token handed over here (see ServerStore).
                let domain = NSFileProviderDomain(identifier: NSFileProviderDomainIdentifier(server.id), displayName: name)
                domain.userInfo = ["token": token ?? ""]
                try await NSFileProviderManager.add(domain)
            } catch {
                status[server.id] = "Could not add to Finder: \(error.localizedDescription)"
            }
        }
    }

    private func domain(_ id: String) -> NSFileProviderDomain? {
        guard let server = servers.first(where: { $0.id == id }) else { return nil }
        return NSFileProviderDomain(identifier: NSFileProviderDomainIdentifier(id), displayName: server.name)
    }

    func openInFinder(_ id: String) {
        guard let domain = domain(id), let manager = NSFileProviderManager(for: domain) else { return }
        manager.getUserVisibleURL(for: .rootContainer) { url, error in
            Task { @MainActor in
                // The URL is security-scoped: the sandbox lets the app hand it to Finder while
                // it holds access.
                if let url {
                    let scoped = url.startAccessingSecurityScopedResource()
                    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                    NSWorkspace.shared.activateFileViewerSelecting([url])
                }
                else if let error { self.status[id] = "Could not open in Finder: \(error.localizedDescription)" }
            }
        }
    }

    // MARK: Links from the web app

    /// Shows the folder or file a web page's link is about in Finder (see `LocalLink`).
    func open(_ url: URL) {
        guard let link = LocalLink(url) else { return }
        Task {
            guard let server = await server(for: link) else {
                tell("OwnNAS on this Mac is not signed in to that server", "Add it from the OwnNAS menu in the menu bar, then try again.")
                return
            }
            guard let domain = domain(server.id), let manager = NSFileProviderManager(for: domain) else { return }
            do {
                let top = try await manager.getUserVisibleURL(for: .rootContainer)
                let scoped = top.startAccessingSecurityScopedResource()
                defer { if scoped { top.stopAccessingSecurityScopedResource() } }
                let place = await Task.detached(priority: .userInitiated) { link.locate(under: top) }.value
                // A folder opens in a Finder window. A file, or a folder macOS treats as a file
                // (an app, say), is only selected there: never opened.
                if place.isFolder && !NSWorkspace.shared.isFilePackage(atPath: place.url.path) {
                    NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: place.url.path)
                } else {
                    NSWorkspace.shared.activateFileViewerSelecting([place.url])
                }
                if !place.complete {
                    tell("“\(link.parts.last ?? "")” is not in Finder", "Finder shows the nearest folder that is. Check that the server can be reached, and that the account signed in here can see it (\(server.username)).")
                }
            } catch {
                tell("Could not open \(server.name) in Finder", needsAllowing.contains(server.id) ? "Finder shows OwnNAS once you allow it in System Settings (from the OwnNAS menu)." : error.localizedDescription)
            }
        }
    }

    /// The server a link is about. Servers signed in to before they had ids are asked for theirs,
    /// which is then kept.
    private func server(for link: LocalLink) async -> SavedServer? {
        if let found = link.server(among: servers) { return found }
        for saved in servers where saved.serverId == nil {
            guard let token = store.token(saved.id), let connection = Server.made(address: saved.address, token: token, caPem: saved.caPem, pinned: saved.pinned, headers: saved.headers) else { continue }
            let id = await Task.detached { try? connection.account().serverId }.value
            guard let id, let index = servers.firstIndex(where: { $0.id == saved.id }) else { continue }
            servers[index].serverId = id
            store.save(servers)
        }
        return link.server(among: servers)
    }

    private func tell(_ title: String, _ detail: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        NSApp.activate()
        alert.runModal()
    }

    /// Checks again whether macOS lets the Finder locations sync (the person may have just
    /// allowed them).
    func checkAllowed() async {
        let domains = (try? await NSFileProviderManager.domains()) ?? []
        #if DEBUG
        for domain in domains {
            Logger(subsystem: "app.ownnas.mac", category: "domains").notice("domain \(domain.identifier.rawValue, privacy: .public) enabled \(domain.userEnabled, privacy: .public) hasToken \((domain.userInfo?["token"] as? String)?.isEmpty == false, privacy: .public) disconnected \(domain.isDisconnected, privacy: .public)")
        }
        #endif
        needsAllowing = Set(domains.filter { !$0.userEnabled }.map(\.identifier.rawValue)).intersection(servers.map(\.id))
    }

    /// System Settings where File Provider extensions are turned on (General › Login Items &
    /// Extensions › File Providers).
    func openExtensionSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.LoginItems-Settings.extension") { NSWorkspace.shared.open(url) }
    }

    // MARK: Changes on the server

    /// Follows a server's change feed while the app runs: each change tells Finder to ask the
    /// Finder extension what changed (it reads the feed itself, from where it got to). A server
    /// that cannot say what changed (it cannot watch its folder, or is from before the feed) has
    /// Finder look every minute instead: the extension then lists the folders Finder has again.
    private func watch(_ saved: SavedServer) {
        watches[saved.id]?.cancel()
        let store = self.store
        watches[saved.id] = Task { [weak self] in
            var cursor = ""
            var server: Server?
            while !Task.isCancelled {
                do {
                    if server == nil {
                        // The token Finder's location was given, when the Keychain has none.
                        var token = store.token(saved.id)
                        if token == nil { token = await self?.domainToken(saved.id) }
                        guard let token, !token.isEmpty else { throw ClientError.Unauthorized }
                        server = try Server(address: saved.address, token: token, caPem: saved.caPem.map { Data($0.utf8) }, pinned: saved.pinned, headers: saved.headers)
                    }
                    let connection = server!
                    let asked = cursor
                    let feed = try await Task.detached { try connection.changes(cursor: asked, waitSeconds: 25) }.value
                    if !feed.changes.isEmpty || feed.expired || (!feed.watching && !feed.scanning) {
                        feedLog.notice("\(saved.id, privacy: .public): \(feed.changes.count) changes from \(asked.isEmpty ? "the start" : asked, privacy: .public) to \(feed.cursor, privacy: .public)\(feed.expired ? ", expired" : "", privacy: .public)\(feed.watching ? "" : feed.scanning ? ", found by the server looking through its folders" : ", the server is not watching its folder", privacy: .public)")
                    }
                    if !asked.isEmpty && (feed.expired || !feed.changes.isEmpty) { self?.tellFinder(saved.id) }
                    cursor = feed.cursor
                    if feed.watching {
                        self?.status[saved.id] = "Up to date"
                    } else if feed.scanning {
                        // The server finds changes by looking through its folders: those made
                        // through OwnNAS come in seconds, those made on its disk in minutes.
                        self?.status[saved.id] = "Up to date (the server cannot watch its folder: changes made on its disk take up to 5 minutes)"
                    } else {
                        // The server waited for nothing: changes there are not told.
                        self?.status[saved.id] = "Up to date (the server cannot watch its folder: Finder looks for changes every minute)"
                        try await Task.sleep(for: .seconds(35))
                        self?.tellFinder(saved.id)
                    }
                } catch ClientError.Unauthorized {
                    // Kept trying: signing in again in the window starts a new watch, and a token
                    // that could not be read a moment ago may be readable later.
                    server = nil
                    feedLog.error("\(saved.id, privacy: .public): the change feed was refused (signed out?), trying again in 5 minutes")
                    self?.status[saved.id] = "Signed out by the server: sign in again"
                    try? await Task.sleep(for: .seconds(300))
                } catch ClientError.NotFound {
                    // A server from before the change feed.
                    self?.status[saved.id] = "Connected. Finder looks for changes every minute (update the server for them to show at once)"
                    try? await Task.sleep(for: .seconds(60))
                    self?.tellFinder(saved.id)
                } catch is CancellationError {
                    feedLog.notice("\(saved.id, privacy: .public): stopped following the change feed")
                    return
                } catch {
                    server = nil
                    feedLog.error("\(saved.id, privacy: .public): the change feed failed: \(userMessage(error), privacy: .public)")
                    self?.status[saved.id] = "Cannot reach the server: \(userMessage(error))"
                    try? await Task.sleep(for: .seconds(15))
                }
            }
        }
    }

    /// The token handed to the server's Finder location (see `syncDomains`).
    private func domainToken(_ id: String) async -> String? {
        let domains = (try? await NSFileProviderManager.domains()) ?? []
        return domains.first { $0.identifier.rawValue == id }?.userInfo?["token"] as? String
    }

    /// Lists every folder Finder has of this server again (Refresh in Finder in the menu).
    func refresh(_ id: String) {
        store.requestRefresh(id)
        tellFinder(id)
    }

    private func tellFinder(_ id: String) {
        guard let domain = domain(id) else {
            feedLog.error("\(id, privacy: .public): no Finder location to tell of changes")
            return
        }
        guard let manager = NSFileProviderManager(for: domain) else {
            feedLog.error("\(id, privacy: .public): Finder's location could not be reached")
            return
        }
        manager.signalEnumerator(for: .workingSet) { error in
            if let error { feedLog.error("\(id, privacy: .public): Finder was not told of changes: \(error.localizedDescription, privacy: .public)") }
            else { feedLog.notice("\(id, privacy: .public): told Finder of changes") }
        }
    }

    // MARK: The app

    func setOpensAtLogin(_ on: Bool) {
        do {
            if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
        } catch {
            NSAlert(error: error).runModal()
        }
        opensAtLogin = SMAppService.mainApp.status == .enabled
    }

    /// The window to add a server (or sign in to one again).
    /// With `moving`, the window moves the server to a new address (Change address).
    func showSignIn(_ existing: SavedServer? = nil, moving: Bool = false) {
        signInWindow?.close()
        let window = NSWindow(contentViewController: NSHostingController(rootView: SignInView(existing: existing, moving: moving, close: { [weak self] in self?.signInWindow?.close() }).environmentObject(self)))
        window.title = existing.map { moving ? "Change the address of \($0.name)" : "Sign in to \($0.name)" } ?? "Add an OwnNAS server"
        window.styleMask = [.titled, .closable]
        window.isReleasedWhenClosed = false
        window.center()
        signInWindow = window
        NSApp.activate()
        window.makeKeyAndOrderFront(nil)
    }
}

/// What the change feed brought and what Finder was told (`log stream --predicate 'subsystem == "app.ownnas.mac"'`).
let feedLog = Logger(subsystem: "app.ownnas.mac", category: "changes")

/// A message for a failed call, in words for people.
func userMessage(_ error: Error) -> String {
    switch error {
    case ClientError.Unauthorized: return "Wrong username or password"
    case ClientError.NotFound: return "Not found on the server"
    case ClientError.Untrusted: return "The server's certificate is not trusted"
    case ClientError.TwoFactor(let reason): return reason
    case ClientError.Failed(let reason): return reason
    default: return error.localizedDescription
    }
}
