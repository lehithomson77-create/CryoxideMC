import AuthenticationServices
import UIKit

/// Microsoft sign-in through login.live.com with the official Minecraft
/// launcher's client ID, the way other third-party launchers do it.
/// Microsoft sends the user back to the `ms-xal-00000000402b5328` scheme
/// with a `code`, which the Rust engine swaps for tokens.
final class WebLogin: NSObject, ASWebAuthenticationPresentationContextProviding {
    static let shared = WebLogin()
    static let clientID = "00000000402b5328"

    private var session: ASWebAuthenticationSession?

    private static let authorizeURL = URL(string:
        "https://login.live.com/oauth20_authorize.srf"
        + "?client_id=\(clientID)"
        + "&response_type=code"
        + "&scope=service%3A%3Auser.auth.xboxlive.com%3A%3AMBI_SSL"
        + "&redirect_url=https%3A%2F%2Flogin.live.com%2Foauth20_desktop.srf")!

    /// Calls back on the main thread with the code, or an error message, or
    /// (nil, nil) when the user cancelled.
    func start(completion: @escaping (_ code: String?, _ error: String?) -> Void) {
        let session = ASWebAuthenticationSession(
            url: Self.authorizeURL,
            callbackURLScheme: "ms-xal-\(Self.clientID)"
        ) { callbackURL, error in
            DispatchQueue.main.async {
                self.session = nil
                if let error = error as? ASWebAuthenticationSessionError, error.code == .canceledLogin {
                    completion(nil, nil)
                    return
                }
                if let error {
                    completion(nil, error.localizedDescription)
                    return
                }
                let items = URLComponents(url: callbackURL ?? URL(string: "x:")!, resolvingAgainstBaseURL: false)?.queryItems ?? []
                if let code = items.first(where: { $0.name == "code" })?.value, !code.isEmpty {
                    completion(code, nil)
                } else if let err = items.first(where: { $0.name == "error" })?.value {
                    completion(nil, err.hasPrefix("access_denied") ? nil : "Microsoft sign-in failed: \(err)")
                } else {
                    completion(nil, "Microsoft didn't return a sign-in code.")
                }
            }
        }
        session.presentationContextProvider = self
        session.prefersEphemeralWebBrowserSession = false
        self.session = session
        if !session.start() {
            self.session = nil
            completion(nil, "Couldn't open the Microsoft sign-in page.")
        }
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap { $0.windows }
            .first { $0.isKeyWindow } ?? ASPresentationAnchor()
    }
}
