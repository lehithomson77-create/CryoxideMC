import SwiftUI
import UniformTypeIdentifiers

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
    @State private var importingWorld = false
    @State private var pickingSkin = false
    @State private var importError: String?
    @State private var sharing: SharedFile?
    @State private var page: MenuPage?

    private var offlineNameValid: Bool {
        let n = offlineName
        return (3...16).contains(n.count) && n.allSatisfy { $0.isLetter || $0.isNumber || $0 == "_" } && n.allSatisfy(\.isASCII)
    }

    private var usingOffline: Bool { playOffline || engine.playerName == nil }

    var body: some View {
        List {
            header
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
        .refreshable {
            store.servers.forEach { engine.ping($0) }
            engine.listWorlds()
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
        .onChange(of: engine.joinRequest) { request in
            guard let request else { return }
            engine.joinRequest = nil
            page = nil
            join(request)
        }
        .alert("Invite", isPresented: Binding(get: { engine.pendingInvite != nil && !inChat }, set: { if !$0 { engine.pendingInvite = nil } })) {
            if let inv = engine.pendingInvite {
                Button("Join") { engine.joinFriend(name: inv.name, server: inv.server, invite: inv.id) }
                Button("Not now", role: .cancel) { engine.pendingInvite = nil }
            }
        } message: {
            Text(engine.pendingInvite.map { "\($0.name) invited you to play on \($0.server)." } ?? "")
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

    private var header: some View {
        HStack(spacing: 14) {
            Image("Gear").resizable().interpolation(.none).frame(width: 52, height: 52)
            VStack(alignment: .leading, spacing: 2) {
                Text("OxideMC").font(.title2.bold())
                Text("Minecraft: Java Edition \(engine.gameVersion)").font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer()
            if !engine.friends.isEmpty {
                let online = engine.friends.filter(\.online).count
                Button { page = .friends } label: {
                    Label("\(online)", systemImage: "person.2.fill")
                        .font(.subheadline.bold())
                        .foregroundStyle(online > 0 ? .green : .secondary)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("\(online) friends online")
            }
        }
        .listRowBackground(Color.clear)
        .padding(.vertical, 4)
    }

    private var accountSection: some View {
        Section("Account") {
            if let name = engine.playerName {
                HStack(spacing: 12) {
                    Group {
                        if let head = engine.head {
                            Image(uiImage: head).interpolation(.none).resizable()
                        } else {
                            Image(systemName: "person.crop.square.fill").resizable().foregroundStyle(.orange)
                        }
                    }
                    .frame(width: 44, height: 44)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(name).font(.headline)
                        Text("Microsoft account").font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Sign out", role: .destructive) { engine.signOut() }
                        .buttonStyle(.borderless)
                }
                Button { pickingSkin = true } label: { Label("Change skin", systemImage: "tshirt") }
                    .sheet(isPresented: $pickingSkin) { SkinSheet() }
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
                        Text("\(world.survival ? "Survival" : "Creative") · seed \(world.seed)").font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                .swipeActions {
                    Button(role: .destructive) { engine.deleteWorld(world.name) } label: { Label("Delete", systemImage: "trash") }
                }
                .swipeActions(edge: .leading) {
                    Button { shareWorld(world.name) } label: { Label("Back up", systemImage: "square.and.arrow.up") }.tint(.blue)
                }
                .contextMenu {
                    Button { shareWorld(world.name) } label: { Label("Back up or share", systemImage: "square.and.arrow.up") }
                    Button(role: .destructive) { engine.deleteWorld(world.name) } label: { Label("Delete", systemImage: "trash") }
                }
            }
            Button { creatingWorld = true } label: { Label("New world", systemImage: "plus.square.on.square") }
            Button { importingWorld = true } label: { Label("Import a world", systemImage: "square.and.arrow.down") }
        } header: {
            Text("Singleplayer")
        } footer: {
            Text("Worlds on this device, saved as you play. They're in the Files app (On My iPhone › OxideMC › Worlds) and in your device backups. Swipe right on a world to save a copy anywhere.")
        }
        .fileImporter(isPresented: $importingWorld, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result {
                importError = engine.importWorld(from: url)
            }
        }
        .alert("Import failed", isPresented: Binding(get: { importError != nil }, set: { if !$0 { importError = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(importError ?? "")
        }
        .sheet(item: $sharing) { file in
            ShareSheet(items: [file.url])
        }
        .onAppear { engine.listWorlds() }
        .sheet(isPresented: $creatingWorld) {
            NewWorldSheet { name, seed, survival in
                activeServer = Server(name: name, address: "Singleplayer")
                engine.playSingleplayer(name: name, seed: seed, survival: survival)
                inChat = true
            }
        }
    }

    private func shareWorld(_ name: String) {
        if let url = engine.exportWorld(name) {
            sharing = SharedFile(url: url)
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
                    ServerRow(server: server, status: engine.serverStatus[server.address])
                }
                .onAppear { if engine.serverStatus[server.address] == nil { engine.ping(server) } }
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

/// A server in the list: its icon, message, players and ping.
struct ServerRow: View {
    let server: Server
    let status: ServerStatus?

    var body: some View {
        HStack(spacing: 12) {
            Group {
                if let icon = status?.icon {
                    Image(uiImage: icon).interpolation(.none).resizable()
                } else {
                    Image("Gear").resizable().interpolation(.none).opacity(0.5)
                }
            }
            .frame(width: 48, height: 48)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(server.name).font(.headline).foregroundStyle(.primary).lineLimit(1)
                    Spacer()
                    if let st = status, st.online {
                        Text("\(st.players)/\(st.maxPlayers)").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        PingBars(ping: st.ping)
                    }
                }
                if let st = status {
                    if st.online {
                        Text(st.motd.isEmpty ? server.address : st.motd)
                            .font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                    } else {
                        Label(st.error ?? "Offline", systemImage: "wifi.slash")
                            .font(.subheadline).foregroundStyle(.red)
                    }
                } else {
                    Text(server.address).font(.subheadline).foregroundStyle(.secondary)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }
}

struct NewWorldSheet: View {
    let onCreate: (String, String, Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var name = "New World"
    @State private var seed = ""
    @State private var survival = true

    var body: some View {
        NavigationStack {
            Form {
                TextField("World name", text: $name)
                Picker("Game mode", selection: $survival) {
                    Text("Survival").tag(true)
                    Text("Creative").tag(false)
                }
                .pickerStyle(.segmented)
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
                        onCreate(name.trimmingCharacters(in: .whitespaces), seed, survival)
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


/// A file to share, for the share sheet.
struct SharedFile: Identifiable {
    let url: URL
    var id: String { url.path }
}

/// The system share sheet (AirDrop, Files, iCloud Drive…).
struct ShareSheet: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}


/// Picking a new skin: a 64×64 PNG, classic or slim arms.
struct SkinSheet: View {
    @ObservedObject private var engine = Engine.shared
    @Environment(\.dismiss) private var dismiss
    @State private var picking = false
    @State private var png: Data?
    @State private var preview: UIImage?
    @State private var slim = false
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack {
                        Spacer()
                        Group {
                            if let preview {
                                Image(uiImage: preview).interpolation(.none).resizable().scaledToFit()
                            } else {
                                Image(systemName: "photo").resizable().scaledToFit().foregroundStyle(.secondary).padding(30)
                            }
                        }
                        .frame(width: 160, height: 160)
                        .background(Color(white: 0.9))
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                        .accessibilityLabel(preview == nil ? "No picture chosen" : "Chosen skin picture")
                        Spacer()
                    }
                    Button { picking = true } label: { Label(png == nil ? "Choose a skin picture" : "Choose another", systemImage: "folder") }
                    Picker("Arms", selection: $slim) {
                        Text("Classic (4 pixels)").tag(false)
                        Text("Slim (3 pixels)").tag(true)
                    }
                } footer: {
                    Text("A Minecraft skin is a 64×64 PNG. Save one from a skin site to Files, then choose it here. It changes your skin everywhere you play Java Edition.")
                }
                if let problem {
                    Section { Text(problem).foregroundStyle(.red) }
                }
                if let result = engine.skinResult {
                    Section { Label(result.message, systemImage: result.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill").foregroundStyle(result.ok ? .green : .red) }
                }
                Section {
                    Button {
                        if let png { engine.uploadSkin(png, slim: slim) }
                    } label: {
                        HStack { Text("Use this skin"); if engine.skinBusy { Spacer(); ProgressView() } }
                    }
                    .disabled(png == nil || engine.skinBusy)
                    Button("Back to the default skin", role: .destructive) { engine.resetSkin() }
                        .disabled(engine.skinBusy)
                }
            }
            .navigationTitle("Skin")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.png]) { result in
                guard case .success(let url) = result else { return }
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                guard let data = try? Data(contentsOf: url), let image = UIImage(data: data) else {
                    problem = "That picture couldn't be opened."
                    return
                }
                let w = Int(image.size.width * image.scale), h = Int(image.size.height * image.scale)
                guard w == 64, h == 64 || h == 32 else {
                    problem = "Skins are 64×64 pixels. That picture is \(w)×\(h)."
                    return
                }
                problem = nil
                png = data
                preview = image
            }
            .onAppear { engine.skinResult = nil }
        }
    }
}
