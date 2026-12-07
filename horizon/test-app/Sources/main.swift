// CryoxideMC Test: starts the new engine's game straight away.
//
// Put the prepared "26.3" folder from the PC into this app's folder (Files app:
// On My iPhone › CryoxideMC Test, or iTunes / Apple Devices file sharing on the
// PC). The game's window then becomes the app: this call doesn't return.
import Foundation

let files = FileManager.default
let documents = files.urls(for: .documentDirectory, in: .userDomainMask)[0]
let resources = documents.appendingPathComponent("26.3", isDirectory: true)
let gameDir = documents.appendingPathComponent("game", isDirectory: true)
let logs = documents.appendingPathComponent("logs", isDirectory: true)
for folder in [gameDir, logs] {
    try? files.createDirectory(at: folder, withIntermediateDirectories: true)
}

let note = documents.appendingPathComponent("Put the 26.3 folder here.txt")
if !files.fileExists(atPath: note.path) {
    try? """
    Copy the prepared 26.3 folder from your PC into this folder, next to this note.
    On the PC it's in:
    %APPDATA%\\horizon-launcher\\versions\\<version>\\.local\\horizon-client\\26.3

    Then open CryoxideMC Test again. Worlds go in "game", logs and crash reports in "logs".
    """.write(to: note, atomically: true, encoding: .utf8)
}

var arguments = [
    "--resources", resources.path,
    "--game-dir", gameDir.path,
    "--home", logs.path,
    "--render-distance", "6",
]
// A world name in "world.txt" opens that world straight away (handy for testing).
if let world = try? String(contentsOf: documents.appendingPathComponent("world.txt"), encoding: .utf8)
    .trimmingCharacters(in: .whitespacesAndNewlines), !world.isEmpty {
    arguments += ["--world", world]
}

exit(cryoxide_horizon_main(arguments.joined(separator: "\u{1f}")))
