import BeebeebWide
import SwiftUI
import UIKit

/// No third-party keyboard anywhere in Pass: a keyboard extension sees every key typed into it, and the editor's
/// masked fields are plain text fields (iOS refuses custom keyboards only for secure ones). Other extension points
/// (share, AutoFill, ...) stay allowed.
final class PassAppDelegate: NSObject, UIApplicationDelegate {
    func application(_ application: UIApplication,
                     shouldAllowExtensionPointIdentifier extensionPointIdentifier: UIApplication.ExtensionPointIdentifier) -> Bool {
        extensionPointIdentifier != .keyboard
    }

    /// An iPad and an iPhone Duo every way, another iPhone upright.
    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        BBOrientation.allowed(for: window)
    }

    /// iOS wants the background task registered before the launch ends.
    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        BackupEngine.shared.registerBackgroundTask()
        return true
    }
}

@main
struct BeebeebPassApp: App {
    @UIApplicationDelegateAdaptor(PassAppDelegate.self) private var appDelegate
    @StateObject private var model = AppModel()
    @StateObject private var autofill = AutoFillStatus.shared
    @StateObject private var prebuilt = PrebuiltTabs()
    @Environment(\.scenePhase) private var phase
    init() { Signpost.begin("cold-start-to-list"); SecretFile.sweepLeftovers(); ExportFiles.sweep(); Perf.startWatchdog() }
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
                ZStack {
                    // Below the lock screen: built during the unlock, shown only once the stage is .unlocked.
                    if model.stage == .unlocked || prebuilt.building {
                        let live = model.stage == .unlocked
                        MainTabs().opacity(live ? 1 : 0).allowsHitTesting(live).accessibilityHidden(!live)
                    }
                    switch model.stage {
                    case .signedOut: if model.showSignIn { SignInView() } else { WelcomeView() }
                    case .localSetup(let step): LocalSetupView(step: step)
                    case .localLocked: LocalLockedView()
                    case .signUp: SignUpView()
                    case .secondFactor: SecondFactorView()
                    case .recovery: if model.planGate { PlanGateView(app: model) } else { RecoveryView() }
                    case .faceIdOffer: FaceIdOfferView()
                    case .autofillOffer: AutoFillOfferView()
                    case .locked: UnlockView()
                    case .unlocked: EmptyView()
                    }
                }
            }
            .upgradeResumeHost()
            .backupAskHost()
            .openBackupHost()
            .backupDeleteFailedHost()
            .environmentObject(model)
            .environmentObject(autofill)
            .environmentObject(prebuilt)
            .environmentObject(VaultIndex.shared)
            .environmentObject(HealthStore.shared)
            .onChange(of: model.stage) { _, st in if st != .locked { prebuilt.building = false } }
            .onReceive(model.$stage.dropFirst()) { if $0 == .unlocked { LaunchTiming.mark("unlocked"); Signpost.begin("unlocked-to-list") } }   // willSet: the moment the derivation ended
            .task { BackupEngine.shared.start(model) }
            .task { await autofill.refresh() }
            .task { await DebugSeed.runIfRequested() }
            .task { await LaunchScript.runIfRequested(model) }
            .task { if model.stage == .signedOut { await model.detectAccount() } }
            .modifier(CredentialExchange.ImportHandler(model: model))
            .modifier(AddCodeHost(model: model))
            .modifier(SessionEndedHost(model: model))
            .onChange(of: phase) { _, p in
                if p == .active, model.lockOnReturn {   // not the stage: the watcher on the tabs may have locked already
                    PrivacyCover.releaseAfterLock(model)   // the cover stays up until the lock screen stands
                } else {
                    PrivacyCover.set(p != .active)
                }
                model.live.setForeground(p == .active)
                BackupEngine.shared.phase(p)
                if p == .active { Task { await autofill.refresh(); await model.freshen(); await model.writeIdentitiesOnForeground() } }
                if p == .active, model.stage == .signedOut { Task { await model.detectAccount() } }
            }
        }
        .bbWideRoot()
    }
}
