import SwiftUI

struct HomeView: View {
    @ObservedObject private var engine = Engine.shared
    @StateObject private var store = ServerStore()
    @AppStorage("offlineName") private var offlineName = ""
    @AppStorage("playOffline") private var playOffline = true

    @State private var showingAdd = false
    @State private var editing: Server?
    @State private var activeServer: Server?
    @State private var inChat = false
    @State private var problem: String?
    @State private var menuOpen = false
    @State private var creatingWorld = false
    @State private var page: MenuPage?

    private var offlineNameValid: Bool {
        let n = offlineName
        return (3...16).contains(n.count) && n.allSatisfy { $0.isLetter || $0.isNumber || $0 == "_" } && n.allSatisfy(\.isASCII)
    }

    private var usingOffline: Bool { playOffline || engine.playerName == nil }

    var body: some View {
        List {
            accountSection
            singleplayerSection
            serversSection
            Section {
                EmptyView()
            } footer: {
                Text("OxideMC · Minecraft: Java Edition \(engine.gameVersion)\nNot an official Minecraft product. Not approved by or associated with Mojang or Microsoft.")
                    .font(.footnote)
            }
        }
        .navigationTitle("OxideMC")
        .toolbar {
            ToolbarItem(placement: .navigationBarLeading) {
                Button {
                    withAnimation(.easeOut(duration: 0.2)) { menuOpen = true }
                } label: {
                    Label("Menu", systemImage: "line.3.horizontal")
                }
            }
            ToolbarItem(placement: .primaryAction) {
                Button {
                    showingAdd = true
                } label: {
                    Label("Add server", systemImage: "plus")
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { BottomAdBar() }
        .overlay { SideMenu(open: $menuOpen) { page = $0 } }
        .sheet(item: $page) { MenuPageSheet(page: $0) }
        .sheet(isPresented: $showingAdd) {
            ServerEditor(server: nil) { store.servers.append($0) }
        }
        .sheet(item: $editing) { server in
            ServerEditor(server: server) { updated in
                if let i = store.servers.firstIndex(where: { $0.id == updated.id }) {
                    store.servers[i] = updated
                }
            }
        }
        .sheet(item: $engine.authCode) { code in
            SignInSheet(code: code)
        }
        .fullScreenCover(isPresented: $inChat, onDismiss: { engine.listWorlds() }) {
            if let server = activeServer {
                GameView(server: server)
            }
        }
        .alert("Can't join", isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(problem ?? "")
        }
        .alert("Sign-in problem", isPresented: Binding(get: { engine.authError != nil }, set: { if !$0 { engine.authError = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(engine.authError ?? "")
        }
    }

    /// Where the game's own textures are up to (they download after the
    /// first Microsoft sign-in; until then blocks are plain colours).
    @ViewBuilder private var texturesRow: some View {
        switch engine.assetsState {
        case "downloading", "loading":
            VStack(alignment: .leading, spacing: 4) {
                Text(engine.assetsMessage).font(.subheadline)
                ProgressView(value: Double(engine.assetsProgress))
            }
        case "ready":
            Label("Minecraft textures ready", systemImage: "checkmark.seal.fill")
                .font(.subheadline)
                .foregroundStyle(.green)
        case "error":
            Label(engine.assetsMessage, systemImage: "exclamationmark.triangle.fill")
                .font(.subheadline)
                .foregroundStyle(.orange)
        default:
            if engine.playerName == nil {
                Text("Sign in once to get Minecraft's textures. Until then, blocks are drawn in plain colours.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var accountSection: some View {
        Section("Account") {
            if let name = engine.playerName {
                HStack {
                    Image(systemName: "person.crop.circle.fill").foregroundStyle(.orange)
                    Text(name).bold()
                    Spacer()
                    Button("Sign out", role: .destructive) { engine.signOut() }
                }
                Toggle("Play offline instead", isOn: $playOffline)
            } else {
                Button {
                    engine.signIn()
                } label: {
                    HStack {
                        Label("Sign in with Microsoft", systemImage: "person.badge.key")
                        if engine.signingIn {
                            Spacer()
                            ProgressView()
                        }
                    }
                }
                .disabled(engine.signingIn)
            }
            texturesRow
            if usingOffline {
                TextField("Offline name (3–16 letters, numbers, _)", text: $offlineName)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                Text("Offline names only work on servers with online-mode turned off.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var singleplayerSection: some View {
        Section {
            ForEach(engine.worlds) { world in
                Button {
                    activeServer = Server(name: world.name, address: "Singleplayer")
                    engine.playSingleplayer(name: world.name, seed: nil)
                    inChat = true
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(world.name).font(.headline).foregroundStyle(.primary)
                        Text("Creative · seed \(world.seed)").font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                .swipeActions {
                    Button(role: .destructive) { engine.deleteWorld(world.name) } label: { Label("Delete", systemImage: "trash") }
                }
            }
            Button { creatingWorld = true } label: { Label("New world", systemImage: "plus.square.on.square") }
        } header: {
            Text("Singleplayer")
        } footer: {
            Text("Creative worlds on this device, saved as you build. Survival and mobs come later.")
        }
        .onAppear { engine.listWorlds() }
        .sheet(isPresented: $creatingWorld) {
            NewWorldSheet { name, seed in
                activeServer = Server(name: name, address: "Singleplayer")
                engine.playSingleplayer(name: name, seed: seed)
                inChat = true
            }
        }
    }

    private var serversSection: some View {
        Section("Servers") {
            if store.servers.isEmpty {
                Text("Tap + to add a server.")
                    .foregroundStyle(.secondary)
            }
            ForEach(store.servers) { server in
                Button {
                    join(server)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(server.name).font(.headline).foregroundStyle(.primary)
                        Text(server.address).font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                .swipeActions {
                    Button(role: .destructive) {
                        store.servers.removeAll { $0.id == server.id }
                    } label: {
                        Label("Delete", systemImage: "trash")
                    }
                    Button {
                        editing = server
                    } label: {
                        Label("Edit", systemImage: "pencil")
                    }
                    .tint(.orange)
                }
            }
            .onMove { store.servers.move(fromOffsets: $0, toOffset: $1) }
        }
    }

    private func join(_ server: Server) {
        if usingOffline && !offlineNameValid {
            problem = "Pick an offline name first (3–16 letters, numbers or underscores), or sign in with Microsoft."
            return
        }
        activeServer = server
        engine.connect(to: server, offlineName: usingOffline ? offlineName : nil)
        inChat = true
    }
}

struct NewWorldSheet: View {
    let onCreate: (String, String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var name = "New World"
    @State private var seed = ""

    var body: some View {
        NavigationStack {
            Form {
                TextField("World name", text: $name)
                TextField("Seed (leave empty for random)", text: $seed)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
            }
            .navigationTitle("New world")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create") {
                        dismiss()
                        onCreate(name.trimmingCharacters(in: .whitespaces), seed)
                    }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
    }
}

struct ServerEditor: View {
    let server: Server?
    let onSave: (Server) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var address = ""

    var body: some View {
        NavigationStack {
            Form {
                TextField("Server name", text: $name)
                TextField("Address (e.g. play.example.com)", text: $address)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)
            }
            .navigationTitle(server == nil ? "Add server" : "Edit server")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        var s = server ?? Server(name: "", address: "")
                        s.name = name.isEmpty ? address : name
                        s.address = address.trimmingCharacters(in: .whitespaces)
                        onSave(s)
                        dismiss()
                    }
                    .disabled(address.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .onAppear {
                name = server?.name ?? ""
                address = server?.address ?? ""
            }
        }
    }
}

struct SignInSheet: View {
    let code: AuthCode
    @Environment(\.dismiss) private var dismiss
    @State private var copied = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 24) {
                Text("Go to the Microsoft page and enter this code:")
                    .multilineTextAlignment(.center)
                Text(code.code)
                    .font(.system(size: 40, weight: .bold, design: .monospaced))
                    .textSelection(.enabled)
                Button(copied ? "Copied!" : "Copy code") {
                    UIPasteboard.general.string = code.code
                    copied = true
                }
                .buttonStyle(.bordered)
                if let url = URL(string: code.url) {
                    Link("Open \(url.host ?? "microsoft.com/link")", destination: url)
                        .buttonStyle(.borderedProminent)
                        .tint(.orange)
                }
                ProgressView("Waiting for you to sign in…")
                Spacer()
            }
            .padding(.top, 32)
            .padding(.horizontal)
            .navigationTitle("Sign in")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
    }
}
