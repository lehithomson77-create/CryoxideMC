// First start of the new engine without game files: asks for the "26.3" folder
// prepared on a PC, copies it in, then asks to reopen the app.
import SwiftUI
import UniformTypeIdentifiers
import UIKit

final class SetupAppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = UIHostingController(rootView: SetupView().tint(.orange))
        window.makeKeyAndVisible()
        self.window = window
        return true
    }
}

struct SetupView: View {
    @State private var picking = false
    @State private var copying = false
    @State private var done = false
    @State private var problem: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 14) {
                    Image("Gear").resizable().interpolation(.none).frame(width: 56, height: 56)
                    VStack(alignment: .leading) {
                        Text("Set up CryoxideMC").font(.title.bold())
                        Text("One time: the game files from your PC").foregroundStyle(.secondary)
                    }
                }
                if done {
                    Label("Game files are in. Close CryoxideMC and open it again to play.", systemImage: "checkmark.circle.fill")
                        .foregroundStyle(.green)
                    Button("Close CryoxideMC") { exit(0) }
                        .buttonStyle(.borderedProminent)
                } else {
                    Text("The new engine needs the game files that Horizon's launcher prepared on your PC, in a folder called 26.3. Copy that folder to your iPhone (iCloud Drive works), then choose it here.")
                    Button {
                        picking = true
                    } label: {
                        HStack {
                            Label("Choose the 26.3 folder", systemImage: "folder.badge.plus")
                            if copying {
                                ProgressView().padding(.leading, 6)
                            }
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(copying)
                    if let problem {
                        Text(problem).foregroundStyle(.red)
                    }
                    Text("Or put the folder in On My iPhone › CryoxideMC Test with the Files app, then open CryoxideMC again. The files are only for you: don't share them.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
            .padding(28)
            .frame(maxWidth: 640, alignment: .leading)
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result { copyIn(url) }
        }
    }

    private func copyIn(_ picked: URL) {
        problem = nil
        copying = true
        DispatchQueue.global(qos: .userInitiated).async {
            let message = Self.copy(picked)
            DispatchQueue.main.async {
                copying = false
                if let message { problem = message } else { done = true }
            }
        }
    }

    /// Copies the prepared folder (or the 26.3 folder inside the one picked) into Documents.
    private static func copy(_ picked: URL) -> String? {
        let scoped = picked.startAccessingSecurityScopedResource()
        defer { if scoped { picked.stopAccessingSecurityScopedResource() } }
        let files = FileManager.default
        let marker = "horizon-prepare.json"
        var source = picked
        if !files.fileExists(atPath: source.appendingPathComponent(marker).path) {
            let inner = picked.appendingPathComponent("26.3", isDirectory: true)
            guard files.fileExists(atPath: inner.appendingPathComponent(marker).path) else {
                return "That isn't the prepared 26.3 folder (it has no \(marker))."
            }
            source = inner
        }
        let target = GamePaths.shared.resources
        try? files.removeItem(at: target)
        do {
            try files.copyItem(at: source, to: target)
            return nil
        } catch {
            return "Couldn't copy the folder: \(error.localizedDescription)"
        }
    }
}
