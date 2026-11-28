import Combine
import Foundation
import Network
import SwiftUI
import UIKit

/// Scans waiting to reach the server. A scan is kept here, in the app's own lasting storage (not
/// the temporary folder, which iOS may empty), from the moment Send is pressed until the server
/// confirms it holds the whole file: only then is the copy here deleted. Until then it is sent
/// again by itself (when the app comes back, when the network does, and every few minutes), and
/// can be sent again, shared or deleted by hand.
@MainActor
final class ScanOutbox: ObservableObject {
    struct Item: Codable, Identifiable, Equatable {
        let id: UUID
        /// The saved server's id, and the folder there.
        let server: String
        let dir: String
        /// The file's name (also its name here, in its own folder).
        let name: String
        let size: UInt64
        let created: Date
        /// When the pages were scanned: the file's date on the server.
        let taken: Date
        var attempts = 0
        var lastTry: Date?
        var lastError: String?
    }

    @Published private(set) var items: [Item] = []
    /// What is being sent now, and how much of it has gone.
    @Published private(set) var sending: UUID?
    @Published private(set) var sent: UInt64 = 0
    /// The last scan that arrived, for a moment.
    @Published var arrived: String?

    private let hub: Hub
    private var running = false
    private var again = false
    private let monitor = NWPathMonitor()
    private var timer: Timer?
    private var signIns: AnyCancellable?

    private static let folder: URL = {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base.appendingPathComponent("Scan outbox", isDirectory: true)
    }()
    private static var manifest: URL { folder.appendingPathComponent("items.json") }

    init(hub: Hub) {
        self.hub = hub
        load()
        monitor.pathUpdateHandler = { [weak self] path in
            guard path.status == .satisfied else { return }
            Task { @MainActor in self?.sendAll() }
        }
        monitor.start(queue: .main)
        // Signed in again (or a server added): what was waiting for it goes now.
        signIns = hub.$servers.dropFirst().sink { [weak self] _ in
            Task { @MainActor in self?.sendAll() }
        }
        // Now and then while something waits: a server that was off may be back.
        timer = Timer.scheduledTimer(withTimeInterval: 180, repeats: true) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.items.isEmpty else { return }
                self.sendAll()
            }
        }
    }

    func file(_ item: Item) -> URL {
        Self.folder.appendingPathComponent(item.id.uuidString, isDirectory: true).appendingPathComponent(item.name)
    }

    func serverName(_ item: Item) -> String {
        hub.servers.first { $0.id == item.server }?.name ?? "a server that was removed"
    }

    /// Takes files written for a scan (moving them here) and starts sending them.
    func add(_ files: [Uploader.Pending], server: String, dir: String, taken: Date) throws {
        let manager = FileManager.default
        var added: [Item] = []
        for pending in files {
            let id = UUID()
            let place = Self.folder.appendingPathComponent(id.uuidString, isDirectory: true)
            try manager.createDirectory(at: place, withIntermediateDirectories: true)
            let target = place.appendingPathComponent(pending.name)
            try manager.moveItem(at: pending.file, to: target)
            let size = (try? manager.attributesOfItem(atPath: target.path)[.size] as? NSNumber)?.uint64Value ?? 0
            added.append(Item(id: id, server: server, dir: dir, name: pending.name, size: size, created: Date(), taken: taken))
        }
        items.append(contentsOf: added)
        save()
        sendAll()
    }

    /// Sends what waits, one at a time, oldest first. A call while sending runs again after.
    func sendAll() {
        guard !items.isEmpty else { return }
        if running {
            again = true
            return
        }
        running = true
        Task {
            repeat {
                again = false
                for item in items where items.contains(where: { $0.id == item.id }) {
                    await send(item)
                }
            } while again
            sending = nil
            running = false
        }
    }

    /// Deletes a scan that has not reached the server.
    func discard(_ item: Item) {
        guard sending != item.id else { return }
        forget(item)
    }

    private func send(_ item: Item) async {
        let url = file(item)
        guard FileManager.default.fileExists(atPath: url.path) else {
            forget(item)
            return
        }
        guard hub.servers.contains(where: { $0.id == item.server }) else {
            note(item, error: "The server it was going to was removed from this app. Share the scan to keep it.")
            return
        }
        sending = item.id
        sent = 0
        // Finishes the upload when the app goes to the background meanwhile.
        let background = UIApplication.shared.beginBackgroundTask(withName: "Send scan")
        defer { if background != .invalid { UIApplication.shared.endBackgroundTask(background) } }
        let fd = open(url.path, O_RDONLY)
        guard fd >= 0 else {
            note(item, error: "The scan could not be read here.")
            return
        }
        let tracker = Tracker { [weak self] done in Task { @MainActor in self?.sent = done } }
        let (dir, name, size, taken) = (item.dir, item.name, item.size, Int64(item.taken.timeIntervalSince1970 * 1000))
        do {
            // The call takes the descriptor over and closes it; it returns once the server says
            // it holds all of the file.
            _ = try await hub.call(item.server) { try $0.sendConfirmed(dir: dir, name: name, fd: fd, size: size, mtimeMs: taken, transfer: tracker) }
            forget(item)
            arrived = name
            hub.changed()
        } catch {
            note(item, error: outboxMessage(error))
        }
    }

    /// Why a scan did not go, in words: the network's own errors name addresses and codes.
    private func outboxMessage(_ error: Error) -> String {
        let text = userMessage(error)
        let lower = text.lowercased()
        let unreachable = ["connection", "connect error", "dns", "timed out", "timeout", "os error", "network", "unreachable", "broken pipe", "reset by peer"]
        if unreachable.contains(where: lower.contains) && !lower.hasPrefix("the server has only") {
            return "Could not reach the server; it is sent as soon as it can be reached"
        }
        return text
    }

    private func note(_ item: Item, error: String) {
        guard let index = items.firstIndex(where: { $0.id == item.id }) else { return }
        items[index].attempts += 1
        items[index].lastTry = Date()
        items[index].lastError = error
        save()
    }

    private func forget(_ item: Item) {
        try? FileManager.default.removeItem(at: file(item).deletingLastPathComponent())
        items.removeAll { $0.id == item.id }
        save()
    }

    private func load() {
        guard let data = try? Data(contentsOf: Self.manifest), let saved = try? JSONDecoder().decode([Item].self, from: data) else { return }
        // A scan whose file is gone (deleted by hand in Files) is not waiting any more.
        items = saved.filter { FileManager.default.fileExists(atPath: file($0).path) }
    }

    private func save() {
        try? FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        guard let data = try? JSONEncoder().encode(items) else { return }
        try? data.write(to: Self.manifest, options: .atomic)
    }
}

extension View {
    /// A bar while scans wait to reach the server: what is being sent, or how many wait and why,
    /// with the list to send again, share or delete them.
    func scanOutbox(_ outbox: ScanOutbox) -> some View {
        modifier(ScanOutboxBar(outbox: outbox))
    }
}

private struct ScanOutboxBar: ViewModifier {
    @ObservedObject var outbox: ScanOutbox
    @State private var showing = false

    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .bottom) {
                if !outbox.items.isEmpty {
                    Button { showing = true } label: {
                        HStack(spacing: 10) {
                            Image(systemName: outbox.sending == nil ? "tray.and.arrow.up" : "arrow.up.circle")
                            VStack(alignment: .leading, spacing: 3) {
                                Text(title).font(.footnote.weight(.semibold)).lineLimit(1)
                                if let sending = current {
                                    ProgressView(value: sending.size > 0 ? min(Double(outbox.sent) / Double(sending.size), 1) : 0)
                                } else if let error = outbox.items.first?.lastError {
                                    Text(error).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                }
                            }
                            Spacer()
                            Image(systemName: "chevron.up").font(.caption).foregroundStyle(.secondary)
                        }
                        .padding(.horizontal).padding(.vertical, 10)
                        .frame(maxWidth: .infinity)
                        .background(.bar)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("scan-outbox")
                }
            }
            .sheet(isPresented: $showing) { ScanOutboxList(outbox: outbox) }
    }

    private var current: ScanOutbox.Item? { outbox.items.first { $0.id == outbox.sending } }

    private var title: String {
        let count = outbox.items.count
        if let current { return count > 1 ? "Sending “\(current.name)” (\(count) scans waiting)" : "Sending “\(current.name)”" }
        return count == 1 ? "1 scan waiting to be sent" : "\(count) scans waiting to be sent"
    }
}

private struct ScanOutboxList: View {
    @ObservedObject var outbox: ScanOutbox
    @Environment(\.dismiss) private var dismiss
    @State private var deleting: ScanOutbox.Item?

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(outbox.items) { item in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(item.name).font(.body.weight(.medium))
                            Text("To \(outbox.serverName(item)) · \(item.dir.isEmpty ? "the top folder" : item.dir) · \(bytes(item.size))")
                                .font(.caption).foregroundStyle(.secondary)
                            if outbox.sending == item.id {
                                Text("Sending…").font(.caption).foregroundStyle(.secondary)
                            } else if let error = item.lastError {
                                Text("Not sent yet: \(error)").font(.caption).foregroundStyle(.red)
                            } else {
                                Text("Waiting").font(.caption).foregroundStyle(.secondary)
                            }
                            HStack(spacing: 16) {
                                ShareLink(item: outbox.file(item)) { Label("Share", systemImage: "square.and.arrow.up") }
                                Button(role: .destructive) { deleting = item } label: { Label("Delete", systemImage: "trash") }
                                    .disabled(outbox.sending == item.id)
                            }
                            .font(.caption)
                            .buttonStyle(.borderless)
                            .padding(.top, 2)
                        }
                        .padding(.vertical, 2)
                    }
                } footer: {
                    Text("Scans stay on this phone until the server confirms it has all of each file. They are sent again by themselves when the network or the app comes back. Share one to keep it somewhere else meanwhile.")
                }
            }
            .navigationTitle("Waiting to be sent")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Send now") { outbox.sendAll() }.disabled(outbox.sending != nil)
                }
            }
            .confirmationDialog("Delete “\(deleting?.name ?? "")”?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
                Button("Delete the scan", role: .destructive) {
                    if let item = deleting { outbox.discard(item) }
                    deleting = nil
                }
            } message: {
                Text("It has not reached the server, so it will be gone for good.")
            }
            .onChange(of: outbox.items.isEmpty) { if outbox.items.isEmpty { dismiss() } }
        }
    }
}
