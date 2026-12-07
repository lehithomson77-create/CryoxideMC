import Foundation
import SwiftUI

struct ChatLine: Identifiable, Equatable {
    let id = UUID()
    let text: String
    let kind: String
    let time = Date()
}

struct PlayerEntry: Identifiable, Equatable {
    var id: String { name }
    let name: String
    let ping: Int
}

struct WorldEntry: Identifiable, Equatable {
    var id: String { name }
    let name: String
    let seed: String
    var survival = false
}

struct FriendEntry: Identifiable, Equatable {
    var id: String { xuid }
    let xuid: String
    let gamertag: String
    let online: Bool
    let status: String
    let picture: URL?
    let mutual: Bool
}

/// A friend on the OxideMC friends service.
struct OxideFriendEntry: Identifiable, Equatable {
    var id: String { uuid }
    let uuid: String
    let name: String
    let online: Bool
    let status: String
    let server: String?

    var statusText: String {
        switch status {
        case "server": return server.map { "Playing on \($0)" } ?? "Playing on a server"
        case "singleplayer": return "Playing singleplayer"
        case "menu": return "In the menus"
        default: return "Offline"
        }
    }
}

struct FriendInvite: Identifiable, Equatable {
    let id: String
    let name: String
    let server: String
}

struct ServerStatus: Equatable {
    let online: Bool
    let motd: String
    let players: Int
    let maxPlayers: Int
    let version: String
    let ping: Int
    let icon: UIImage?
    let error: String?
}

extension UIImage {
    /// A tiny RGBA picture, kept crisp when scaled up.
    static func fromRGBA(_ data: Data, width: Int, height: Int) -> UIImage? {
        guard let provider = CGDataProvider(data: data as CFData),
              let cg = CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
                               space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                               provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent) else { return nil }
        return UIImage(cgImage: cg)
    }
}

struct AuthCode: Identifiable, Equatable {
    var id: String { code }
    let code: String
    let url: String
}

/// The bridge to the Rust engine. Commands go in as JSON through
/// `oxide_send`; events come back through `oxide_poll`, which we drain on
/// the main thread 20 times a second.
final class Engine: ObservableObject {
    static let shared = Engine()

    @Published var playerName: String?
    @Published var signingIn = false
    @Published var authCode: AuthCode?
    @Published var authError: String?

    @Published var lines: [ChatLine] = []
    @Published var status = ""
    @Published var connecting = false
    @Published var inGame = false
    @Published var codeOfConduct: String?
    @Published var disconnectReason: String?
    /// True once the world has loaded around the player.
    @Published var worldReady = false
    @Published var health: Float = 20
    /// Set while the death screen shows.
    @Published var deathMessage: String?
    /// A sign being written on.
    @Published var signEdit: SignEdit?
    /// Pictures of the loom's patterns, by pattern.
    @Published var loomIcons: [String: UIImage] = [:]
    /// The OxideMC friends service (when Config has its address).
    @Published var oxideFriends: [OxideFriendEntry] = []
    @Published var friendRequests: [(uuid: String, name: String)] = []
    @Published var invites: [FriendInvite] = []
    @Published var oxideFriendsMessage: String?
    @Published var oxideFriendsError: String?
    /// An invite to answer from the home screen.
    @Published var pendingInvite: FriendInvite?
    /// A server to join (from the friends list or an invite).
    @Published var joinRequest: Server?
    private var seenInvites: Set<String> = []
    var friendsServiceOn: Bool { !Config.friendsServiceURL.isEmpty }
    /// Changing the skin: waiting for Minecraft, then what it said.
    @Published var skinBusy = false
    @Published var skinResult: (ok: Bool, message: String)?
    @Published var armor = 0
    @Published var food = 20
    @Published var heldSlot = 0
    @Published var inventory = InventoryState()
    @Published var hotbar: [SlotItem?] = Array(repeating: nil, count: 9)
    @Published var inventoryOpen = false
    /// Saved singleplayer worlds: name and seed.
    @Published var worlds: [WorldEntry] = []
    /// Who's on the server (from its player list).
    @Published var players: [PlayerEntry] = []
    @Published var isSingleplayer = false
    /// The signed-in player's face, from their skin.
    @Published var head: UIImage?
    /// Xbox friends, and why they couldn't load.
    @Published var friends: [FriendEntry] = []
    @Published var friendsError: String?
    @Published var friendsLoading = false
    /// Server list pings by address.
    @Published var serverStatus: [String: ServerStatus] = [:]
    /// Flying (creative): from the server's abilities.
    @Published var flying = false
    @Published var mayFly = false
    /// Bumped when item icons arrive, so views redraw.
    @Published var iconsVersion: UInt64 = 0
    /// The game's textures: "", "downloading", "loading", "ready" or "error".
    @Published var assetsState = ""
    @Published var assetsProgress: Float = 0
    @Published var assetsMessage = ""

    let gameVersion: String
    private var timer: Timer?
    private let maxLines = 500

    private init() {
        if let p = oxide_version() {
            gameVersion = String(cString: p)
            oxide_free(p)
        } else {
            gameVersion = "?"
        }
        playerName = UserDefaults.standard.string(forKey: "playerName")
        // Downloaded game files live in Application Support (not backed up
        // to iCloud: they can always be fetched again).
        if var dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
            .appendingPathComponent("Minecraft", isDirectory: true) {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try? dir.setResourceValues(values)
            // Saved worlds live in Documents: the Files app shows them and
            // device backups (iCloud or computer) keep them.
            let worlds = Engine.worldsFolder
            try? FileManager.default.createDirectory(at: worlds, withIntermediateDirectories: true)
            let data = try? JSONSerialization.data(withJSONObject: ["cmd": "set_data_dir", "path": dir.path, "worlds": worlds.path])
            if let data, let json = String(data: data, encoding: .utf8) {
                json.withCString { oxide_send($0) }
            }
            if !Config.friendsServiceURL.isEmpty {
                let share = UserDefaults.standard.object(forKey: "shareServer") as? Bool ?? true
                for command in [["cmd": "friends_share", "share": share] as [String: Any], ["cmd": "set_friends_service", "url": Config.friendsServiceURL]] {
                    if let d = try? JSONSerialization.data(withJSONObject: command), let j = String(data: d, encoding: .utf8) {
                        j.withCString { oxide_send($0) }
                    }
                }
            }
        }
        pushSettings()
        timer = Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { [weak self] _ in
            self?.drain()
        }
    }

    var canSignIn: Bool { true }

    // MARK: Commands

    private func send(_ command: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: command),
              let json = String(data: data, encoding: .utf8) else { return }
        json.withCString { oxide_send($0) }
    }

    func signIn() {
        authError = nil
        if !Config.microsoftClientID.isEmpty {
            // Your own approved Azure app: device code at microsoft.com/link.
            signingIn = true
            send(["cmd": "sign_in", "client_id": Config.microsoftClientID])
            return
        }
        // The launcher-ID way: Microsoft's own sign-in page.
        WebLogin.shared.start { [weak self] code, error in
            guard let self else { return }
            if let code {
                self.signingIn = true
                self.send(["cmd": "sign_in_code", "code": code])
            } else if let error {
                self.authError = error
            }
        }
    }

    /// At launch: refresh the saved sign-in without asking the user.
    func signInSilently() {
        guard let token = Keychain.get("refreshToken") else { return }
        signingIn = true
        send(["cmd": "sign_in", "client_id": Config.signInClientID, "refresh_token": token])
    }

    func signOut() {
        head = nil
        friends = []
        friendsError = nil
        send(["cmd": "sign_out"])
        #if HORIZON_ENGINE
        cryoxide_account_changed()
        #endif
        Keychain.set(nil, for: "refreshToken")
        UserDefaults.standard.removeObject(forKey: "playerName")
        playerName = nil
    }

    func connect(to server: Server, offlineName: String?) {
        #if HORIZON_ENGINE
        HorizonBridge.connect(address: server.address, name: offlineName ?? playerName ?? "Player")
        return ()
        #endif
        let (host, port) = server.hostAndPort
        lines = []
        status = "Connecting…"
        isSingleplayer = false
        disconnectReason = nil
        codeOfConduct = nil
        inGame = false
        worldReady = false
        health = 20
        food = 20
        armor = 0
        deathMessage = nil
        heldSlot = 0
        hotbar = Array(repeating: nil, count: 9)
        inventory = InventoryState()
        inventoryOpen = false
        players = []
        connecting = true
        var cmd: [String: Any] = ["cmd": "connect", "host": host, "port": Int(port)]
        if let name = offlineName { cmd["offline_name"] = name }
        send(cmd)
    }

    func listWorlds() {
        #if HORIZON_ENGINE
        worlds = HorizonBridge.worlds()
        #else
        send(["cmd": "list_worlds"])
        #endif
    }

    func refreshFriends() {
        friendsLoading = true
        send(["cmd": "refresh_friends"])
    }

    func addFriend(_ gamertag: String) {
        friendsLoading = true
        send(["cmd": "add_friend", "gamertag": gamertag])
    }

    func removeFriend(_ xuid: String) {
        friendsLoading = true
        send(["cmd": "remove_friend", "xuid": xuid])
    }

    /// Asks a server for its status (message, players, ping, icon).
    func ping(_ server: Server) {
        let (host, port) = server.hostAndPort
        send(["cmd": "ping_server", "address": server.address, "host": host, "port": Int(port)])
    }

    func deleteWorld(_ name: String) {
        #if HORIZON_ENGINE
        HorizonBridge.deleteWorld(name)
        listWorlds()
        #else
        send(["cmd": "delete_world", "name": name])
        #endif
    }

    /// Opens (or creates) a singleplayer world.
    func playSingleplayer(name: String, seed: String?, survival: Bool = false) {
        #if HORIZON_ENGINE
        HorizonBridge.play(world: name, seed: seed, survival: survival)
        return ()
        #endif
        lines = []
        status = "Creating the world…"
        isSingleplayer = true
        players = []
        disconnectReason = nil
        codeOfConduct = nil
        inGame = false
        worldReady = false
        health = 20
        food = 20
        armor = 0
        deathMessage = nil
        heldSlot = 0
        hotbar = Array(repeating: nil, count: 9)
        inventory = InventoryState()
        inventoryOpen = false
        players = []
        connecting = true
        var cmd: [String: Any] = ["cmd": "singleplayer", "name": name, "survival": survival]
        if let seed, !seed.isEmpty { cmd["seed"] = seed }
        send(cmd)
    }

    func sendChat(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        send(["cmd": "chat", "text": trimmed])
    }

    func acceptCodeOfConduct() {
        codeOfConduct = nil
        send(["cmd": "accept_code_of_conduct"])
    }

    func disconnect() {
        send(["cmd": "disconnect"])
        connecting = false
        inGame = false
        worldReady = false
    }

    /// Sends field of view and render distance to the engine.
    func pushSettings() {
        let d = UserDefaults.standard
        let fov = d.double(forKey: "fov")
        let dist = d.integer(forKey: "renderDistance")
        send(["cmd": "settings", "fov": fov == 0 ? 70 : fov, "view_distance": dist == 0 ? 8 : dist])
    }

    static var worldsFolder: URL {
        (FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory)
            .appendingPathComponent("Worlds", isDirectory: true)
    }

    /// A copy of a world as one file to share or keep (.oxideworld).
    func exportWorld(_ name: String) -> URL? {
        #if HORIZON_ENGINE
        return HorizonBridge.exportWorld(name)
        #endif
        let source = Engine.worldsFolder.appendingPathComponent(name, isDirectory: true).appendingPathComponent("world.txt")
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("\(name).oxideworld")
        try? FileManager.default.removeItem(at: out)
        do {
            try FileManager.default.copyItem(at: source, to: out)
            return out
        } catch {
            return nil
        }
    }

    /// Brings in a world file (from Files, AirDrop…). Returns an error message.
    func importWorld(from url: URL) -> String? {
        #if HORIZON_ENGINE
        let problem = HorizonBridge.importWorld(from: url)
        listWorlds()
        return problem
        #endif
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let text = try? String(contentsOf: url, encoding: .utf8), text.hasPrefix("seed ") || text.contains("\nseed ") else {
            return "That isn't a CryoxideMC world file."
        }
        let base = url.deletingPathExtension().lastPathComponent
            .filter { $0.isLetter || $0.isNumber || $0 == " " || $0 == "_" || $0 == "-" }
            .trimmingCharacters(in: .whitespaces)
        var name = base.isEmpty ? "Imported world" : base
        var n = 2
        while FileManager.default.fileExists(atPath: Engine.worldsFolder.appendingPathComponent(name).path) {
            name = "\(base.isEmpty ? "Imported world" : base) \(n)"
            n += 1
        }
        let folder = Engine.worldsFolder.appendingPathComponent(name, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try text.write(to: folder.appendingPathComponent("world.txt"), atomically: true, encoding: .utf8)
        } catch {
            return "Couldn't save the world: \(error.localizedDescription)"
        }
        listWorlds()
        return nil
    }

    func loomPick(_ pattern: String) { send(["cmd": "loom_pick", "pattern": pattern]) }

    func refreshOxideFriends() { send(["cmd": "refresh_oxide_friends"]) }
    func requestFriend(_ name: String) { send(["cmd": "oxide_friend_request", "name": name.trimmingCharacters(in: .whitespaces)]) }
    func acceptFriend(_ uuid: String) { send(["cmd": "oxide_friend_accept", "uuid": uuid]) }
    func declineFriend(_ uuid: String) { send(["cmd": "oxide_friend_decline", "uuid": uuid]) }
    func removeOxideFriend(_ uuid: String) { send(["cmd": "oxide_friend_remove", "uuid": uuid]) }
    func invite(_ uuid: String) { send(["cmd": "invite_friend", "uuid": uuid]) }
    func setShareServer(_ share: Bool) { send(["cmd": "friends_share", "share": share]) }

    /// Joins a friend's server (or the one in an invite).
    func joinFriend(name: String, server: String, invite: String? = nil) {
        if let invite {
            send(["cmd": "clear_invite", "id": invite])
            invites.removeAll { $0.id == invite }
        }
        joinRequest = Server(name: "\(name)'s server", address: server)
    }

    func dismissInvite(_ invite: FriendInvite) {
        send(["cmd": "clear_invite", "id": invite.id])
        invites.removeAll { $0.id == invite.id }
    }

    func uploadSkin(_ png: Data, slim: Bool) {
        skinBusy = true
        skinResult = nil
        send(["cmd": "upload_skin", "png": png.base64EncodedString(), "slim": slim])
    }

    func resetSkin() {
        skinBusy = true
        skinResult = nil
        send(["cmd": "reset_skin"])
    }

    func setSignText(_ edit: SignEdit) {
        signEdit = nil
        send(["cmd": "sign_text", "x": edit.x, "y": edit.y, "z": edit.z, "lines": edit.lines])
    }

    func respawn() {
        deathMessage = nil
        send(["cmd": "respawn"])
    }

    func openInventory() {
        inventoryOpen = true
        send(["cmd": "open_inventory"])
    }

    func closeWindow() {
        inventoryOpen = false
        send(["cmd": "close_window"])
    }

    func click(slot: Int, button: Int, mode: Int) {
        send(["cmd": "click", "slot": slot, "button": button, "mode": mode])
    }

    func drop(all: Bool) {
        send(["cmd": "drop", "all": all])
    }

    func selectSlot(_ slot: Int) {
        heldSlot = slot
        oxide_select_slot(Int32(slot))
    }

    // MARK: Events

    private func drain() {
        if ItemIcons.shared.refresh() { iconsVersion = ItemIcons.shared.version }
        while let p = oxide_poll() {
            let json = String(cString: p)
            oxide_free(p)
            handle(json)
        }
    }

    private func append(_ text: String, _ kind: String) {
        lines.append(ChatLine(text: text, kind: kind))
        if lines.count > maxLines {
            lines.removeFirst(lines.count - maxLines)
        }
    }

    private func handle(_ json: String) {
        guard let data = json.data(using: .utf8),
              let event = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let type = event["type"] as? String else { return }
        let text = { (key: String) in event[key] as? String ?? "" }

        switch type {
        case "auth_code":
            authCode = AuthCode(code: text("user_code"), url: text("verification_uri"))
        case "auth_ok":
            friendsError = nil
            signingIn = false
            authCode = nil
            refreshFriends()
            authError = nil
            playerName = text("name")
            UserDefaults.standard.set(playerName, forKey: "playerName")
            let refresh = text("refresh_token")
            if !refresh.isEmpty { Keychain.set(refresh, for: "refreshToken") }
            #if HORIZON_ENGINE
            cryoxide_account_changed()
            #endif
        case "auth_error":
            signingIn = false
            authCode = nil
            authError = text("message")
        case "status":
            status = text("text")
        case "joined":
            connecting = false
            inGame = true
            append("Connected to \(text("server")) · Minecraft \(text("version"))", "info")
        case "chat":
            append(text("text"), text("kind"))
        case "code_of_conduct":
            codeOfConduct = text("text")
        case "health":
            health = (event["health"] as? NSNumber)?.floatValue ?? health
            food = (event["food"] as? NSNumber)?.intValue ?? food
        case "oxide_friends":
            oxideFriendsError = event["error"] as? String
            if let m = event["message"] as? String { oxideFriendsMessage = m }
            if let list = event["friends"] as? [[String: Any]] {
                oxideFriends = list.map {
                    OxideFriendEntry(uuid: $0["uuid"] as? String ?? "", name: $0["name"] as? String ?? "",
                                     online: $0["online"] as? Bool ?? false, status: $0["status"] as? String ?? "offline",
                                     server: $0["server"] as? String)
                }
            }
            if let list = event["requests"] as? [[String: Any]] {
                friendRequests = list.map { ($0["uuid"] as? String ?? "", $0["name"] as? String ?? "") }
            }
            if let list = event["invites"] as? [[String: Any]] {
                invites = list.map { FriendInvite(id: $0["id"] as? String ?? "", name: $0["name"] as? String ?? "", server: $0["server"] as? String ?? "") }
                for inv in invites where !seenInvites.contains(inv.id) {
                    seenInvites.insert(inv.id)
                    if inGame {
                        append("\(inv.name) invited you to play on \(inv.server). Open Friends from the menu to join.", "system")
                    } else {
                        pendingInvite = inv
                    }
                }
            }
        case "loom_icons":
            for pair in event["icons"] as? [[Any]] ?? [] {
                guard pair.count == 2, let id = pair[0] as? String, let b64 = pair[1] as? String,
                      let data = Data(base64Encoded: b64), data.count == 20 * 40 * 4 else { continue }
                loomIcons[id] = UIImage.fromRGBA(data, width: 20, height: 40)
            }
        case "skin_result":
            skinBusy = false
            skinResult = (event["ok"] as? Bool ?? false, text("message"))
        case "edit_sign":
            let lines = (event["lines"] as? [String] ?? []) + Array(repeating: "", count: 4)
            signEdit = SignEdit(x: (event["x"] as? NSNumber)?.intValue ?? 0, y: (event["y"] as? NSNumber)?.intValue ?? 0,
                                z: (event["z"] as? NSNumber)?.intValue ?? 0, lines: Array(lines.prefix(4)))
        case "died":
            inventoryOpen = false
            deathMessage = text("message")
        case "held_slot":
            heldSlot = (event["slot"] as? NSNumber)?.intValue ?? heldSlot
        case "inventory":
            var state = InventoryState()
            state.window = (event["window"] as? NSNumber)?.intValue ?? 0
            state.menu = text("menu")
            state.title = text("title")
            state.slots = (event["slots"] as? [Any] ?? []).map { SlotItem($0) }
            state.carried = SlotItem(event["carried"])
            state.loomOptions = (event["options"] as? [[Any]] ?? []).compactMap { pair in
                guard pair.count == 2, let id = pair[0] as? String, let name = pair[1] as? String else { return nil }
                return LoomOption(id: id, name: name)
            }
            state.loomChosen = event["chosen"] as? String
            state.progress = (event["progress"] as? NSNumber)?.doubleValue ?? -1
            state.fuel = (event["fuel"] as? NSNumber)?.doubleValue ?? -1
            armor = (event["armor"] as? NSNumber)?.intValue ?? armor
            inventory = state
            let bar = (event["hotbar"] as? [Any] ?? []).map { SlotItem($0) }
            if bar.count == 9 { hotbar = bar }
        case "players":
            players = (event["players"] as? [[String: Any]] ?? []).map {
                PlayerEntry(name: $0["name"] as? String ?? "", ping: ($0["ping"] as? NSNumber)?.intValue ?? 0)
            }
        case "worlds":
            worlds = (event["worlds"] as? [[String: Any]] ?? []).map {
                WorldEntry(name: $0["name"] as? String ?? "", seed: $0["seed"] as? String ?? "", survival: $0["survival"] as? Bool ?? false)
            }
        case "head":
            if let data = Data(base64Encoded: text("rgba")), data.count == 256 {
                head = UIImage.fromRGBA(data, width: 8, height: 8)
            }
        case "friends":
            friendsLoading = false
            friendsError = event["error"] as? String
            if friendsError == nil || !(event["friends"] as? [Any] ?? []).isEmpty {
                friends = (event["friends"] as? [[String: Any]] ?? []).map {
                    FriendEntry(xuid: $0["xuid"] as? String ?? "", gamertag: $0["gamertag"] as? String ?? "",
                                online: $0["online"] as? Bool ?? false, status: $0["status"] as? String ?? "",
                                picture: ($0["picture"] as? String).flatMap(URL.init(string:)), mutual: $0["mutual"] as? Bool ?? false)
                }
            }
        case "server_status":
            let st = ServerStatus(online: event["online"] as? Bool ?? false, motd: text("motd"),
                                  players: (event["players"] as? NSNumber)?.intValue ?? 0,
                                  maxPlayers: (event["max_players"] as? NSNumber)?.intValue ?? 0,
                                  version: text("version"), ping: (event["ping"] as? NSNumber)?.intValue ?? -1,
                                  icon: (event["icon"] as? String).flatMap { Data(base64Encoded: $0) }.flatMap(UIImage.init(data:)),
                                  error: event["error"] as? String)
            serverStatus[text("address")] = st
        case "sound":
            SoundPlayer.shared.play(path: text("path"),
                                    volume: (event["volume"] as? NSNumber)?.floatValue ?? 1,
                                    pitch: (event["pitch"] as? NSNumber)?.floatValue ?? 1)
        case "abilities":
            flying = event["flying"] as? Bool ?? false
            mayFly = event["may_fly"] as? Bool ?? false
        case "open_screen":
            inventoryOpen = true
        case "close_screen":
            inventoryOpen = false
        case "assets":
            assetsState = text("state")
            assetsProgress = (event["progress"] as? NSNumber)?.floatValue ?? 0
            assetsMessage = text("message")
        case "disconnected":
            let reason = text("reason")
            if connecting || inGame {
                disconnectReason = reason
            }
            connecting = false
            inGame = false
            worldReady = false
            append("Disconnected: \(reason)", "info")
        default:
            break
        }
    }
}


/// A sign's position and its four lines.
struct SignEdit: Equatable {
    let x: Int
    let y: Int
    let z: Int
    var lines: [String]
}
