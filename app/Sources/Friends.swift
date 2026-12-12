// CryoxideMC Friends tab: connects to the optional CryoxideMC friends-service
// Cloudflare Worker (friends-service/src/worker.js).
import SwiftUI
import UIKit

// MARK: Models

struct FriendEntry: Codable, Identifiable, Equatable {
    let uuid: String
    let name: String
    let online: Bool
    let status: String
    let server: String?
    var id: String { uuid }
}

struct FriendRequestEntry: Codable, Identifiable, Equatable {
    let uuid: String
    let name: String
    var id: String { uuid }
}

struct ServerInviteEntry: Codable, Identifiable, Equatable {
    let id: String
    let from: String
    let name: String
    let server: String
}

private struct FriendsStateResponse: Codable {
    let friends: [FriendEntry]?
    let requests: [FriendRequestEntry]?
    let invites: [ServerInviteEntry]?
    let message: String?
    let error: String?
}

private struct FriendsLoginResponse: Codable {
    let session: String?
    let error: String?
}

// MARK: Service Client

@MainActor
final class FriendsModel: ObservableObject {
    static let shared = FriendsModel()

    private static let urlDefaultsKey = "cryoxide.friendsServiceURL"

    @Published var serviceURLString: String {
        didSet {
            UserDefaults.standard.set(serviceURLString.trimmingCharacters(in: .whitespacesAndNewlines),
                                      forKey: Self.urlDefaultsKey)
            sessionToken = nil
        }
    }
    @Published var friends: [FriendEntry] = []
    @Published var requests: [FriendRequestEntry] = []
    @Published var invites: [ServerInviteEntry] = []
    @Published var loading = false
    @Published var errorMessage: String?
    @Published var noticeMessage: String?

    private var sessionToken: String?

    init() {
        let saved = UserDefaults.standard.string(forKey: Self.urlDefaultsKey) ?? ""
        serviceURLString = saved.isEmpty ? Config.friendsServiceURL : saved
    }

    var configuredURL: URL? {
        var trimmed = serviceURLString.trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard !trimmed.isEmpty else { return nil }
        if !trimmed.contains("://") {
            trimmed = "https://" + trimmed
        }
        guard let url = URL(string: trimmed),
              let scheme = url.scheme?.lowercased(),
              (scheme == "https" || scheme == "http"),
              let host = url.host, !host.isEmpty else {
            return nil
        }
        return url
    }

    func clearSession() {
        sessionToken = nil
        friends = []
        requests = []
        invites = []
        errorMessage = nil
        noticeMessage = nil
    }

    func refresh() async {
        guard configuredURL != nil else { return }
        guard Account.shared.name != nil else { return }
        loading = true
        errorMessage = nil
        defer { loading = false }
        do {
            try await ensureSession()
            let response = try await call("/presence", body: [
                "status": "menu",
                "share": false,
            ])
            apply(response)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func sendRequest(playerName: String) async {
        let clean = playerName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return }
        errorMessage = nil
        noticeMessage = nil
        do {
            try await ensureSession()
            let response = try await call("/friends/request", body: ["name": clean])
            apply(response)
            if let msg = response.message { noticeMessage = msg }
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func respond(to uuid: String, accept: Bool) async {
        errorMessage = nil
        do {
            try await ensureSession()
            let path = accept ? "/friends/accept" : "/friends/decline"
            let response = try await call(path, body: ["uuid": uuid])
            apply(response)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func removeFriend(uuid: String) async {
        errorMessage = nil
        do {
            try await ensureSession()
            let response = try await call("/friends/remove", body: ["uuid": uuid])
            apply(response)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func dismissInvite(id: String) async {
        errorMessage = nil
        do {
            try await ensureSession()
            let response = try await call("/invites/clear", body: ["id": id])
            apply(response)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func apply(_ response: FriendsStateResponse) {
        if let f = response.friends { friends = f }
        if let r = response.requests { requests = r }
        if let i = response.invites { invites = i }
    }

    private func ensureSession() async throws {
        if sessionToken != nil { return }
        guard let base = configuredURL else {
            throw SetupError("Set your Friends service URL first.")
        }
        guard let mcToken = Account.shared.minecraftToken, !mcToken.isEmpty else {
            throw SetupError("Sign in with Microsoft first to use Friends.")
        }
        var req = URLRequest(url: base.appendingPathComponent("login"))
        req.httpMethod = "POST"
        req.setValue("Bearer \(mcToken)", forHTTPHeaderField: "Authorization")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = Data("{}".utf8)
        let (data, response) = try await URLSession.shared.data(for: req)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        let decoded = try? JSONDecoder().decode(FriendsLoginResponse.self, from: data)
        guard status == 200, let session = decoded?.session, !session.isEmpty else {
            throw SetupError(decoded?.error ?? "Couldn't sign in to the friends service (HTTP \(status)).")
        }
        sessionToken = session
    }

    private func call(_ path: String, body: [String: Any]) async throws -> FriendsStateResponse {
        guard let base = configuredURL else {
            throw SetupError("Set your Friends service URL first.")
        }
        guard let session = sessionToken else {
            throw SetupError("Not connected to the friends service.")
        }
        let cleanPath = path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        var req = URLRequest(url: base.appendingPathComponent(cleanPath))
        req.httpMethod = "POST"
        req.setValue("Bearer \(session)", forHTTPHeaderField: "Authorization")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: body)
        let (data, response) = try await URLSession.shared.data(for: req)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 401 {
            sessionToken = nil
            throw SetupError("Friends session expired. Pull to refresh to reconnect.")
        }
        let decoded = try? JSONDecoder().decode(FriendsStateResponse.self, from: data)
        if status != 200 {
            throw SetupError(decoded?.error ?? "Friends service error (HTTP \(status)).")
        }
        return decoded ?? FriendsStateResponse(friends: nil, requests: nil, invites: nil, message: nil, error: nil)
    }
}

// MARK: Friends Tab UI

struct FriendsTab: View {
    @ObservedObject private var account = AccountModel.shared
    @ObservedObject private var model = FriendsModel.shared
    @State private var addName = ""
    @State private var urlDraft = ""
    @State private var editingServer = false
    @State private var copiedServer: String?
    @Environment(\.openLauncherSection) private var openSection

    private var headerSubtitle: String {
        guard model.configuredURL != nil, account.name != nil else { return "Play together on Java servers" }
        let online = model.friends.filter(\.online).count
        return model.friends.isEmpty ? "Play together on Java servers" : "\(online) of \(model.friends.count) online"
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .bottom) {
                PageHeader(title: "Friends", subtitle: headerSubtitle)
                if model.loading {
                    ProgressView().padding(.bottom, 4)
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 14)
            .padding(.bottom, 2)
            list
        }
    }

    private var list: some View {
        List {
            if model.configuredURL == nil || editingServer {
                serverSetupSection
            } else if account.name == nil {
                Section {
                    HStack(spacing: 14) {
                        IconTile(symbol: "person.crop.circle.badge.exclamationmark", size: 44)
                        Text("Sign in with your Microsoft account on the Account page to see your friends and join their servers.")
                            .foregroundStyle(.secondary)
                            .font(.footnote)
                        Spacer(minLength: 0)
                        Button("Go to Account") { openSection(.account) }
                            .buttonStyle(.bordered)
                            .buttonBorderShape(.capsule)
                            .controlSize(.small)
                    }
                    .padding(.vertical, 4)
                }
            } else {
                addFriendSection

                if let notice = model.noticeMessage {
                    Section {
                        Label(notice, systemImage: "checkmark.circle.fill")
                            .font(.footnote)
                            .foregroundStyle(.green)
                    }
                }
                if let err = model.errorMessage {
                    Section {
                        Label(err, systemImage: "exclamationmark.triangle.fill")
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }

                if !model.invites.isEmpty {
                    Section("Server invites") {
                        ForEach(model.invites) { invite in
                            HStack(spacing: 12) {
                                PlayerAvatarView(identifier: invite.from, size: 36)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(invite.name).font(.body.weight(.semibold))
                                    Text(invite.server).font(.caption.monospaced()).foregroundStyle(.secondary)
                                }
                                Spacer()
                                Button("Copy") {
                                    UIPasteboard.general.string = invite.server
                                    copiedServer = invite.server
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                            }
                            .swipeActions(edge: .trailing) {
                                Button("Dismiss", role: .destructive) {
                                    Task { await model.dismissInvite(id: invite.id) }
                                }
                            }
                        }
                    }
                }

                if !model.requests.isEmpty {
                    Section("Friend requests") {
                        ForEach(model.requests) { req in
                            HStack(spacing: 12) {
                                PlayerAvatarView(identifier: req.uuid, size: 36)
                                Text(req.name).font(.body.weight(.semibold))
                                Spacer()
                                Button {
                                    Task { await model.respond(to: req.uuid, accept: true) }
                                } label: {
                                    Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                                }
                                .buttonStyle(.plain)
                                Button {
                                    Task { await model.respond(to: req.uuid, accept: false) }
                                } label: {
                                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }

                Section {
                    if model.loading && model.friends.isEmpty {
                        HStack {
                            ProgressView()
                            Text("Connecting to friends service…").font(.footnote).foregroundStyle(.secondary)
                        }
                    } else if model.friends.isEmpty {
                        HStack(spacing: 12) {
                            IconTile(symbol: "person.2.fill", color: .secondary, size: 36)
                            Text("No friends yet. Add a friend by their Minecraft username above.")
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 2)
                    } else {
                        ForEach(model.friends) { friend in
                            HStack(spacing: 12) {
                                ZStack(alignment: .bottomTrailing) {
                                    PlayerAvatarView(identifier: friend.uuid, size: 40)
                                    Circle()
                                        .fill(friend.online ? Color.green : Color.secondary.opacity(0.5))
                                        .frame(width: 11, height: 11)
                                        .overlay(Circle().stroke(Color(.systemBackground), lineWidth: 2))
                                }
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(friend.name).font(.body.weight(.semibold))
                                    Text(statusSummary(for: friend))
                                        .font(.caption)
                                        .foregroundStyle(friend.online ? .primary : .secondary)
                                }
                                Spacer()
                                if let server = friend.server, !server.isEmpty {
                                    Button("Copy IP") {
                                        UIPasteboard.general.string = server
                                        copiedServer = server
                                    }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                                }
                            }
                            .swipeActions(edge: .trailing) {
                                Button("Remove", role: .destructive) {
                                    Task { await model.removeFriend(uuid: friend.uuid) }
                                }
                            }
                        }
                    }
                } header: {
                    Text("Friends (\(model.friends.filter(\.online).count) online)")
                }

                Section {
                    Button {
                        urlDraft = model.serviceURLString
                        editingServer = true
                    } label: {
                        Label("Change friends service URL", systemImage: "server.rack")
                            .font(.footnote)
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .animation(.spring(response: 0.45, dampingFraction: 0.85), value: model.friends)
        .animation(.spring(response: 0.45, dampingFraction: 0.85), value: model.requests)
        .animation(.spring(response: 0.45, dampingFraction: 0.85), value: model.invites)
        .refreshable {
            await model.refresh()
        }
        .onAppear {
            urlDraft = model.serviceURLString
            if model.configuredURL != nil && account.name != nil {
                Task { await model.refresh() }
            }
        }
        .onChange(of: account.name) { newName in
            if newName == nil {
                model.clearSession()
            } else if model.configuredURL != nil {
                Task { await model.refresh() }
            }
        }
        .alert("Server address copied", isPresented: Binding(get: { copiedServer != nil }, set: { if !$0 { copiedServer = nil } })) {
            if hasGameFiles {
                Button("Launch CryoxideMC") {
                    copiedServer = nil
                    LauncherOverlay.start()
                }
            }
            Button("OK", role: .cancel) {}
        } message: {
            Text("Copied \(copiedServer ?? "") to your clipboard. Paste it into Multiplayer to join.")
        }
    }

    private var addFriendSection: some View {
        Section {
            HStack {
                TextField("Minecraft username", text: $addName)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                Button("Add") {
                    let target = addName
                    addName = ""
                    Task { await model.sendRequest(playerName: target) }
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(addName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        } header: {
            Text("Add a friend")
        }
    }

    private var serverSetupSection: some View {
        Section {
            TextField("https://cryoxidemc-friends.…workers.dev", text: $urlDraft)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if let err = model.errorMessage {
                Label(err, systemImage: "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(.red)
            }
            HStack {
                Button("Save & Connect") {
                    model.serviceURLString = urlDraft
                    if model.configuredURL == nil {
                        model.errorMessage = "Enter a valid URL (for example, https://cryoxidemc-friends.yourname.workers.dev)."
                    } else {
                        model.errorMessage = nil
                        editingServer = false
                        Task { await model.refresh() }
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(urlDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                if editingServer {
                    Button("Cancel", role: .cancel) {
                        editingServer = false
                    }
                }
            }
        } header: {
            Text("Friends service URL")
        } footer: {
            Text("Deploy the Cloudflare Worker in friends-service/ (via GitHub Actions → Deploy friends service) and paste its workers.dev address here.")
        }
    }

    private func statusSummary(for friend: FriendEntry) -> String {
        guard friend.online else { return "Offline" }
        if let server = friend.server, !server.isEmpty {
            return "Playing on \(server)"
        }
        switch friend.status {
        case "server": return "In multiplayer"
        case "singleplayer": return "In singleplayer"
        default: return "Online in menu"
        }
    }
}
