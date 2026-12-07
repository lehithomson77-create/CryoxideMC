// CryoxideMC: starts Horizon. Horizon's own window becomes the app, with its real
// title screen, menus and game. The launcher (Launcher.swift) is laid over it when
// the app opens; Start fades it away and leaves you on Horizon's title screen.
import Foundation

let files = FileManager.default
let documents = files.urls(for: .documentDirectory, in: .userDomainMask).first ?? files.temporaryDirectory
// The game files prepared on a PC: copy the "26.3" folder here with the Files app.
let resources = documents.appendingPathComponent("26.3", isDirectory: true)
// Horizon's game folder: worlds (saves), options, resource packs, screenshots.
let gameDir = documents.appendingPathComponent("game", isDirectory: true)
// Logs and crash reports, and ads.txt (why an ad did or didn't load).
let logs = documents.appendingPathComponent("logs", isDirectory: true)

for folder in [gameDir, logs] {
    try? files.createDirectory(at: folder, withIntermediateDirectories: true)
}
let note = documents.appendingPathComponent("Put the 26.3 folder here.txt")
if !files.fileExists(atPath: resources.appendingPathComponent("horizon-prepare.json").path) {
    try? """
    CryoxideMC needs the game files prepared on your PC, in a folder called 26.3.
    Copy that folder into this folder (On My iPhone > CryoxideMC), next to this note,
    then open CryoxideMC again. The files are only for you: don't share them.
    """.write(to: note, atomically: true, encoding: .utf8)
} else {
    try? files.removeItem(at: note)
}

// The saved Microsoft sign-in, refreshed in the background; Horizon gets it when it's back.
Account.shared.restore()
LauncherOverlay.showWhenReady()

let arguments = ["--resources", resources.path, "--game-dir", gameDir.path, "--home", logs.path]
exit(cryoxide_horizon_main(arguments.joined(separator: "\u{1f}")))
