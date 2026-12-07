// What CryoxideMC lays over Horizon, and only while Horizon's title screen shows:
// an account button (top right) and a small ad in the free top-left corner, clear of
// Horizon's logo, buttons and bottom lines. Both fade away when a world or server
// opens, so nothing of ours is ever over the game itself.
import GoogleMobileAds
import SwiftUI
import UIKit

/// Horizon calls this on the main thread when its title screen appears or goes.
@_cdecl("cryoxide_title_changed")
public func cryoxideTitleChanged(_ atTitle: Bool) {
    DispatchQueue.main.async { TitleOverlay.shared.setVisible(atTitle) }
}

final class TitleOverlay: NSObject, BannerViewDelegate {
    static let shared = TitleOverlay()

    private weak var root: UIViewController?
    private let accountButton = UIButton(type: .system)
    private let adHolder = UIView()
    private var banner: BannerView?
    private var adsStarted = false
    private var lastAdStatus = "No ad requested yet."

    func setVisible(_ visible: Bool) {
        if visible && root == nil && !attach() {
            // Horizon's window isn't up yet: try again in a moment.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                if cryoxide_at_title() { self.setVisible(true) }
            }
            return
        }
        guard root != nil else { return }
        let views = [accountButton, adHolder]
        if visible { views.forEach { $0.isHidden = false } }
        UIView.animate(withDuration: 0.45, delay: 0, usingSpringWithDamping: 0.9, initialSpringVelocity: 0.4, options: [.beginFromCurrentState, .allowUserInteraction]) {
            for view in views {
                view.alpha = visible ? 1 : 0
                view.transform = visible ? .identity : CGAffineTransform(scaleX: 0.92, y: 0.92)
            }
        } completion: { _ in
            if !visible { views.forEach { $0.isHidden = true } }
        }
    }

    /// Adds the button and the ad over Horizon's window. False if the window isn't there yet.
    private func attach() -> Bool {
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        guard let window = windows.first(where: \.isKeyWindow) ?? windows.first,
              let root = window.rootViewController else { return false }
        self.root = root
        let view = root.view!

        // Account button: a glass capsule on iOS 26, a soft grey one before.
        accountButton.translatesAutoresizingMaskIntoConstraints = false
        accountButton.showsMenuAsPrimaryAction = true
        accountButton.alpha = 0
        view.addSubview(accountButton)
        NSLayoutConstraint.activate([
            accountButton.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
            accountButton.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -16),
        ])
        Account.shared.onChange = { [weak self] in self?.refreshAccountButton() }
        refreshAccountButton()

        // The ad: a standard 320 × 50 banner in the free top-left corner.
        adHolder.translatesAutoresizingMaskIntoConstraints = false
        adHolder.alpha = 0
        adHolder.layer.cornerRadius = 10
        adHolder.layer.cornerCurve = .continuous
        adHolder.clipsToBounds = true
        view.addSubview(adHolder)
        NSLayoutConstraint.activate([
            adHolder.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
            adHolder.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 16),
            adHolder.widthAnchor.constraint(equalToConstant: 320),
            adHolder.heightAnchor.constraint(equalToConstant: 50),
        ])
        loadAd(in: root)
        return true
    }

    // MARK: Account button

    private func refreshAccountButton() {
        var config: UIButton.Configuration
        if #available(iOS 26.0, *) {
            config = .glass()
        } else {
            config = .gray()
        }
        config.cornerStyle = .capsule
        config.image = UIImage(systemName: Account.shared.name == nil ? "person.crop.circle.badge.plus" : "person.crop.circle.fill")
        config.imagePadding = 8
        config.title = Account.shared.name ?? "Sign in"
        config.contentInsets = NSDirectionalEdgeInsets(top: 8, leading: 14, bottom: 8, trailing: 16)
        UIView.transition(with: accountButton, duration: 0.25, options: .transitionCrossDissolve) {
            self.accountButton.configuration = config
        }
        accountButton.menu = makeMenu()
    }

    private func makeMenu() -> UIMenu {
        var account: [UIMenuElement] = []
        if let name = Account.shared.name {
            account.append(UIAction(title: "Signed in as \(name)", image: UIImage(systemName: "checkmark.seal.fill"), attributes: .disabled) { _ in })
            account.append(UIAction(title: "Sign out", image: UIImage(systemName: "rectangle.portrait.and.arrow.right"), attributes: .destructive) { _ in
                Account.shared.signOut()
            })
        } else {
            account.append(UIAction(title: "Sign in with Microsoft", image: UIImage(systemName: "person.badge.key.fill")) { [weak self] _ in
                Account.shared.signIn { problem in
                    if let problem { self?.alert("Sign-in problem", problem) }
                }
            })
        }
        let more: [UIMenuElement] = [
            UIAction(title: "Ad status", image: UIImage(systemName: "megaphone")) { [weak self] _ in
                guard let self else { return }
                self.alert("Ad status", self.lastAdStatus + "\n\nA new app that isn't on the App Store often gets few or no ads at first (\"no fill\"). Details are in logs/ads.txt in the Files app.")
            },
            UIAction(title: "Licences", image: UIImage(systemName: "doc.text")) { [weak self] _ in
                let sheet = UIHostingController(rootView: LicencesView())
                self?.root?.present(sheet, animated: true)
            },
        ]
        return UIMenu(children: [
            UIMenu(options: .displayInline, children: account),
            UIMenu(options: .displayInline, children: more),
        ])
    }

    private func alert(_ title: String, _ message: String) {
        let alert = UIAlertController(title: title, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        root?.present(alert, animated: true)
    }

    // MARK: Ad

    private func loadAd(in root: UIViewController) {
        if !adsStarted {
            MobileAds.shared.start(completionHandler: nil)
            adsStarted = true
        }
        let banner = BannerView(adSize: AdSizeBanner)
        banner.adUnitID = Ads.bannerUnitID
        banner.rootViewController = root
        banner.delegate = self
        banner.translatesAutoresizingMaskIntoConstraints = false
        adHolder.addSubview(banner)
        NSLayoutConstraint.activate([
            banner.centerXAnchor.constraint(equalTo: adHolder.centerXAnchor),
            banner.centerYAnchor.constraint(equalTo: adHolder.centerYAnchor),
        ])
        self.banner = banner
        Log.write("Requesting a banner (\(Ads.bannerUnitID == Ads.testBannerUnitID ? "Google test ad" : "real ad unit"))", file: "ads.txt")
        banner.load(Request())
    }

    func bannerViewDidReceiveAd(_ bannerView: BannerView) {
        lastAdStatus = "An ad loaded."
        Log.write("Ad loaded", file: "ads.txt")
    }

    func bannerView(_ bannerView: BannerView, didFailToReceiveAdWithError error: Error) {
        let ns = error as NSError
        lastAdStatus = "No ad: \(ns.localizedDescription) (error \(ns.code)\(ns.code == 1 ? ", no fill" : ""))."
        Log.write("Ad failed: \(ns.domain) \(ns.code) \(ns.localizedDescription)", file: "ads.txt")
    }
}

/// The ad units. Debug builds always use Google's test ad, so testing never counts as
/// an invalid click; a file called "test-ads" in Documents switches Release builds to it too.
enum Ads {
    static let testBannerUnitID = "ca-app-pub-3940256099942544/2435281174"
    static let realBannerUnitID = "ca-app-pub-5008563616917380/9276376630"

    static var bannerUnitID: String {
        #if DEBUG
        return testBannerUnitID
        #else
        let flag = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("test-ads")
        return FileManager.default.fileExists(atPath: flag.path) ? testBannerUnitID : realBannerUnitID
        #endif
    }
}

/// Licences: CryoxideMC's (GNU AGPL) and the game engine's (Horizon, GNU LGPL).
struct LicencesView: View {
    private struct Entry: Identifiable {
        let id: String
        let title: String
    }

    private let entries = [
        Entry(id: "AGPL-3.0", title: "CryoxideMC: GNU Affero General Public License v3"),
        Entry(id: "AGPL-exception", title: "CryoxideMC: extra permission (section 7)"),
        Entry(id: "Engine-LGPL-3.0", title: "Game engine (Horizon): GNU Lesser General Public License v3"),
        Entry(id: "Engine-GPL-3.0", title: "Game engine (Horizon): GNU General Public License v3"),
        Entry(id: "Engine-MIT", title: "Game engine (Horizon): MIT licence"),
        Entry(id: "Engine-notices", title: "Game engine (Horizon): third-party notices"),
        Entry(id: "third-party", title: "Rust libraries"),
    ].filter { Bundle.main.url(forResource: $0.id, withExtension: "txt") != nil }

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text("CryoxideMC runs Horizon, a Rust rewrite of Minecraft: Java Edition, on iPhone and iPad. CryoxideMC is free software under the GNU AGPL v3 or later; Horizon is under the GNU LGPL v3 or later. The source of both, with CryoxideMC's changes to Horizon, is on GitHub.")
                    Link("Source on GitHub", destination: URL(string: "https://github.com/lehithomson77-create/OxideMC")!)
                }
                Section {
                    ForEach(entries) { entry in
                        NavigationLink(entry.title) { LicenceText(file: entry.id, title: entry.title) }
                    }
                }
                Section {
                    Text("Minecraft is a trademark of Mojang Synergies AB. CryoxideMC is not an official Minecraft product and is not approved by or associated with Mojang or Microsoft. It contains none of Mojang's files.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
            .navigationTitle("Licences")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}

private struct LicenceText: View {
    let file: String
    let title: String

    var body: some View {
        ScrollView {
            Text((try? String(contentsOf: Bundle.main.url(forResource: file, withExtension: "txt")!, encoding: .utf8)) ?? "")
                .font(.system(.footnote, design: .monospaced))
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}
