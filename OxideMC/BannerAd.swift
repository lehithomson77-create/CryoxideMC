import GoogleMobileAds
import SwiftUI
import UIKit

/// What happened to the last ad request, for the ad check in About.
final class AdStatus: ObservableObject {
    static let shared = AdStatus()
    @Published var loaded = false
    @Published var message = "No ad requested yet."
    @Published var code: Int?
}

/// An AdMob banner as wide as the screen (an anchored adaptive banner).
/// Shown only on the launcher screens, never in game.
struct BannerAdView: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> BannerViewController {
        BannerViewController()
    }

    func updateUIViewController(_ controller: BannerViewController, context: Context) {}
}

final class BannerViewController: UIViewController, BannerViewDelegate {
    private let banner = BannerView(adSize: AdSizeBanner)
    private var loadedWidth: CGFloat = 0

    override func viewDidLoad() {
        super.viewDidLoad()
        banner.adUnitID = Config.bannerAdUnitID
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
        banner.load(Request())
    }

    func bannerViewDidReceiveAd(_ bannerView: BannerView) {
        let status = AdStatus.shared
        status.loaded = true
        status.code = nil
        status.message = Config.useTestAds ? "A Google test ad loaded." : "An ad loaded."
    }

    func bannerView(_ bannerView: BannerView, didFailToReceiveAdWithError error: Error) {
        let ns = error as NSError
        let status = AdStatus.shared
        status.loaded = false
        status.code = ns.code
        status.message = ns.localizedDescription
    }
}

/// The ad bar along the bottom of the launcher.
struct BottomAdBar: View {
    var body: some View {
        BannerAdView()
            .frame(maxWidth: .infinity)
            .frame(height: 56)
            .background(.bar)
    }
}

/// The hidden ad check (tap the logo in About five times).
struct AdCheckSection: View {
    @ObservedObject private var status = AdStatus.shared
    @AppStorage("testAds") private var testAds = false

    var body: some View {
        Section {
            Label(status.message, systemImage: status.loaded ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(status.loaded ? .green : .orange)
            if let code = status.code {
                Text("Error code \(code)\(code == 1 ? ": no fill" : "")").font(.caption).foregroundStyle(.secondary)
            }
            LabeledContent("Ads in use", value: Config.useTestAds ? "Google test ads" : "Real ads")
            Toggle("Show Google test ads", isOn: $testAds)
        } header: {
            Text("Ad check")
        } footer: {
            Text("\"No fill\" means AdMob had no ad to send. That's normal for a new app, especially one that isn't on the App Store: ads usually start slowly. Turn on test ads to check that ads can show at all; they earn nothing. The switch takes effect the next time you open CryoxideMC.")
        }
    }
}
