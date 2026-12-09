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

    static func mem(_ tag: String) {
        let mb = Int(Double(os_proc_available_memory()) / 1_048_576)
        write("MEM \(tag): \(mb) MB available")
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
