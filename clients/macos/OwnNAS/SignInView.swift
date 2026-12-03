import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Adds a server, or signs in again to one. A server whose HTTPS certificate is not publicly
/// trusted shows its fingerprint to compare and pin, or takes the `ca.crt` from
/// `ownnas tls generate`.
struct SignInView: View {
    @EnvironmentObject private var hub: MacHub
    let existing: SavedServer?
    /// Moves `existing` to a new address (Change address) instead of signing in to it again.
    var moving = false
    let close: () -> Void

    @State private var address = ""
    @State private var username = ""
    @State private var password = ""
    @State private var caPem: String?
    @State private var pinned: [String] = []
    /// A header for a reverse proxy in front of the server (an access key, a client id).
    @State private var headerName = ""
    @State private var headerValue = ""
    @State private var working = false
    @State private var problem: String?
    @State private var fingerprint: String?
    /// Shown once the server asks for a two-factor code (the account has two-factor sign-in on).
    @State private var askCode = false
    @State private var code = ""
    @FocusState private var codeFocused: Bool

    private var ready: Bool {
        !working && !address.isEmpty && !username.isEmpty && !password.isEmpty && (!askCode || !code.trimmingCharacters(in: .whitespaces).isEmpty)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(moving
                ? "Type the server's new address and sign in there. Its place in Finder and the files downloaded there stay, once the new address is checked to lead to the same server."
                : "Your OwnNAS server's files show in Finder's sidebar. They download when you open them, and changes go back to the server.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Form {
                TextField(moving ? "New address" : "Server address", text: $address, prompt: Text("https://nas.example:8787"))
                    .textContentType(.URL)
                    .disabled(existing != nil && !moving)
                TextField("Username", text: $username).textContentType(.username)
                    .disabled(existing != nil)
                SecureField("Password", text: $password).textContentType(.password)
                    .onSubmit(signIn)
                if askCode {
                    TextField("Two-factor code", text: $code, prompt: Text("123456 or a recovery code"))
                        .textContentType(.oneTimeCode)
                        .focused($codeFocused)
                        .onSubmit(signIn)
                }
                LabeledContent("Certificate") {
                    Button(caPem == nil ? "Trust a private certificate authority…" : "Certificate authority chosen ✓", action: chooseCA)
                }
                LabeledContent("Additional header") {
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            TextField("Header", text: $headerName, prompt: Text("X-Access-Key")).labelsHidden()
                            SecureField("Value", text: $headerValue, prompt: Text("Value")).labelsHidden()
                        }
                        Text("Optional. Sent with every request, for a reverse proxy that asks for its own key or identification.")
                            .font(.caption).foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            if let problem {
                Text(problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("Cancel", action: close).keyboardShortcut(.cancelAction)
                if working { ProgressView().controlSize(.small) }
                Button("Sign in", action: signIn)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!ready)
            }
        }
        .padding(20)
        .frame(width: 440)
        .onAppear {
            guard let existing, address.isEmpty else { return }
            address = existing.address
            username = existing.username
            caPem = existing.caPem
            pinned = existing.pinned
            headerName = existing.headerName ?? ""
            headerValue = existing.headerValue ?? ""
        }
        .alert("Is this your server?", isPresented: Binding(get: { fingerprint != nil }, set: { if !$0 { fingerprint = nil } })) {
            Button("Trust it") {
                if let fingerprint { pinned.append(fingerprint) }
                fingerprint = nil
                signIn()
            }
            Button("Cancel", role: .cancel) { fingerprint = nil }
        } message: {
            Text("Its certificate is not publicly trusted. Compare this fingerprint with the one “ownnas serve” prints:\n\n\(fingerprint ?? "")")
        }
    }

    private func chooseCA() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.x509Certificate, .data, .text]
        panel.message = "Choose the ca.crt from “ownnas tls generate”"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        if let text = try? String(contentsOf: url, encoding: .utf8), text.contains("BEGIN CERTIFICATE") {
            caPem = text
            problem = nil
        } else {
            problem = "That is not a PEM certificate (ca.crt)."
        }
    }

    private func signIn() {
        guard ready else { return }
        do {
            try checkHeader(name: headerName, value: headerValue)
        } catch {
            problem = userMessage(error)
            return
        }
        working = true
        problem = nil
        Task {
            defer { working = false }
            do {
                try await hub.signIn(address: address, username: username, password: password, caPem: caPem, pinned: pinned, header: (headerName, headerValue), code: askCode ? code : nil, moving: moving ? existing : nil)
                close()
            } catch let ClientError.TwoFactor(reason) {
                // The first time, the field appearing says enough; after that, the code was wrong.
                problem = askCode ? reason : "Enter the 6-digit code from your authenticator app, or a recovery code."
                askCode = true
                code = ""
                codeFocused = true
            } catch ClientError.Untrusted {
                let typed = address
                do {
                    fingerprint = try await Task.detached { try serverFingerprint(address: try normalizeAddress(input: typed)) }.value
                } catch {
                    problem = userMessage(error)
                }
            } catch {
                problem = userMessage(error)
            }
        }
    }
}
