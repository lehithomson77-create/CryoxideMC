// The launcher's side of the new engine: where its files live, the launcher laid over
// the game's title screen, and the launcher's requests (play, create, join).
import GoogleMobileAds
import SwiftUI
import UIKit

/// Where the new engine's files live, all in Documents so the Files app shows them.
struct GamePaths {
    static let shared = GamePaths()

    let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first
        ?? FileManager.default.temporaryDirectory

    /// The game files prepared on a PC (the "26.3" folder).
    var resources: URL { documents.appendingPathComponent("26.3", isDirectory: true) }
    /// The game folder: worlds (saves), options, screenshots.
    var gameDir: URL { documents.appendingPathComponent("game", isDirectory: true) }
    var saves: URL { gameDir.appendingPathComponent("saves", isDirectory: true) }
    /// Logs and crash reports.
    var logs: URL { documents.appendingPathComponent("logs", isDirectory: true) }

    var hasGameFiles: Bool {
        FileManager.default.fileExists(atPath: resources.appendingPathComponent("horizon-prepare.json").path)
    }

    func makeFolders() {
        for folder in [saves, logs] {
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        }
    }

    /// The engine's arguments.
    var arguments: [String] {
        let distance = UserDefaults.standard.integer(forKey: "renderDistance")
        return [
            "--resources", resources.path,
            "--game-dir", gameDir.path,
            "--home", logs.path,
            "--render-distance", String(distance == 0 ? 6 : min(distance, 12)),
        ]
    }
}

/// The engine calls this on the main thread when its title screen appears or goes.
@_cdecl("cryoxide_title_changed")
public func cryoxideTitleChanged(_ atTitle: Bool) {
    DispatchQueue.main.async { LauncherOverlay.shared.setVisible(atTitle) }
}

/// The launcher, laid over the game's window while the title screen shows.
final class LauncherOverlay {
    static let shared = LauncherOverlay()
    private var host: UIViewController?
    private var adsStarted = false

    func setVisible(_ visible: Bool) {
        if visible && host == nil {
            attach()
            if host == nil {
                // The window isn't there yet: try again shortly.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
                    if cryoxide_at_title() { self?.setVisible(true) }
                }
                return
            }
        }
        host?.view.isHidden = !visible
        if visible { Engine.shared.listWorlds() }
    }

    /// Hides the launcher for a world or server that's opening. If the game is still at
    /// its title a few seconds later (the request failed), the launcher comes back.
    func hideForGame() {
        setVisible(false)
        DispatchQueue.main.asyncAfter(deadline: .now() + 6) { [weak self] in
            if cryoxide_at_title() { self?.setVisible(true) }
        }
    }

    private func attach() {
        let windows = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
        guard let window = windows.first(where: \.isKeyWindow) ?? windows.first,
              let root = window.rootViewController else { return }
        if !adsStarted {
            MobileAds.shared.start(completionHandler: nil)
            adsStarted = true
        }
        let hosting = UIHostingController(rootView: HomeView().tint(.orange))
        hosting.view.backgroundColor = .systemBackground
        root.addChild(hosting)
        hosting.view.frame = root.view.bounds
        hosting.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        root.view.addSubview(hosting.view)
        hosting.didMove(toParent: root)
        host = hosting
    }
}

/// The launcher's requests to the engine.
enum HorizonBridge {
    /// Plays the world in saves/<world>, or makes it if there's none.
    static func play(world: String, seed: String?, survival: Bool) {
        let paths = GamePaths.shared
        let level = paths.saves.appendingPathComponent(world, isDirectory: true).appendingPathComponent("level.dat")
        if FileManager.default.fileExists(atPath: level.path) {
            cryoxide_open_world(world)
        } else if let folder = cryoxide_create_world(paths.saves.path, world, seed ?? "", !survival) {
            cryoxide_free(folder)
        }
        LauncherOverlay.shared.hideForGame()
    }

    static func connect(address: String, name: String) {
        cryoxide_connect(address, name)
        LauncherOverlay.shared.hideForGame()
    }

    /// The worlds in saves, newest first.
    static func worlds() -> [WorldEntry] {
        guard let p = cryoxide_list_worlds(GamePaths.shared.saves.path) else { return [] }
        defer { cryoxide_free(p) }
        guard let data = String(cString: p).data(using: .utf8),
              let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else { return [] }
        return list.compactMap { w in
            guard let folder = w["folder"] as? String, !(w["corrupted"] as? Bool ?? false) else { return nil }
            return WorldEntry(name: folder, seed: "", survival: (w["game_mode"] as? Int ?? 0) != 1)
        }
    }

    static func deleteWorld(_ folder: String) {
        try? FileManager.default.removeItem(at: GamePaths.shared.saves.appendingPathComponent(folder, isDirectory: true))
    }

    /// A zip of the world, to save or share.
    static func exportWorld(_ folder: String) -> URL? {
        let source = GamePaths.shared.saves.appendingPathComponent(folder, isDirectory: true)
        var result: URL?
        var error: NSError?
        NSFileCoordinator().coordinate(readingItemAt: source, options: .forUploading, error: &error) { zipped in
            let out = FileManager.default.temporaryDirectory.appendingPathComponent("\(folder).zip")
            try? FileManager.default.removeItem(at: out)
            if (try? FileManager.default.copyItem(at: zipped, to: out)) != nil { result = out }
        }
        return result
    }

    /// Copies a Java Edition world folder (one with level.dat) into saves. Returns a problem to show.
    static func importWorld(from url: URL) -> String? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let files = FileManager.default
        if url.pathExtension.lowercased() == "zip" {
            return "Unzip it first: tap the zip in the Files app, then import the folder it makes."
        }
        guard files.fileExists(atPath: url.appendingPathComponent("level.dat").path) else {
            return "That isn't a Java Edition world: pick the world's folder, the one with level.dat in it."
        }
        let base = url.lastPathComponent
        var name = base
        var n = 2
        while files.fileExists(atPath: GamePaths.shared.saves.appendingPathComponent(name).path) {
            name = "\(base) (\(n))"
            n += 1
        }
        do {
            try files.copyItem(at: url, to: GamePaths.shared.saves.appendingPathComponent(name, isDirectory: true))
            return nil
        } catch {
            return "Couldn't copy the world: \(error.localizedDescription)"
        }
    }
}
