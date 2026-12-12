// CryoxideMC's first-launch setup, with no PC: after Microsoft sign-in (which proves the player
// owns Minecraft), download Minecraft: Java Edition from Mojang's own servers, as every launcher
// does, then run Horizon's preparer on the phone to make the game files. The preparer's Java
// steps run in the app (OpenJDK Mobile, an interpreter: no JIT), once; the game itself is Rust.
import CryptoKit
import os
import SwiftUI
import UIKit

// MARK: Where setup works

enum SetupPaths {
    static let base = documents.appendingPathComponent("setup", isDirectory: true)
    /// Minecraft as the official launcher lays it out: versions/, libraries/, assets/.
    static let minecraft = base.appendingPathComponent("minecraft", isDirectory: true)
    static let serverJar = minecraft.appendingPathComponent("server.jar")
    /// The preparer's folder: the copy shipped with the app, and its scratch files (.local).
    static let root = base.appendingPathComponent("root", isDirectory: true)
    static let temp = base.appendingPathComponent("tmp", isDirectory: true)
    static let bundledRoot = Bundle.main.bundleURL.appendingPathComponent("prepare-root", isDirectory: true)
    /// Here while the game files are being made: the app doesn't start the game with them yet.
    static let incomplete = resourceCandidates[0].appendingPathComponent(".cryoxide-setup-incomplete")
    /// Remembers completed setup stages so crashes resume where they left off.
    static let checkpoint = base.appendingPathComponent("checkpoint.json")
}

/// Persisted setup progress so a crash in Step 3 never forces re-downloading Step 2.
struct SetupCheckpoint: Codable {
    var version: String
    var downloadComplete: Bool
    var totalBytes: Int64
    var lastPrepareStep: String?
    var lastPrepareFraction: Double

    static func load() -> SetupCheckpoint? {
        guard let data = try? Data(contentsOf: SetupPaths.checkpoint) else { return nil }
        return try? JSONDecoder().decode(SetupCheckpoint.self, from: data)
    }

    func save() {
        try? FileManager.default.createDirectory(at: SetupPaths.base, withIntermediateDirectories: true)
        if let data = try? JSONEncoder().encode(self) {
            try? data.write(to: SetupPaths.checkpoint, options: .atomic)
        }
    }

    static func clear() {
        try? FileManager.default.removeItem(at: SetupPaths.checkpoint)
    }
}

/// What research-lock.json pins: the version, and the checksums the preparer accepts.
struct Pins {
    let version: String
    let client: String
    let server: String
    /// The version JSON's SHA-1 the preparer pins, and every one it accepts.
    let manifest: String?
    let manifests: Set<String>

    static func load() throws -> Pins {
        let data = try Data(contentsOf: SetupPaths.bundledRoot.appendingPathComponent("research-lock.json"))
        guard let lock = (try JSONSerialization.jsonObject(with: data) as? [String: Any])?["minecraft"] as? [String: Any],
              let version = lock["version"] as? String,
              let client = lock["client_sha1"] as? String,
              let server = lock["server_sha1"] as? String else {
            throw SetupError("This copy of CryoxideMC is missing its setup files. Reinstall the app.")
        }
        var manifests = Set(lock["accepted_manifest_sha1"] as? [String] ?? [])
        let pinned = lock["manifest_sha1"] as? String
        if let pinned { manifests.insert(pinned) }
        return Pins(version: version, client: client, server: server, manifest: pinned, manifests: manifests)
    }
}

struct SetupError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

// MARK: Download from Mojang

struct DownloadItem: Sendable {
    let url: URL
    let path: URL
    let sha1: String?
    let size: Int64
}

enum Mojang {
    static let manifest = URL(string: "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")!

    static func json(_ url: URL) async throws -> [String: Any] {
        let (data, _) = try await URLSession.shared.data(from: url)
        guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw SetupError("Mojang sent something unexpected (\(url.lastPathComponent)).")
        }
        return object
    }

    static func sha1(_ data: Data) -> String {
        Insecure.SHA1.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    /// Fetches `url` to `path`, checking its SHA-1, with a few tries.
    static func save(_ item: DownloadItem) async throws {
        var lastError: Error = SetupError("Couldn't download \(item.path.lastPathComponent).")
        for _ in 0..<4 {
            do {
                let (temporary, response) = try await URLSession.shared.download(from: item.url)
                if let http = response as? HTTPURLResponse, http.statusCode != 200 {
                    throw SetupError("Mojang answered \(http.statusCode) for \(item.path.lastPathComponent).")
                }
                if let expected = item.sha1 {
                    let data = try Data(contentsOf: temporary, options: .mappedIfSafe)
                    guard sha1(data) == expected else {
                        throw SetupError("\(item.path.lastPathComponent) arrived damaged.")
                    }
                }
                let files = FileManager.default
                try files.createDirectory(at: item.path.deletingLastPathComponent(), withIntermediateDirectories: true)
                try? files.removeItem(at: item.path)
                try files.moveItem(at: temporary, to: item.path)
                return
            } catch {
                lastError = error
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
        throw lastError
    }

    /// Everything to download for `pins.version`: the version's JSON and asset index are
    /// fetched first (they list the rest).
    static func plan(_ pins: Pins) async throws -> [DownloadItem] {
        let versionFolder = SetupPaths.minecraft.appendingPathComponent("versions/\(pins.version)", isDirectory: true)
        let versionJSON = versionFolder.appendingPathComponent("\(pins.version).json")
        // The version JSON the preparer pins, from Mojang's package store: Mojang republishes a
        // version's JSON now and then, and the preparer accepts only the ones it lists.
        var pinnedSaved = false
        if let existing = try? Data(contentsOf: versionJSON, options: .mappedIfSafe),
           pins.manifests.contains(sha1(existing)) {
            pinnedSaved = true
        }
        if !pinnedSaved,
           let pinned = pins.manifest,
           let url = URL(string: "https://piston-meta.mojang.com/v1/packages/\(pinned)/\(pins.version).json") {
            do {
                try await save(DownloadItem(url: url, path: versionJSON, sha1: pinned, size: 0))
                pinnedSaved = true
            } catch {
                Log.write("The pinned \(pins.version) JSON didn't download: \(error.localizedDescription)", file: "setup.txt")
            }
        }
        if !pinnedSaved {
            let listing = try await json(manifest)
            guard let entry = (listing["versions"] as? [[String: Any]])?.first(where: { $0["id"] as? String == pins.version }),
                  let url = (entry["url"] as? String).flatMap(URL.init(string:)),
                  let sha = entry["sha1"] as? String else {
                throw SetupError("Mojang doesn't list Minecraft \(pins.version).")
            }
            if !pins.manifests.contains(sha) {
                Log.write("Mojang's \(pins.version) JSON \(sha) isn't one the preparer lists", file: "setup.txt")
            }
            try await save(DownloadItem(url: url, path: versionJSON, sha1: sha, size: 0))
        }
        guard let version = try JSONSerialization.jsonObject(with: Data(contentsOf: versionJSON)) as? [String: Any],
              let downloads = version["downloads"] as? [String: Any] else {
            throw SetupError("Minecraft \(pins.version)'s file list didn't read.")
        }
        var items: [DownloadItem] = []
        func add(_ info: [String: Any]?, to path: URL, sha1 pinned: String? = nil) {
            guard let info, let url = (info["url"] as? String).flatMap(URL.init(string:)) else { return }
            let size = (info["size"] as? NSNumber)?.int64Value ?? 0
            items.append(DownloadItem(url: url, path: path, sha1: pinned ?? info["sha1"] as? String, size: size))
        }
        add(downloads["client"] as? [String: Any], to: versionFolder.appendingPathComponent("\(pins.version).jar"), sha1: pins.client)
        add(downloads["server"] as? [String: Any], to: SetupPaths.serverJar, sha1: pins.server)
        // Every library, whatever system its rules name: the preparer checks the ones it uses.
        for library in version["libraries"] as? [[String: Any]] ?? [] {
            guard let artifact = (library["downloads"] as? [String: Any])?["artifact"] as? [String: Any],
                  let path = artifact["path"] as? String, !path.contains("..") else { continue }
            add(artifact, to: SetupPaths.minecraft.appendingPathComponent("libraries/\(path)"))
        }
        guard let index = version["assetIndex"] as? [String: Any],
              let id = index["id"] as? String,
              let indexURL = (index["url"] as? String).flatMap(URL.init(string:)) else {
            throw SetupError("Minecraft \(pins.version) names no assets.")
        }
        let indexPath = SetupPaths.minecraft.appendingPathComponent("assets/indexes/\(id).json")
        let expectedIndexSha = index["sha1"] as? String
        let indexAlreadyValid: Bool = {
            guard let data = try? Data(contentsOf: indexPath, options: .mappedIfSafe) else { return false }
            if let expected = expectedIndexSha { return sha1(data) == expected }
            return !data.isEmpty
        }()
        if !indexAlreadyValid {
            try await save(DownloadItem(url: indexURL, path: indexPath, sha1: expectedIndexSha, size: 0))
        }
        guard let objects = (try JSONSerialization.jsonObject(with: Data(contentsOf: indexPath)) as? [String: Any])?["objects"] as? [String: [String: Any]] else {
            throw SetupError("Minecraft's asset list didn't read.")
        }
        var seen = Set<String>()
        for object in objects.values {
            guard let hash = object["hash"] as? String, hash.count == 40, seen.insert(hash).inserted else { continue }
            let prefix = String(hash.prefix(2))
            items.append(DownloadItem(
                url: URL(string: "https://resources.download.minecraft.net/\(prefix)/\(hash)")!,
                path: SetupPaths.minecraft.appendingPathComponent("assets/objects/\(prefix)/\(hash)"),
                sha1: hash,
                size: (object["size"] as? NSNumber)?.int64Value ?? 0))
        }
        return items
    }
}

// MARK: The setup's state

private let prepareListener: @convention(c) (Int32, Float, UnsafePointer<CChar>?) -> Void = { kind, fraction, text in
    let line = text.map { String(cString: $0) } ?? ""
    if !line.isEmpty { Log.write(line, file: "setup.txt") }
    Task { @MainActor in SetupModel.shared.heard(kind: kind, fraction: fraction, line: line) }
}

@MainActor
final class SetupModel: ObservableObject {
    static let shared = SetupModel()

    enum Phase: Equatable {
        case waiting, downloading, preparing, finished
        case failed(String)
    }

    @Published var phase: Phase = .waiting
    @Published var downloaded: Int64 = 0
    @Published var total: Int64 = 0
    @Published var prepared: Double = 0
    @Published var line = ""
    /// Step 2 (Download) already finished and is verified on disk: skip straight to Step 3.
    @Published var downloadDone = false
    /// Live available memory (MB) reported by iOS while setup is running.
    @Published var availableMemoryMB = SetupDiag.availableMemoryMB()
    /// Setup ran before and was cut short: the button says Continue.
    @Published var resumable = FileManager.default.fileExists(atPath: SetupPaths.base.path)

    private var activeCheckpoint: SetupCheckpoint?
    private var memoryWatchTask: Task<Void, Never>?

    init() {
        SetupDiag.watchMemoryWarnings()
        restoreCheckpoint()
        if let failure = SetupGuard.lastRunFailure() { phase = .failed(failure) }
    }

    private func restoreCheckpoint() {
        guard let cp = SetupCheckpoint.load(),
              let pins = try? Pins.load(),
              cp.version == pins.version,
              isDownloadValidOnDisk(for: pins) else {
            return
        }
        activeCheckpoint = cp
        downloadDone = cp.downloadComplete
        if cp.downloadComplete {
            total = cp.totalBytes
            downloaded = cp.totalBytes
            prepared = cp.lastPrepareFraction
            if let last = cp.lastPrepareStep { line = last }
            resumable = true
        }
    }

    private func isDownloadValidOnDisk(for pins: Pins) -> Bool {
        let fm = FileManager.default
        let clientJar = SetupPaths.minecraft.appendingPathComponent("versions/\(pins.version)/\(pins.version).jar")
        let versionJSON = SetupPaths.minecraft.appendingPathComponent("versions/\(pins.version)/\(pins.version).json")
        return fm.fileExists(atPath: clientJar.path)
            && fm.fileExists(atPath: SetupPaths.serverJar.path)
            && fm.fileExists(atPath: versionJSON.path)
    }

    var working: Bool { phase == .downloading || phase == .preparing }

    func resetSetup() {
        guard !working else { return }
        let fm = FileManager.default
        try? fm.removeItem(at: SetupPaths.base)
        try? fm.removeItem(at: SetupPaths.incomplete)
        SetupGuard.finish()
        activeCheckpoint = nil
        downloadDone = false
        downloaded = 0
        total = 0
        prepared = 0
        line = ""
        resumable = false
        phase = .waiting
        Log.write("Setup reset by user", file: "setup.txt")
    }

    func start() {
        guard !working else { return }
        guard Account.shared.name != nil else {
            phase = .failed("Sign in with your Microsoft account first: it shows Mojang you own Minecraft: Java Edition.")
            return
        }
        UIApplication.shared.isIdleTimerDisabled = true
        failure = nil
        Log.write("Setup started (build \(Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"))", file: "setup.txt")
        memoryWatchTask?.cancel()
        memoryWatchTask = Task { [weak self] in
            while !Task.isCancelled {
                self?.availableMemoryMB = SetupDiag.availableMemoryMB()
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
        Task {
            do {
                let pins = try Pins.load()
                if downloadDone && isDownloadValidOnDisk(for: pins) {
                    Log.write("Resuming at Step 3: Minecraft \(pins.version) already downloaded", file: "setup.txt")
                } else {
                    SetupGuard.begin("Step 2: downloading Minecraft files")
                    try await download(pins: pins)
                    let cp = SetupCheckpoint(
                        version: pins.version,
                        downloadComplete: true,
                        totalBytes: total,
                        lastPrepareStep: nil,
                        lastPrepareFraction: 0
                    )
                    cp.save()
                    activeCheckpoint = cp
                    downloadDone = true
                }
                SetupGuard.begin("Step 3: preparing game files")
                SetupDiag.mem("before prepare")
                try await prepare()
                SetupDiag.mem("after prepare")
                SetupGuard.finish()
                finish()
            } catch {
                SetupGuard.finish()
                Log.write("Setup stopped: \(error.localizedDescription)", file: "setup.txt")
                withAnimation(.spring(response: 0.5, dampingFraction: 0.85)) {
                    phase = .failed(error.localizedDescription)
                }
                resumable = true
            }
            memoryWatchTask?.cancel()
            memoryWatchTask = nil
            availableMemoryMB = SetupDiag.availableMemoryMB()
            UIApplication.shared.isIdleTimerDisabled = false
        }
    }

    private func download(pins: Pins) async throws {
        withAnimation(.spring(response: 0.5, dampingFraction: 0.85)) { phase = .downloading }
        line = "Checking downloaded files…"
        let all = try await Mojang.plan(pins)
        let missing = await Task.detached(priority: .userInitiated) {
            let fm = FileManager.default
            return all.filter { item in
                let size = (try? fm.attributesOfItem(atPath: item.path.path)[.size] as? NSNumber)?.int64Value
                return size == nil || (item.size > 0 && size != item.size)
            }
        }.value
        total = all.reduce(0) { $0 + $1.size }
        downloaded = total - missing.reduce(0) { $0 + $1.size }
        if missing.isEmpty {
            line = "All Minecraft \(pins.version) files already downloaded"
            downloaded = total
            return
        }
        line = "Downloading Minecraft \(pins.version) from Mojang (\(missing.count) files left)"
        try await withThrowingTaskGroup(of: Int64.self) { group in
            var next = missing.makeIterator()
            for _ in 0..<8 {
                guard let item = next.next() else { break }
                group.addTask { try await Mojang.save(item); return item.size }
            }
            while let size = try await group.next() {
                downloaded += size
                if let item = next.next() {
                    group.addTask { try await Mojang.save(item); return item.size }
                }
            }
        }
        downloaded = total
    }

    private func prepare() async throws {
        withAnimation(.spring(response: 0.5, dampingFraction: 0.85)) { phase = .preparing }
        prepared = activeCheckpoint?.lastPrepareFraction ?? 0
        line = "Getting ready…"
        try await Task.detached(priority: .userInitiated) {
            try Self.refreshRootOnDisk()
        }.value
        let files = FileManager.default
        let output = resourceCandidates[0]
        try files.createDirectory(at: output, withIntermediateDirectories: true)
        try files.createDirectory(at: SetupPaths.temp, withIntermediateDirectories: true)
        files.createFile(atPath: SetupPaths.incomplete.path, contents: Data())
        // Size Java's heap from what iOS actually allows this process right now (not total
        // physical RAM), leaving headroom for Metaspace, Zero interpreter stacks, and Rust.
        let availMB = Double(os_proc_available_memory()) / 1_048_576
        let heap = Int32(min(1024, max(512, availMB * 0.45)))
        Log.write("Preparing with Java heap \(heap) MB (available memory: \(Int(availMB)) MB)", file: "setup.txt")
        SetupDiag.write("PREPARE heap=\(heap)MB avail=\(Int(availMB))MB")
        SetupDiag.captureJVMStdio()
        let ok: Bool = await withCheckedContinuation { done in
            let thread = Thread {
                let result = cryoxide_prepare(
                    SetupPaths.root.path,
                    SetupPaths.minecraft.path,
                    SetupPaths.serverJar.path,
                    output.path,
                    SetupPaths.root.appendingPathComponent("cryoxide/host.jar").path,
                    SetupPaths.temp.path,
                    heap,
                    prepareListener)
                done.resume(returning: result)
            }
            thread.stackSize = 8 << 20
            thread.qualityOfService = .userInitiated
            thread.start()
        }
        if !ok {
            throw SetupError(failure ?? "Setup stopped. The log is in Files › CryoxideMC › logs › setup.txt.")
        }
    }

    private var failure: String?

    /// The preparer's folder from the app, over any older copy (its scratch files stay).
    private nonisolated static func refreshRootOnDisk() throws {
        let files = FileManager.default
        try files.createDirectory(at: SetupPaths.root, withIntermediateDirectories: true)
        for name in try files.contentsOfDirectory(atPath: SetupPaths.bundledRoot.path) {
            let target = SetupPaths.root.appendingPathComponent(name)
            try? files.removeItem(at: target)
            try files.copyItem(at: SetupPaths.bundledRoot.appendingPathComponent(name), to: target)
        }
        let magic = Data([0xCA, 0xFE, 0xBA, 0xBE])
        if let walk = files.enumerator(at: SetupPaths.root, includingPropertiesForKeys: nil) {
            for case let url as URL in walk where url.pathExtension == "class" {
                guard let h = try? FileHandle(forUpdating: url) else { continue }
                defer { try? h.close() }
                if (try? h.read(upToCount: 4)) == Data(count: 4) {
                    try h.seek(toOffset: 0)
                    try h.write(contentsOf: magic)
                }
            }
        }
    }

    fileprivate func heard(kind: Int32, fraction: Float, line: String) {
        switch kind {
        case 1:
            let next = Double(fraction)
            withAnimation(.easeOut(duration: 0.4)) { prepared = next }
            if var cp = activeCheckpoint, abs(next - cp.lastPrepareFraction) >= 0.05 {
                cp.lastPrepareFraction = next
                cp.save()
                activeCheckpoint = cp
            }
        case 2:
            failure = line
        default:
            if !line.isEmpty {
                self.line = line
                SetupGuard.begin("Step 3: \(line)")
                if var cp = activeCheckpoint, cp.lastPrepareStep != line {
                    cp.lastPrepareStep = line
                    cp.save()
                    activeCheckpoint = cp
                }
            }
        }
    }

    private func finish() {
        let files = FileManager.default
        try? files.removeItem(at: SetupPaths.incomplete)
        // Minecraft's download and the preparer's scratch: about a gigabyte no longer needed.
        try? files.removeItem(at: SetupPaths.base)
        activeCheckpoint = nil
        downloadDone = false
        Log.write("Setup finished", file: "setup.txt")
        resumable = false
        withAnimation(.spring(response: 0.6, dampingFraction: 0.8)) { phase = .finished }
    }
}

// MARK: The setup panel

/// First-time setup, on the Play page beside the hero (whose big button starts, continues or
/// finishes it): the three steps as a timeline, live progress, errors, and starting over.
struct SetupPanel: View {
    @ObservedObject private var setup = SetupModel.shared
    @ObservedObject private var account = AccountModel.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var showPC = false
    @State private var signInProblem: String?
    @State private var confirmReset = false

    var body: some View {
        VStack(spacing: 12) {
            header
            steps
            progress
            if setup.resumable && !setup.working && setup.phase != .finished {
                resetButton
            }
            if setup.phase != .finished {
                pcInstead
            }
        }
        .animation(Brand.spring(reduceMotion), value: setup.phase)
        .animation(Brand.spring(reduceMotion), value: setup.downloadDone)
        .alert("Sign-in problem", isPresented: Binding(get: { signInProblem != nil }, set: { if !$0 { signInProblem = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(signInProblem ?? "")
        }
    }

    private var header: some View {
        HStack(spacing: 12) {
            IconTile(symbol: setup.phase == .finished ? "checkmark.circle.fill" : "shippingbox.fill",
                     color: setup.phase == .finished ? .green : Brand.orange, size: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text(setup.phase == .finished ? "Minecraft is ready" : "First-time setup")
                    .font(.headline)
                Text(setup.phase == .finished
                     ? "Close CryoxideMC, open it again and tap Start."
                     : "Downloads Minecraft: Java Edition 26.3 from Mojang and prepares it right here. No PC needed.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 4)
        .accessibilityElement(children: .combine)
    }

    // MARK: Steps

    private enum StepState { case waiting, current, working, done }

    private func state(of phase: SetupModel.Phase) -> StepState {
        if setup.phase == .finished { return .done }
        if phase == .downloading && setup.downloadDone { return .done }
        let order: [SetupModel.Phase] = [.downloading, .preparing, .finished]
        let current = order.firstIndex(of: setup.phase)
        let mine = order.firstIndex(of: phase)!
        guard let current else { return .waiting }
        if current > mine { return .done }
        return current == mine ? .working : .waiting
    }

    private var steps: some View {
        VStack(spacing: 0) {
            step(1, "Sign in with Microsoft",
                 detail: account.name.map { "Signed in as \($0)" } ?? "Shows Mojang you own Minecraft: Java Edition",
                 symbol: "person.crop.circle", state: account.name != nil ? .done : .current, last: false)
            step(2, "Download from Mojang", detail: downloadDetail,
                 symbol: "arrow.down.circle", state: state(of: .downloading), last: false)
            step(3, "Prepare on this device", detail: prepareDetail,
                 symbol: "gearshape.2", state: state(of: .preparing), last: true)
        }
        .launcherCard(radius: 20, padding: 12)
    }

    private func color(for state: StepState) -> Color {
        switch state {
        case .done: return .green
        case .waiting: return .secondary
        case .current, .working: return Brand.orange
        }
    }

    private func step(_ number: Int, _ title: String, detail: String, symbol: String, state: StepState, last: Bool) -> some View {
        HStack(alignment: .top, spacing: 12) {
            ZStack {
                    Circle()
                        .fill(color(for: state).opacity(state == .waiting ? 0.12 : 0.18))
                    if state == .working {
                        ProgressView().controlSize(.small).tint(Brand.orange)
                    } else {
                        Image(systemName: state == .done ? "checkmark" : symbol)
                            .font(.system(size: 14, weight: .bold))
                            .foregroundStyle(color(for: state))
                            .transition(.scale.combined(with: .opacity))
                            .id(state == .done)
                    }
                }
            .frame(width: 32, height: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(state == .waiting ? .secondary : .primary)
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .contentTransition(.numericText())
                    .animation(.easeOut(duration: 0.3), value: detail)
            }
            .padding(.top, 6)
            .padding(.bottom, last ? 0 : 10)
            Spacer(minLength: 0)
            if number == 1 && account.name == nil {
                Button {
                    account.signingIn = true
                    Account.shared.signIn { error in
                        account.signingIn = false
                        signInProblem = error
                    }
                } label: {
                    if account.signingIn { ProgressView().controlSize(.small) } else { Text("Sign in") }
                }
                .buttonStyle(.bordered)
                .buttonBorderShape(.capsule)
                .controlSize(.small)
                .disabled(account.signingIn)
                .padding(.top, 3)
            }
        }
        .background(alignment: .topLeading) {
            // The line down to the next step.
            if !last {
                Capsule()
                    .fill(state == .done ? Color.green.opacity(0.5) : Color.primary.opacity(0.1))
                    .frame(width: 2)
                    .frame(maxHeight: .infinity)
                    .padding(.top, 35)
                    .padding(.bottom, 3)
                    .padding(.leading, 15)
            }
        }
        .animation(Brand.spring(reduceMotion), value: state)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Step \(number): \(title). \(detail)")
    }

    private var downloadDetail: String {
        if setup.downloadDone {
            if setup.total > 0 {
                let format = ByteCountFormatter()
                format.countStyle = .file
                return "Downloaded (\(format.string(fromByteCount: setup.total))) · saved on this device"
            }
            return "Downloaded · saved on this device"
        }
        guard setup.total > 0 else { return "About 1 GB: the game, its libraries, textures and sounds" }
        let format = ByteCountFormatter()
        format.countStyle = .file
        return "\(format.string(fromByteCount: setup.downloaded)) of \(format.string(fromByteCount: setup.total))"
    }

    private var prepareDetail: String {
        switch setup.phase {
        case .preparing: return "\(Int(setup.prepared * 100))% · runs once, can take a while"
        case .finished: return "Done"
        default: return "Runs once. Keep CryoxideMC open while it works."
        }
    }

    // MARK: Progress and errors

    private var fraction: Double {
        setup.phase == .downloading
            ? (setup.total > 0 ? Double(setup.downloaded) / Double(setup.total) : 0)
            : setup.prepared
    }

    private var memoryPill: some View {
        HStack(spacing: 6) {
            Circle()
                .fill(setup.availableMemoryMB < 300 ? Color.red : setup.availableMemoryMB < 700 ? Color.orange : Color.green)
                .frame(width: 7, height: 7)
            Text("Free RAM: \(setup.availableMemoryMB) MB")
                .font(.caption2.weight(.medium).monospacedDigit())
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(Color.primary.opacity(0.06), in: Capsule())
    }

    @ViewBuilder private var progress: some View {
        if setup.working {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .firstTextBaseline) {
                    Text(setup.phase == .downloading ? "Downloading" : "Preparing")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text("\(Int(fraction * 100))%")
                        .font(.subheadline.weight(.semibold).monospacedDigit())
                        .foregroundStyle(Brand.orange)
                        .contentTransition(.numericText())
                        .animation(.easeOut(duration: 0.3), value: Int(fraction * 100))
                }
                SmoothProgressBar(value: fraction)
                Text(setup.line)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Label("Keep CryoxideMC open and your device charging. Leaving the app pauses setup.", systemImage: "bolt.fill")
                    .font(.caption)
                    .foregroundStyle(Brand.orange)
                memoryPill
            }
            .launcherCard(radius: 20, padding: 14)
            .transition(.opacity.combined(with: .move(edge: .top)))
        }
        if case .failed(let message) = setup.phase {
            VStack(alignment: .leading, spacing: 10) {
                Label(message, systemImage: "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(.red)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 10) {
                    ShareLink(item: SetupLogExport(), preview: SharePreview("CryoxideMC Setup Log")) {
                        Label("Share setup log", systemImage: "square.and.arrow.up")
                            .font(.caption.weight(.medium))
                    }
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.capsule)
                    .controlSize(.small)
                    Spacer(minLength: 0)
                    memoryPill
                }
            }
            .launcherCard(tint: .red, radius: 18, padding: 12)
            .transition(.opacity.combined(with: .scale(scale: 0.97)))
        }
    }

    private var resetButton: some View {
        Button(role: .destructive) {
            confirmReset = true
        } label: {
            Label("Start over (clear downloads)", systemImage: "trash")
                .font(.footnote.weight(.medium))
        }
        .buttonStyle(.borderless)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 6)
        .confirmationDialog("Clear downloaded setup files?", isPresented: $confirmReset, titleVisibility: .visible) {
            Button("Clear downloads and start over", role: .destructive) { setup.resetSetup() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This deletes the downloaded Minecraft files and scratch data so setup can start from Step 2.")
        }
    }

    private var pcInstead: some View {
        DisclosureGroup(isExpanded: $showPC.animation(Brand.spring(reduceMotion))) {
            Text("""
            On a computer, prepare Minecraft: Java Edition 26.3 with the game engine's PC launcher, then \
            copy its prepared 26.3 folder into Files › On My iPhone › CryoxideMC, and open CryoxideMC again.
            """)
            .font(.footnote)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.top, 6)
        } label: {
            Label("Have a PC? Copy the game files instead", systemImage: "desktopcomputer")
                .font(.footnote.weight(.medium))
                .foregroundStyle(.primary)
        }
        .tint(.secondary)
        .launcherCard(radius: 16, padding: 12)
    }
}
