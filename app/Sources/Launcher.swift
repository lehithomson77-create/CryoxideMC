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

/// Runs the app when the game files aren't there yet: just the launcher, in its own window
/// in the app's window scene (CryoxideSceneDelegate, SceneSupport.swift).
final class SetupAppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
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

/// The launcher: a glass sidebar (Play, Friends, Account, Settings) beside the selected page,
/// over a warm backdrop, with the ad along the bottom.
struct LauncherView: View {
    @State private var settingsOpen = false
    @State private var section: LauncherSection = .play
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geo in
            HStack(spacing: 0) {
                LauncherSidebar(selection: $section, settingsOpen: $settingsOpen, compact: geo.size.width < 820)
                ZStack {
                    page
                        .id(section)
                        .transition(pageTransition)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()
            }
        }
        .background(LauncherBackdrop())
        .safeAreaInset(edge: .bottom, spacing: 0) { AdBar() }
        .sheet(isPresented: $settingsOpen) { SettingsSheet().tint(Brand.orange) }
        .environment(\.openLauncherSection) { target in
            withAnimation(Brand.spring(reduceMotion)) { section = target }
        }
    }

    @ViewBuilder private var page: some View {
        switch section {
        case .play: PlayTab()
        case .friends: FriendsTab()
        case .account: AccountTab()
        }
    }

    private var pageTransition: AnyTransition {
        reduceMotion
            ? .opacity
            : .asymmetric(insertion: .opacity.combined(with: .offset(y: 14)).combined(with: .scale(scale: 0.985)),
                          removal: .opacity)
    }
}

extension View {
    /// Liquid Glass on iOS 26, a filled button before.
    @ViewBuilder func prominentButton() -> some View {
        if #available(iOS 26.0, *) {
            self.buttonStyle(.glassProminent)
        } else {
            self.buttonStyle(.borderedProminent)
        }
    }
}

// MARK: Play

/// Play: the hero (logo, title, the big Start / Set up button) on the left; the player, the
/// game files and updates, or the first-time setup, on the right.
struct PlayTab: View {
    @ObservedObject private var account = AccountModel.shared
    @ObservedObject private var updates = UpdateChecker.shared
    @ObservedObject private var setup = SetupModel.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var appeared = false
    @State private var signInProblem: String?

    var body: some View {
        GeometryReader { geo in
            if geo.size.width >= 560 {
                HStack(spacing: 18) {
                    ScrollView(showsIndicators: false) {
                        hero
                            .frame(maxWidth: .infinity)
                            .frame(minHeight: geo.size.height)
                    }
                    ScrollView(showsIndicators: false) {
                        sideColumn
                            .padding(.vertical, 14)
                    }
                    .frame(width: min(360, geo.size.width * 0.5))
                }
                .padding(.horizontal, 16)
            } else {
                ScrollView {
                    VStack(spacing: 22) {
                        hero
                        sideColumn.frame(maxWidth: 480)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 20)
                }
            }
        }
        .onAppear {
            withAnimation(reduceMotion ? .easeOut(duration: 0.2) : .spring(response: 0.6, dampingFraction: 0.85)) { appeared = true }
            updates.checkIfNeeded()
        }
        .alert("Sign-in problem", isPresented: Binding(get: { signInProblem != nil }, set: { if !$0 { signInProblem = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(signInProblem ?? "")
        }
    }

    private func signIn() {
        account.signingIn = true
        Account.shared.signIn { error in
            account.signingIn = false
            signInProblem = error
        }
    }

    // MARK: Hero

    /// The current setup step's progress, for the ring around the logo.
    private var setupFraction: Double? {
        guard !hasGameFiles else { return nil }
        switch setup.phase {
        case .downloading: return setup.total > 0 ? Double(setup.downloaded) / Double(setup.total) : 0
        case .preparing: return setup.prepared
        case .finished: return 1
        default: return nil
        }
    }

    private var heroSubtitle: String {
        if hasGameFiles { return "Minecraft: Java Edition 26.3" }
        switch setup.phase {
        case .downloading:
            return "Step 2 of 3 · Downloading \(Int((setupFraction ?? 0) * 100))%"
        case .preparing:
            return "Step 3 of 3 · Preparing \(Int(setup.prepared * 100))%"
        case .finished:
            return "Minecraft is ready. Close and reopen CryoxideMC."
        default:
            return "Minecraft: Java Edition 26.3"
        }
    }

    private var hero: some View {
        VStack(spacing: 12) {
            HeroEmblem(progress: setupFraction, size: 84)
                .animation(Brand.spring(reduceMotion), value: setupFraction == nil)
            VStack(spacing: 4) {
                Text("CryoxideMC")
                    .font(.system(.largeTitle, design: .rounded).weight(.heavy))
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                Text(heroSubtitle)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .contentTransition(.numericText())
                    .animation(.easeOut(duration: 0.3), value: heroSubtitle)
            }
            primaryAction
                .padding(.top, 4)
            HStack(spacing: 6) {
                Image(systemName: "bolt.fill").font(.caption2).foregroundStyle(Brand.orange)
                Text("RUST · METAL · NO JIT")
                    .font(.caption2.weight(.bold))
                    .tracking(0.8)
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 5)
            .glassPanel(Capsule())
            .accessibilityElement(children: .combine)
        }
        .padding(.vertical, 12)
        .opacity(appeared ? 1 : 0)
        .offset(y: appeared || reduceMotion ? 0 : 12)
    }

    @ViewBuilder private var primaryAction: some View {
        if hasGameFiles {
            HeroButton(title: "Start", symbol: "play.fill") { LauncherOverlay.start() }
        } else if setup.phase == .finished {
            VStack(spacing: 6) {
                // The game starts when the app opens with its files: a fresh start.
                HeroButton(title: "Close CryoxideMC", symbol: "arrow.clockwise") { exit(0) }
                Text("Then open it again from your Home Screen.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        } else if account.name == nil {
            HeroButton(title: account.signingIn ? "Signing in…" : "Sign in to set up",
                       symbol: "person.badge.key.fill", busy: account.signingIn) { signIn() }
                .disabled(account.signingIn)
        } else if setup.working {
            HeroButton(title: setup.phase == .downloading ? "Downloading…" : "Preparing…", busy: true) {}
                .disabled(true)
        } else {
            HeroButton(title: setup.downloadDone ? "Continue preparing" : (setup.resumable ? "Continue setup" : "Set up"),
                       symbol: setup.downloadDone ? "gearshape.2.fill" : "arrow.down.circle.fill") { setup.start() }
        }
    }

    // MARK: Side column

    @ViewBuilder private var sideColumn: some View {
        VStack(spacing: 12) {
            if hasGameFiles {
                playerCard
                gameFilesCard
            } else {
                SetupPanel()
            }
            if let update = updates.available {
                updateCard(update)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(Brand.spring(reduceMotion), value: updates.available)
        .opacity(appeared ? 1 : 0)
        .offset(x: appeared || reduceMotion ? 0 : 16)
    }

    private var playerCard: some View {
        HStack(spacing: 12) {
            if let name = account.name {
                PlayerAvatarView(identifier: account.uuid ?? name, size: 44)
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).font(.headline)
                    Label("Ready for Java servers", systemImage: "checkmark.seal.fill")
                        .font(.caption)
                        .foregroundStyle(.green)
                }
                Spacer(minLength: 0)
            } else {
                IconTile(symbol: "person.crop.circle.badge.exclamationmark", size: 44)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Not signed in").font(.headline)
                    Text("Sign in with Microsoft for servers and friends")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                Button {
                    signIn()
                } label: {
                    if account.signingIn { ProgressView().controlSize(.small) } else { Text("Sign in") }
                }
                .buttonStyle(.bordered)
                .buttonBorderShape(.capsule)
                .controlSize(.small)
                .disabled(account.signingIn)
            }
        }
        .launcherCard()
    }

    private var gameFilesCard: some View {
        HStack(spacing: 12) {
            IconTile(symbol: "checkmark.circle.fill", color: .green, size: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text("Game files ready").font(.headline)
                Text("Minecraft 26.3 prepared on this device")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .launcherCard()
        .accessibilityElement(children: .combine)
    }

    private func updateCard(_ update: ReleaseUpdate) -> some View {
        Link(destination: update.url) {
            HStack(spacing: 12) {
                IconTile(symbol: "arrow.down.app.fill", size: 44)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Update available (\(update.tag))")
                        .font(.headline)
                        .foregroundStyle(.primary)
                    Text("Tap to download the latest CryoxideMC.ipa")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                Image(systemName: "arrow.up.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(Brand.orange)
            }
            .launcherCard(tint: Brand.orange)
        }
    }
}

// MARK: Account

/// Account: the player (or Microsoft sign-in) on the left, what sign-in is for on the right.
struct AccountTab: View {
    @ObservedObject private var account = AccountModel.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var problem: String?
    @State private var copiedUUID = false

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width >= 560
            ScrollView(showsIndicators: false) {
                VStack(spacing: 14) {
                    PageHeader(title: "Account", subtitle: "Your Microsoft account for Minecraft: Java Edition")
                    if wide {
                        HStack(alignment: .top, spacing: 14) {
                            profileCard.frame(maxWidth: .infinity)
                            infoCard.frame(width: min(300, geo.size.width * 0.44))
                        }
                    } else {
                        profileCard
                        infoCard
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
                .animation(Brand.spring(reduceMotion), value: account.name)
            }
        }
        .alert("Sign-in problem", isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(problem ?? "")
        }
    }

    @ViewBuilder private var profileCard: some View {
        if let name = account.name {
            VStack(spacing: 14) {
                HStack(spacing: 16) {
                    PlayerAvatarView(identifier: account.uuid ?? name, size: 72)
                        .shadow(color: Brand.orange.opacity(0.3), radius: 12, y: 4)
                    VStack(alignment: .leading, spacing: 5) {
                        Text(name).font(.title2.bold()).lineLimit(1).minimumScaleFactor(0.7)
                        Label("Microsoft account · Java Edition", systemImage: "checkmark.seal.fill")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.green)
                        if let uuid = account.uuid {
                            Button {
                                UIPasteboard.general.string = uuid
                                UINotificationFeedbackGenerator().notificationOccurred(.success)
                                withAnimation(.easeOut(duration: 0.2)) { copiedUUID = true }
                                DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                                    withAnimation(.easeOut(duration: 0.2)) { copiedUUID = false }
                                }
                            } label: {
                                Label(copiedUUID ? "UUID copied!" : "UUID: \(uuid.prefix(8))…",
                                      systemImage: copiedUUID ? "checkmark" : "doc.on.doc")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(copiedUUID ? Color.green : Color.secondary)
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 4)
                                    .background(Color.primary.opacity(0.06), in: Capsule())
                            }
                            .buttonStyle(.plain)
                            .accessibilityHint("Copies your UUID")
                        }
                    }
                    Spacer(minLength: 0)
                }
                HStack {
                    Spacer()
                    Button("Sign out", role: .destructive) {
                        withAnimation { Account.shared.signOut() }
                    }
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.capsule)
                }
            }
            .launcherCard(radius: 22, padding: 18)
            .transition(.opacity.combined(with: .scale(scale: 0.97)))
        } else {
            VStack(spacing: 12) {
                IconTile(symbol: "person.badge.key.fill", size: 56)
                VStack(spacing: 4) {
                    Text("Sign in with Microsoft").font(.title3.bold())
                    Text("Use the account that owns Minecraft: Java Edition.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                Button {
                    account.signingIn = true
                    Account.shared.signIn { error in
                        account.signingIn = false
                        problem = error
                    }
                } label: {
                    HStack(spacing: 8) {
                        if account.signingIn {
                            ProgressView().tint(.white)
                        } else {
                            Image(systemName: "person.badge.key.fill")
                        }
                        Text("Sign in with Microsoft").fontWeight(.semibold)
                    }
                    .padding(.horizontal, 10)
                }
                .prominentButton()
                .buttonBorderShape(.capsule)
                .controlSize(.large)
                .disabled(account.signingIn)
            }
            .frame(maxWidth: .infinity)
            .launcherCard(radius: 22, padding: 20)
            .transition(.opacity.combined(with: .scale(scale: 0.97)))
        }
    }

    private var infoCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("What sign-in is for")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(.secondary)
                .textCase(.uppercase)
            infoRow("arrow.down.circle.fill", "Setup", "Shows Mojang you own the game before it downloads")
            infoRow("server.rack", "Multiplayer", "Join Java servers as yourself")
            infoRow("person.2.fill", "Friends", "See who's online and where they play")
            Divider()
            Text("You sign in on Microsoft's own page. Singleplayer works without signing in.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .launcherCard(radius: 22, padding: 16)
    }

    private func infoRow(_ symbol: String, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            IconTile(symbol: symbol, size: 30)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.subheadline.weight(.semibold))
                Text(detail).font(.caption).foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

// MARK: Settings

struct SettingsSheet: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var ads = Ads.status
    @ObservedObject private var updates = UpdateChecker.shared

    private var shortVersion: String {
        let short = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        return "\(short) (build \(build))"
    }

    private var version: String {
        "CryoxideMC \(shortVersion) · Minecraft: Java Edition 26.3"
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 16) {
                        BrandMark(size: 56)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("CryoxideMC").font(.title3.bold())
                            Text("By Frost Studios · Rust + Metal")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                            Text("Version \(shortVersion)")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.tertiary)
                        }
                        Spacer()
                    }
                    .padding(.vertical, 6)
                }
                Section("App") {
                    NavigationLink { StorageManagerView() } label: { settingsLabel("Storage & Logs", "internaldrive.fill", .gray) }
                    ShareLink(item: SetupLogExport(), preview: SharePreview("CryoxideMC Setup Log")) {
                        settingsLabel("Share setup log", "square.and.arrow.up", .blue)
                    }
                    Button {
                        updates.check(manual: true)
                    } label: {
                        HStack {
                            settingsLabel("Check for updates", "arrow.triangle.2.circlepath", .green)
                            if updates.checking {
                                Spacer()
                                ProgressView()
                            }
                        }
                    }
                    .disabled(updates.checking)
                    if let update = updates.available {
                        Link(destination: update.url) {
                            settingsLabel("Download \(update.tag)", "arrow.down.circle.fill", Brand.orange)
                        }
                    } else if let status = updates.statusText {
                        Text(status).font(.caption).foregroundStyle(.secondary)
                    }
                }
                Section("About") {
                    NavigationLink { LicencesView() } label: { settingsLabel("Licences", "doc.text.fill", .indigo) }
                    Link(destination: URL(string: "https://froststudios.org/privacy.html")!) { settingsLabel("Privacy policy", "hand.raised.fill", .blue) }
                    Link(destination: URL(string: "mailto:support@froststudios.org")!) { settingsLabel("Get help", "envelope.fill", .teal) }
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

    /// A settings row: white symbol on a coloured rounded square, like the Settings app.
    private func settingsLabel(_ title: String, _ symbol: String, _ color: Color) -> some View {
        Label {
            Text(title).foregroundStyle(.primary)
        } icon: {
            Image(systemName: symbol)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 29, height: 29)
                .background(color.gradient, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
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
            .overlay(alignment: .top) { Divider() }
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
