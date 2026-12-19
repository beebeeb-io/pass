import SwiftUI
import StoreKit

/// "Sync comes with a plan": the paywall shown in place of the dead end when sync is refused with pass_not_enabled.
/// Same type, buttons and spacing as the Turn-on-sync steps. Prices are StoreKit's localized ones; the app shows no
/// web price and no link to a web checkout.
struct PaywallStep: View {
    @ObservedObject var m: UpgradeModel
    @ObservedObject var store: StoreModel
    let close: () -> Void
    /// "Continue" once the plan is active. Nil: carry on where sync was refused (`UpgradeModel.planActivated`).
    var onContinue: (() async -> Void)? = nil
    /// "Sign in with that account" on the other-account card. Nil: the host's default (`signInElsewhere`).
    var onSignInElsewhere: (() -> Void)? = nil
    @EnvironmentObject private var app: AppModel
    @Environment(\.theme) private var t
    @State private var selected: String?
    @State private var opened = false
    @State private var manage = false
    @State private var continuing = false

    private static let benefits: [(icon: String, title: String)] = [
        ("arrow.triangle.2.circlepath", "Sync on all your devices"),
        ("lock", "Still end-to-end encrypted"),
        ("person.2", "Sharing and Send"),
    ]

    private var chosen: Product? { store.products.first { $0.id == (selected ?? store.products.first?.id) } }

    var body: some View {
        Group {
            if case .active(let name) = store.outcome { activeBody(name) } else { buyBody }
        }
        .toolbar {
            if !isActive { ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: leave).accessibilityIdentifier("upgrade-back") } }
        }
        .navigationBarBackButtonHidden(true)
        .task {
            // An outcome or error left by an earlier visit (the store lives as long as the app) is not shown as new.
            if !opened { opened = true; store.clearOutcome() }
            if store.load == .idle { await store.loadProducts() }
        }
        .manageSubscriptionsSheet(isPresented: $manage)
    }

    /// "Not now" / Cancel. On the create path the account exists already: Settings then shows it with "Finish setup".
    private func leave() {
        if m.creating, !m.email.isEmpty { PendingAccount.save(m.email) }
        close()
    }

    private var isActive: Bool { if case .active = store.outcome { true } else { false } }

    /// The server took the purchase: the plan is active. Continue carries on (sync, or closes the sheet).
    private func activeBody(_ name: String?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    Image(systemName: "checkmark.circle.fill").font(.largeTitle).foregroundStyle(t.greenText).accessibilityHidden(true)
                    Text("Plan active").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader).accessibilityIdentifier("paywall-active-title")
                    Text(name.map { String(localized: "Your \($0) plan is active. Sync, sharing and Send come with it.", comment: "The placeholder is a plan name, such as Starter") }
                         ?? String(localized: "Your plan is active. Sync, sharing and Send come with it."))
                        .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("paywall-active-body")
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, Space.xl)
            }
            .scrollIndicators(.hidden)
            Foot {
                PrimaryButton(title: String(localized: "Continue"), busy: continuing, id: "paywall-continue") {
                    guard !continuing else { return }
                    continuing = true
                    PendingAccount.clear()
                    Task {
                        if let onContinue { await onContinue() } else { await m.planActivated() }
                        continuing = false
                    }
                }
            }
        }
        .accessibilityIdentifier("paywall-active")
    }

    /// "Sign in with that account": a signed-in account (refused write, no-plan gate) signs out to the sign-in screen;
    /// the Turn-on-sync flow on this iPhone's vault goes to its sign-in step (the vault moves into the paying account).
    private func signInElsewhere() {
        store.clearOutcome()
        if let onSignInElsewhere { onSignInElsewhere(); return }
        if m.refusedWrite { app.planRefused = false; Task { await app.signOut() }; return }
        m.needsPlan = false
        m.start()
    }

    private var buyBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    VStack(alignment: .leading, spacing: Space.md) {
                        Text("Sync comes with a plan").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("paywall-title").accessibilityAddTraits(.isHeader)
                        Text("Your vault is ready. Choose a plan to turn on sync. Nothing on this iPhone is removed.")
                            .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                    }
                    benefits
                    switch store.load {
                    case .idle, .loading: ProgressView().frame(maxWidth: .infinity).padding(.vertical, Space.xl).accessibilityIdentifier("paywall-loading")
                    case .failed: failed
                    case .ready: plans
                    }
                    status.id("paywall-status")
                    fineprint
                }
                .padding(.top, Space.md)
            }
            .scrollIndicators(.hidden)
            // The outcome shows right away, also when the plans are scrolled away from it.
            .onChange(of: store.outcome) { _, o in if o != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
            .onChange(of: store.message) { _, msg in if msg != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
            }
            Foot {
                PrimaryButton(title: buyTitle, busy: store.buying != nil, id: "paywall-buy") { if let p = chosen { Task { await store.purchase(p) } } }
                    .disabled(chosen == nil || store.restoring)
                GlassButton(title: store.restoring ? "Restoring…" : "Restore Purchases", id: "paywall-restore") { Task { await store.restore() } }
                    .disabled(store.buying != nil || store.restoring)
                GlassButton(title: "Not now", id: "paywall-close", action: leave)
            }
        }
    }

    /// Under the plans: the error line, "waiting for approval", or the other-account card.
    @ViewBuilder private var status: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            ErrorLine(text: store.message).accessibilityIdentifier("paywall-message")
            switch store.outcome {
            case .pending:
                Label { Text("Waiting for approval. Sync turns on once it is approved.").fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "hourglass").foregroundStyle(t.accentDeep) }
                    .font(.body).accessibilityElement(children: .combine).accessibilityIdentifier("paywall-pending")
            case .otherAccount: otherAccount
            default: EmptyView()
            }
        }
    }

    /// This Apple Account already pays for a plan bought under another Beebeeb account (pass-ios-launch 122). The server
    /// does not say which account; the two ways out: sign in with that account, or change the subscription at Apple.
    private var otherAccount: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Label { Text("This purchase belongs to another Beebeeb account").font(.headline).fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "person.crop.circle.badge.exclamationmark").foregroundStyle(t.redText) }
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier("paywall-other-title")
            Text("Your Apple Account already pays for a Beebeeb plan that was bought while signed in to another Beebeeb account. Sign in with that account to use it, or change the subscription in your Apple Account.")
                .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("paywall-other-body")
            GlassButton(title: String(localized: "Sign in with that account"), id: "paywall-other-sign-in") { signInElsewhere() }
            GlassButton(title: String(localized: "Manage subscription"), id: "paywall-other-manage") { manage = true }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.lg).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityIdentifier("paywall-other-account")
    }

    private var buyTitle: String {
        guard let p = chosen else { return String(localized: "Choose a plan") }
        return store.trialDays[p.id] != nil ? String(localized: "Start free trial") : String(localized: "Subscribe")
    }

    private var benefits: some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text("Every plan includes").font(.footnote.weight(.semibold)).foregroundStyle(t.textSecondary)
            ForEach(Self.benefits, id: \.title) { b in
                Label { Text(LocalizedStringKey(b.title)).font(.body) } icon: { Image(systemName: b.icon).foregroundStyle(t.accentDeep).frame(width: 24) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.lg).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier("paywall-includes")
    }

    private var failed: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Plans can't be loaded right now. Check your connection and try again.").font(.body).foregroundStyle(t.textSecondary)
            GlassButton(title: "Try again", id: "paywall-reload") { Task { await store.loadProducts() } }
        }
    }

    private var plans: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            ForEach(PassPlans.plans, id: \.self) { plan in
                let rows = store.products.filter { PassPlans.plan(of: $0.id) == plan }
                if !rows.isEmpty {
                    VStack(alignment: .leading, spacing: Space.xs) {
                        Text(rows[0].displayName).font(.headline).accessibilityAddTraits(.isHeader)
                        Text(rows[0].description).font(.footnote).foregroundStyle(t.textSecondary)
                        VStack(spacing: 0) {
                            ForEach(Array(rows.enumerated()), id: \.element.id) { i, p in
                                if i > 0 { Divider().overlay(t.separator) }
                                PlanRow(product: p, trialDays: store.trialDays[p.id], selected: p.id == (selected ?? store.products.first?.id)) { selected = p.id }
                            }
                        }
                        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                        .padding(.top, Space.xs)
                    }
                }
            }
        }
    }

    private var fineprint: some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text("Payment is charged to your Apple Account. The plan renews each period until you cancel it in your Apple Account settings, at least 24 hours before it renews.")
                .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: Space.lg) {
                Link("Terms of Use", destination: PassPlans.termsURL).accessibilityIdentifier("paywall-terms")
                Link("Privacy", destination: PassPlans.privacyURL).accessibilityIdentifier("paywall-privacy")
            }
            .font(.footnote.weight(.medium))
        }
    }
}

/// Settings > "Finish setup: choose a plan" and the "needs sync" cards while an account waits for its plan
/// (pass-ios-launch 122). While this run still holds that account's sign-in (right after "Not now") the paywall opens at
/// once; once the plan is active, or without that sign-in (after a relaunch), Turn on sync signs in and moves the vault up.
struct FinishSetupSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    private enum Phase { case paywall, sync }
    @State private var phase: Phase?

    var body: some View {
        Group {
            switch phase {
            case .paywall: FinishPaywall(app: app, close: { dismiss() }, next: { phase = .sync })
            case .sync: TurnOnSyncSheet()
            case nil: ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task {
            guard phase == nil else { return }
            let s = app.session
            phase = await Task.detached { s.isSignedIn() }.value ? .paywall : .sync
        }
    }
}

private struct FinishPaywall: View {
    @StateObject private var m: UpgradeModel
    @ObservedObject private var store: StoreModel
    let close: () -> Void
    let next: () -> Void
    init(app: AppModel, close: @escaping () -> Void, next: @escaping () -> Void) {
        _m = StateObject(wrappedValue: UpgradeModel(app: app))
        _store = ObservedObject(wrappedValue: app.plans)
        self.close = close; self.next = next
    }
    var body: some View {
        NavigationStack {
            PaywallStep(m: m, store: store, close: close, onContinue: { next() }, onSignInElsewhere: next)
                .padding(.horizontal, 20).padding(.bottom, 12)
        }
    }
}

/// One product: period on the left, the price per period (most prominent) on the right, the trial under the period.
private struct PlanRow: View {
    let product: Product
    let trialDays: Int?
    let selected: Bool
    let action: () -> Void
    @Environment(\.theme) private var t

    private var period: String {
        switch product.subscription?.subscriptionPeriod.unit {
        case .year: String(localized: "Yearly")
        default: String(localized: "Monthly")
        }
    }
    private var per: String {
        switch product.subscription?.subscriptionPeriod.unit {
        case .year: String(localized: "per year")
        default: String(localized: "per month")
        }
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.md) {
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? t.accentDeep : t.textTertiary).imageScale(.large)
                VStack(alignment: .leading, spacing: 2) {
                    Text(period).font(.body.weight(.medium))
                    if let d = trialDays {
                        Text("\(d)-day free trial").font(.footnote).foregroundStyle(t.greenText)
                    }
                }
                Spacer(minLength: Space.sm)
                VStack(alignment: .trailing, spacing: 2) {
                    Text(product.displayPrice).font(.title3.weight(.semibold))
                    Text(per).font(.footnote).foregroundStyle(t.textSecondary)
                }
            }
            .padding(.horizontal, Space.lg).padding(.vertical, Space.md)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).foregroundStyle(t.text)
        .accessibilityElement(children: .combine)
        .accessibilityValue(selected ? "selected" : "not selected")
        .accessibilityIdentifier("paywall-plan-\(product.id)")
    }
}

private struct Foot<C: View>: View {
    @ViewBuilder var content: () -> C
    var body: some View { VStack(spacing: Space.md, content: content).padding(.top, Space.md) }
}
