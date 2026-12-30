import BeebeebWide
import SwiftUI
import StoreKit

/// The plans sheet, design F: one plan for every Beebeeb app. The
/// yellow ticket names the plan and its storage, with the plan switch inside it; two tiles pick the period; the pinned
/// footer buys. In a large window the same parts stand together as one block. Every plan, amount, unit, name, price, trial and saving comes from `StoreClient.offers`.
public struct PaywallView: View {
    @ObservedObject var store: StoreClient
    let onClose: () -> Void
    let onSignInElsewhere: () -> Void
    private let lead: LocalizedStringKey
    /// The icons of the apps the plan is for, in order. The package has no pictures; none hides the row.
    private let icons: [Image]
    /// "Continue" under a plan that was bought elsewhere (`StoreClient.held`).
    let onContinue: () -> Void

    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.paywallStaticLayout) private var staticLayout
    @Environment(\.openURL) private var openURL
    #if os(iOS)
    @Environment(\.bbWindow) private var window
    #endif
    @State private var plan: String?
    @State private var period = "yearly"
    @State private var opened = false
    @State private var manage = false
    private var ty = PaywallType()

    /// `onContinue` nil: `onClose`.
    public init(store: StoreClient, onClose: @escaping () -> Void, onSignInElsewhere: @escaping () -> Void, onContinue: (() -> Void)? = nil,
                lead: LocalizedStringKey = "Pass and Drive today, and what we build next. Your storage is shared between them.",
                icons: [Image] = []) {
        self.store = store; self.onClose = onClose; self.onSignInElsewhere = onSignInElsewhere; self.onContinue = onContinue ?? onClose
        self.lead = lead; self.icons = icons
    }

    private static let benefits: [(icon: String, title: LocalizedStringKey)] = [
        ("lock", "End-to-end encrypted, made in Europe"),
        ("iphone", "Sync on all your devices"),
        ("person.2", "Sharing and Send"),
    ]

    /// The sheet's scroller. The snapshot helper's ImageRenderer draws nothing inside a ScrollView (or a ProgressView), so
    /// the tests set `paywallStaticLayout` and the content is laid out plainly from the top instead.
    @ViewBuilder private func scroller<C: View>(@ViewBuilder _ content: () -> C) -> some View {
        if staticLayout { content().frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top) }
        else { ScrollView { content() }.scrollIndicators(.hidden) }
    }

    // MARK: offers

    private var plans: [OfferPlan] { store.offers.plans.sorted { $0.sortOrder < $1.sortOrder } }
    private var currentID: String { plan ?? store.offers.defaultPlan }
    private var current: OfferPlan? { plans.first { $0.id == currentID } ?? plans.first }
    private func offer(_ p: OfferPlan?, _ per: String) -> OfferPeriod? { p?.periods.first { $0.period == per } }
    private var chosen: OfferPeriod? { offer(current, period) }
    private func storageText(_ p: OfferPlan) -> String { p.storageAmount + " " + p.storageUnit }

    private var cardFill: Color { t.dark ? t.card : t.tile }
    private var iconTint: Color { t.dark ? t.accent : t.accentDeep }

    public var body: some View {
        ZStack {   // one view: the tasks and sheets around it stay when the form changes
            #if os(iOS)
            if !staticLayout, BlockWindow.fits(window.size) { blockPage } else { sheet }
            #else
            sheet
            #endif
        }
        .manageSubscriptionsSheet(isPresented: $manage)
        .onChange(of: manage) { _, open in if !open { Task { await store.checkChargedTwice() } } }
        .task {
            if !opened { opened = true; store.opened() }
            store.start()
        }
    }

    private var sheet: some View {
        Group {
            if case .active(let name) = store.outcome { activeBody(name) } else if let held = store.held { heldBody(held) } else { buyBody }
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
    }

    // MARK: buy

    private var buyBody: some View {
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                scroller {
                    VStack(alignment: .leading, spacing: 0) {
                        header
                        ticket(current, active: false).padding(.top, 18)
                        if !ownedElsewhere {
                            benefits.padding(.top, 18).padding(.horizontal, 6)
                            periods.padding(.top, 18)
                        }
                        status.id("paywall-status").padding(.top, ownedElsewhere ? 18 : Space.md)
                        if typeSize.isAccessibilitySize { secondary.padding(.top, Space.lg) }
                    }
                    .padding(.bottom, Space.md)
                }
                .onChange(of: store.outcome) { _, o in if o != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
                .onChange(of: store.message) { _, m in if m != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
            }
            footer
        }
        .overlay(alignment: .topTrailing) { closeButton }
    }

    #if os(iOS)
    /// The same parts in a large window, as one block. The cross is in the bar of the system there.
    private var blockPage: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                BlockPage(ground: t.surface, close: onClose) {
                    if case .active(let name) = store.outcome {
                        appsRow.padding(.horizontal, 4).blockPart(.head)
                        activeTicket(name)
                            // On an anchor behind it, so the parts keep their own ids.
                            .background(Color.clear.accessibilityElement().accessibilityIdentifier("paywall-active"))
                            .blockPart(.head)
                        activeNote(name).padding(.horizontal, 4).blockPart(.head)
                        benefits.padding(.horizontal, 6)
                        activeButton
                    } else if let held = store.held {
                        appsRow.padding(.horizontal, 4).blockPart(.head)
                        heldTicket(held).blockPart(.head)
                        heldNote(held).padding(.horizontal, 4).blockPart(.head)
                        if store.chargedTwice { messageLine }
                        if held.hasSync { benefits.padding(.horizontal, 6) }
                        heldButton(held)
                        heldManage(held).blockCentred()
                    } else {
                        header.blockPart(.head)
                        ticket(current, active: false)
                        if !ownedElsewhere {
                            benefits.padding(.horizontal, 6).blockPart(.aside)
                            periods
                        }
                        status.id("paywall-status")
                        mainButton
                        secondary.blockCentred()
                    }
                }
                .onChange(of: store.outcome) { _, o in if o != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
                .onChange(of: store.message) { _, m in if m != nil { withAnimation { proxy.scrollTo("paywall-status", anchor: .center) } } }
            }
        }
    }
    #endif

    /// The purchase belongs to another Beebeeb account (PI-SAP06): no benefits, tiles or buy button, only the card.
    private var ownedElsewhere: Bool { if case .otherAccount = store.outcome { return true } else { return false } }

    private var closeButton: some View {
        Button(action: onClose) {
            Image(systemName: "xmark").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textSecondary)
                .frame(width: 32, height: 32).background(t.tile, in: Circle())
                .frame(width: 44, height: 44).contentShape(Circle())
        }
        .buttonStyle(.plain)
        .offset(x: 8, y: -2)
        .accessibilityLabel(Text("Close")).accessibilityIdentifier("paywall-close-x")
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 0) {
            appsRow.padding(.top, 14)
            Text("One plan for\nevery Beebeeb app")
                .font(.system(size: ty.title, weight: .heavy).width(.expanded)).tracking(-0.04 * ty.title)
                .padding(.vertical, -0.05 * ty.title)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 14)
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier("paywall-title")
            Text(lead)
                .font(.system(size: ty.lead)).lineSpacing(3).foregroundStyle(t.textSecondary)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 7)
                .accessibilityIdentifier("paywall-lead")
        }
        .padding(.horizontal, 4)
    }

    /// The apps' own icons (Pass, Drive) and a dashed tile for what comes next.
    @ViewBuilder private var appsRow: some View {
        if !icons.isEmpty {
            HStack(spacing: 8) {
                ForEach(icons.indices, id: \.self) { i in
                    icons[i].resizable().interpolation(.high).frame(width: 46, height: 46)
                        .clipShape(RoundedRectangle(cornerRadius: 12))
                }
                Image(systemName: "plus").font(.system(size: 18, weight: .light)).foregroundStyle(t.textTertiary)
                    .frame(width: 46, height: 46)
                    .background(t.dark ? Color(hex: 0x0C0C0D) : t.tile, in: RoundedRectangle(cornerRadius: 12))
                    .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(t.textTertiary, style: StrokeStyle(lineWidth: 1.5, dash: [4, 3])))
            }
            .accessibilityHidden(true)
        }
    }

    /// The yellow ticket: the plan's name, its storage huge, and (while buying) the switch that picks the plan.
    private func ticket(_ p: OfferPlan?, name planName: String? = nil, active: Bool, hasSync: Bool = true, paymentFailed: Bool = false) -> some View {
        let ink = t.accentTextOn
        let name = Text(planName ?? p?.name ?? "").font(.system(size: ty.label, weight: .heavy)).tracking(0.04 * ty.label)
            .textCase(.uppercase).foregroundStyle(ink.opacity(0.65)).accessibilityIdentifier("paywall-plan-name")
        return VStack(alignment: .leading, spacing: 0) {
            if active {
                if planName != "" { name }
                Label { paymentFailed ? Text("Plan not active") : hasSync ? Text("Plan active") : Text("Sync not included") } icon: { Image(systemName: hasSync ? "checkmark.circle.fill" : "xmark.circle.fill") }
                    .font(.system(size: ty.active, weight: .heavy).width(.expanded)).tracking(-0.03 * ty.active)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 6)
                    .accessibilityAddTraits(.isHeader).accessibilityIdentifier("paywall-active-title")
            } else if typeSize.isAccessibilitySize {
                name
                switcher.padding(.top, Space.sm)
            } else {
                HStack(alignment: .center, spacing: Space.sm) { name; Spacer(minLength: Space.sm); switcher }
            }
            if let p {
                HStack(alignment: .firstTextBaseline, spacing: 3) {
                    Text(p.storageAmount).font(.system(size: ty.storage, weight: .heavy).width(.expanded)).tracking(-0.04 * ty.storage)
                    Text(p.storageUnit).font(.system(size: ty.unit, weight: .heavy).width(.expanded)).tracking(-0.04 * ty.unit)
                }
                .lineLimit(1).minimumScaleFactor(0.5)
                .padding(.vertical, -0.11 * ty.storage).padding(.top, 2)
                .accessibilityElement(children: .combine).accessibilityIdentifier("paywall-storage")
                Text("Storage for all your Beebeeb apps").font(.system(size: ty.small, weight: .semibold)).foregroundStyle(ink.opacity(0.66))
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 4)
            }
        }
        .foregroundStyle(ink)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 14).padding(.horizontal, 18)
        .background(t.accent, in: RoundedRectangle(cornerRadius: 22))
        .accessibilityElement(children: .contain).accessibilityIdentifier("paywall-card")
    }

    /// The chips inside the ticket, one per offered plan: picks the plan.
    private var switcher: some View {
        HStack(spacing: 0) {
            ForEach(plans) { p in
                let on = p.id == current?.id
                Button { plan = p.id } label: {
                    Text(storageText(p)).font(.system(size: ty.small, weight: .bold)).lineLimit(1).fixedSize()
                        .padding(.vertical, 5).padding(.horizontal, 10)
                        .foregroundStyle(on ? t.accent : t.accentTextOn)
                        .background(on ? t.accentTextOn : .clear, in: RoundedRectangle(cornerRadius: 9))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("\(p.name), \(storageText(p))"))
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityIdentifier("paywall-plan-\(p.id)")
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

    // MARK: periods

    @ViewBuilder private var periods: some View {
        let state: StoreClient.Load = store.load
        if state == .failed {
            failed
        } else {
            // Loading keeps both tiles, each with a spinner where the price goes (PI-SAP02).
            AdaptiveStack(alignment: .top, spacing: 10) {
                periodTile("monthly", loading: state != .ready)
                periodTile("yearly", loading: state != .ready)
            }
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier(state == .ready ? "paywall-tiles" : "paywall-loading")
        }
    }

    private func periodTile(_ per: String, loading: Bool = false) -> some View {
        let o = offer(current, per)
        let on = per == period
        let yearly = per == "yearly"
        let sub: String = {
            guard yearly, let m = o.flatMap({ store.perMonth[$0.productID] ?? $0.perMonth }) else { return String(localized: "per month") }
            return String(localized: "\(m) per month", comment: "Under a yearly price: the same price per month, such as € 3,92 per month")
        }()
        return Button { period = per } label: {
            VStack(alignment: .leading, spacing: 0) {
                Text(yearly ? "Yearly" : "Monthly").font(.system(size: ty.small)).foregroundStyle(t.textSecondary)
                // While loading the priced rows are laid out invisibly, so the tile keeps its height when prices arrive.
                Text(loading ? "€ 00,00" : (o?.displayPrice ?? "–")).font(.system(size: ty.price, weight: .bold)).foregroundStyle(t.text).padding(.top, 2)
                    .opacity(loading ? 0 : 1)
                Text(sub).font(.system(size: ty.tiny)).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
                    .opacity(loading ? 0 : 1)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(.vertical, 10).padding(.horizontal, 14)
            .background(cardFill, in: RoundedRectangle(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(on ? t.accent : .clear, lineWidth: 1.5))
            .overlay(alignment: .topLeading) {
                if loading {
                    (staticLayout ? AnyView(Image(systemName: "circle.dotted").foregroundStyle(t.textSecondary)) : AnyView(ProgressView()))
                        .frame(height: ty.price * 1.3).padding(.leading, 16).padding(.top, 10 + ty.small * 1.2 + 6)
                }
            }
            .overlay(alignment: .topTrailing) {
                if !loading, yearly, let s = current?.savingsPercent {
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
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "wifi.slash").font(.system(size: ty.icon * 0.82)).foregroundStyle(t.text)
                    .frame(width: ty.icon + 4, height: ty.icon).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 4) {
                    Text("Plans can't be loaded right now").font(.system(size: ty.lead + 1, weight: .bold)).fixedSize(horizontal: false, vertical: true)
                    Text("Check your connection and try again.").font(.system(size: ty.lead - 0.5)).foregroundStyle(t.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Button { Task { await store.load() } } label: {
                Text("Try again").font(.system(size: ty.price - 1, weight: .semibold)).foregroundStyle(t.text)
                    .frame(maxWidth: .infinity).padding(.vertical, 15)
                    .background(t.dark ? Color.white.opacity(0.12) : Color.white, in: Capsule()).contentShape(Capsule())
            }
            .buttonStyle(.plain).accessibilityIdentifier("paywall-reload")
        }
        .padding(.vertical, 16).padding(.horizontal, 18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(cardFill, in: RoundedRectangle(cornerRadius: 22))
        .accessibilityIdentifier("paywall-failed")
    }

    private func secondaryButton(_ title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text(title).font(.headline).frame(maxWidth: .infinity) }
            .buttonStyle(OutlineButtonStyle()).accessibilityIdentifier(id)
    }

    // MARK: status

    /// Under the tiles: the error line (also "charged, not delivered"), "waiting for approval", or the other-account card.
    @ViewBuilder private var status: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            messageLine
            switch store.outcome {
            case .pending:
                HStack(spacing: 12) {
                    Image(systemName: "hourglass").font(.system(size: ty.icon * 0.82, weight: .medium)).foregroundStyle(iconTint)
                        .frame(width: ty.icon, height: ty.icon)
                    Text("Waiting for approval. Sync turns on once it is approved.").font(.system(size: ty.lead))
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 6)
                .accessibilityElement(children: .combine).accessibilityIdentifier("paywall-pending")
            case .otherAccount: otherAccount
            default: EmptyView()
            }
        }
    }

    @ViewBuilder private var messageLine: some View {
        if let msg = store.message {
            Label(msg, systemImage: "exclamationmark.circle").font(.subheadline).foregroundStyle(t.redText)
                .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("paywall-message")
            if store.chargedTwice {
                textButton(String(localized: "Manage subscription"), id: "paywall-charged-manage") { manage = true }
            }
        }
    }

    /// "...has a subscription for a plan on **m•••@beebeeb.io**. ..." when the server named the buyer, else the generic sentence.
    private var otherAccountBody: Text {
        if let who = store.ownerMasked {
            return Text("Your Apple Account already has a subscription for a plan on ") + Text(who).bold().foregroundColor(t.text)
                + Text(". Sign in with that account, or change the subscription in your Apple Account.")
        }
        return Text("Your Apple Account already has a subscription for a Beebeeb plan that was bought while signed in to another Beebeeb account. Sign in with that account, or change the subscription in your Apple Account.")
    }

    private var otherAccount: some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: "person.crop.circle.badge.exclamationmark").font(.system(size: ty.icon)).foregroundStyle(t.redText)
                .frame(width: ty.icon + 4).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.sm) {
                Text("This purchase belongs to another Beebeeb account").font(.system(size: ty.lead + 1, weight: .bold)).fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader).accessibilityIdentifier("paywall-other-title")
                otherAccountBody
                    .font(.system(size: ty.lead - 0.5)).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("paywall-other-body")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(Space.lg).background(cardFill, in: RoundedRectangle(cornerRadius: 16))
        .accessibilityIdentifier("paywall-other-account")
    }

    // MARK: footer

    /// "Try 14 days free" / "then € 46,99 per year" while the trial is open, else "Subscribe" / the price.
    static func cta(_ o: OfferPeriod?) -> (title: String, sub: String?) {
        guard let o, let price = o.displayPrice else { return (String(localized: "Choose a plan"), nil) }
        let per = o.period == "yearly" ? String(localized: "per year") : String(localized: "per month")
        if let d = o.trialDays, d > 0 {
            return (String(localized: "Try \(d) days free", comment: "The buy button while the free trial is open; the placeholder is days"),
                    String(localized: "then \(price) \(per)", comment: "Under Try N days free: the price after the trial, such as then € 46,99 per year"))
        }
        return (String(localized: "Subscribe"), "\(price) \(per)")
    }

    private var footer: some View {
        VStack(spacing: 0) {
            mainButton
            if !typeSize.isAccessibilitySize { secondary }
        }
        .padding(.top, Space.md)
    }

    private var mainButton: some View {
        let state: StoreClient.Load = store.load
        let c = Self.cta(state == .ready ? chosen : nil)
        let pending: Bool = { if case .pending = store.outcome { return !store.askedEarlier } else { return false } }()
        return Group {
            if ownedElsewhere {
                AmberButton(title: String(localized: "Sign in with that account"), sub: nil, busy: false, id: "paywall-other-sign-in") {
                    store.clearOutcome(); onSignInElsewhere()
                }
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            } else {
                AmberButton(title: c.title, sub: c.sub, busy: store.buying != nil, id: "paywall-buy") {
                    if let id = chosen?.productID { Task { await store.purchase(productID: id) } }
                }
                .disabled(!staticLayout && (chosen?.displayPrice == nil || state != .ready || pending || store.restoring || store.buying != nil))
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            }
        }
    }

    private var secondary: some View {
        VStack(spacing: 0) {
            AdaptiveStack(spacing: typeSize.isAccessibilitySize ? 0 : 22) {
                if ownedElsewhere {
                    textButton(String(localized: "Manage subscription"), id: "paywall-other-manage") { manage = true }
                } else {
                    textButton(store.restoring ? String(localized: "Restoring…") : String(localized: "Restore Purchases"), id: "paywall-restore") { Task { await store.restore() } }
                        .disabled(store.buying != nil || store.restoring)
                }
                textButton(String(localized: "Not now"), id: "paywall-close", action: onClose)
            }
            .padding(.top, 3)
            if !ownedElsewhere { legal }
        }
    }

    private func textButton(_ title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: ty.label)).foregroundStyle(t.textSecondary).padding(.vertical, 8).contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityIdentifier(id)
    }

    private var legal: some View {
        var terms = AttributedString(String(localized: "Terms of Use")); terms.link = URL(string: "https://beebeeb.io/terms")
        var privacy = AttributedString(String(localized: "Privacy")); privacy.link = URL(string: "https://beebeeb.io/privacy")
        let lead = AttributedString(String(localized: "Charged to your Apple Account. Renews until cancelled at least 24 hours before renewal.") + " ")
        return Text(lead + terms + AttributedString(" · ") + privacy)
            .font(.system(size: ty.legal)).lineSpacing(1.5).foregroundStyle(t.textTertiary).tint(t.textSecondary)
            .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("paywall-legal")
    }

    // MARK: plan bought elsewhere

    /// The account holds a plan that cannot be changed here: what it holds and where to change it. No price, no buy button, no
    /// restore. The storage only for a plan Apple bills: a trial on the web has less than its plan until the first payment.
    /// A failed payment: no storage either, the plan is not active.
    private func heldBody(_ h: HeldPlan) -> some View {
        VStack(spacing: 0) {
            scroller {
                VStack(alignment: .leading, spacing: 0) {
                    appsRow.padding(.top, 14).padding(.horizontal, 4)
                    heldTicket(h).padding(.top, 18)
                    heldNote(h).padding(.top, 14).padding(.horizontal, 4)
                    if store.chargedTwice { VStack(alignment: .leading, spacing: 0) { messageLine }.padding(.top, 14).padding(.horizontal, 4) }
                    if h.hasSync { benefits.padding(.top, 18).padding(.horizontal, 6) }
                }
                .padding(.bottom, Space.md)
            }
            heldButton(h).padding(.top, Space.md)
            heldManage(h).padding(.top, 3)
        }
        .overlay(alignment: .topTrailing) { closeButton }
    }

    private func heldTicket(_ h: HeldPlan) -> some View {
        ticket(h.manageURL == nil || h.paymentFailed ? nil : plans.first { $0.id == h.planID }, name: h.name, active: true,
               hasSync: h.hasSync, paymentFailed: h.paymentFailed)
    }

    private func heldNote(_ h: HeldPlan) -> some View {
        Text(h.note).font(.system(size: ty.lead)).lineSpacing(3).foregroundStyle(t.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("paywall-held-note")
    }

    private func heldButton(_ h: HeldPlan) -> some View {
        AmberButton(title: h.hasSync ? String(localized: "Continue") : String(localized: "Not now"), sub: nil, id: "paywall-held-continue",
                    action: h.hasSync ? onContinue : onClose)
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }

    @ViewBuilder private func heldManage(_ h: HeldPlan) -> some View {
        if let url = h.manageURL {
            textButton(String(localized: "Manage subscription"), id: "paywall-held-manage") { openURL(url) }
        }
    }

    // MARK: plan active

    private func activeBody(_ name: String?) -> some View {
        VStack(spacing: 0) {
            scroller {
                VStack(alignment: .leading, spacing: 0) {
                    appsRow.padding(.top, 14).padding(.horizontal, 4)
                    activeTicket(name).padding(.top, 18)
                    activeNote(name).padding(.top, 14).padding(.horizontal, 4)
                    benefits.padding(.top, 18).padding(.horizontal, 6)
                }
                .padding(.bottom, Space.md)
            }
            activeButton.padding(.top, Space.md).padding(.bottom, Space.lg)
        }
        .accessibilityIdentifier("paywall-active")
    }

    private func activeTicket(_ name: String?) -> some View {
        ticket(name.flatMap { n in plans.first { $0.name == n } } ?? current, active: true)
    }

    private func activeNote(_ name: String?) -> some View {
        Text(name.map { String(localized: "Your \($0) plan is active. Sync, sharing and Send come with it.", comment: "The placeholder is a plan name, such as Starter") }
             ?? String(localized: "Your plan is active. Sync, sharing and Send come with it."))
            .font(.system(size: ty.lead)).lineSpacing(3).foregroundStyle(t.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("paywall-active-body")
    }

    private var activeButton: some View {
        AmberButton(title: String(localized: "Done"), sub: nil, id: "paywall-continue") { store.clearOutcome(); onClose() }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
}

private struct PaywallStaticLayoutKey: EnvironmentKey { static let defaultValue = false }
extension EnvironmentValues {
    /// Tests only: lay the sheet out without ScrollView / ProgressView / disabled state, which ImageRenderer cannot draw.
    var paywallStaticLayout: Bool { get { self[PaywallStaticLayoutKey.self] } set { self[PaywallStaticLayoutKey.self] = newValue } }
}

private struct AdaptiveStack<Content: View>: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    var alignment: VerticalAlignment = .center
    var spacing: CGFloat? = nil
    @ViewBuilder var content: () -> Content
    var body: some View {
        if typeSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: spacing, content: content)
        } else {
            HStack(alignment: alignment, spacing: spacing, content: content)
        }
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
