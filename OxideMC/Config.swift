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

    /// Your OxideMC friends service (friends-service/README.md shows how to
    /// put it on Cloudflare for free), like
    /// "https://oxidemc-friends.yourname.workers.dev". Empty: Xbox friends only.
    static let friendsServiceURL = ""

    /// Google AdMob. Release builds show your real ads; Debug builds show
    /// Google's test ads so testing never counts as invalid clicks.
    static let adMobAppID = "ca-app-pub-5008563616917380~9042628254"
    #if DEBUG
    static let bannerAdUnitID = "ca-app-pub-3940256099942544/2435281174" // Google's test banner
    #else
    static let bannerAdUnitID = "ca-app-pub-5008563616917380/9276376630"
    #endif
}
