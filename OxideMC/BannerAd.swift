import GoogleMobileAds
import SwiftUI
import UIKit

/// A standard 320×50 AdMob banner. Place it in its own reserved space so it
/// never covers buttons or game controls (AdMob bans accounts for ads that
/// get accidental taps).
struct BannerAdView: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> BannerViewController {
        BannerViewController()
    }

    func updateUIViewController(_ controller: BannerViewController, context: Context) {}
}

final class BannerViewController: UIViewController {
    private let banner = BannerView(adSize: AdSizeBanner)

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
        banner.load(Request())
    }
}

/// The banner pinned to the trailing corner of a reserved strip.
struct CornerBanner: View {
    var body: some View {
        HStack {
            Spacer(minLength: 0)
            BannerAdView()
                .frame(width: 320, height: 50)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(.bar)
    }
}
