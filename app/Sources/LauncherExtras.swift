// CryoxideMC launcher extras: player skin avatar, GitHub release update checker,
// and in-app storage / diagnostics manager.
import SwiftUI
import UIKit

// MARK: Player Skin Avatar

/// Displays the signed-in player's Minecraft head (pixel-crisp) with a graceful fallback.
struct PlayerAvatarView: View {
    let identifier: String
    var size: CGFloat = 44

    private var avatarURL: URL? {
        let clean = identifier.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty,
              let encoded = clean.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) else {
            return nil
        }
        return URL(string: "https://mc-heads.net/avatar/\(encoded)/128")
    }

    var body: some View {
        AsyncImage(url: avatarURL) { phase in
            switch phase {
            case .success(let image):
                image
                    .resizable()
                    .interpolation(.none)
                    .scaledToFill()
            default:
                ZStack {
                    Color.orange.opacity(0.15)
                    Image(systemName: "person.crop.circle.fill")
                        .font(.system(size: size * 0.6))
                        .foregroundStyle(.orange)
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: size * 0.22, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: size * 0.22, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }
}

// MARK: In-App Update Checker

struct ReleaseUpdate: Equatable {
    let tag: String
    let buildNumber: Int
    let url: URL
}

@MainActor
final class UpdateChecker: ObservableObject {
    static let shared = UpdateChecker()

    @Published var available: ReleaseUpdate?
    @Published var checking = false
    @Published var statusText: String?

    private var hasChecked = false

    private static let latestAPI = URL(string: "https://api.github.com/repos/lehithomson77-create/CryoxideMC/releases/latest")!

    var currentBuild: Int {
        Int(Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "") ?? 0
    }

    func checkIfNeeded() {
        guard !hasChecked else { return }
        hasChecked = true
        check(manual: false)
    }

    func check(manual: Bool) {
        guard !checking else { return }
        checking = true
        if manual { statusText = "Checking GitHub releases…" }
        Task {
            defer { checking = false }
            do {
                var req = URLRequest(url: Self.latestAPI)
                req.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
                req.setValue("CryoxideMC-iOS", forHTTPHeaderField: "User-Agent")
                let (data, response) = try await URLSession.shared.data(for: req)
                guard let http = response as? HTTPURLResponse, http.statusCode == 200,
                      let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let tag = json["tag_name"] as? String,
                      let html = json["html_url"] as? String,
                      let url = URL(string: html) else {
                    if manual { statusText = "Couldn't check for updates right now." }
                    return
                }
                let remoteBuild = Self.parseBuildNumber(from: tag)
                if remoteBuild > 0 && currentBuild > 0 && remoteBuild > currentBuild {
                    available = ReleaseUpdate(tag: tag, buildNumber: remoteBuild, url: url)
                    statusText = "Update available: \(tag)"
                } else {
                    available = nil
                    if manual { statusText = "You're up to date (build \(currentBuild))." }
                }
            } catch {
                if manual { statusText = "Update check failed: \(error.localizedDescription)" }
            }
        }
    }

    private static func parseBuildNumber(from tag: String) -> Int {
        let digits = tag.split(whereSeparator: { !$0.isNumber }).last
        return digits.flatMap { Int($0) } ?? 0
    }
}

// MARK: Storage Manager

struct StorageManagerView: View {
    @State private var gameFilesBytes: Int64 = 0
    @State private var worldsBytes: Int64 = 0
    @State private var setupCacheBytes: Int64 = 0
    @State private var logsBytes: Int64 = 0
    @State private var loading = true
    @State private var confirmClearSetup = false
    @State private var confirmClearLogs = false

    private var totalBytes: Int64 {
        gameFilesBytes + worldsBytes + setupCacheBytes + logsBytes
    }

    private func format(_ bytes: Int64) -> String {
        let formatter = ByteCountFormatter()
        formatter.countStyle = .file
        return formatter.string(fromByteCount: bytes)
    }

    var body: some View {
        List {
            Section {
                row("Prepared game files", bytes: gameFilesBytes, symbol: "shippingbox.fill", color: .orange)
                row("Worlds & game data", bytes: worldsBytes, symbol: "globe.americas.fill", color: .green)
                row("Setup downloads & cache", bytes: setupCacheBytes, symbol: "arrow.down.circle.fill", color: .blue)
                row("Logs & diagnostics", bytes: logsBytes, symbol: "doc.text.fill", color: .secondary)
            } header: {
                Text("Storage breakdown")
            } footer: {
                if loading {
                    Text("Calculating folder sizes…")
                } else {
                    Text("Total used by CryoxideMC: \(format(totalBytes))")
                }
            }

            Section {
                Button(role: .destructive) {
                    confirmClearSetup = true
                } label: {
                    Label("Clear setup downloads & cache", systemImage: "trash")
                }
                .disabled(setupCacheBytes == 0 || SetupModel.shared.working)
                .confirmationDialog("Clear setup downloads?", isPresented: $confirmClearSetup, titleVisibility: .visible) {
                    Button("Clear setup cache (\(format(setupCacheBytes)))", role: .destructive) {
                        SetupModel.shared.resetSetup()
                        refresh()
                    }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("Removes temporary Minecraft downloads and setup scratch files. Prepared game files and worlds are not touched.")
                }

                Button(role: .destructive) {
                    confirmClearLogs = true
                } label: {
                    Label("Clear logs", systemImage: "doc.badge.ellipsis")
                }
                .disabled(logsBytes == 0)
                .confirmationDialog("Clear diagnostic logs?", isPresented: $confirmClearLogs, titleVisibility: .visible) {
                    Button("Clear logs (\(format(logsBytes)))", role: .destructive) {
                        clearLogs()
                        refresh()
                    }
                    Button("Cancel", role: .cancel) {}
                }
            } header: {
                Text("Cleanup")
            }

            Section {
                ShareLink(item: SetupLogExport(), preview: SharePreview("CryoxideMC Setup Log")) {
                    Label("Share setup & diagnostic log", systemImage: "square.and.arrow.up")
                }
                HStack {
                    Label("Free memory now", systemImage: "memorychip")
                    Spacer()
                    Text("\(SetupDiag.availableMemoryMB()) MB")
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
            } header: {
                Text("Diagnostics")
            }
        }
        .navigationTitle("Storage & Logs")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { refresh() }
        .refreshable { await recalculate() }
    }

    private func row(_ title: String, bytes: Int64, symbol: String, color: Color) -> some View {
        HStack {
            Label {
                Text(title)
            } icon: {
                Image(systemName: symbol).foregroundStyle(color)
            }
            Spacer()
            if loading {
                ProgressView().controlSize(.small)
            } else {
                Text(format(bytes))
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }
        }
    }

    private func refresh() {
        Task { await recalculate() }
    }

    private func recalculate() async {
        loading = true
        let results = await Task.detached(priority: .utility) { () -> (Int64, Int64, Int64, Int64) in
            let gameSize = Self.folderSize(at: resources)
            let worldsSize = Self.folderSize(at: gameDir)
            let setupSize = Self.folderSize(at: SetupPaths.base)
            let logsSize = Self.folderSize(at: logs) + Self.fileSize(at: SetupDiag.logURL)
            return (gameSize, worldsSize, setupSize, logsSize)
        }.value
        gameFilesBytes = results.0
        worldsBytes = results.1
        setupCacheBytes = results.2
        logsBytes = results.3
        loading = false
    }

    private func clearLogs() {
        let fm = FileManager.default
        if let items = try? fm.contentsOfDirectory(at: logs, includingPropertiesForKeys: nil) {
            for item in items { try? fm.removeItem(at: item) }
        }
        try? fm.removeItem(at: SetupDiag.logURL)
    }

    private static func fileSize(at url: URL) -> Int64 {
        (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize).map(Int64.init) ?? 0
    }

    private static func folderSize(at url: URL) -> Int64 {
        let fm = FileManager.default
        guard fm.fileExists(atPath: url.path) else { return 0 }
        guard let enumerator = fm.enumerator(
            at: url,
            includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey],
            options: [.skipsHiddenFiles]
        ) else { return 0 }
        var total: Int64 = 0
        for case let fileURL as URL in enumerator {
            if let values = try? fileURL.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
               values.isRegularFile == true {
                total += Int64(values.fileSize ?? 0)
            }
        }
        return total
    }
}
