import GoogleMobileAds
import SwiftUI
import UIKit

/// An AdMob banner as wide as the screen (an anchored adaptive banner).
/// Shown only on the launcher screens, never in game.
struct BannerAdView: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> BannerViewController {
        BannerViewController()
    }

    func updateUIViewController(_ controller: BannerViewController, context: Context) {}
}

final class BannerViewController: UIViewController {
    private let banner = BannerView(adSize: AdSizeBanner)
    private var loadedWidth: CGFloat = 0

    override func viewDidLoad() {
        super.viewDidLoad()
        banner.adUnitID = Config.bannerAdUnitID
        banner.rootViewController = self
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
}

/// The ad bar along the bottom of the launcher.
struct BottomAdBar: View {
    var body: some View {
        BannerAdView()
            .frame(maxWidth: .infinity)
            .frame(height: 60)
            .background(.bar)
    }
}
