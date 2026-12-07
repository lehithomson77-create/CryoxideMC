import Foundation

/// Settings you change in one place.
enum Config {
    /// Your own Microsoft (Azure) app's client ID. Leave empty to sign in the
    /// way other third-party launchers do, through login.live.com with the
    /// official Minecraft launcher's ID (see WebLogin.swift). Once Microsoft
    /// approves your app for Minecraft sign-in, put its ID here and sign-in
    /// switches to the device code at microsoft.com/link.
    static let microsoftClientID = ""

    /// The client ID sign-in actually uses.
    static var signInClientID: String {
        microsoftClientID.isEmpty ? WebLogin.clientID : microsoftClientID
    }

    /// Your CryoxideMC friends service (friends-service/README.md shows how to
    /// put it on Cloudflare for free), like
    /// "https://oxidemc-friends.yourname.workers.dev". Empty: Xbox friends only.
    static let friendsServiceURL = ""

    /// Google AdMob. Release builds show your real ads (unless the hidden ad
    /// check turns on test ads); Debug builds always show Google's test ads so
    /// testing never counts as invalid clicks.
    static let adMobAppID = "ca-app-pub-5008563616917380~9042628254"
    static let testBannerAdUnitID = "ca-app-pub-3940256099942544/2435281174" // Google's test banner
    static let realBannerAdUnitID = "ca-app-pub-5008563616917380/9276376630"

    /// Read once at launch: the ad check's switch takes effect on the next launch.
    static let useTestAds: Bool = {
        #if DEBUG
        return true
        #else
        return UserDefaults.standard.bool(forKey: "testAds")
        #endif
    }()

    static var bannerAdUnitID: String { useTestAds ? testBannerAdUnitID : realBannerAdUnitID }
}
