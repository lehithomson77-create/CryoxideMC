import Foundation

/// Settings you change in one place.
enum Config {
    /// Your Microsoft (Azure) app's client ID, for "Sign in with Microsoft".
    /// Leave empty until Microsoft approves your app for Minecraft sign-in;
    /// offline play (for offline-mode servers) works without it.
    static let microsoftClientID = ""

    /// Google AdMob. Release builds show your real ads; Debug builds show
    /// Google's test ads so testing never counts as invalid clicks.
    static let adMobAppID = "ca-app-pub-5008563616917380~9042628254"
    #if DEBUG
    static let bannerAdUnitID = "ca-app-pub-3940256099942544/2435281174" // Google's test banner
    #else
    static let bannerAdUnitID = "ca-app-pub-5008563616917380/9276376630"
    #endif
}
