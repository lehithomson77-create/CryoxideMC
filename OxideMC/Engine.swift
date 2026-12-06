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
            let data = try? JSONSerialization.data(withJSONObject: ["cmd": "set_data_dir", "path": dir.path])
            if let data, let json = String(data: data, encoding: .utf8) {
                json.withCString { oxide_send($0) }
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
        send(["cmd": "sign_out"])
        Keychain.set(nil, for: "refreshToken")
        UserDefaults.standard.removeObject(forKey: "playerName")
        playerName = nil
    }

    func connect(to server: Server, offlineName: String?) {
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

    func listWorlds() { send(["cmd": "list_worlds"]) }

    func deleteWorld(_ name: String) { send(["cmd": "delete_world", "name": name]) }

    /// Opens (or creates) a singleplayer world.
    func playSingleplayer(name: String, seed: String?) {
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
        heldSlot = 0
        hotbar = Array(repeating: nil, count: 9)
        inventory = InventoryState()
        inventoryOpen = false
        players = []
        connecting = true
        var cmd: [String: Any] = ["cmd": "singleplayer", "name": name]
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
            signingIn = false
            authCode = nil
            authError = nil
            playerName = text("name")
            UserDefaults.standard.set(playerName, forKey: "playerName")
            let refresh = text("refresh_token")
            if !refresh.isEmpty { Keychain.set(refresh, for: "refreshToken") }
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
        case "held_slot":
            heldSlot = (event["slot"] as? NSNumber)?.intValue ?? heldSlot
        case "inventory":
            var state = InventoryState()
            state.window = (event["window"] as? NSNumber)?.intValue ?? 0
            state.menu = text("menu")
            state.title = text("title")
            state.slots = (event["slots"] as? [Any] ?? []).map { SlotItem($0) }
            state.carried = SlotItem(event["carried"])
            inventory = state
            let bar = (event["hotbar"] as? [Any] ?? []).map { SlotItem($0) }
            if bar.count == 9 { hotbar = bar }
        case "players":
            players = (event["players"] as? [[String: Any]] ?? []).map {
                PlayerEntry(name: $0["name"] as? String ?? "", ping: ($0["ping"] as? NSNumber)?.intValue ?? 0)
            }
        case "worlds":
            worlds = (event["worlds"] as? [[String: Any]] ?? []).map { WorldEntry(name: $0["name"] as? String ?? "", seed: $0["seed"] as? String ?? "") }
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
