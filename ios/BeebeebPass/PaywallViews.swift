import BeebeebWide
import BeebeebAccountKit
import StoreKit
import SwiftUI

/// The plans sheet: the package's `PaywallView` (design F) driven by the
/// package's `StoreClient`, with what only Pass knows around it: the pending-account bookkeeping on "Not now", the
/// carry-on after "Done", and where "Sign in with that account" goes. Shown when sync is refused with pass_not_enabled,
/// at the plan gate and from "Finish setup".
struct PaywallStep: View {
    @ObservedObject var m: UpgradeModel
    @ObservedObject var store: StoreClient
    let close: () -> Void
    /// "Done" once the plan is active. Nil: carry on where sync was refused (`UpgradeModel.planActivated`).
    var onContinue: (() async -> Void)? = nil
    /// "Sign in with that account" on the other-account card. Nil: the host's default.
    var onSignInElsewhere: (() -> Void)? = nil
    @EnvironmentObject private var app: AppModel
    @Environment(\.scenePhase) private var phase
    /// The server took a purchase while this sheet was open: the package's close button then means "Done".
    @State private var activated = false
    /// The app was in the background: the App Store may have another Apple Account since.
    @State private var wasAway = false

    init(m: UpgradeModel, store: StoreClient, close: @escaping () -> Void, onContinue: (() async -> Void)? = nil,
         onSignInElsewhere: (() -> Void)? = nil) {
        self.m = m; self.store = store; self.close = close; self.onContinue = onContinue; self.onSignInElsewhere = onSignInElsewhere
    }

    var body: some View {
        AccountKitThemed {
            PaywallView(store: store, onClose: finish, onSignInElsewhere: signInElsewhere, onContinue: proceed,
                        icons: [Image("ProductPass"), Image("ProductDrive")])
        }
        .onChange(of: store.outcome) { _, o in if case .active = o { activated = true } }
        .task { store.held = nil; await store.load(); await store.deliverUnfinished() }   // an approval that came while no paywall was open
        // Back from Apple's page under "Manage subscription": the payment may be fixed, or the plan ended.
        // The other-account card may be about an Apple Account that is signed out by now; the next tap asks the server again.
        .onChange(of: phase) { _, p in
            if p == .background { wasAway = true }
            guard p == .active else { return }
            let other = wasAway && store.outcome == .otherAccount
            wasAway = false
            if other { store.clearOutcome() }
            if other || store.held != nil { Task { await store.load() } }
        }
    }

    /// Close ("Not now", the x) or Done.
    private func finish() {
        if activated { proceed() } else { leave() }
    }

    /// The account has its plan, bought here just now or held from elsewhere already: carry on.
    private func proceed() {
        PendingAccount.clear()
        Task { if let onContinue { await onContinue() } else { await m.planActivated() } }
    }

    /// "Not now" / close. On the create path the account exists already: Settings then shows it with "Finish setup".
    private func leave() {
        if !m.email.isEmpty {
            if m.creating { PendingAccount.save(m.email) }
            else if m.needsPlan, !m.refusedWrite { PendingAccount.saveSignedIn(m.email) }   // 127: sign-in path, no plan
        }
        close()
    }

    /// "Sign in with that account": a signed-in account (refused write, no-plan gate) signs out to the sign-in screen;
    /// the Turn-on-sync flow on this iPhone's vault goes to its sign-in step (the vault moves into the paying account).
    private func signInElsewhere() {
        if let onSignInElsewhere { onSignInElsewhere(); return }
        if m.refusedWrite { app.planRefused = false; Task { await app.signOut() }; return }
        m.signInInstead()
    }
}

/// Settings > "Finish setup: choose a plan" and the "needs sync" cards while an account waits for its plan
/// (pass-ios-launch 122). While this run still holds that account's sign-in (right after "Not now") the paywall opens at
/// once; once the plan is active, or without that sign-in (after a relaunch), Turn on sync signs in and moves the vault up.
struct FinishSetupSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    private enum Phase { case paywall, sync, signIn(String) }
    @State private var phase: Phase?

    var body: some View {
        Group {
            switch phase {
            case .paywall: FinishPaywall(app: app, close: { dismiss() }, next: { phase = .sync })
            case .sync: TurnOnSyncSheet()
            case .signIn(let email): TurnOnSyncSheet(signInEmail: email)
            case nil: ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task {
            guard phase == nil else { return }
            let s = app.session
            let signedIn = await Task.detached { s.isSignedIn() }.value
            // A plan bought elsewhere (web) is picked up here: no paywall, Turn on sync carries on.
            let planActive = signedIn ? await Task.detached { (try? s.applePlanState()).flatMap(PlanState.parse).map { $0.plan != "none" && !$0.plan.isEmpty } ?? false }.value : false
            switch FinishSetupStart.start(signedIn: signedIn, planActive: planActive) {
            case .plans: phase = .paywall
            case .sync: phase = .sync
            case .signIn: phase = PendingAccount.email(in: app).map(Phase.signIn) ?? .sync
            }
        }
    }
}

private struct FinishPaywall: View {
    @StateObject private var m: UpgradeModel
    @ObservedObject private var store: StoreClient
    @Environment(\.bbWindow) private var window
    let close: () -> Void
    let next: () -> Void
    init(app: AppModel, close: @escaping () -> Void, next: @escaping () -> Void) {
        _m = StateObject(wrappedValue: UpgradeModel(app: app))
        _store = ObservedObject(wrappedValue: app.plans)
        self.close = close; self.next = next
    }
    var body: some View {
        let wide = BlockWindow.fits(window.size)
        // One PaywallStep for both forms: the chosen plan and what was bought stand in it, and a window can be made smaller.
        PaywallStep(m: m, store: store, close: close, onContinue: { next() }, onSignInElsewhere: next)
            .padding(.horizontal, wide ? 0 : 20).padding(.bottom, wide ? 0 : 12)
    }
}
