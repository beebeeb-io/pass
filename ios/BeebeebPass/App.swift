import SwiftUI

@main
struct BeebeebPassApp: App {
    @StateObject private var model = AppModel()
    @StateObject private var autofill = AutoFillStatus.shared
    @Environment(\.scenePhase) private var phase
    init() { SecretFile.sweepLeftovers() }
    var body: some Scene {
        WindowGroup {
            #if DEBUG
            if ProcessInfo.processInfo.environment["BB_DRIVE_PROBE"] == "1" { DriveProbeView() }
            else if let frame = ProcessInfo.processInfo.environment["BB_AUTOFILL_PREVIEW"] { AutoFillPreview(frame: frame) }
            else { root }
            #else
            root
            #endif
        }
    }

    private var root: some View {
        Group {
            Themed {
                switch model.stage {
                case .signedOut: if model.showSignIn { SignInView() } else { WelcomeView() }
                case .localSetup(let step): LocalSetupView(step: step)
                case .localLocked: LocalLockedView()
                case .signUp: SignUpView()
                case .secondFactor: SecondFactorView()
                case .recovery: RecoveryView()
                case .faceIdOffer: FaceIdOfferView()
                case .autofillOffer: AutoFillOfferView()
                case .locked: UnlockView()
                case .unlocked: MainTabs()
                }
            }
            .upgradeResumeHost()
            .environmentObject(model)
            .environmentObject(autofill)
            .task { await autofill.refresh() }
            .task { await DebugSeed.runIfRequested() }
            .task { if model.stage == .signedOut { await model.detectDrive() } }
            .onChange(of: phase) { _, p in
                if p == .active { Task { await autofill.refresh(); await model.writeIdentitiesOnForeground() } }
                if p == .active, model.stage == .signedOut { Task { await model.detectDrive() } }
            }
        }
    }
}
