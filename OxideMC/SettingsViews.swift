import SwiftUI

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
                        Button { addingOxide = true } label: { Label("By Minecraft name (CryoxideMC)", systemImage: "cube") }
                        Button { adding = true } label: { Label("By Xbox gamertag", systemImage: "gamecontroller") }
                    } label: { Label("Add friend", systemImage: "person.badge.plus") }
                    .disabled(engine.playerName == nil)
                } else {
                    Button { adding = true } label: { Label("Add friend", systemImage: "person.badge.plus") }
                        .disabled(engine.playerName == nil)
                }
            }
        }
        .alert("Add a CryoxideMC friend", isPresented: $addingOxide) {
            TextField("Minecraft name", text: $minecraftName)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Send request") {
                engine.requestFriend(minecraftName)
                minecraftName = ""
            }
            Button("Cancel", role: .cancel) { minecraftName = "" }
        } message: {
            Text("They'll get a friend request next time they open CryoxideMC.")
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
        Section("CryoxideMC friends") {
            if engine.oxideFriends.isEmpty {
                Text("No CryoxideMC friends yet. Tap + to add someone by their Minecraft name.").foregroundStyle(.secondary)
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
                    Text("CryoxideMC friends see the server you're on and can join you. Servers on your home network are never shared.")
                }
            }
        }
        .onChange(of: fov) { _ in Engine.shared.pushSettings() }
        .onChange(of: renderDistance) { _ in Engine.shared.pushSettings() }
        .navigationTitle("Game")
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
    @State private var taps = 0
    @AppStorage("adCheckShown") private var adCheckShown = false

    var body: some View {
        List {
            Section {
                HStack(spacing: 14) {
                    Image("Gear").resizable().interpolation(.none).frame(width: 64, height: 64)
                        .onTapGesture {
                            taps += 1
                            if taps >= 5 { adCheckShown = true }
                        }
                        .accessibilityHidden(true)
                    VStack(alignment: .leading) {
                        Text("CryoxideMC").font(.title2.bold())
                        Text("Minecraft: Java Edition \(engine.gameVersion)").foregroundStyle(.secondary)
                        Text("by Frost Studios").foregroundStyle(.secondary)
                        Text("Version \(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?") (\(Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"))")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            Section {
                Text("CryoxideMC is a Minecraft: Java Edition client written in Rust. It needs no JIT and no Java. Textures and models are downloaded from Mojang after you sign in with the Microsoft account that owns the game.")
                Text("Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            if adCheckShown {
                AdCheckSection()
                Section { Button("Hide the ad check") { adCheckShown = false; taps = 0 } }
            }
        }
        .navigationTitle("About")
    }
}

/// The gear button's sheet: game settings, controls, mods, about and licences.
struct SettingsSheet: View {
    @ObservedObject private var engine = Engine.shared
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    NavigationLink { SettingsPage() } label: { Label("Game", systemImage: "slider.horizontal.3") }
                    NavigationLink { ControlsPage() } label: { Label("Controls", systemImage: "gamecontroller.fill") }
                    NavigationLink { ModsPage() } label: {
                        HStack {
                            Label("Mods", systemImage: "puzzlepiece.extension.fill")
                            Spacer()
                            Text("Experimental")
                                .font(.caption2.bold())
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Capsule().fill(Color.orange.opacity(0.25)))
                                .foregroundStyle(.orange)
                        }
                    }
                }
                Section {
                    NavigationLink { AboutPage() } label: { Label("About", systemImage: "info.circle.fill") }
                    NavigationLink { LicencesPage() } label: { Label("Licences", systemImage: "doc.text.fill") }
                    Link(destination: URL(string: "https://froststudios.org/privacy.html")!) {
                        Label("Privacy policy", systemImage: "hand.raised.fill")
                    }
                    Link(destination: URL(string: "mailto:support@froststudios.org")!) {
                        Label("Get help", systemImage: "envelope.fill")
                    }
                } footer: {
                    Text("CryoxideMC by Frost Studios · froststudios.org")
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
    }
}

/// Licences: CryoxideMC's own (GNU AGPL) and the software it's built from.
struct LicencesPage: View {
    var body: some View {
        List {
            Section {
                Text("CryoxideMC is free software: you can share and change it under the GNU Affero General Public License, version 3 or (at your option) any later version. It comes with no warranty.")
                Link("Source code on GitHub", destination: URL(string: "https://github.com/lehithomson77-create/OxideMC")!)
                NavigationLink("GNU Affero General Public License v3") { TextFilePage(title: "GNU AGPL v3", file: "AGPL-3.0") }
                NavigationLink("Extra permission (section 7)") { TextFilePage(title: "Extra permission", file: "AGPL-exception") }
            } header: {
                Text("CryoxideMC")
            } footer: {
                Text("© 2026 Frost Studios.")
            }
            #if HORIZON_ENGINE
            Section {
                Text("The game engine is Horizon, a Rust rewrite of Minecraft: Java Edition, under the GNU Lesser General Public License, version 3 or later. Parts of it are under the MIT licence. CryoxideMC's changes to it are published with its source.")
                Link("Engine source", destination: URL(string: "https://github.com/lehithomson77-create/OxideMC/tree/horizon-src")!)
                Link("CryoxideMC's changes to the engine", destination: URL(string: "https://github.com/lehithomson77-create/OxideMC/tree/horizon-port/horizon")!)
                NavigationLink("GNU Lesser General Public License v3") { TextFilePage(title: "GNU LGPL v3", file: "Engine-LGPL-3.0") }
                NavigationLink("GNU General Public License v3") { TextFilePage(title: "GNU GPL v3", file: "Engine-GPL-3.0") }
                NavigationLink("MIT licence") { TextFilePage(title: "MIT licence", file: "Engine-MIT") }
                NavigationLink("The engine's third-party notices") { TextFilePage(title: "Third-party notices", file: "Engine-notices") }
            } header: {
                Text("Game engine")
            }
            #endif
            Section {
                if Bundle.main.url(forResource: "third-party", withExtension: "txt") != nil {
                    NavigationLink("Rust libraries") { TextFilePage(title: "Rust libraries", file: "third-party") }
                }
                Link("Google Mobile Ads SDK (Google's terms)", destination: URL(string: "https://developers.google.com/admob/terms")!)
            } header: {
                Text("Built with")
            } footer: {
                Text("Each library keeps its own licence; the full texts are in the list above.")
            }
            Section {
                Text("Minecraft is a trademark of Mojang Synergies AB. CryoxideMC is not an official Minecraft product and is not approved by or associated with Mojang or Microsoft. It contains none of Mojang's files: they're downloaded from Mojang for the account that owns the game.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Licences")
    }
}

/// A licence text bundled with the app.
struct TextFilePage: View {
    let title: String
    let file: String

    private var text: String {
        guard let url = Bundle.main.url(forResource: file, withExtension: "txt"),
              let s = try? String(contentsOf: url, encoding: .utf8) else { return "This text is missing from this build." }
        return s
    }

    var body: some View {
        ScrollView {
            Text(text)
                .font(.system(.footnote, design: .monospaced))
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}
