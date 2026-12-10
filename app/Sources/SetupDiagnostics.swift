import SwiftUI
import UIKit
import UniformTypeIdentifiers
import os

enum SetupDiag {
    static let logURL = FileManager.default
        .urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("setup_diag.log")

    static func write(_ text: String) {
        let line = "\(ISO8601DateFormatter().string(from: Date())) \(text)\n"
        if let handle = try? FileHandle(forWritingTo: logURL) {
            handle.seekToEndOfFile()
            handle.write(Data(line.utf8))
            try? handle.synchronize()
            try? handle.close()
        } else {
            try? line.write(to: logURL, atomically: true, encoding: .utf8)
        }
    }

    static func availableMemoryMB() -> Int {
        Int(Double(os_proc_available_memory()) / 1_048_576)
    }

    static func mem(_ tag: String) {
        let mb = availableMemoryMB()
        write("MEM \(tag): \(mb) MB available")
    }

    /// Combines setup.txt, setup_diag.log, jvm_stdio.txt, and hs_err.log into a single shareable file in tmp.
    static func combinedLogURL() -> URL {
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("cryoxide-setup-log.txt")
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let setupLog = docs.appendingPathComponent("logs/setup.txt")
        let jvmStdio = docs.appendingPathComponent("logs/jvm_stdio.txt")
        let hsErr = docs.appendingPathComponent("logs/hs_err.log")
        var parts: [String] = []
        let short = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        parts.append("CryoxideMC \(short) (build \(build)) · Free memory: \(availableMemoryMB()) MB")
        if let diag = try? String(contentsOf: logURL, encoding: .utf8), !diag.isEmpty {
            parts.append("=== setup_diag.log ===\n" + diag)
        }
        if let setup = try? String(contentsOf: setupLog, encoding: .utf8), !setup.isEmpty {
            parts.append("=== logs/setup.txt ===\n" + setup)
        }
        if let stdio = try? String(contentsOf: jvmStdio, encoding: .utf8), !stdio.isEmpty {
            // Keep the last 16 KB so the share sheet stays fast even if loadfunctions() is verbose.
            let tail = stdio.count > 16384 ? "...(truncated)...\n" + String(stdio.suffix(16384)) : stdio
            parts.append("=== logs/jvm_stdio.txt ===\n" + tail)
        }
        if let err = try? String(contentsOf: hsErr, encoding: .utf8), !err.isEmpty {
            let tail = err.count > 16384 ? String(err.prefix(16384)) + "\n...(truncated)..." : err
            parts.append("=== logs/hs_err.log ===\n" + tail)
        }
        if parts.count == 1 {
            parts.append("(No setup logs recorded yet.)")
        }
        try? parts.joined(separator: "\n\n").write(to: out, atomically: true, encoding: .utf8)
        return out
    }

    /// Redirects C stdout & stderr (unbuffered, shared FD via dup2) to logs/jvm_stdio.txt
    /// so any OpenJDK VM initialization error or fatal native output is preserved cleanly.
    static func captureJVMStdio() {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let logsDir = docs.appendingPathComponent("logs", isDirectory: true)
        try? FileManager.default.createDirectory(at: logsDir, withIntermediateDirectories: true)
        let stdioURL = logsDir.appendingPathComponent("jvm_stdio.txt")
        let hsErrURL = logsDir.appendingPathComponent("hs_err.log")
        try? FileManager.default.removeItem(at: stdioURL)
        try? FileManager.default.removeItem(at: hsErrURL)
        if freopen(stdioURL.path, "a", stdout) != nil {
            dup2(fileno(stdout), fileno(stderr))
            setvbuf(stdout, nil, _IONBF, 0)
            setvbuf(stderr, nil, _IONBF, 0)
        }
        let bundleLib = Bundle.main.bundleURL.appendingPathComponent("lib/lib/modules").path
        let exists = FileManager.default.fileExists(atPath: bundleLib)
        write("JVM_STDIO_CAPTURE path=\(stdioURL.path) modules_exists=\(exists)")
    }

    static func watchMemoryWarnings() {
        NotificationCenter.default.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification,
            object: nil, queue: .main
        ) { _ in
            mem("MEMORY WARNING")
        }
    }
}

/// Lazy Transferable wrapper so ShareLink only builds the combined log file when tapped.
struct SetupLogExport: Transferable {
    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(exportedContentType: .plainText) { _ in
            SentTransferredFile(SetupDiag.combinedLogURL())
        }
    }
}
