import UIKit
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

    /// Combines setup.txt and setup_diag.log into a single shareable file in tmp.
    static func combinedLogURL() -> URL {
        let out = FileManager.default.temporaryDirectory.appendingPathComponent("cryoxide-setup-log.txt")
        let setupLog = FileManager.default
            .urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("logs/setup.txt")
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
        if parts.count == 1 {
            parts.append("(No setup logs recorded yet.)")
        }
        try? parts.joined(separator: "\n\n").write(to: out, atomically: true, encoding: .utf8)
        return out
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
