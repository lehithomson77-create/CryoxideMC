import Foundation

struct Server: Identifiable, Codable, Hashable {
    var id = UUID()
    var name: String
    var address: String

    /// "play.example.com", "play.example.com:25566" or "[::1]:25565".
    var hostAndPort: (String, UInt16) {
        var text = address.trimmingCharacters(in: .whitespaces)
        var port: UInt16 = 25565
        if text.hasPrefix("[") {
            // IPv6 in brackets, optionally followed by :port.
            if let close = text.firstIndex(of: "]") {
                let host = String(text[text.index(after: text.startIndex)..<close])
                let rest = text[text.index(after: close)...]
                if rest.hasPrefix(":"), let p = UInt16(rest.dropFirst()) { port = p }
                return (host, port)
            }
        }
        if text.filter({ $0 == ":" }).count == 1, let colon = text.lastIndex(of: ":") {
            if let p = UInt16(text[text.index(after: colon)...]) { port = p }
            text = String(text[..<colon])
        }
        return (text, port)
    }
}

final class ServerStore: ObservableObject {
    @Published var servers: [Server] {
        didSet { save() }
    }

    private let key = "servers"

    init() {
        if let data = UserDefaults.standard.data(forKey: key),
           let saved = try? JSONDecoder().decode([Server].self, from: data) {
            servers = saved
        } else {
            servers = []
        }
    }

    private func save() {
        if let data = try? JSONEncoder().encode(servers) {
            UserDefaults.standard.set(data, forKey: key)
        }
    }
}
