// CryoxideMC: the launcher opens first (Launcher.swift, in its own window). Horizon starts
// underneath but opens no window and loads nothing until Start; then its real title
// screen, menus and game take over.
import Foundation

import UIKit

let files = FileManager.default
let documents = files.urls(for: .documentDirectory, in: .userDomainMask).first ?? files.temporaryDirectory
// Horizon's game folder: worlds (saves), options, resource packs, screenshots.
let gameDir = documents.appendingPathComponent("game", isDirectory: true)
// Logs and crash reports, and ads.txt (why an ad did or didn't load).
let logs = documents.appendingPathComponent("logs", isDirectory: true)

/// The game files prepared on a PC (Horizon's manifest is horizon-resources.json). The
/// "26.3" folder copied into On My iPhone › CryoxideMC; a copy that landed one folder
/// deeper, or the whole horizon-client folder, works too.
let resourceCandidates = ["26.3", "26.3/26.3", "horizon-client/26.3", ".local/horizon-client/26.3"]
    .map { documents.appendingPathComponent($0, isDirectory: true) }
func findGameFiles() -> URL? {
    resourceCandidates.first {
        files.fileExists(atPath: $0.appendingPathComponent("horizon-resources.json").path)
            // Setup on the phone was cut short: not ready yet (Setup.swift).
            && !files.fileExists(atPath: $0.appendingPathComponent(".cryoxide-setup-incomplete").path)
    }
}
let foundResources = findGameFiles()
let resources = foundResources ?? resourceCandidates[0]
let hasGameFiles = foundResources != nil

for folder in [gameDir, logs] {
    try? files.createDirectory(at: folder, withIntermediateDirectories: true)
}
let note = documents.appendingPathComponent("Put the 26.3 folder here.txt")
if !hasGameFiles {
    try? """
    CryoxideMC sets Minecraft up itself: open the app, sign in with Microsoft and tap Set up.
    (Or, with a PC: copy the 26.3 folder the game engine's PC launcher prepared, the one with
    horizon-resources.json inside, into this folder, then open CryoxideMC again.)
    The game files are only for you: don't share them.
    """.write(to: note, atomically: true, encoding: .utf8)
} else {
    try? files.removeItem(at: note)
}

// The saved Microsoft sign-in, refreshed in the background; Horizon gets it when it's back.
Account.shared.restore()

if hasGameFiles {
    LauncherOverlay.showWhenReady()
    let arguments = ["--resources", resources.path, "--game-dir", gameDir.path, "--home", logs.path]
    exit(cryoxide_horizon_main(arguments.joined(separator: "\u{1f}")))
} else {
    // Without the game files Horizon can only quit, so the launcher opens on its own and
    // says how to copy them over. The game starts the next time the app opens.
    exit(UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(SetupAppDelegate.self)))
}
