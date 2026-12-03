import SwiftUI

/// The servers signed in from this device.
struct ServersView: View {
    @EnvironmentObject private var hub: Hub
    @EnvironmentObject private var backup: PhotoBackup
    @State private var signingIn: SignInTarget?
    @State private var removing: SavedServer?
    @State private var choosingLook = false

    var body: some View {
        List {
            if hub.servers.isEmpty {
                VStack(spacing: 12) {
                    Image(systemName: "externaldrive.connected.to.line.below").font(.system(size: 44)).foregroundStyle(.tint)
                    Text("Connect to your OwnNAS").font(.title2.bold())
                    Text("Sign in with the address, username, and password you use in the browser.")
                        .multilineTextAlignment(.center).foregroundStyle(.secondary)
                    Button("Add server") { signingIn = SignInTarget(existing: nil) }.buttonStyle(.borderedProminent)
                }
                .frame(maxWidth: .infinity).padding(.vertical, 40).listRowBackground(Color.clear)
            }
            if !hub.servers.isEmpty {
                Section {
                    Button { hub.path.append(.backup) } label: {
                        HStack(spacing: 14) {
                            Image(systemName: "photo.badge.arrow.down").font(.title2).foregroundStyle(.tint).frame(width: 36)
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Photo backup").font(.headline).foregroundStyle(.primary)
                                Text(backupLine).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                    }
                }
                .themedFormRow()
            }
            ForEach(hub.servers) { server in
                Button {
                    if hub.signedIn(server.id) { hub.path.append(.browse(server: server.id, path: "")) } else { signingIn = SignInTarget(existing: server) }
                } label: {
                    HStack(spacing: 14) {
                        Image(systemName: "externaldrive.fill").font(.title2).foregroundStyle(.tint).frame(width: 36)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(server.name).font(.headline).foregroundStyle(.primary)
                            Text(hub.signedIn(server.id) ? "\(server.username) · \(server.host)" : "Signed out · tap to sign in")
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                }
                .contextMenu {
                    Button("Gallery", systemImage: "photo.on.rectangle") { hub.path.append(.gallery(server: server.id)) }
                    Button("Sign in again", systemImage: "person.badge.key") { signingIn = SignInTarget(existing: server) }
                    Button("Change address", systemImage: "arrow.triangle.swap") { signingIn = SignInTarget(existing: server, moving: true) }
                    Button("Remove", systemImage: "trash", role: .destructive) { removing = server }
                }
                .swipeActions {
                    Button("Remove", role: .destructive) { removing = server }
                }
                .themedFormRow()
            }
        }
        .navigationTitle("OwnNAS")
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button("Appearance", systemImage: "paintpalette") { choosingLook = true }
            }
            ToolbarItem(placement: .primaryAction) {
                Button("Add server", systemImage: "plus") { signingIn = SignInTarget(existing: nil) }
            }
        }
        .sheet(isPresented: $choosingLook) { AppearanceView() }
        .sheet(item: $signingIn) { target in
            NavigationStack { SignInView(existing: target.existing, moving: target.moving) }
        }
        .confirmationDialog("Remove \(removing?.name ?? "")?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible) {
            Button("Remove server", role: .destructive) {
                if let removing {
                    backup.forgetServer(removing.id)
                    hub.remove(removing.id)
                }
                removing = nil
            }
        } message: {
            Text("This device signs out. Nothing on the server changes.")
        }
    }
}

extension ServersView {
    /// What the backup is doing, in a line.
    private var backupLine: String {
        let state = backup.state
        guard let id = backup.settings.serverId, let server = hub.server(id) else { return "Off" }
        if state.running { return "Backing up \(state.done) of \(state.total)…" }
        if backup.settings.paused { return "Paused" }
        return "To \(server.name) · \(state.lastResult ?? "on")"
    }
}

struct SignInTarget: Identifiable {
    let id = UUID()
    let existing: SavedServer?
    var moving = false
}
