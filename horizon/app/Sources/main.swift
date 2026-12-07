// CryoxideMC with the new engine. The game engine's window becomes the app: the
// launcher (HomeView) is laid over its title screen (see HorizonBridge.swift).
// Without the game files prepared on a PC, a setup screen asks for them first.
import UIKit

let paths = GamePaths.shared
paths.makeFolders()

if paths.hasGameFiles {
    // The saved sign-in, refreshed in the background; the engine gets it when it's back.
    Engine.shared.signInSilently()
    exit(cryoxide_horizon_main(paths.arguments.joined(separator: "\u{1f}")))
} else {
    exit(UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(SetupAppDelegate.self)))
}
