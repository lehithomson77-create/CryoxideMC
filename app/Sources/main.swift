// CryoxideMC: starts Horizon. Horizon's own window becomes the app, with its real
// title screen, menus and game. The launcher (Launcher.swift) is laid over it when
// the app opens; Start fades it away and leaves you on Horizon's title screen.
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
    resourceCandidates.first { files.fileExists(atPath: $0.appendingPathComponent("horizon-resources.json").path) }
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
    CryoxideMC needs the game files prepared on your PC, in a folder called 26.3
    (it has a file called horizon-resources.json inside).
    Copy that folder into this folder (On My iPhone > CryoxideMC), next to this note,
    then close CryoxideMC completely and open it again. The files are only for you: don't share them.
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
