import GoogleMobileAds
import SwiftUI

@main
struct OxideMCApp: App {
    init() {
        MobileAds.shared.start(completionHandler: nil)
        Engine.shared.signInSilently()
    }

    var body: some Scene {
        WindowGroup {
            NavigationStack {
                HomeView()
            }
            .tint(.orange)
        }
    }
}
