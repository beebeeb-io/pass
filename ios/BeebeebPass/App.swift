import SwiftUI

@main
struct BeebeebPassApp: App {
    @StateObject private var model = AppModel()
    @Environment(\.scenePhase) private var phase
    init() { SecretFile.sweepLeftovers() }
    var body: some Scene {
        WindowGroup {
            Themed {
                switch model.stage {
                case .signedOut: if model.showSignIn { SignInView() } else { WelcomeView() }
                case .localSetup(let step): LocalSetupView(step: step)
                case .localLocked: LocalLockedView()
                case .signUp: SignUpView()
                case .secondFactor: SecondFactorView()
                case .recovery: RecoveryView()
                case .faceIdOffer: FaceIdOfferView()
                case .locked: UnlockView()
                case .unlocked: VaultListView()
                }
            }
            .upgradeResumeHost()
            .environmentObject(model)
            .task { await DebugSeed.runIfRequested() }
        }
    }
}
