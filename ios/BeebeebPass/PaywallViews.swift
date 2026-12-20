import SwiftUI
import StoreKit

/// The plans sheet (pass-ios-launch 126, design F of board/briefs/pass-ios-launch/lead-12-19-paywall-v4): one plan for
/// every Beebeeb app. The yellow ticket names the plan and its storage, with a switch inside it that picks the plan; two
/// tiles pick the period; the footer buys. Prices are StoreKit's localized ones; the app shows no web price and no link to
/// a web checkout. Shown when sync is refused with pass_not_enabled, at the plan gate and from "Finish setup".
struct PaywallStep: View {
    @ObservedObject var m: UpgradeModel
    @ObservedObject var store: StoreModel
    let close: () -> Void
    /// "Done" once the plan is active. Nil: carry on where sync was refused (`UpgradeModel.planActivated`).
    var onContinue: (() async -> Void)? = nil
    /// "Sign in with that account" on the other-account card. Nil: the host's default (`signInElsewhere`).
    var onSignInElsewhere: (() -> Void)? = nil
    /// The plan and period the sheet opens on: Basic, yearly (lead 12-19).
    var initialPlan: String? = nil
    var initialPeriod = "yearly"
    @EnvironmentObject private var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var plan: String?
    @State private var period: String?
    @State private var opened = false
    @State private var manage = false
    @State private var continuing = false
    private var ty = PaywallType()

    init(m: UpgradeModel, store: StoreModel, close: @escaping () -> Void, onContinue: (() async -> Void)? = nil,
         onSignInElsewhere: (() -> Void)? = nil, initialPlan: String? = nil, initialPeriod: String = "yearly") {
        self.m = m; self.store = store; self.close = close; self.onContinue = onContinue
        self.onSignInElsewhere = onSignInElsewhere; self.initialPlan = initialPlan; self.initialPeriod = initialPeriod
    }

    private static let benefits: [(icon: String, title: LocalizedStringKey)] = [
        ("lock", "End-to-end encrypted, made in Europe"),
        ("iphone", "Sync on all your devices"),
        ("person.2", "Sharing and Send"),
    ]

    private var currentPlan: String { plan ?? initialPlan ?? store.catalog.defaultPlan }
    /// The plans the switcher offers, in the server's order.
    private var planIDs: [String] { store.catalog.plans.map(\.id) }
    private var currentPeriod: String { period ?? initialPeriod }
    private func product(_ plan: String, _ period: String) -> Product? { store.products.first { $0.id == "io.beebeeb.pass.\(plan).\(period)" } }
    private var chosen: Product? { product(currentPlan, currentPeriod) }
    /// The plan's name from the server's catalog ("Basic"); the App Store's name, then the id capitalised, if it is missing.
    private func planName(_ plan: String) -> String { store.catalog.plan(plan)?.name ?? product(plan, "monthly")?.displayName ?? product(plan, "yearly")?.displayName ?? plan.capitalized }

    // The design's fills: cards and the close button sit on these, the ticket and the button on amber.
    private var cardFill: Color { t.dark ? t.card : t.tile }
    private var iconTint: Color { t.dark ? t.accent : t.accentDeep }

    var body: some View {
        Group {
            if case .active(let name) = store.outcome { activeBody(name) } else { buyBody }
        }
        .toolbar(.hidden, for: .navigationBar)
        .navigationBarBackButtonHidden(true)
        .task {
            // An outcome or error left by an earlier visit (the store lives as long as the app) is not shown as new.
            if !opened { opened = true; store.clearOutcome() }
            async let catalog: Void = store.loadCatalog()
            if store.load == .idle { await store.loadProducts() }
            await catalog
        }
        .manageSubscriptionsSheet(isPresented: $manage)
    }

    /// "Not now" / close. On the create path the account exists already: Settings then shows it with "Finish setup".
    private func leave() {
        if !m.email.isEmpty {
            if m.creating { PendingAccount.save(m.email) }
            else if m.needsPlan, !m.refusedWrite { PendingAccount.saveSignedIn(m.email) }   // 127: sign-in path, no plan
        }
        close()
    }

    // MARK: buy

    private var buyBody: some View {
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        header
                        ticket(plan: currentPlan, active: false).padding(.top, 18)
                        benefits.padding(.top, 18).padding(.horizontal, 6)
                        periods.padding(.top, 18)
                        status.id("paywall-status").padding(.top, Space.md)
                        // At the accessibility sizes only the buy button stays pinned; the rest scrolls with the sheet.
                        if typeSize.isAccessibilitySize { secondary.padding(.top, Space.lg) }
                    }
                    .padding(.bottom, Space.md)
                }
                .scrollIndicators(.hidden)
                // The outcome shows right away, also when the plans are scrolled away from it.
                .onChange(of: store.outcome) { _, o in if o != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
                .onChange(of: store.message) { _, msg in if msg != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
            }
            footer
        }
        .overlay(alignment: .topTrailing) { closeButton }
    }

    /// The round (x): 32 pt drawn, 44 pt to tap, 18 pt from the screen edge (the hosts pad 20).
    private var closeButton: some View {
        Button(action: leave) {
            Image(systemName: "xmark").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textSecondary)
                .frame(width: 32, height: 32).background(t.tile, in: Circle())
                .frame(width: 44, height: 44).contentShape(Circle())
        }
        .buttonStyle(.plain)
        .offset(x: 8, y: -2)
        .accessibilityLabel(Text("Close")).accessibilityIdentifier("upgrade-back")
    }

    /// Pass, Drive and a dashed tile for what comes next; the title; the line under it.
    private var header: some View {
        VStack(alignment: .leading, spacing: 0) {
            appsRow.padding(.top, 14)
            Text("One plan for\nevery Beebeeb app")
                .font(.system(size: ty.title, weight: .heavy).width(.expanded)).tracking(-0.04 * ty.title)
                .padding(.vertical, -0.05 * ty.title)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 14)
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier("paywall-title")
            Text("Pass and Drive today, and what we build next. Your storage is shared between them.")
                .font(.system(size: ty.lead)).lineSpacing(3).foregroundStyle(t.textSecondary)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 7)
                .accessibilityIdentifier("paywall-lead")
        }
        .padding(.horizontal, 4)
    }

    private var appsRow: some View {
        HStack(spacing: 8) {
            Image("ProductPass").resizable().frame(width: 46, height: 46).clipShape(RoundedRectangle(cornerRadius: 12))
            Image("ProductDrive").resizable().frame(width: 46, height: 46).clipShape(RoundedRectangle(cornerRadius: 12))
            Image(systemName: "plus").font(.system(size: 18, weight: .light)).foregroundStyle(Color(.tertiaryLabel))
                .frame(width: 46, height: 46)
                .background(t.dark ? Color(hex: 0x0C0C0D) : t.tile, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color(.tertiaryLabel), style: StrokeStyle(lineWidth: 1.5, dash: [4, 3])))
        }
        .accessibilityHidden(true)
    }

    /// The yellow ticket: the plan's name, its storage huge, and (while buying) the switch that picks the plan.
    /// Plan active: the same ticket with "Plan active" over the storage.
    private func ticket(plan: String, active: Bool) -> some View {
        let ink = t.accentTextOn
        let s = store.catalog.plan(plan).map { (amount: $0.amount, unit: $0.unit) } ?? PassPlans.storage[plan] ?? (amount: "", unit: "")
        let name = Text(planName(plan)).font(.system(size: ty.label, weight: .heavy)).tracking(0.04 * ty.label)
            .textCase(.uppercase).foregroundStyle(ink.opacity(0.65)).accessibilityIdentifier("paywall-plan-name")
        return VStack(alignment: .leading, spacing: 0) {
            if active {
                name
                Label { Text("Plan active") } icon: { Image(systemName: "checkmark.circle.fill") }
                    .font(.system(size: ty.active, weight: .heavy).width(.expanded)).tracking(-0.03 * ty.active)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 6)
                    .accessibilityAddTraits(.isHeader).accessibilityIdentifier("paywall-active-title")
            } else if typeSize.isAccessibilitySize {
                name
                switcher.padding(.top, Space.sm)
            } else {
                HStack(alignment: .center, spacing: Space.sm) { name; Spacer(minLength: Space.sm); switcher }
            }
            HStack(alignment: .firstTextBaseline, spacing: 3) {
                Text(s.amount).font(.system(size: ty.storage, weight: .heavy).width(.expanded)).tracking(-0.04 * ty.storage)
                Text(s.unit).font(.system(size: ty.unit, weight: .heavy).width(.expanded)).tracking(-0.04 * ty.unit)
            }
            .lineLimit(1).minimumScaleFactor(0.5)
            .padding(.vertical, -0.11 * ty.storage).padding(.top, 2)
            .accessibilityElement(children: .combine).accessibilityIdentifier("paywall-storage")
            Text("Storage for all your Beebeeb apps").font(.system(size: ty.small, weight: .semibold)).foregroundStyle(ink.opacity(0.66))
                .fixedSize(horizontal: false, vertical: true).padding(.top, 4)
        }
        .foregroundStyle(ink)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 14).padding(.horizontal, 18)
        .background(t.accent, in: RoundedRectangle(cornerRadius: 22))
        .accessibilityElement(children: .contain).accessibilityIdentifier("paywall-card")
    }

    /// 100 GB / 200 GB / 1 TB inside the ticket: picks the plan.
    private var switcher: some View {
        HStack(spacing: 0) {
            ForEach(planIDs, id: \.self) { p in
                let on = p == currentPlan
                Button { plan = p } label: {
                    Text(store.catalog.plan(p)?.storageText ?? PassPlans.storageText(p)).font(.system(size: ty.small, weight: .bold)).lineLimit(1).fixedSize()
                        .padding(.vertical, 5).padding(.horizontal, 10)
                        .foregroundStyle(on ? t.accent : t.accentTextOn)
                        .background(on ? t.accentTextOn : .clear, in: RoundedRectangle(cornerRadius: 9))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("\(planName(p)), \(store.catalog.plan(p)?.storageText ?? PassPlans.storageText(p))"))
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityIdentifier("paywall-plan-\(p)")
            }
        }
        .padding(3)
        .background(t.accentTextOn.opacity(0.12), in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .contain).accessibilityIdentifier("paywall-plan-switch")
    }

    private var benefits: some View {
        VStack(alignment: .leading, spacing: 11) {
            ForEach(Self.benefits, id: \.icon) { b in
                HStack(spacing: 12) {
                    Image(systemName: b.icon).font(.system(size: ty.icon * 0.82, weight: .medium)).foregroundStyle(iconTint)
                        .frame(width: ty.icon, height: ty.icon)
                    Text(b.title).font(.system(size: ty.lead)).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine).accessibilityIdentifier("paywall-includes")
    }

    /// Monthly and Yearly tiles with StoreKit's prices; loading and the reload while the products are not there.
    @ViewBuilder private var periods: some View {
        switch store.load {
        case .idle, .loading: ProgressView().frame(maxWidth: .infinity).padding(.vertical, Space.xl).accessibilityIdentifier("paywall-loading")
        case .failed: failed
        case .ready:
            AdaptiveStack(alignment: .top, spacing: 10) {
                periodTile("monthly")
                periodTile("yearly")
            }
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var savings: Int? {
        guard let mo = product(currentPlan, "monthly"), let yr = product(currentPlan, "yearly") else { return nil }
        return PassPlans.savingsPercent(monthly: mo.price, yearly: yr.price)
    }

    private func periodTile(_ per: String) -> some View {
        let p = product(currentPlan, per)
        let on = per == currentPeriod
        let yearly = per == "yearly"
        let sub: String = {
            guard yearly, let p else { return String(localized: "per month") }
            let month = (p.price / 12).formatted(p.priceFormatStyle)
            return String(localized: "\(month) per month", comment: "Under a yearly price: the same price per month, such as € 3,92 per month")
        }()
        return Button { period = per } label: {
            VStack(alignment: .leading, spacing: 0) {
                Text(yearly ? "Yearly" : "Monthly").font(.system(size: ty.small)).foregroundStyle(t.textSecondary)
                Text(p?.displayPrice ?? "–").font(.system(size: ty.price, weight: .bold)).foregroundStyle(t.text).padding(.top, 2)
                Text(sub).font(.system(size: ty.tiny)).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(.vertical, 10).padding(.horizontal, 14)
            .background(cardFill, in: RoundedRectangle(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(on ? t.accent : .clear, lineWidth: 1.5))
            .overlay(alignment: .topTrailing) {
                if yearly, let s = savings {
                    Text("−\(s)%").font(.system(size: ty.badge, weight: .bold)).foregroundStyle(t.accentTextOn)
                        .padding(.vertical, 2).padding(.horizontal, 7)
                        .background(t.accent, in: RoundedRectangle(cornerRadius: 8))
                        .offset(x: -10, y: -9)
                        .accessibilityLabel(Text("Save \(s)%")).accessibilityIdentifier("paywall-save")
                }
            }
            .contentShape(RoundedRectangle(cornerRadius: 16))
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("paywall-period-\(per)")
    }

    private var failed: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Plans can't be loaded right now. Check your connection and try again.").font(.body).foregroundStyle(t.textSecondary)
            GlassButton(title: "Try again", id: "paywall-reload") { Task { await store.loadProducts() } }
        }
    }

    /// Under the tiles: the error line, "waiting for approval", or the other-account card.
    @ViewBuilder private var status: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            ErrorLine(text: store.message).accessibilityIdentifier("paywall-message")
            switch store.outcome {
            case .pending:
                Label { Text("Waiting for approval. Sync turns on once it is approved.").fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "hourglass").foregroundStyle(iconTint) }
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
        .padding(Space.lg).background(cardFill, in: RoundedRectangle(cornerRadius: 16))
        .accessibilityIdentifier("paywall-other-account")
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

    // MARK: footer

    /// The buy button's two lines: "Try 14 days free" / "then € 46,99 per year" while the trial is open to this Apple
    /// Account, else "Subscribe" / the price.
    static func cta(product: Product?, trialDays: Int?) -> (title: String, sub: String?) {
        guard let p = product else { return (String(localized: "Choose a plan"), nil) }
        let per = p.subscription?.subscriptionPeriod.unit == .year ? String(localized: "per year") : String(localized: "per month")
        if let d = trialDays {
            return (String(localized: "Try \(d) days free", comment: "The buy button while the free trial is open; the placeholder is days"),
                    String(localized: "then \(p.displayPrice) \(per)", comment: "Under Try N days free: the price after the trial, such as then € 46,99 per year"))
        }
        return (String(localized: "Subscribe"), "\(p.displayPrice) \(per)")
    }

    private var footer: some View {
        let c = Self.cta(product: chosen, trialDays: chosen.flatMap { store.trialDays[$0.id] })
        return VStack(spacing: 0) {
            AmberButton(title: c.title, sub: c.sub, busy: store.buying != nil, id: "paywall-buy") {
                if let p = chosen { Task { await store.purchase(p) } }
            }
            .disabled(chosen == nil || store.restoring || store.buying != nil)
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            if !typeSize.isAccessibilitySize { secondary }
        }
        .padding(.top, Space.md)
    }

    /// Restore Purchases, Not now and the renewal terms under the buy button.
    private var secondary: some View {
        VStack(spacing: 0) {
            AdaptiveStack(spacing: typeSize.isAccessibilitySize ? 0 : 22) {
                textButton(store.restoring ? String(localized: "Restoring…") : String(localized: "Restore Purchases"), id: "paywall-restore") { Task { await store.restore() } }
                    .disabled(store.buying != nil || store.restoring)
                textButton(String(localized: "Not now"), id: "paywall-close", action: leave)
            }
            .padding(.top, 3)
            legal
        }
    }

    private func textButton(_ title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: ty.label)).foregroundStyle(t.textSecondary).padding(.vertical, 8).contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityIdentifier(id)
    }

    /// Renewal terms with the Terms of Use and Privacy links inline, as the design sets them.
    private var legal: some View {
        var terms = AttributedString(String(localized: "Terms of Use")); terms.link = PassPlans.termsURL
        var privacy = AttributedString(String(localized: "Privacy")); privacy.link = PassPlans.privacyURL
        let lead = AttributedString(String(localized: "Charged to your Apple Account. Renews until cancelled at least 24 hours before renewal.") + " ")
        return Text(lead + terms + AttributedString(" · ") + privacy)
            .font(.system(size: ty.legal)).lineSpacing(1.5).foregroundStyle(t.textTertiary).tint(t.textSecondary)
            .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("paywall-legal")
    }

    // MARK: plan active

    /// The server took the purchase: the ticket says "Plan active" over the storage; Done carries on (sync, or closes).
    private func activeBody(_ name: String?) -> some View {
        let bought = name.flatMap { n in store.products.first { $0.displayName == n } }.flatMap { PassPlans.plan(of: $0.id) } ?? currentPlan
        return VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    appsRow.padding(.top, 14).padding(.horizontal, 4)
                    ticket(plan: bought, active: true).padding(.top, 18)
                    Text(name.map { String(localized: "Your \($0) plan is active. Sync, sharing and Send come with it.", comment: "The placeholder is a plan name, such as Starter") }
                         ?? String(localized: "Your plan is active. Sync, sharing and Send come with it."))
                        .font(.system(size: ty.lead)).lineSpacing(3).foregroundStyle(t.textSecondary)
                        .fixedSize(horizontal: false, vertical: true).padding(.top, 14).padding(.horizontal, 4)
                        .accessibilityIdentifier("paywall-active-body")
                    benefits.padding(.top, 18).padding(.horizontal, 6)
                }
                .padding(.bottom, Space.md)
            }
            .scrollIndicators(.hidden)
            AmberButton(title: String(localized: "Done"), sub: nil, busy: continuing, id: "paywall-continue") {
                guard !continuing else { return }
                continuing = true
                PendingAccount.clear()
                Task {
                    if let onContinue { await onContinue() } else { await m.planActivated() }
                    continuing = false
                }
            }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            .padding(.top, Space.md).padding(.bottom, Space.lg)
        }
        .accessibilityIdentifier("paywall-active")
    }
}

/// The paywall's type sizes (design F), each scaled with Dynamic Type from its text style.
private struct PaywallType: DynamicProperty {
    @ScaledMetric(relativeTo: .title) var title: CGFloat = 28
    @ScaledMetric(relativeTo: .title2) var active: CGFloat = 22
    @ScaledMetric(relativeTo: .subheadline) var lead: CGFloat = 14.5
    @ScaledMetric(relativeTo: .largeTitle) var storage: CGFloat = 60
    @ScaledMetric(relativeTo: .title2) var unit: CGFloat = 24
    @ScaledMetric(relativeTo: .footnote) var label: CGFloat = 13
    @ScaledMetric(relativeTo: .footnote) var small: CGFloat = 12.5
    @ScaledMetric(relativeTo: .title3) var price: CGFloat = 18
    @ScaledMetric(relativeTo: .caption) var tiny: CGFloat = 11.5
    @ScaledMetric(relativeTo: .caption2) var badge: CGFloat = 11
    @ScaledMetric(relativeTo: .caption2) var legal: CGFloat = 10.5
    @ScaledMetric(relativeTo: .body) var icon: CGFloat = 22
}

/// The sheet's buy button: amber capsule, 54 pt, a second line under the title (the trial's price). PrimaryButton
/// carries one line only.
private struct AmberButton: View {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var isEnabled
    @ScaledMetric(relativeTo: .headline) private var size: CGFloat = 17
    @ScaledMetric(relativeTo: .caption) private var subSize: CGFloat = 12
    let title: String
    let sub: String?
    var busy = false
    let id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    ProgressView().tint(t.accentTextOn)
                } else {
                    VStack(spacing: 1) {
                        Text(title).font(.system(size: size, weight: .bold))
                        if let sub { Text(sub).font(.system(size: subSize, weight: .semibold)).opacity(0.7) }
                    }
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                }
            }
            .foregroundStyle(t.accentTextOn)
            .frame(maxWidth: .infinity, minHeight: 54)
            .padding(.horizontal, Space.lg)
            .background(t.accent.opacity(isEnabled || busy ? 1 : 0.5), in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text([title, sub].compactMap { $0 }.joined(separator: ", ")))
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(id)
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
            case .signIn: phase = PendingAccount.isSignIn() ? .signIn(PendingAccount.email(entryEmail: nil) ?? "") : .sync
            }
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
