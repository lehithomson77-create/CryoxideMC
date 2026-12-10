// Microsoft sign-in for Horizon, which has none of its own (its PC launcher signs in
// for it). Signs in on Microsoft's page with the official Minecraft launcher's client ID,
// as other third-party launchers do, then Xbox Live, XSTS and Minecraft services, and
// hands Horizon the player and token. The refresh token stays in the Keychain.
import AuthenticationServices
import Foundation
import Security
import UIKit

final class Account: NSObject, ASWebAuthenticationPresentationContextProviding {
    static let shared = Account()

    /// The signed-in player's name, UUID, and Minecraft access token, or nil.
    private(set) var name: String?
    private(set) var uuid: String?
    private(set) var minecraftToken: String?
    /// Called on the main thread when `name` changes.
    var onChange: (() -> Void)?

    private static let clientID = "00000000402b5328"
    private static let redirect = "https://login.live.com/oauth20_desktop.srf"
    private static let scope = "service::user.auth.xboxlive.com::MBI_SSL"
    private var web: ASWebAuthenticationSession?

    // MARK: Signing in and out

    /// Signs in again silently with the saved refresh token, if there is one.
    func restore() {
        guard let refresh = Keychain.get("refreshToken") else { return }
        Task {
            do {
                let live = try await Self.liveToken(["refresh_token": refresh, "grant_type": "refresh_token"])
                try await finish(live)
            } catch {
                Log.write("Saved sign-in didn't refresh: \(error.localizedDescription)")
            }
        }
    }

    /// Opens Microsoft's sign-in page. Calls back on the main thread with an error to show, or nil.
    func signIn(completion: @escaping (String?) -> Void) {
        var page = URLComponents(string: "https://login.live.com/oauth20_authorize.srf")!
        page.queryItems = [
            URLQueryItem(name: "client_id", value: Self.clientID),
            URLQueryItem(name: "response_type", value: "code"),
            URLQueryItem(name: "scope", value: Self.scope),
            URLQueryItem(name: "redirect_url", value: Self.redirect),
        ]
        let session = ASWebAuthenticationSession(url: page.url!, callbackURLScheme: "ms-xal-\(Self.clientID)") { url, error in
            self.web = nil
            if let error = error as? ASWebAuthenticationSessionError, error.code == .canceledLogin {
                DispatchQueue.main.async { completion(nil) }
                return
            }
            let items = url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: false)?.queryItems } ?? []
            guard let code = items.first(where: { $0.name == "code" })?.value, !code.isEmpty else {
                DispatchQueue.main.async { completion(error?.localizedDescription ?? "Microsoft didn't return a sign-in code.") }
                return
            }
            Task {
                do {
                    let live = try await Self.liveToken(["code": code, "grant_type": "authorization_code"])
                    try await self.finish(live)
                    DispatchQueue.main.async { completion(nil) }
                } catch {
                    DispatchQueue.main.async { completion(error.localizedDescription) }
                }
            }
        }
        session.presentationContextProvider = self
        web = session
        if !session.start() {
            web = nil
            completion("Couldn't open the Microsoft sign-in page.")
        }
    }

    func signOut() {
        Keychain.set(nil, for: "refreshToken")
        cryoxide_clear_account()
        name = nil
        uuid = nil
        minecraftToken = nil
        onChange?()
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first ?? ASPresentationAnchor()
    }

    // MARK: Microsoft → Xbox Live → XSTS → Minecraft

    private struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    /// A login.live.com token from a code or a refresh token.
    private static func liveToken(_ extra: [String: String]) async throws -> (access: String, refresh: String) {
        var url = URLComponents(string: "https://login.live.com/oauth20_token.srf")!
        url.queryItems = [
            URLQueryItem(name: "client_id", value: clientID),
            URLQueryItem(name: "redirect_url", value: redirect),
            URLQueryItem(name: "scope", value: scope),
        ] + extra.map { URLQueryItem(name: $0.key, value: $0.value) }
        let (status, json) = try await request(URLRequest(url: url.url!))
        guard let access = json["access_token"] as? String else {
            throw Failure(message: extra["refresh_token"] != nil
                ? "Your saved sign-in expired. Please sign in again."
                : "Microsoft sign-in failed: \(json["error_description"] as? String ?? "HTTP \(status)")")
        }
        return (access, json["refresh_token"] as? String ?? "")
    }

    /// The rest of the chain, then Horizon gets the account.
    private func finish(_ live: (access: String, refresh: String)) async throws {
        let (_, xbl) = try await Self.post("https://user.auth.xboxlive.com/user/authenticate", [
            "Properties": ["AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": live.access],
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        ])
        guard let xblToken = xbl["Token"] as? String else { throw Failure(message: "Xbox Live sign-in failed.") }
        let (_, xsts) = try await Self.post("https://xsts.auth.xboxlive.com/xsts/authorize", [
            "Properties": ["SandboxId": "RETAIL", "UserTokens": [xblToken]],
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        ])
        if let code = xsts["XErr"] as? Int { throw Failure(message: Self.xboxProblem(code)) }
        guard let xstsToken = xsts["Token"] as? String,
              let claims = xsts["DisplayClaims"] as? [String: Any],
              let xui = (claims["xui"] as? [[String: Any]])?.first,
              let uhs = xui["uhs"] as? String else { throw Failure(message: "Xbox sign-in failed.") }
        let (status, mc) = try await Self.post("https://api.minecraftservices.com/authentication/login_with_xbox",
                                               ["identityToken": "XBL3.0 x=\(uhs);\(xstsToken)"])
        guard let token = mc["access_token"] as? String else {
            throw Failure(message: "Minecraft sign-in failed (HTTP \(status)).")
        }
        var profileRequest = URLRequest(url: URL(string: "https://api.minecraftservices.com/minecraft/profile")!)
        profileRequest.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let (profileStatus, profile) = try await Self.request(profileRequest)
        if profileStatus == 404 { throw Failure(message: "This account doesn't own Minecraft: Java Edition.") }
        guard let name = profile["name"] as? String, let uuid = profile["id"] as? String else {
            throw Failure(message: "Couldn't load your Minecraft profile (HTTP \(profileStatus)).")
        }
        if !live.refresh.isEmpty { Keychain.set(live.refresh, for: "refreshToken") }
        await MainActor.run {
            if cryoxide_set_account(name, uuid, token) {
                self.name = name
                self.uuid = uuid
                self.minecraftToken = token
                self.onChange?()
            }
        }
    }

    private static func xboxProblem(_ code: Int) -> String {
        switch code {
        case 2148916233: return "This Microsoft account has no Xbox profile yet. Sign in once at minecraft.net, then try again."
        case 2148916235: return "Xbox Live isn't available in your country."
        case 2148916236, 2148916237: return "This account needs adult verification on the Xbox website."
        case 2148916238: return "This is a child account. An adult needs to add it to a Microsoft family group first."
        default: return "Xbox sign-in failed (error \(code))."
        }
    }

    private static func post(_ url: String, _ body: [String: Any]) async throws -> (Int, [String: Any]) {
        var request = URLRequest(url: URL(string: url)!)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.httpBody = try JSONSerialization.data(withJSONObject: body)
        return try await self.request(request)
    }

    private static func request(_ request: URLRequest) async throws -> (Int, [String: Any]) {
        let (data, response) = try await URLSession.shared.data(for: request)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        return (status, json)
    }
}

/// The refresh token in the Keychain (the same entry earlier CryoxideMC builds used,
/// so a saved sign-in carries over).
enum Keychain {
    private static let service = "com.froststudios.oxidemc"

    static func set(_ value: String?, for key: String) {
        let base: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: key,
        ]
        SecItemDelete(base as CFDictionary)
        guard let value, let data = value.data(using: .utf8) else { return }
        var item = base
        item[kSecValueData as String] = data
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        SecItemAdd(item as CFDictionary, nil)
    }

    static func get(_ key: String) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: key,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }
}

/// Appends lines to logs/cryoxide.txt (Files app: On My iPhone > CryoxideMC > logs).
enum Log {
    static func write(_ line: String, file: String = "cryoxide.txt") {
        let folder = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("logs")
        let url = folder.appendingPathComponent(file)
        let stamped = "\(ISO8601DateFormatter().string(from: Date()))  \(line)\n"
        if let handle = try? FileHandle(forWritingTo: url) {
            handle.seekToEndOfFile()
            handle.write(Data(stamped.utf8))
            try? handle.close()
        } else {
            try? stamped.write(to: url, atomically: true, encoding: .utf8)
        }
    }
}
