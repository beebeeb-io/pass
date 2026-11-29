import AuthenticationServices
import Foundation

/// Credential Exchange (import from another password manager through iOS). Stub from pass-ios-launch 02: the scene
/// hands the activity over and nothing happens yet; task 05 fills it.
enum CredentialExchange {
    /// The activity type iOS continues into the app with.
    static var activityType: String { ASCredentialExchangeActivity }

    static func handle(_ activity: NSUserActivity, model: AppModel) async {}
}
