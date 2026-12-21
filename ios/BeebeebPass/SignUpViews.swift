import SwiftUI

/// `stage == .signUp` (Welcome's or the sign-in screen's "Create a Beebeeb account", Guus 12-18): the Turn on sync sheet's
/// create-account steps with no vault yet. Those steps are the package's `SignUpFlowView` (PI-L02..L05, over
/// `PassAuthBackend`); its password step makes the vault and the account at once, then the words, Face ID, the paywall
/// and the vault follow in `UpgradeFlow`.
struct SignUpView: View {
    var body: some View { TurnOnSyncSheet(fresh: true) }
}
