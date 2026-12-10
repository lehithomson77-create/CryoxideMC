// CryoxideMC's launcher: the screen you see when you open the app. Play (a big Start
// button), Account (Microsoft sign-in), settings behind the gear with the version along
// the bottom, and the ad. Horizon doesn't open or load anything until Start; then the
// launcher fades out and Horizon's own Minecraft title screen comes up.
import GoogleMobileAds
import SwiftUI
import UIKit

/// Horizon calls this when its title screen appears or goes (not needed by the launcher).
@_cdecl("cryoxide_title_changed")
public func cryoxideTitleChanged(_ atTitle: Bool) {}

// MARK: Laying the launcher over Horizon's window

enum LauncherOverlay {
    private static var window: UIWindow?

    /// Shows the launcher in its own window, on top, as soon as the app has a screen.
    /// Horizon waits behind it with no window of its own until Start.
    static func showWhenReady() {
        DispatchQueue.main.async {
            guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { showWhenReady() }
                return
            }
            MobileAds.shared.start(completionHandler: nil)
            let hosting = UIHostingController(rootView: LauncherView().tint(.orange))
            hosting.view.backgroundColor = .systemBackground
            let window = UIWindow(windowScene: scene)
            window.windowLevel = .normal + 1
            window.rootViewController = hosting
            window.makeKeyAndVisible()
            self.window = window
        }
    }

    /// Start: Horizon opens its window and loads the game under the launcher, which then
    /// fades away.
    static func start() {
        guard let window else { return }
        cryoxide_start()
        UIView.animate(withDuration: 0.5, delay: 0.35, options: [.curveEaseInOut]) {
            window.alpha = 0
            window.rootViewController?.view.transform = CGAffineTransform(scaleX: 1.04, y: 1.04)
        } completion: { _ in
            window.isHidden = true
            self.window = nil
        }
    }
}

/// Runs the app when the game files aren't there yet: just the launcher, in its own window.
final class SetupAppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        let root = UIViewController()
        root.view.backgroundColor = .systemBackground
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        LauncherOverlay.showWhenReady()
        return true
    }
}

// MARK: The launcher

/// The signed-in player, for SwiftUI.
final class AccountModel: ObservableObject {
    static let shared = AccountModel()
    @Published var name: String? = Account.shared.name
    @Published var uuid: String? = Account.shared.uuid
    @Published var signingIn = false

    init() {
        Account.shared.onChange = { [weak self] in
            self?.name = Account.shared.name
            self?.uuid = Account.shared.uuid
            if Account.shared.name == nil {
                Task { @MainActor in FriendsModel.shared.clearSession() }
            }
        }
    }
}

struct LauncherView: View {
    @State private var settingsOpen = false

    var body: some View {
        TabView {
            NavigationStack { PlayTab().launcherChrome(title: "Play", settingsOpen: $settingsOpen) }
                .tabItem { Label("Play", systemImage: "play.fill") }
            NavigationStack { FriendsTab().launcherChrome(title: "Friends", settingsOpen: $settingsOpen) }
                .tabItem { Label("Friends", systemImage: "person.2.fill") }
            NavigationStack { AccountTab().launcherChrome(title: "Account", settingsOpen: $settingsOpen) }
                .tabItem { Label("Account", systemImage: "person.crop.circle.fill") }
        }
        .sheet(isPresented: $settingsOpen) { SettingsSheet() }
    }
}

extension View {
    /// Every tab: its title, the gear for settings, and the ad along the bottom.
    func launcherChrome(title: String, settingsOpen: Binding<Bool>) -> some View {
        self
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .navigationBarLeading) {
                    Button { settingsOpen.wrappedValue = true } label: { Label("Settings", systemImage: "gearshape.fill") }
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { AdBar() }
    }

    /// Liquid Glass on iOS 26, a filled button before.
    @ViewBuilder func prominentButton() -> some View {
        if #available(iOS 26.0, *) {
            self.buttonStyle(.glassProminent)
        } else {
            self.buttonStyle(.borderedProminent)
        }
    }
}

struct PlayTab: View {
    @ObservedObject private var account = AccountModel.shared
    @ObservedObject private var updates = UpdateChecker.shared
    @State private var appeared = false
    @State private var floating = false

    @State private var settingUp = false

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                Image("Gear")
                    .resizable()
                    .interpolation(.none)
                    .frame(width: 96, height: 96)
                    .shadow(color: .orange.opacity(0.35), radius: 18, y: 6)
                    .offset(y: floating ? -4 : 4)
                    .animation(.easeInOut(duration: 2.4).repeatForever(autoreverses: true), value: floating)
                    .accessibilityHidden(true)
                VStack(spacing: 4) {
                    Text("CryoxideMC").font(.largeTitle.bold())
                    Text("Minecraft: Java Edition 26.3").font(.headline).foregroundStyle(.secondary)
                }
                Button {
                    if hasGameFiles { LauncherOverlay.start() } else { settingUp = true }
                } label: {
                    Label(hasGameFiles ? "Start" : "Set up", systemImage: hasGameFiles ? "play.fill" : "arrow.down.circle.fill")
                        .font(.title2.bold())
                        .frame(minWidth: 220)
                        .padding(.vertical, 6)
                }
                .prominentButton()
                .controlSize(.large)
                .padding(.top, 6)
                VStack(spacing: 8) {
                    if let name = account.name {
                        HStack(spacing: 8) {
                            PlayerAvatarView(identifier: account.uuid ?? name, size: 28)
                            Label("Playing as \(name)", systemImage: "checkmark.seal.fill")
                                .foregroundStyle(.green)
                        }
                    } else {
                        Label("Not signed in: online servers need your Microsoft account (Account tab)", systemImage: "person.crop.circle.badge.exclamationmark")
                            .foregroundStyle(.secondary)
                    }
                    if !hasGameFiles {
                        Label("First time: Set up downloads Minecraft from Mojang and prepares it on this iPhone", systemImage: "sparkles")
                            .foregroundStyle(.orange)
                    }
                    if let update = updates.available {
                        Link(destination: update.url) {
                            Label("New build available (\(update.tag)) — Tap to download", systemImage: "arrow.down.app.fill")
                                .font(.footnote.weight(.semibold))
                                .padding(.horizontal, 12)
                                .padding(.vertical, 8)
                                .background(Color.orange.opacity(0.14), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        }
                        .padding(.top, 4)
                    }
                }
                .font(.footnote)
                .multilineTextAlignment(.center)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 24)
            .opacity(appeared ? 1 : 0)
            .scaleEffect(appeared ? 1 : 0.96)
        }
        .onAppear {
            withAnimation(.spring(response: 0.6, dampingFraction: 0.85)) { appeared = true }
            floating = true
            updates.checkIfNeeded()
        }
        .fullScreenCover(isPresented: $settingUp) {
            SetupView().tint(.orange)
        }
    }
}

struct AccountTab: View {
    @ObservedObject private var account = AccountModel.shared
    @State private var problem: String?

    var body: some View {
        List {
            Section {
                if let name = account.name {
                    HStack(spacing: 14) {
                        PlayerAvatarView(identifier: account.uuid ?? name, size: 48)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(name).font(.title3.bold())
                            Text("Microsoft account").font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Sign out", role: .destructive) {
                            withAnimation { Account.shared.signOut() }
                        }
                        .buttonStyle(.bordered)
                    }
                    .padding(.vertical, 4)
                } else {
                    Button {
                        account.signingIn = true
                        Account.shared.signIn { error in
                            account.signingIn = false
                            problem = error
                        }
                    } label: {
                        HStack {
                            Label("Sign in with Microsoft", systemImage: "person.badge.key.fill")
                            if account.signingIn {
                                Spacer()
                                ProgressView()
                            }
                        }
                    }
                    .disabled(account.signingIn)
                }
            } header: {
                Text("Microsoft account")
            } footer: {
                Text("Use the Microsoft account that owns Minecraft: Java Edition. You sign in on Microsoft's own page. Singleplayer works without signing in.")
            }
        }
        .alert("Sign-in problem", isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(problem ?? "")
        }
    }
}

// MARK: Settings

struct SettingsSheet: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var ads = Ads.status
    @ObservedObject private var updates = UpdateChecker.shared

    private var version: String {
        let short = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        return "CryoxideMC \(short) (build \(build)) · Minecraft: Java Edition 26.3"
    }

    var body: some View {
        NavigationStack {
            List {
                Section("App") {
                    NavigationLink { StorageManagerView() } label: { Label("Storage & Logs", systemImage: "internaldrive.fill") }
                    ShareLink(item: SetupLogExport(), preview: SharePreview("CryoxideMC Setup Log")) {
                        Label("Share setup log", systemImage: "square.and.arrow.up")
                    }
                    Button {
                        updates.check(manual: true)
                    } label: {
                        HStack {
                            Label("Check for updates", systemImage: "arrow.triangle.2.circlepath")
                            if updates.checking {
                                Spacer()
                                ProgressView()
                            }
                        }
                    }
                    .disabled(updates.checking)
                    if let update = updates.available {
                        Link(destination: update.url) {
                            Label("Download \(update.tag)", systemImage: "arrow.down.circle.fill")
                                .foregroundStyle(.orange)
                        }
                    } else if let status = updates.statusText {
                        Text(status).font(.caption).foregroundStyle(.secondary)
                    }
                }
                Section {
                    NavigationLink { LicencesView() } label: { Label("Licences", systemImage: "doc.text.fill") }
                    Link(destination: URL(string: "https://froststudios.org/privacy.html")!) { Label("Privacy policy", systemImage: "hand.raised.fill") }
                    Link(destination: URL(string: "mailto:support@froststudios.org")!) { Label("Get help", systemImage: "envelope.fill") }
                }
                Section {
                    Label(ads.message, systemImage: ads.loaded ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                        .foregroundStyle(ads.loaded ? .green : .orange)
                } header: {
                    Text("Ad status")
                } footer: {
                    Text("\"No fill\" means Google had no ad to send. New apps that aren't on the App Store often get few or no ads at first. Details are in logs/ads.txt in the Files app.")
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Text(version)
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(.bar)
            }
        }
    }
}

// MARK: Ad

/// The ad units and what happened to the last request. Debug builds always use Google's
/// test ad; a file called "test-ads" in Documents switches Release builds to it too.
final class Ads: ObservableObject {
    static let status = Ads()
    @Published var loaded = false
    @Published var message = "No ad requested yet."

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

/// The ad along the bottom of the launcher (never in game).
struct AdBar: View {
    var body: some View {
        BannerAd()
            .frame(maxWidth: .infinity)
            .frame(height: 56)
            .background(.bar)
    }
}

private struct BannerAd: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> BannerController { BannerController() }
    func updateUIViewController(_ controller: BannerController, context: Context) {}
}

final class BannerController: UIViewController, BannerViewDelegate {
    private let banner = BannerView(adSize: AdSizeBanner)
    private var loadedWidth: CGFloat = 0

    override func viewDidLoad() {
        super.viewDidLoad()
        banner.adUnitID = Ads.bannerUnitID
        banner.rootViewController = self
        banner.delegate = self
        banner.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(banner)
        NSLayoutConstraint.activate([
            banner.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            banner.centerYAnchor.constraint(equalTo: view.centerYAnchor),
        ])
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let width = view.bounds.width
        guard width > 0, abs(width - loadedWidth) > 1 else { return }
        loadedWidth = width
        banner.adSize = currentOrientationAnchoredAdaptiveBanner(width: width)
        Log.write("Requesting a banner (\(Ads.bannerUnitID == Ads.testBannerUnitID ? "Google test ad" : "real ad unit"))", file: "ads.txt")
        banner.load(Request())
    }

    func bannerViewDidReceiveAd(_ bannerView: BannerView) {
        Ads.status.loaded = true
        Ads.status.message = "An ad loaded."
        Log.write("Ad loaded", file: "ads.txt")
    }

    func bannerView(_ bannerView: BannerView, didFailToReceiveAdWithError error: Error) {
        let ns = error as NSError
        Ads.status.loaded = false
        Ads.status.message = "No ad: \(ns.localizedDescription) (error \(ns.code)\(ns.code == 1 ? ", no fill" : ""))"
        Log.write("Ad failed: \(ns.domain) \(ns.code) \(ns.localizedDescription)", file: "ads.txt")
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
        Entry(id: "Java-OpenJDK", title: "Java for setup (OpenJDK Mobile): GPL v2 with the Classpath Exception"),
        Entry(id: "Java-notices", title: "Java for setup: third-party notices"),
    ].filter { Bundle.main.url(forResource: $0.id, withExtension: "txt") != nil }

    var body: some View {
            List {
                Section {
                    Text("CryoxideMC runs Horizon, a Rust rewrite of Minecraft: Java Edition, on iPhone and iPad. CryoxideMC is free software under the GNU AGPL v3 or later; Horizon is under the GNU LGPL v3 or later. The source of both, with CryoxideMC's changes to Horizon, is on GitHub.")
                    Link("Source on GitHub", destination: URL(string: "https://github.com/lehithomson77-create/CryoxideMC")!)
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
