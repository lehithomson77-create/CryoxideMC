import SwiftUI
import os

enum SetupGuard {
    static let url = FileManager.default
        .urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("setup_inflight.txt")

    // Call before each setup step
    static func begin(_ step: String) {
        try? step.write(to: url, atomically: true, encoding: .utf8)
    }
    // Call after setup finishes successfully
    static func finish() { try? FileManager.default.removeItem(at: url) }

    // Call at launch: returns an error message if last run died mid-step
    static func lastRunFailure() -> String? {
        guard let step = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        try? FileManager.default.removeItem(at: url)
        let avail = Int(Double(os_proc_available_memory()) / 1_048_576)
        return "E-KILLED: the app was stopped during \"\(step)\". It was likely killed by the system (usually memory). Error code: E100. Free memory now: \(avail) MB."
    }
}
