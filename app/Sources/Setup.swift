// CryoxideMC manual game-files import: players prepare Minecraft: Java Edition 26.3
// with Horizon's launcher on a computer and import the resulting `26.3` folder
// (containing `horizon-resources.json`) via the iOS folder picker or Files app.
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// MARK: Where setup / import works

enum SetupPaths {
    static let base = documents.appendingPathComponent("setup", isDirectory: true)
    /// Present while files are being copied so the app never launches half-copied data.
    static let incomplete = resourceCandidates[0].appendingPathComponent(".cryoxide-setup-incomplete")
}

struct SetupError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

// MARK: Import state

@MainActor
final class SetupModel: ObservableObject {
    static let shared = SetupModel()

    enum Phase: Equatable {
        case waiting, importing, finished
        case failed(String)
    }

    @Published var phase: Phase = .waiting
    @Published var progress: Double = 0
    @Published var line = ""
    /// Kept for compatibility with PlayTab / StorageManagerView.
    @Published var downloadDone = false
    @Published var resumable = false

    var working: Bool { phase == .importing }

    func resetSetup() {
        guard !working else { return }
        let fm = FileManager.default
        try? fm.removeItem(at: SetupPaths.base)
        try? fm.removeItem(at: SetupPaths.incomplete)
        SetupGuard.finish()
        progress = 0
        line = ""
        phase = .waiting
    }

    /// Checks whether the user already dropped `26.3` into Files › On My iPhone › CryoxideMC.
    func recheckFilesApp() {
        guard !working else { return }
        if findGameFiles() != nil {
            try? FileManager.default.removeItem(at: SetupPaths.base)
            SetupGuard.finish()
            withAnimation(.spring(response: 0.5, dampingFraction: 0.85)) {
                phase = .finished
            }
        } else {
            withAnimation(.spring(response: 0.4, dampingFraction: 0.85)) {
                phase = .failed("No valid 26.3 folder found in Files › On My iPhone › CryoxideMC yet. Make sure horizon-resources.json is inside it.")
            }
        }
    }

    /// Copies a user-selected `26.3` folder from the iOS Files picker into Documents/26.3.
    func importFolder(from pickedURL: URL) {
        guard !working else { return }
        UIApplication.shared.isIdleTimerDisabled = true
        withAnimation(.spring(response: 0.45, dampingFraction: 0.85)) {
            phase = .importing
        }
        progress = 0
        line = "Checking selected folder…"

        Task {
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            do {
                try await copyValidatedFolder(from: pickedURL)
                withAnimation(.spring(response: 0.6, dampingFraction: 0.8)) {
                    phase = .finished
                }
            } catch {
                try? FileManager.default.removeItem(at: SetupPaths.incomplete)
                Log.write("Import failed: \(error.localizedDescription)", file: "setup.txt")
                withAnimation(.spring(response: 0.45, dampingFraction: 0.85)) {
                    phase = .failed(error.localizedDescription)
                }
            }
        }
    }

    private func copyValidatedFolder(from pickedURL: URL) async throws {
        let dest = resourceCandidates[0]
        let incompleteURL = SetupPaths.incomplete
        let setupBase = SetupPaths.base

        try await Task.detached(priority: .userInitiated) {
            let scoped = pickedURL.startAccessingSecurityScopedResource()
            defer { if scoped { pickedURL.stopAccessingSecurityScopedResource() } }

            let fm = FileManager.default
            guard let source = Self.locatePreparedFolder(inside: pickedURL, fm: fm) else {
                throw SetupError("That folder doesn't contain horizon-resources.json. Select the prepared 26.3 folder from Horizon's launcher.")
            }

            // If the user selected Documents/26.3 itself, it's already in place.
            let stdSrc = source.standardizedFileURL.resolvingSymlinksInPath()
            let stdDst = dest.standardizedFileURL.resolvingSymlinksInPath()
            if stdSrc == stdDst {
                try? fm.removeItem(at: incompleteURL)
                try? fm.removeItem(at: setupBase)
                return
            }

            await MainActor.run {
                SetupModel.shared.line = "Scanning files…"
            }

            var filesToCopy: [(src: URL, rel: String)] = []
            if let enumerator = fm.enumerator(
                at: source,
                includingPropertiesForKeys: [.isDirectoryKey],
                options: [.skipsPackageDescendants]
            ) {
                let basePath = source.standardizedFileURL.path
                for case let itemURL as URL in enumerator {
                    let isDir = (try? itemURL.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? false
                    if isDir { continue }
                    let full = itemURL.standardizedFileURL.path
                    guard full.hasPrefix(basePath) else { continue }
                    let rel = String(full.dropFirst(basePath.count)).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
                    if !rel.isEmpty {
                        filesToCopy.append((itemURL, rel))
                    }
                }
            }

            guard !filesToCopy.isEmpty else {
                throw SetupError("The selected folder appears to be empty.")
            }

            try? fm.removeItem(at: dest)
            try fm.createDirectory(at: dest, withIntermediateDirectories: true)
            fm.createFile(atPath: incompleteURL.path, contents: Data())

            let total = filesToCopy.count
            for (idx, entry) in filesToCopy.enumerated() {
                let target = dest.appendingPathComponent(entry.rel)
                try fm.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
                try? fm.removeItem(at: target)
                try fm.copyItem(at: entry.src, to: target)

                if idx % 25 == 0 || idx + 1 == total {
                    let frac = Double(idx + 1) / Double(total)
                    let label = "Copying game files (\(idx + 1) of \(total))…"
                    await MainActor.run {
                        SetupModel.shared.progress = frac
                        SetupModel.shared.line = label
                    }
                }
            }

            try? fm.removeItem(at: incompleteURL)
            try? fm.removeItem(at: setupBase)
            SetupGuard.finish()
            Log.write("Imported 26.3 manually (\(total) files)", file: "setup.txt")
        }.value
    }

    private nonisolated static func locatePreparedFolder(inside root: URL, fm: FileManager) -> URL? {
        let candidates = [
            root,
            root.appendingPathComponent("26.3", isDirectory: true),
            root.appendingPathComponent("horizon-client/26.3", isDirectory: true),
            root.appendingPathComponent(".local/horizon-client/26.3", isDirectory: true),
        ]
        return candidates.first {
            fm.fileExists(atPath: $0.appendingPathComponent("horizon-resources.json").path)
        }
    }
}

// MARK: Manual Import Screen

struct SetupView: View {
    @ObservedObject private var setup = SetupModel.shared
    @Environment(\.dismiss) private var dismiss
    @State private var pickerOpen = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 22) {
                    header

                    VStack(spacing: 0) {
                        stepRow(1, "Prepare on your PC or Mac",
                                detail: "Run Horizon's launcher for Minecraft 26.3, then find its prepared 26.3 folder (with horizon-resources.json inside).",
                                symbol: "desktopcomputer")
                        Divider().padding(.leading, 60)
                        stepRow(2, "Transfer 26.3 to your iPhone",
                                detail: "Send the 26.3 folder via AirDrop, iCloud Drive, or Apple Devices / Finder into On My iPhone › CryoxideMC.",
                                symbol: "folder.badge.plus")
                        Divider().padding(.leading, 60)
                        stepRow(3, "Import into CryoxideMC",
                                detail: "Tap Import 26.3 folder below, or tap Check Files app if you copied it straight into CryoxideMC.",
                                symbol: "checkmark.seal")
                    }
                    .background(Color(.secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 18, style: .continuous))

                    statusArea
                    actions
                }
                .frame(maxWidth: 620)
                .frame(maxWidth: .infinity)
                .padding(24)
            }
            .background(Color(.systemGroupedBackground))
            .navigationTitle("Import Game Files")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .navigationBarTrailing) {
                    Button("Close") { dismiss() }.disabled(setup.working)
                }
            }
            .fileImporter(
                isPresented: $pickerOpen,
                allowedContentTypes: [.folder],
                allowsMultipleSelection: false
            ) { result in
                switch result {
                case .success(let urls):
                    if let first = urls.first {
                        setup.importFolder(from: first)
                    }
                case .failure(let error):
                    setup.phase = .failed(error.localizedDescription)
                }
            }
        }
        .interactiveDismissDisabled(setup.working)
    }

    private var header: some View {
        VStack(spacing: 8) {
            Image(systemName: setup.phase == .finished ? "checkmark.circle.fill" : "folder.fill.badge.plus")
                .font(.system(size: 50, weight: .semibold))
                .foregroundStyle(setup.phase == .finished ? Color.green : Color.orange)
                .accessibilityHidden(true)
            Text(setup.phase == .finished ? "Minecraft 26.3 is ready" : "Import Minecraft 26.3")
                .font(.title2.bold())
            Text(setup.phase == .finished
                 ? "Close CryoxideMC and open it again to start playing."
                 : "CryoxideMC uses the prepared 26.3 folder from Horizon's PC/Mac launcher. No Mojang files are included in the app.")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
        .padding(.top, 4)
    }

    private func stepRow(_ number: Int, _ title: String, detail: String, symbol: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            ZStack {
                Circle()
                    .fill(setup.phase == .finished ? Color.green.opacity(0.18) : Color.orange.opacity(0.18))
                    .frame(width: 36, height: 36)
                Image(systemName: setup.phase == .finished ? "checkmark" : symbol)
                    .font(.system(size: 15, weight: .bold))
                    .foregroundStyle(setup.phase == .finished ? Color.green : Color.orange)
            }
            VStack(alignment: .leading, spacing: 3) {
                Text("\(number). \(title)").font(.body.weight(.semibold))
                Text(detail).font(.footnote).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
    }

    @ViewBuilder private var statusArea: some View {
        if setup.working {
            VStack(alignment: .leading, spacing: 8) {
                ProgressView(value: setup.progress)
                    .tint(.orange)
                Text(setup.line)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
            }
            .padding(14)
            .background(Color(.secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        }
        if case .failed(let message) = setup.phase {
            Label(message, systemImage: "exclamationmark.triangle.fill")
                .font(.footnote)
                .foregroundStyle(.red)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
                .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
    }

    @ViewBuilder private var actions: some View {
        if setup.phase == .finished {
            Button {
                exit(0)
            } label: {
                Label("Close CryoxideMC", systemImage: "arrow.clockwise")
                    .font(.headline)
                    .frame(minWidth: 240)
                    .padding(.vertical, 4)
            }
            .prominentButton()
            .controlSize(.large)
            Text("Then open CryoxideMC again from your Home Screen.")
                .font(.footnote)
                .foregroundStyle(.secondary)
        } else {
            VStack(spacing: 10) {
                Button {
                    pickerOpen = true
                } label: {
                    Label("Import 26.3 folder", systemImage: "folder.badge.plus")
                        .font(.headline)
                        .frame(minWidth: 240)
                        .padding(.vertical, 4)
                }
                .prominentButton()
                .controlSize(.large)
                .disabled(setup.working)

                Button {
                    setup.recheckFilesApp()
                } label: {
                    Label("Already copied via Files app? Check now", systemImage: "arrow.clockwise")
                        .font(.footnote.weight(.medium))
                }
                .buttonStyle(.bordered)
                .disabled(setup.working)
            }
        }
    }
}
