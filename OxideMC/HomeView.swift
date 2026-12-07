import SwiftUI
import UniformTypeIdentifiers

/// The launcher's tabs.
enum LauncherTab: Hashable { case play, servers, friends, account }

struct HomeView: View {
    @ObservedObject private var engine = Engine.shared
    @StateObject private var store = ServerStore()
    @AppStorage("offlineName") private var offlineName = ""
    @AppStorage("playOffline") private var playOffline = true

    @State private var tab: LauncherTab = .play
    @State private var showingAdd = false
    @State private var editing: Server?
    @State private var activeServer: Server?
    @State private var inChat = false
    @State private var problem: String?
    @State private var settingsOpen = false
    @State private var creatingWorld = false
    @State private var importingWorld = false
    @State private var pickingSkin = false
    @State private var importError: String?
    @State private var sharing: SharedFile?

    private var offlineNameValid: Bool {
        let n = offlineName
        return (3...16).contains(n.count) && n.allSatisfy { $0.isLetter || $0.isNumber || $0 == "_" } && n.allSatisfy(\.isASCII)
    }

    private var usingOffline: Bool { playOffline || engine.playerName == nil }

    private var onlineFriends: Int { engine.friends.filter(\.online).count + engine.oxideFriends.filter(\.online).count }

    var body: some View {
        TabView(selection: $tab) {
            NavigationStack { playTab }
                .tabItem { Label("Play", systemImage: "play.fill") }
                .tag(LauncherTab.play)
            NavigationStack { serversTab }
                .tabItem { Label("Servers", systemImage: "server.rack") }
                .tag(LauncherTab.servers)
            NavigationStack { FriendsPage().modifier(LauncherPage(title: "Friends", settingsOpen: $settingsOpen)) }
                .tabItem { Label("Friends", systemImage: "person.2.fill") }
                .badge(onlineFriends)
                .tag(LauncherTab.friends)
            NavigationStack { accountTab }
                .tabItem { Label("Account", systemImage: "person.crop.circle.fill") }
                .tag(LauncherTab.account)
        }
        .sheet(isPresented: $settingsOpen) { SettingsSheet() }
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
        .sheet(item: $sharing) { file in
            ShareSheet(items: [file.url])
        }
        .sheet(isPresented: $creatingWorld) {
            NewWorldSheet { name, seed, survival in
                activeServer = Server(name: name, address: "Singleplayer")
                engine.playSingleplayer(name: name, seed: seed, survival: survival)
                startGame()
            }
        }
        .sheet(isPresented: $pickingSkin) { SkinSheet() }
        .fileImporter(isPresented: $importingWorld, allowedContentTypes: [.folder, .item]) { result in
            if case .success(let url) = result {
                importError = engine.importWorld(from: url)
            }
        }
        .fullScreenCover(isPresented: $inChat, onDismiss: { engine.listWorlds() }) {
            if let server = activeServer {
                GameView(server: server)
            }
        }
        .onAppear { engine.listWorlds() }
        .onChange(of: engine.joinRequest) { request in
            guard let request else { return }
            engine.joinRequest = nil
            settingsOpen = false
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
            if problem?.hasPrefix("Pick an offline name") == true {
                Button("Go to Account") { tab = .account }
            }
            Button("OK", role: .cancel) {}
        } message: {
            Text(problem ?? "")
        }
        .alert("Import failed", isPresented: Binding(get: { importError != nil }, set: { if !$0 { importError = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(importError ?? "")
        }
        .alert("Sign-in problem", isPresented: Binding(get: { engine.authError != nil }, set: { if !$0 { engine.authError = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(engine.authError ?? "")
        }
    }

    // MARK: Play

    private var playTab: some View {
        List {
            header
            if engine.assetsState != "ready" { Section { texturesRow } }
            Section {
                ForEach(engine.worlds) { world in
                    Button {
                        activeServer = Server(name: world.name, address: "Singleplayer")
                        engine.playSingleplayer(name: world.name, seed: nil)
                        startGame()
                    } label: {
                        HStack(spacing: 12) {
                            Image(systemName: world.survival ? "heart.fill" : "cube.fill")
                                .foregroundStyle(world.survival ? .red : .orange)
                                .frame(width: 28)
                                .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(world.name).font(.headline).foregroundStyle(.primary)
                                Text(world.seed.isEmpty ? (world.survival ? "Survival" : "Creative") : "\(world.survival ? "Survival" : "Creative") · seed \(world.seed)").font(.subheadline).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Image(systemName: "play.circle.fill").font(.title2).foregroundStyle(.orange).accessibilityHidden(true)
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
                Text(Self.worldsFooter)
            }
            Section {
                EmptyView()
            } footer: {
                Text("CryoxideMC · Minecraft: Java Edition \(engine.gameVersion) · by Frost Studios\nNot an official Minecraft product. Not approved by or associated with Mojang or Microsoft.")
                    .font(.footnote)
            }
        }
        .refreshable { engine.listWorlds() }
        .modifier(LauncherPage(title: "Play", settingsOpen: $settingsOpen))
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
                Button { tab = .account } label: {
                    Text("Sign in once to get Minecraft's textures. Until then, blocks are drawn in plain colours.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    private var header: some View {
        HStack(spacing: 14) {
            Image("Gear").resizable().interpolation(.none).frame(width: 52, height: 52)
            VStack(alignment: .leading, spacing: 2) {
                Text("CryoxideMC").font(.title2.bold())
                Text("Minecraft: Java Edition \(engine.gameVersion)").font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer()
            Button { tab = .account } label: {
                HStack(spacing: 8) {
                    Text(engine.playerName ?? (offlineNameValid ? offlineName : "Sign in"))
                        .font(.subheadline.bold())
                        .foregroundStyle(.primary)
                    Group {
                        if let head = engine.head {
                            Image(uiImage: head).interpolation(.none).resizable()
                        } else {
                            Image(systemName: "person.crop.square.fill").resizable().foregroundStyle(.orange)
                        }
                    }
                    .frame(width: 32, height: 32)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                }
            }
            .buttonStyle(.borderless)
            .accessibilityLabel("Account")
        }
        .listRowBackground(Color.clear)
        .padding(.vertical, 4)
    }

    #if HORIZON_ENGINE
    private static let worldsFooter = "Java Edition worlds, saved as you play, in the Files app (game › saves) and your device backups. Import a world folder from your PC, or swipe right on a world to save a copy."
    #else
    private static let worldsFooter = "Worlds on this device, saved as you play. They're in the Files app (On My iPhone › CryoxideMC › Worlds) and in your device backups. Swipe right on a world to save a copy anywhere."
    #endif

    /// Shows the game. In the new-engine build the game is already behind the launcher,
    /// which hides itself when the world or server opens.
    private func startGame() {
        #if !HORIZON_ENGINE
        inChat = true
        #endif
    }

    private func shareWorld(_ name: String) {
        if let url = engine.exportWorld(name) {
            sharing = SharedFile(url: url)
        }
    }

    // MARK: Servers

    private var serversTab: some View {
        List {
            Section {
                if store.servers.isEmpty {
                    Button { showingAdd = true } label: { Label("Add a server", systemImage: "plus.circle.fill") }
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
                    .contextMenu {
                        Button { editing = server } label: { Label("Edit", systemImage: "pencil") }
                        Button(role: .destructive) { store.servers.removeAll { $0.id == server.id } } label: { Label("Delete", systemImage: "trash") }
                    }
                }
                .onMove { store.servers.move(fromOffsets: $0, toOffset: $1) }
            } footer: {
                if usingOffline {
                    Text(offlineNameValid
                         ? "Joining as \(offlineName) (offline). Offline names only work on servers with online-mode turned off. Sign in on the Account tab for other servers."
                         : "Pick an offline name or sign in with Microsoft on the Account tab before joining.")
                } else if let name = engine.playerName {
                    Text("Joining as \(name). Java Edition servers running Minecraft \(engine.gameVersion).")
                }
            }
        }
        .refreshable { store.servers.forEach { engine.ping($0) } }
        .modifier(LauncherPage(title: "Servers", settingsOpen: $settingsOpen))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { showingAdd = true } label: { Label("Add server", systemImage: "plus") }
            }
        }
    }

    private func join(_ server: Server) {
        if usingOffline && !offlineNameValid {
            problem = "Pick an offline name first (3–16 letters, numbers or underscores), or sign in with Microsoft."
            return
        }
        activeServer = server
        engine.connect(to: server, offlineName: usingOffline ? offlineName : nil)
        startGame()
    }

    // MARK: Account

    private var accountTab: some View {
        List {
            Section {
                if let name = engine.playerName {
                    HStack(spacing: 14) {
                        Group {
                            if let head = engine.head {
                                Image(uiImage: head).interpolation(.none).resizable()
                            } else {
                                Image(systemName: "person.crop.square.fill").resizable().foregroundStyle(.orange)
                            }
                        }
                        .frame(width: 56, height: 56)
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                        .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(name).font(.title3.bold())
                            Text("Microsoft account").font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Sign out", role: .destructive) { engine.signOut() }
                            .buttonStyle(.bordered)
                    }
                    .padding(.vertical, 4)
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
            } header: {
                Text("Microsoft account")
            } footer: {
                if engine.playerName == nil {
                    Text("Use the Microsoft account that owns Minecraft: Java Edition. You sign in on Microsoft's own page.")
                }
            }

            if engine.playerName != nil {
                Section {
                    Button { pickingSkin = true } label: { Label("Change skin", systemImage: "tshirt.fill") }
                } header: {
                    Text("Skin")
                } footer: {
                    Text("Your skin changes everywhere you play Java Edition.")
                }
            }

            Section {
                if engine.playerName != nil {
                    Toggle("Play offline instead", isOn: $playOffline)
                }
                if usingOffline {
                    TextField("Offline name (3–16 letters, numbers, _)", text: $offlineName)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    if !offlineName.isEmpty && !offlineNameValid {
                        Text("Use 3–16 letters, numbers or underscores.").font(.caption).foregroundStyle(.red)
                    }
                }
            } header: {
                Text("Offline")
            } footer: {
                Text("Offline names only work on servers with online-mode turned off. Singleplayer works either way.")
            }
        }
        .modifier(LauncherPage(title: "Account", settingsOpen: $settingsOpen))
    }
}

/// Every launcher tab: its title, the gear button for settings, and the ad bar.
struct LauncherPage: ViewModifier {
    let title: String
    @Binding var settingsOpen: Bool

    func body(content: Content) -> some View {
        content
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .navigationBarLeading) {
                    Button { settingsOpen = true } label: { Label("Settings", systemImage: "gearshape.fill") }
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { BottomAdBar() }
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
