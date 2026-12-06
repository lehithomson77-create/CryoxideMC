import SwiftUI

enum MenuPage: String, Identifiable, CaseIterable {
    case friends, settings, controls, mods, about
    var id: String { rawValue }

    var title: String {
        switch self {
        case .friends: return "Friends"
        case .settings: return "Settings"
        case .controls: return "Controls"
        case .mods: return "Mods"
        case .about: return "About"
        }
    }

    var symbol: String {
        switch self {
        case .friends: return "person.2.fill"
        case .settings: return "gearshape.fill"
        case .controls: return "gamecontroller.fill"
        case .mods: return "puzzlepiece.extension.fill"
        case .about: return "info.circle.fill"
        }
    }
}

/// The launcher's side menu (☰, top left).
struct SideMenu: View {
    @Binding var open: Bool
    var choose: (MenuPage) -> Void

    var body: some View {
        ZStack(alignment: .leading) {
            if open {
                Color.black.opacity(0.35)
                    .ignoresSafeArea()
                    .onTapGesture { withAnimation(.easeOut(duration: 0.2)) { open = false } }
                    .transition(.opacity)
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 10) {
                        Image("Gear")
                            .resizable()
                            .interpolation(.none)
                            .frame(width: 36, height: 36)
                        Text("OxideMC").font(.title2.bold())
                    }
                    .padding(.bottom, 16)
                    ForEach(MenuPage.allCases) { page in
                        Button {
                            withAnimation(.easeOut(duration: 0.2)) { open = false }
                            choose(page)
                        } label: {
                            HStack {
                                Label(page.title, systemImage: page.symbol)
                                if page == .mods {
                                    Text("Experimental")
                                        .font(.caption2.bold())
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(Capsule().fill(Color.orange.opacity(0.25)))
                                        .foregroundStyle(.orange)
                                }
                                Spacer()
                            }
                            .font(.body.weight(.medium))
                            .padding(.vertical, 10)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                    Spacer()
                    Text("Frost Studios").font(.footnote).foregroundStyle(.secondary)
                }
                .padding(24)
                .frame(width: 280)
                .frame(maxHeight: .infinity)
                .background(.regularMaterial)
                .transition(.move(edge: .leading))
            }
        }
    }
}

/// Xbox friends: who's online and what they're doing; add by gamertag.
struct FriendsPage: View {
    @ObservedObject private var engine = Engine.shared
    @State private var adding = false
    @State private var gamertag = ""
    @State private var addingOxide = false
    @State private var minecraftName = ""

    var body: some View {
        List {
            if engine.playerName == nil {
                Section {
                    Text("Sign in with Microsoft to see your Xbox friends.").foregroundStyle(.secondary)
                }
            } else {
                if engine.friendsServiceOn { oxideSections }
                if let error = engine.friendsError {
                    Section { Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(.orange) }
                }
                let online = engine.friends.filter(\.online)
                let offline = engine.friends.filter { !$0.online }
                if !online.isEmpty {
                    Section("Online — \(online.count)") { ForEach(online) { row($0) } }
                }
                if !offline.isEmpty {
                    Section("Offline — \(offline.count)") { ForEach(offline) { row($0) } }
                }
                if engine.friends.isEmpty && engine.friendsError == nil && !engine.friendsLoading {
                    Section { Text("No friends yet. Tap + to add someone by their gamertag.").foregroundStyle(.secondary) }
                }
            }
        }
        .overlay { if engine.friendsLoading && engine.friends.isEmpty { ProgressView() } }
        .refreshable {
            engine.refreshFriends()
            if engine.friendsServiceOn { engine.refreshOxideFriends() }
        }
        .onAppear {
            if engine.playerName != nil {
                engine.refreshFriends()
                if engine.friendsServiceOn { engine.refreshOxideFriends() }
            }
        }
        .navigationTitle("Friends")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                if engine.friendsServiceOn {
                    Menu {
                        Button { addingOxide = true } label: { Label("By Minecraft name (OxideMC)", systemImage: "cube") }
                        Button { adding = true } label: { Label("By Xbox gamertag", systemImage: "gamecontroller") }
                    } label: { Label("Add friend", systemImage: "person.badge.plus") }
                    .disabled(engine.playerName == nil)
                } else {
                    Button { adding = true } label: { Label("Add friend", systemImage: "person.badge.plus") }
                        .disabled(engine.playerName == nil)
                }
            }
        }
        .alert("Add an OxideMC friend", isPresented: $addingOxide) {
            TextField("Minecraft name", text: $minecraftName)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Send request") {
                engine.requestFriend(minecraftName)
                minecraftName = ""
            }
            Button("Cancel", role: .cancel) { minecraftName = "" }
        } message: {
            Text("They'll get a friend request next time they open OxideMC.")
        }
        .alert("Friends", isPresented: Binding(get: { engine.oxideFriendsMessage != nil }, set: { if !$0 { engine.oxideFriendsMessage = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(engine.oxideFriendsMessage ?? "")
        }
        .alert("Add a friend", isPresented: $adding) {
            TextField("Gamertag", text: $gamertag)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Add") {
                engine.addFriend(gamertag)
                gamertag = ""
            }
            Button("Cancel", role: .cancel) { gamertag = "" }
        } message: {
            Text("They'll show as a friend once they add you back on Xbox.")
        }
    }

    /// Friends on OxideMC: requests, invites, who's where (and joining them).
    @ViewBuilder private var oxideSections: some View {
        if let error = engine.oxideFriendsError {
            Section { Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(.orange) }
        }
        if !engine.invites.isEmpty {
            Section("Invites") {
                ForEach(engine.invites) { inv in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(inv.name).font(.headline)
                            Text("Invited you to \(inv.server)").font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Join") { engine.joinFriend(name: inv.name, server: inv.server, invite: inv.id) }
                            .buttonStyle(.borderedProminent)
                    }
                    .swipeActions { Button("Dismiss", role: .destructive) { engine.dismissInvite(inv) } }
                }
            }
        }
        if !engine.friendRequests.isEmpty {
            Section("Friend requests") {
                ForEach(engine.friendRequests, id: \.uuid) { req in
                    HStack {
                        Text(req.name).font(.headline)
                        Spacer()
                        Button("Accept") { engine.acceptFriend(req.uuid) }.buttonStyle(.borderedProminent)
                        Button("Decline") { engine.declineFriend(req.uuid) }.buttonStyle(.bordered)
                    }
                }
            }
        }
        Section("OxideMC friends") {
            if engine.oxideFriends.isEmpty {
                Text("No OxideMC friends yet. Tap + to add someone by their Minecraft name.").foregroundStyle(.secondary)
            }
            ForEach(engine.oxideFriends) { f in
                HStack(spacing: 12) {
                    Text(String(f.name.prefix(1)).uppercased())
                        .font(.headline)
                        .foregroundStyle(.white)
                        .frame(width: 40, height: 40)
                        .background(Color.orange.opacity(0.8))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .overlay(alignment: .bottomTrailing) {
                        Circle().fill(f.online ? Color.green : Color.gray).frame(width: 11, height: 11)
                            .overlay(Circle().stroke(Color(.systemBackground), lineWidth: 2))
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(f.name).font(.headline)
                        Text(f.statusText).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                    if let server = f.server, f.online {
                        Button("Join") { engine.joinFriend(name: f.name, server: server) }
                            .buttonStyle(.borderedProminent)
                    }
                }
                .swipeActions {
                    Button(role: .destructive) { engine.removeOxideFriend(f.uuid) } label: { Label("Remove", systemImage: "person.badge.minus") }
                }
                .accessibilityElement(children: .combine)
                .accessibilityLabel("\(f.name), \(f.statusText)")
            }
        }
    }

    private func row(_ f: FriendEntry) -> some View {
        HStack(spacing: 12) {
            AsyncImage(url: f.picture) { img in
                img.resizable()
            } placeholder: {
                Image(systemName: "person.crop.circle.fill").resizable().foregroundStyle(.secondary)
            }
            .frame(width: 40, height: 40)
            .clipShape(Circle())
            .overlay(alignment: .bottomTrailing) {
                Circle().fill(f.online ? Color.green : Color.gray).frame(width: 11, height: 11)
                    .overlay(Circle().stroke(Color(.systemBackground), lineWidth: 2))
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(f.gamertag).font(.headline)
                Text(f.mutual ? f.status : "Waiting for them to add you back")
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .swipeActions {
            Button(role: .destructive) { engine.removeFriend(f.xuid) } label: { Label("Remove", systemImage: "person.badge.minus") }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(f.gamertag), \(f.online ? "online" : "offline"), \(f.status)")
    }
}

struct SettingsPage: View {
    @AppStorage("lookSensitivity") private var sensitivity = 1.0
    @AppStorage("fov") private var fov = 70.0
    @AppStorage("renderDistance") private var renderDistance = 8
    @AppStorage("virtualCursor") private var virtualCursor = false
    @AppStorage("haptics") private var haptics = true
    @AppStorage("soundVolume") private var soundVolume = 1.0
    @AppStorage("shareServer") private var shareServer = true

    var body: some View {
        Form {
            Section("Video") {
                VStack(alignment: .leading) {
                    Text("Field of view: \(Int(fov))°")
                    Slider(value: $fov, in: 30...110, step: 1)
                }
                Stepper("Render distance: \(renderDistance) chunks", value: $renderDistance, in: 2...16)
                Text("Lower render distance runs cooler and saves battery. Takes effect when you next join a server.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("Sound") {
                VStack(alignment: .leading) {
                    Text("Volume: \(Int(soundVolume * 100))%")
                    Slider(value: $soundVolume, in: 0...1, step: 0.05)
                }
                Text("Sounds come from Mojang the first time they play, after you've signed in once.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("Touch") {
                VStack(alignment: .leading) {
                    Text("Look sensitivity: \(sensitivity, specifier: "%.1f")×")
                    Slider(value: $sensitivity, in: 0.3...3, step: 0.1)
                }
                Toggle("Virtual cursor in inventories", isOn: $virtualCursor)
                Toggle("Vibration", isOn: $haptics)
            }
            if Engine.shared.friendsServiceOn {
                Section {
                    Toggle("Let friends join my server", isOn: $shareServer)
                        .onChange(of: shareServer) { Engine.shared.setShareServer($0) }
                } header: {
                    Text("Friends")
                } footer: {
                    Text("OxideMC friends see the server you're on and can join you. Servers on your home network are never shared.")
                }
            }
        }
        .onChange(of: fov) { _ in Engine.shared.pushSettings() }
        .onChange(of: renderDistance) { _ in Engine.shared.pushSettings() }
        .navigationTitle("Settings")
    }
}

struct ControlsPage: View {
    @State private var editing = false
    @ObservedObject private var layout = ControlLayout.shared

    var body: some View {
        Form {
            Section {
                Button { editing = true } label: { Label("Edit button layout", systemImage: "rectangle.and.hand.point.up.left.fill") }
                Button("Reset to Bedrock layout", role: .destructive) { layout.reset() }
            } footer: {
                Text("Move, resize and fade any button, or add extra ones: sneak, sprint, drop, break, place, inventory and fly.")
            }
            Section("On screen now") {
                ForEach(layout.items) { item in
                    Label(item.kind.title, systemImage: item.kind.symbol)
                }
            }
        }
        .navigationTitle("Controls")
        .fullScreenCover(isPresented: $editing) { LayoutEditor() }
    }
}

struct ModsPage: View {
    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 10) {
                    Label("Experimental", systemImage: "flask.fill")
                        .font(.headline)
                        .foregroundStyle(.orange)
                    Text("Mods written in Rust are on the way: a place to find and install them, and ports of popular Java mods.")
                    Text("Nothing to install yet.")
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 6)
            }
        }
        .navigationTitle("Mods")
    }
}

struct AboutPage: View {
    @ObservedObject private var engine = Engine.shared

    var body: some View {
        List {
            Section {
                HStack(spacing: 14) {
                    Image("Gear").resizable().interpolation(.none).frame(width: 64, height: 64)
                    VStack(alignment: .leading) {
                        Text("OxideMC").font(.title2.bold())
                        Text("Minecraft: Java Edition \(engine.gameVersion)").foregroundStyle(.secondary)
                        Text("by Frost Studios").foregroundStyle(.secondary)
                    }
                }
            }
            Section {
                Text("OxideMC is a Minecraft: Java Edition client written from scratch in Rust. It needs no JIT and no Java. Textures and models are downloaded from Mojang after you sign in with the Microsoft account that owns the game.")
                Text("Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("About")
    }
}

/// A side-menu page in its own sheet.
struct MenuPageSheet: View {
    let page: MenuPage
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                switch page {
                case .friends: FriendsPage()
                case .settings: SettingsPage()
                case .controls: ControlsPage()
                case .mods: ModsPage()
                case .about: AboutPage()
                }
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
    }
}
