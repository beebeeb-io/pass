import BeebeebWide
import BeebeebAccountKit
import Security
import StoreKit
import SwiftUI

/// List row content for the account screens: icon, title, optional second line and trailing value. The system
/// List draws the chevron of a NavigationLink and the row separators.
private struct AcctRow: View {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    let icon: String, title: LocalizedStringResource
    /// `value` is already localised by the caller (a count).
    var sub: LocalizedStringResource?, value: String?, red = false, tile = false
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 30
    @ScaledMetric(relativeTo: .body) private var glyph: CGFloat = 22
    var body: some View {
        HStack(spacing: 12) {
            if tile {
                Image(systemName: icon).font(.subheadline).foregroundStyle(t.textSecondary)
                    .frame(width: side, height: side).background(t.tile, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .accessibilityHidden(true)
            } else {
                Image(systemName: icon).frame(width: glyph).foregroundStyle(red ? t.redText : t.textSecondary)
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).foregroundStyle(red ? t.redText : t.text)
                if let sub { Text(sub).font(.footnote).foregroundStyle(t.textSecondary) }
            }
            Spacer()
            if let value { Text(verbatim: value).foregroundStyle(t.textSecondary) }
        }.opacity(enabled ? 1 : 0.45).frame(minHeight: 44).accessibilityElement(children: .combine)
    }
}

/// Section header as the frames draw it: small capitals.
private func head(_ title: LocalizedStringResource) -> some View { Text(title).font(.footnote).textCase(.uppercase).sectionText() }

private extension View {
    /// Inset-grouped list on the app surface, rows on the card colour.
    func accountList(_ t: Theme) -> some View {
        self.listStyle(.insetGrouped).scrollContentBackground(.hidden).background(t.bg)
    }
}

/// PI-A51: the account profile and the products it signs in to.
struct AccountView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .title3) private var avatar: CGFloat = 56
    @StateObject private var plan = PlanPage()
    /// `entryWords` looks in every vault: the line follows when they are read.
    @ObservedObject private var index = VaultIndex.shared
    var body: some View {
        List {
            Section {
                HStack(spacing: 12) {
                    Text(verbatim: String(app.email.prefix(2)).uppercased()).font(.title3.weight(.semibold))
                        .frame(width: avatar, height: avatar).background(t.tile, in: Circle()).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(verbatim: app.email).font(.subheadline.monospaced())
                            .lineLimit(typeSize.isAccessibilitySize ? nil : 1).minimumScaleFactor(0.7)
                            .accessibilityIdentifier("account-email")
                    }
                }.padding(.vertical, 4).listRowBackground(t.card)
            }
            Section {
                AcctRow(icon: "key", title: "Master key", sub: "12 words that open your vault", tile: true).listRowBackground(t.card)
            } header: { head("Recovery") } footer: {
                (app.entryWords.words != nil
                    ? Text("You can see your 12 words in Settings, Master key. Keep them on paper too, away from this \(BBDevice.word).")
                    : Text("Your 12 words are not on this \(BBDevice.word), and Beebeeb can't show them. Keep them on paper."))
                    .sectionText().accessibilityIdentifier("account-words-note")
            }
            Section {
                HStack(spacing: 12) {
                    AcctRow(icon: "key", title: "Pass", tile: true)
                    Text("This app").font(.caption.weight(.semibold)).foregroundStyle(t.textSecondary)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.badge, in: Capsule())
                }.frame(minHeight: 44).listRowBackground(t.card).accessibilityElement(children: .combine)
            } header: { head("This account uses") } footer: {
                Text("State on this \(BBDevice.word). One account and one master key for every product; each keeps its own encryption keys.").sectionText()
            }
            PlanSection(store: app.plans, plan: plan)
            Section {
                BBLink { SecurityView() } label: { AcctRow(icon: "lock.shield", title: "Sign-in and security") }
                    .accessibilityIdentifier("account-security").listRowBackground(t.card)
                BBLink { ApproveFlowView(app: app) } label: { AcctRow(icon: "iphone.badge.checkmark", title: "Sign in a new device", sub: "Let another device in") }
                    .accessibilityIdentifier("account-approve").listRowBackground(t.card)
            } header: { head("Pass") }
        }
        .modifier(PlanHost(store: app.plans, plan: plan))
        .accountList(t).bbColumn(680).navigationTitle("Account").navigationBarTitleDisplayMode(.large)
    }
}

/// What the server says about the plan and who bills it (`PassSession.applePlanState()`).
struct PlanState: Equatable {
    /// `unknown`: the server named no source, or one this version does not know. Nothing is sold, and no biller is named.
    enum Source: String { case apple, web, google = "google_play", none, unknown
        /// Where a Google Play subscription is changed or cancelled.
        static let googleStoreURL = URL(string: "https://play.google.com/store/account/subscriptions")
    }
    var plan: String
    var source: Source
    var productID: String?
    var renews: Bool
    var expires: Date?
    /// The server's mark that Apple could not collect and still tries. An older server does not send it.
    var billingRetry = false

    static func parse(_ json: String) -> PlanState? {
        guard let d = json.data(using: .utf8), let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
              let plan = o["plan"] as? String else { return nil }
        let source = Source(rawValue: o["billing_source"] as? String ?? "") ?? .unknown
        let expires = (o["expires_at"] as? String).flatMap { ISO8601DateFormatter().date(from: $0) }
        return PlanState(plan: plan, source: source, productID: o["apple_product_id"] as? String,
                         renews: o["renews"] as? Bool ?? false, expires: expires,
                         billingRetry: o["billing_retry"] as? Bool ?? false)
    }

    /// Apple bills a plan that gives no rights now: the payment failed. Also without the mark: "apple" beside no plan.
    var paymentFailed: Bool { source == .apple && (billingRetry || !hasSync) }
    /// The plan that failed comes from the product id (io.beebeeb.pass.basic.yearly): `plan` is then what the account may use now.
    /// nil when the server does not say which plan failed.
    private var shownPlan: String? {
        guard paymentFailed else { return plan }
        guard let parts = productID?.split(separator: "."), parts.count == 5 else { return nil }
        return String(parts[3])
    }

    /// "Starter", "Basic", "Pro"; no plan reads "No plan". Empty when it is not known which plan's payment failed.
    var planName: String {
        guard let shownPlan else { return "" }
        return switch shownPlan {
        case "starter": String(localized: "Starter")
        case "basic": String(localized: "Basic")
        case "pro": String(localized: "Pro")
        case "free": String(localized: "Free")
        case "none", "": String(localized: "No plan")
        default: shownPlan.capitalized
        }
    }

    var period: String? { productID.flatMap { id in ["monthly", "yearly"].first { id.hasSuffix(".\($0)") } } }

    /// Billed by Apple through this app. Apple plans of the Beebeeb Drive app are another subscription, not this one's group.
    var boughtInPass: Bool { source == .apple && productID?.hasPrefix("io.beebeeb.pass.") == true }
    /// Starter, Basic, Pro: a plan with sync, sharing and Send.
    private var hasSync: Bool { !["none", "", "free"].contains(plan) }
    /// A plan nobody bills yet: the web trial without a card.
    var isTrial: Bool { source == .none && hasSync }

    /// The plan as the paywall needs it. One bought in Pass blocks a purchase only under another Apple Account
    /// (`StoreClient.blocking`), so its note says that.
    var held: HeldPlan? {
        switch source {
        case .none, .unknown: return nil   // `unknown` never gets to the paywall: `PassPlanBackend.heldPlan` throws
        case .web:
            return HeldPlan(planID: plan, name: planName, note: hasSync
                ? String(localized: "Managed on the web. Sign in on the web to change it.")
                : String(localized: "This plan has no sync, sharing or Send. It is managed on the web. Sign in on the web to change it."),
                manageURL: nil, hasSync: hasSync)
        case .apple:
            let note = if paymentFailed {
                String(localized: "The payment for this plan failed. Fix it in the App Store subscriptions of the Apple Account that bought it.")
            } else if boughtInPass {
                String(localized: "This plan was bought with another Apple Account. Sign in to the App Store with that account to change or cancel it.")
            } else if productID?.hasPrefix("io.beebeeb.drive.") == true {
                String(localized: "This plan was bought in the Beebeeb Drive app. Change or cancel it in your App Store subscriptions.")
            } else {
                String(localized: "Managed by Apple. Change or cancel it in your App Store subscriptions.")
            }
            // Apple's page, not the in-app sheet: it lists the subscriptions of every app.
            return HeldPlan(planID: shownPlan ?? "", name: planName, note: note, manageURL: URL(string: "https://apps.apple.com/account/subscriptions"),
                            hasSync: !paymentFailed, boughtInApp: boughtInPass, paymentFailed: paymentFailed)
        case .google:
            return HeldPlan(planID: plan, name: planName,
                            note: String(localized: "This plan is paid through Google Play. Change or cancel it in your Google Play subscriptions."),
                            manageURL: Source.googleStoreURL, hasSync: hasSync)
        }
    }

    /// The other Pass plans of the same period: what "Change plan" offers inside the subscription group.
    func otherProductIDs(in offers: Offers) -> [String] {
        guard boughtInPass, let period else { return [] }
        return offers.plans.filter { $0.id != plan }.sorted { $0.sortOrder < $1.sortOrder }
            .compactMap { p in p.periods.first { $0.period == period }?.productID }
    }

    /// Plan row sub line: renewal for Apple, who manages it otherwise.
    func detail(now: Date = Date(), format: (Date) -> String = { $0.formatted(date: .abbreviated, time: .omitted) }) -> String? {
        switch source {
        case .apple:
            if paymentFailed { return String(localized: "Not active") }
            guard let expires else { return nil }
            return renews ? String(localized: "Renews \(format(expires))") : String(localized: "Ends \(format(expires))")
        case .web: return String(localized: "Managed on the web")
        case .google:
            guard let expires else { return nil }
            return renews ? String(localized: "Renews \(format(expires))") : String(localized: "Ends \(format(expires))")
        case .none: return isTrial ? String(localized: "Trial") : nil
        case .unknown: return nil
        }
    }
}

// MARK: account made, plan not chosen (pass-ios-launch 122)

/// The account made on the first-run path whose paywall was answered "Not now": the vault opens offline on this iPhone and
/// Settings shows the account with "Finish setup: choose a plan". Kept as the email only (UserDefaults), and shown only
/// while the vault's own Beebeeb Pass entry names the same email, so a later vault never inherits it. Never a password.
enum PendingAccount {
    private static let key = "pass-pending-account"
    private static let signInKey = "pass-pending-account-signin"
    static func save(_ email: String, defaults: UserDefaults = .standard) {
        let e = email.trimmingCharacters(in: .whitespaces)
        guard !e.isEmpty else { return }
        defaults.set(e, forKey: key)
        defaults.set(false, forKey: signInKey)
    }
    /// pass-ios-launch 127: an EXISTING account signed in through Turn on sync whose paywall was answered "Not now". The
    /// vault has no entry for it (only the create path writes one), so this kind is shown without the entry match.
    static func saveSignedIn(_ email: String, defaults: UserDefaults = .standard) {
        save(email, defaults: defaults)
        if defaults.string(forKey: key) != nil { defaults.set(true, forKey: signInKey) }
    }
    static func isSignIn(defaults: UserDefaults = .standard) -> Bool { defaults.bool(forKey: signInKey) }
    static func clear(defaults: UserDefaults = .standard) { defaults.removeObject(forKey: key); defaults.removeObject(forKey: signInKey) }
    /// The pending email when the open vault's account entry ("Email" field) names it; nil otherwise.
    static func email(entryEmail: String?, defaults: UserDefaults = .standard) -> String? {
        if defaults.bool(forKey: signInKey), let saved = defaults.string(forKey: key) { return saved }
        guard let saved = defaults.string(forKey: key), let entry = entryEmail?.trimmingCharacters(in: .whitespaces),
              saved.caseInsensitiveCompare(entry) == .orderedSame else { return nil }
        return saved
    }
    /// The "Email" field of the vault's Beebeeb Pass entry (item type "account").
    static func entryEmail(_ items: [VaultItem]) -> String? {
        items.first { $0.item.type == "account" }?.item.fields.first { $0.name == "Email" }?.value
    }
    @MainActor static func email(in app: AppModel) -> String? {   // the Settings row and every locked entry read this
        guard app.localUnlocked else { return nil }
        return email(entryEmail: entryEmail(app.items))
    }
}

/// Where "Finish setup" goes for an account that waits for its plan (pass-ios-launch 127): signed in and no plan -> the
/// plans sheet; a plan on the account already (bought on the web) -> straight to sync, no paywall; not signed in (after a
/// relaunch or lock the sign-in is gone) -> sign in with that email.
enum FinishSetupStart: Equatable {
    case plans, sync, signIn
    static func start(signedIn: Bool, planActive: Bool) -> FinishSetupStart {
        guard signedIn else { return .signIn }
        return planActive ? .sync : .plans
    }
}

/// Settings of the offline vault, in place of "Turn on sync" while an account waits for its plan: the account (email,
/// signed in or not) and "Finish setup: choose a plan", which opens the paywall (`FinishSetupSheet`).
struct PendingAccountRows: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .title3) private var avatar: CGFloat = 44
    let email: String
    let finish: () -> Void
    @State private var signedIn = false
    @State private var confirmSignOut = false

    var body: some View {
        Group {
            HStack(spacing: 12) {
                Text(verbatim: String(email.prefix(2)).uppercased()).font(.headline)
                    .frame(width: avatar, height: avatar).background(t.tile, in: Circle()).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: email).font(.subheadline.monospaced())
                        .lineLimit(typeSize.isAccessibilitySize ? nil : 1).minimumScaleFactor(0.7)
                        .accessibilityIdentifier("settings-pending-email")
                    (signedIn ? Text("Signed in. Sync starts once you choose a plan.") : Text("Your Beebeeb account. Sync starts once you choose a plan."))
                        .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("settings-pending-state")
                }
            }
            .padding(.vertical, 4).accessibilityElement(children: .combine).accessibilityIdentifier("settings-pending-account")
            Button(action: finish) {
                HStack(spacing: 12) {
                    Image(systemName: "creditcard").frame(width: 28).foregroundStyle(t.accentDeep).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Finish setup: choose a plan").foregroundStyle(t.text)
                        Text("Sync, sharing and Send come with every plan.").font(.subheadline).foregroundStyle(t.textSecondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary).accessibilityHidden(true)
                }.contentShape(Rectangle()).frame(minHeight: 44)
            }
            .buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("settings-finish-setup")
            Button(role: .destructive) { confirmSignOut = true } label: {
                HStack(spacing: 12) {
                    Image(systemName: "rectangle.portrait.and.arrow.right").frame(width: 28).accessibilityHidden(true)
                    Text("Sign out")
                    Spacer(minLength: 0)
                }.foregroundStyle(t.redText).contentShape(Rectangle()).frame(minHeight: 44)
            }
            .buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("settings-pending-sign-out")
            .alert("Sign out?", isPresented: $confirmSignOut) {
                Button("Sign out", role: .destructive) { signOut() }.accessibilityIdentifier("settings-pending-sign-out-confirm")
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("Your offline vault stays on this \(BBDevice.word). To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device.")
            }
        }
        .task { let s = app.session; signedIn = await Task.detached { s.isSignedIn() }.value }
    }

    /// Leaves the account: the server token is revoked when this run holds one, and the vault is plainly offline again.
    private func signOut() {
        Task {
            if signedIn { let f = app.fetch; _ = await app.run({ f.revoke(); return true }) }
            PendingAccount.clear()
            signedIn = false
            app.objectWillChange.send()
        }
    }
}

/// What the Plan section shows. Held by the page: the section draws it, `PlanHost` loads it.
@MainActor private final class PlanPage: ObservableObject {
    @Published var state: PlanState?
    /// Why the plan cannot be changed here; nil when it can.
    @Published var held: HeldPlan?
    /// This iPhone's Apple Account pays for the plan: only then "Switch to" is offered.
    @Published var canSwitch = false
    @Published var manage = false
    @Published var choosing = false

    func reload(_ app: AppModel) async {
        let s = app.session
        guard let j = try? await Task.detached(operation: { try s.applePlanState() }).value, let new = PlanState.parse(j) else { return }
        do { held = try await app.plans.blocking(new.held); canSwitch = held == nil } catch { held = nil; canSwitch = false }
        state = new
    }
}

/// Loads the plan and presents the paywall and Apple's sheet, on the list of the page. On the Section SwiftUI gives every row,
/// the header and the footer its own copy: each loaded the plan and presented the paywall, which then closed by itself.
private struct PlanHost: ViewModifier {
    @EnvironmentObject var app: AppModel
    @ObservedObject var store: StoreClient
    @ObservedObject var plan: PlanPage
    @Environment(\.scenePhase) private var phase
    @State private var opened = false

    func body(content: Content) -> some View {
        content
            .manageSubscriptionsSheet(isPresented: $plan.manage)
            .fullScreenCover(isPresented: $plan.choosing, onDismiss: { if app.error == AppModel.planExpiredCopy, !app.vaults.isEmpty { app.error = nil } }) { Themed { AccountPaywall(app: app, close: { plan.choosing = false }) }.environmentObject(app) }
            .task {
                if !opened { opened = true; store.opened() }
                await plan.reload(app)
                await store.deliverUnfinished()   // says again what `opened` cleared: a second plan that Apple still renews
                if store.load == .idle || store.load == .failed || store.undelivered { await store.load() }
            }
            .onChange(of: store.delivered) { _, _ in Task { await plan.reload(app) } }
            .onChange(of: plan.manage) { _, open in if !open { Task { await store.deliverUnfinished(); await plan.reload(app) } } }
            .onChange(of: plan.choosing) { _, open in app.choosingPlan = open; if !open { Task { await plan.reload(app); await store.deliverUnfinished() } } }
            // Bought elsewhere since this screen opened. The plan that is shown already is not asked for again.
            .onChange(of: store.held) { _, held in if held != nil, held != plan.held { Task { await plan.reload(app) } } }
            .onChange(of: phase) { _, p in if p == .active { Task { await plan.reload(app) } } }          // back from Apple's page
    }
}

/// Settings > Account > Plan. Bought in Pass: "Managed by Apple", Manage subscription, Change plan inside the group. Bought
/// in the Beebeeb Drive app, or in Pass with another Apple Account: Manage subscription only. Web plans: a line only; no purchase button and no link to the web.
/// No plan, or a trial nobody bills: "Choose a plan". After a changed plan the server is asked again.
private struct PlanSection: View {
    @EnvironmentObject var app: AppModel
    @ObservedObject var store: StoreClient
    @ObservedObject var plan: PlanPage
    @Environment(\.theme) private var t
    @Environment(\.openURL) private var openURL

    private var waiting: Bool { if case .pending = store.outcome { return true } else { return false } }

    var body: some View {
        Section {
            if let state = plan.state {
                AcctRow(icon: "creditcard", title: "Plan", sub: state.detail().map { LocalizedStringResource(stringLiteral: $0) },
                        value: state.planName.isEmpty ? nil : state.planName, tile: true)
                    .accessibilityIdentifier("account-plan").listRowBackground(t.card)
                if state.source == .apple {
                    if !state.paymentFailed, let storage = store.offers.plans.first(where: { $0.id == state.plan }).map({ "\($0.storageAmount) \($0.storageUnit)" }) {
                        AcctRow(icon: "externaldrive", title: "Storage", sub: "For all your Beebeeb apps", value: storage)
                            .accessibilityIdentifier("account-plan-storage").listRowBackground(t.card)
                    }
                    Button { if let url = plan.held?.manageURL { openURL(url) } else { plan.manage = true } } label: { AcctRow(icon: "gearshape", title: "Manage subscription") }
                        .accessibilityIdentifier("account-plan-manage").listRowBackground(t.card)
                    ForEach(plan.canSwitch ? upgrades(state) : [], id: \.productID) { u in
                        Button { Task { await store.purchase(productID: u.productID) } } label: {
                            AcctRow(icon: "arrow.up.circle", title: LocalizedStringResource(stringLiteral: String(localized: "Switch to \(u.name)")),
                                    value: u.price)
                        }.disabled(store.buying != nil || waiting && !store.askedEarlier).accessibilityIdentifier("account-plan-\(u.plan)").listRowBackground(t.card)
                    }
                }
                if state.source == .google {
                    Button { if let url = plan.held?.manageURL ?? PlanState.Source.googleStoreURL { openURL(url) } } label: { AcctRow(icon: "gearshape", title: "Manage subscription") }
                        .accessibilityIdentifier("account-plan-manage").listRowBackground(t.card)
                }
                // A plan on the web and one that Apple still renews: the message below says so, this is where it is cancelled.
                if store.chargedTwice, state.source != .apple, state.source != .google {
                    Button { plan.manage = true } label: { AcctRow(icon: "gearshape", title: "Manage subscription") }
                        .accessibilityIdentifier("account-plan-charged-manage").listRowBackground(t.card)
                }
                // The message below names this button.
                if store.undelivered {
                    Button { Task { await store.restore(); await plan.reload(app) } } label: { AcctRow(icon: "arrow.clockwise", title: "Restore Purchases") }
                        .disabled(store.restoring || store.buying != nil).accessibilityIdentifier("account-plan-restore").listRowBackground(t.card)
                }
                if state.source == .none {
                    Button { plan.choosing = true } label: {
                        AcctRow(icon: "arrow.up.circle", title: "Choose a plan", sub: "Sync, sharing and Send come with every plan.")
                    }.accessibilityIdentifier("account-plan-choose").listRowBackground(t.card)
                }
            }
        } header: { head("Plan") } footer: {
            // One view: the list draws only the first of several. What needs attention comes first.
            VStack(alignment: .leading, spacing: 6) {
                if waiting { Text("Waiting for approval").sectionText().accessibilityIdentifier("account-plan-waiting") }
                ErrorLine(text: store.message)
                if let held = plan.held { Text(verbatim: held.note).sectionText().accessibilityIdentifier("account-plan-note") }
                else if plan.state?.source == .apple { Text("Managed by Apple. Change or cancel it in your App Store subscriptions.").sectionText().accessibilityIdentifier("account-plan-note") }
            }
        }
    }

    /// The other plans of the same period that StoreKit priced.
    private func upgrades(_ s: PlanState) -> [(productID: String, plan: String, name: String, price: String)] {
        s.otherProductIDs(in: store.offers).compactMap { id in
            for p in store.offers.plans { if let per = p.periods.first(where: { $0.productID == id }), let price = per.displayPrice { return (id, p.id, p.name, price) } }
            return nil
        }
    }
}

/// What deleting the account does, in the words of every Beebeeb app.
private let deletePromise: LocalizedStringResource = "We email you a link. Nothing is deleted until you open it and confirm, and then you have 30 days to change your mind."

/// PI-A52 / A57 / A57a: sign-in and security, sign out, delete.
struct SecurityView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var count: Int?
    @State private var confirm: Confirm?
    @State private var err: String?
    /// The delete flow is pushed by this binding, so Done on its last screen can pop the whole flow from here
    /// (the environment's dismiss of the info screen left the "We emailed you a link" screen up on iOS 26.5).
    @State private var deleting = false
    /// PI-A57-words: the entry that holds the words, when there is one; read off the main thread before the question opens.
    @State private var wordsEntry: VaultItem?
    /// Pushed after the question closes and `FocusedItemView` is handed the armed request.
    @State private var openEntry: VaultItem?
    @StateObject private var shares = ShareModel()
    enum Confirm: Identifiable { case pass, all; var id: Self { self } }
    var body: some View {
        List {
            Section {
                BBLink { DevicesView() } label: {
                    AcctRow(icon: "iphone", title: "Devices and sessions", value: count.map { $0.formatted() })
                }.accessibilityIdentifier("security-devices").listRowBackground(t.card)
            } header: { head("Devices") }
            Section {
                Button { confirm = .pass } label: { AcctRow(icon: "rectangle.portrait.and.arrow.right", title: "Sign out of Pass", red: true) }
                    .accessibilityIdentifier("security-sign-out").listRowBackground(t.card)
                Button { confirm = .all } label: {
                    AcctRow(icon: "rectangle.portrait.and.arrow.right", title: "Sign out of all Beebeeb apps", sub: "On this \(BBDevice.word), with this account", red: true)
                }.accessibilityIdentifier("security-sign-out-all").listRowBackground(t.card)
            } header: { head("Sign out") } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Signing out of Pass signs out Pass on this \(BBDevice.word) only. The other Beebeeb apps stay signed in.").sectionText()
                    ErrorLine(text: err)
                }
            }
            Section {
                NavigationLink(isActive: $deleting) { DeleteInfoView(close: { deleting = false }) } label: { AcctRow(icon: "trash", title: "Delete your Beebeeb account", red: true) }
                    .accessibilityIdentifier("security-delete").listRowBackground(t.card)
            } header: { head("Delete") } footer: {
                Text(deletePromise).sectionText()
            }
        }
        .accountList(t).bbColumn(680).navigationTitle("Sign-in and security").navigationBarTitleDisplayMode(.large)
        // PI-A57-words: with the entry that holds the words, Pass's own card at the bottom; without it, the system alert stays.
        .alert(
            confirm == .all ? Text("Sign out of all Beebeeb apps on this \(BBDevice.word)?") : Text("Sign out of Pass?"),
            isPresented: Binding(get: { confirm != nil && wordsEntry == nil }, set: { if !$0 { confirm = nil } }), presenting: confirm
        ) { c in
            Button(role: .destructive) { runSignOut(c) } label: { c == .all ? Text("Sign out of all") : Text("Sign out") }.accessibilityIdentifier("security-confirm-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("security-confirm-cancel")
        } message: { c in
            Text(verbatim: [signOutSentence(c), UnsavedLogins.signOutNote].compactMap { $0 }.joined(separator: "\n\n"))
        }
        .overlay {
            if let c = confirm, let entry = wordsEntry {
                SignOutQuestionCard(
                    title: c == .all ? String(localized: "Sign out of all Beebeeb apps on this \(BBDevice.word)?") : String(localized: "Sign out of Pass?"),
                    text: signOutSentence(c),
                    note: UnsavedLogins.signOutNote,
                    confirmTitle: c == .all ? String(localized: "Sign out of all") : String(localized: "Sign out"),
                    onSeeWords: { seeWords(entry) },
                    onCancel: { confirm = nil },
                    onConfirm: { runSignOut(c) }
                )
            }
        }
        .navigationDestination(item: $openEntry) { e in
            FocusedItemView(row: e).environmentObject(shares)
        }
        .task {
            let s = app.session
            if let j = try? await Task.detached(operation: { try s.sessions() }).value { count = SessionRow.parse(j).count }
            let entry = await SignOutWords.entry(app: app)
            wordsEntry = entry
        }
        .onChange(of: app.stage) { _, _ in
            Task { wordsEntry = await SignOutWords.entry(app: app) }
        }
    }

    /// Sign-out wipes Pass's local copy (store.wipe()), so the frames' data sentence (the data stays on the iPhone) is not said.
    /// Whole sentences per case: a translator cannot reorder a text that is put together from parts.
    private func signOutSentence(_ c: Confirm) -> String {
        c == .pass
            ? app.signOutText(String(localized: "This signs out Pass on this \(BBDevice.word) only. Drive, VPN, Chat and Mail stay signed in. Pass removes its copy of your vaults from this \(BBDevice.word); they stay in your account. To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device."))
            : String(localized: "This signs out Pass and the Beebeeb apps it finds on this \(BBDevice.word) with the same account. Check your other apps after this: one it doesn't find stays signed in. Pass removes its copy of your vaults from this \(BBDevice.word); they stay in your account. To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device. Your other devices stay signed in.")
    }

    private func runSignOut(_ c: Confirm) {
        confirm = nil; err = nil
        Task {
            if c == .all {
                do { try await DeviceSignOut.endOthers(session: app.session) }
                catch { err = (error as? DeviceSignOut.Stopped)?.text ?? AppModel.message(error); return }
            }
            await app.signOut()
        }
    }

    /// PI-A57-words: close the question first, then open the entry, which asks who you are before it shows the words.
    private func seeWords(_ entry: VaultItem) {
        SignOutWordsRequest.arm(entry.id)
        confirm = nil
        Task {
            try? await Task.sleep(nanoseconds: 350_000_000)
            openEntry = entry
        }
    }
}

struct SessionRow: Identifiable, Hashable {
    let id: String, name: String, client: String, lastSeen: Date, current: Bool
    static func parse(_ json: String) -> [SessionRow] {
        guard let a = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [[String: Any]] else { return [] }
        return a.compactMap { o in
            guard let id = o["id"] as? String else { return nil }
            let raw = (o["last_seen_at"] as? Double) ?? 0
            let secs = raw > 1e11 ? raw / 1000 : raw
            let name = (o["device_name"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? String(localized: "Unknown device")
            return SessionRow(id: id, name: name, client: (o["client"] as? String) ?? "",
                              lastSeen: Date(timeIntervalSince1970: secs), current: (o["current"] as? Bool) ?? false)
        }.sorted { $0.current != $1.current ? $0.current : $0.lastSeen > $1.lastSeen }
    }
}

/// PI-A55 / A56: every signed-in device; tap another one to sign it out.
struct DevicesView: View {
    private var thisIPhonePill: some View {
        HStack(spacing: 5) {
            Circle().fill(t.green).frame(width: 6, height: 6)
            Text("This \(BBDevice.word)")
        }.font(.caption.weight(.semibold)).foregroundStyle(t.greenText)
            .padding(.horizontal, 8).padding(.vertical, 4).background(t.greenTint, in: Capsule())
    }
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var rows: [SessionRow] = []
    @State private var loaded = false
    @State private var target: SessionRow?
    @State private var others = false
    @State private var err: String?
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        List {
            Section { SignInNewDeviceButton().listRowBackground(t.card) }
            Section {
                if !loaded { ProgressView().frame(maxWidth: .infinity).listRowBackground(t.card) }
                ForEach(rows) { r in
                    Button { if !r.current { target = r } } label: {
                        HStack(spacing: 12) {
                            Image(systemName: icon(r.client)).frame(width: 22).foregroundStyle(t.textSecondary).accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: r.name).lineLimit(typeSize.isAccessibilitySize ? nil : 1).foregroundStyle(t.text)
                                Text("\(kind(r.client)) · \(r.current ? String(localized: "now", comment: "Devices: this session is in use right now") : ago(r.lastSeen))",
                                     comment: "Devices row: the kind of client, then when it was last seen")
                                    .font(.footnote).foregroundStyle(t.textSecondary)
                                // At the accessibility sizes the pill does not fit beside the name: it goes under it.
                                if r.current && typeSize.isAccessibilitySize { thisIPhonePill }
                            }
                            Spacer()
                            if r.current {
                                if !typeSize.isAccessibilitySize { thisIPhonePill.fixedSize() }
                            } else {
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary)
                                    .accessibilityHidden(true)
                            }
                        }.frame(minHeight: 48)
                    }.accessibilityIdentifier("device-\(r.name)").listRowBackground(t.card)
                        // This iPhone's row does nothing on a tap; the others ask to sign that device out.
                        .accessibilityRemoveTraits(r.current ? .isButton : [])
                        .accessibilityHint(r.current ? Text(verbatim: "") : Text("Signs this device out"))
                }
            } header: { Text("Every device that is signed in to your account.").font(.subheadline).foregroundStyle(t.textSecondary).textCase(nil) } footer: { ErrorLine(text: err) }
        }
        .accountList(t).navigationTitle("Devices and sessions").navigationBarTitleDisplayMode(.large)
        .safeAreaInset(edge: .bottom) {
            if rows.contains(where: { !$0.current }) {
                GlassButton(title: String(localized: "Sign out everywhere else"), id: "devices-sign-out-others") { others = true }.tint(t.text)
                    .padding(.horizontal, 16).padding(.bottom, 8)
            }
        }
        .bbColumn(680)
        .alert("Sign out everywhere else?", isPresented: $others) {
            Button("Sign out", role: .destructive) {
                let s = app.session
                Task {
                    do { try await Task.detached { try s.revokeOthers() }.value; await load() }
                    catch { err = AppModel.message(error) }
                }
            }.accessibilityIdentifier("devices-others-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("devices-others-cancel")
        } message: {
            Text("Every other device is signed out the next time it contacts Beebeeb. To sign in again on such a device you need your password and either your 12 words or another signed-in device.")
        }
        .alert(
            Text("Sign out \(target?.name ?? "")?", comment: "Alert title; the value is a device name"),
            isPresented: Binding(get: { target != nil }, set: { if !$0 { target = nil } }), presenting: target
        ) { r in
            Button("Sign out", role: .destructive) {
                let s = app.session, id = r.id
                Task {
                    do { try await Task.detached { try s.revokeSession(id: id) }.value; await load() }
                    catch { err = AppModel.message(error) }
                }
            }.accessibilityIdentifier("device-confirm-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("device-confirm-cancel")
        } message: { _ in
            Text("Beebeeb on that device is signed out the next time it contacts Beebeeb. Its encrypted data stays on that device until it is removed there. To sign in again on that device you need your password and either your 12 words or another signed-in device.")
        }
        .task { await load() }
    }
    private func load() async {
        let s = app.session
        do { rows = SessionRow.parse(try await Task.detached { try s.sessions() }.value); err = nil }
        catch { err = AppModel.message(error) }
        loaded = true
    }
    /// The client the session reports, in words.
    private func kind(_ c: String) -> String {
        switch c.lowercased() {
        case "": return String(localized: "Session", comment: "Devices: a sign-in whose client is not known")
        case "ios": return String(localized: "iOS app")
        case "android": return String(localized: "Android app")
        case "web": return String(localized: "Web", comment: "Devices: signed in from a browser")
        case "cli": return String(localized: "Command line")
        case "desktop": return String(localized: "Desktop app")
        default: return c
        }
    }
    private func icon(_ c: String) -> String {
        let l = c.lowercased()
        return l.contains("cli") || l.contains("bb") ? "terminal" : l.contains("web") ? "globe" : l.contains("desktop") || l.contains("mac") ? "laptopcomputer" : "iphone"
    }
    private func ago(_ d: Date) -> String { RelativeDateTimeFormatter().localizedString(for: d, relativeTo: Date()) }
}

/// PI-A58: what deleting the account removes.
struct DeleteInfoView: View {
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    /// Pops the whole flow from the screen that pushed it; without it the environment's dismiss is used.
    var close: (() -> Void)?
    /// False without the master key: nothing on this iPhone can be opened, so nothing can be exported.
    var canExport = true
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var next = false
    private var actions: some View {
        VStack(spacing: 8) {
            // A Button, not a NavigationLink: inside a List a link draws as a row with a chevron, not the red button.
            PrimaryButton(title: String(localized: "Continue"), danger: true, id: "delete-continue") { next = true }
            Button { dismiss() } label: { Text("Cancel").font(.headline).foregroundStyle(t.text).frame(maxWidth: .infinity, minHeight: 44) }
                .buttonStyle(.plain).accessibilityIdentifier("delete-cancel")
        }
    }
    var body: some View {
        List {
            // The frame wraps this title over two lines; the system large title truncates it, so it is drawn here.
            // The line under the title sits in the title's row, so both start at the same x (PI-A58).
            VStack(alignment: .leading, spacing: 6) {
                // The frame breaks after "Beebeeb"; the system would avoid the one-word last line and break after "your".
                Text("Delete your Beebeeb\naccount", comment: "Title drawn on two lines; keep the line break where it reads well")
                    .font(.largeTitle.bold())
                    .accessibilityLabel("Delete your Beebeeb account").accessibilityAddTraits(.isHeader)
                Text(deletePromise).font(.subheadline).foregroundStyle(t.text)
                    .fixedSize(horizontal: false, vertical: true)
            }
            // Top and bottom room: with none, the row's rounded corners cut into the first letters of both lines.
            .listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 8, leading: 4, bottom: 8, trailing: 4))
            Section {
                // Icon in its own column: the body text starts under the banner's title, not under the icon.
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Image(systemName: "exclamationmark.circle").font(.footnote.weight(.semibold)).foregroundStyle(t.red)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        // The frame draws the banner title in the text colour at the banner's small size; only the icon is red.
                        if canExport { Text("Export what you want to keep first").font(.footnote.weight(.semibold)).foregroundStyle(t.text) }
                        Text("After those 30 days nobody can bring it back, not even Beebeeb.")
                            .font(.footnote).foregroundStyle(t.text)
                    }
                }.listRowInsets(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16)).listRowBackground(t.redTint)
                    .accessibilityElement(children: .combine)
            }
            Section {
                AcctRow(icon: "folder", title: "Every product's data", sub: "Drive, Pass, VPN, Chat and Mail").listRowBackground(t.card).listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16))
                AcctRow(icon: "lock.rectangle.stack", title: "Vaults you own", sub: "Also deleted for the people you share them with").listRowBackground(t.card).listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16))
                AcctRow(icon: "link", title: "Shared links", sub: "Stop working").listRowBackground(t.card).listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16))
                AcctRow(icon: "person.2", title: "Team access", sub: "Memberships end").listRowBackground(t.card).listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16))
                AcctRow(icon: "iphone", title: "Every device", sub: "Signed out").listRowBackground(t.card).listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16))
            } header: { head("What gets deleted") } footer: { Text("Audit logs are kept for 12 months (GDPR Art. 17).").sectionText() }
            if typeSize.isAccessibilitySize {
                actions.listRowBackground(Color.clear).listRowSeparator(.hidden)
            }
        }
        .accountList(t).listSectionSpacing(.compact).navigationTitle("").navigationBarTitleDisplayMode(.inline)
        .toolbar(width == .side ? .automatic : .hidden, for: .tabBar)
        // Done on the emailed screen closes the whole flow, back to Sign-in and security.
        .navigationDestination(isPresented: $next) { DeleteConfirmView(onDone: { if let close { close() } else { dismiss() } }) }
        .safeAreaInset(edge: .bottom) {
            // At the accessibility sizes the buttons are the last rows of the list, so they never cover the card.
            if !typeSize.isAccessibilitySize {
                actions.padding(.horizontal, 16).padding(.bottom, 8)
                    .background(t.bg)   // text that scrolls under the buttons is covered, not drawn through them
            }
        }
        .bbColumn(680)
    }
}

/// A text field the way PI-A59 / A60 / A61 draw it: small label above, card with a ring (amber while focused, red on error).
private struct DeleteField<Content: View>: View {
    @Environment(\.theme) private var t
    let label: LocalizedStringResource
    var focused = false, failed = false
    @ViewBuilder var content: () -> Content
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote).foregroundStyle(t.textSecondary).padding(.leading, 4)
            content().padding(.horizontal, 14).frame(minHeight: 46)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl)
                    .stroke(failed ? t.red : focused ? t.accent : t.cardBorder, lineWidth: failed || focused ? 2 : 0.5))
        }
    }
}

/// The red full-width button of the delete steps; dimmed when disabled, as PI-A59 draws it.
private struct DeleteButton: View {
    let id: String
    var busy = false
    let action: () -> Void
    var body: some View {
        PrimaryButton(title: String(localized: "Delete account"), busy: busy, danger: true, id: id, action: action)
    }
}

/// PI-A59: type DELETE, tick that the data is gone after the 30 days, then the password step-up on the next screen.
struct DeleteConfirmView: View {
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    var onDone: () -> Void = {}
    @State private var typed = ""
    @State private var understood = false
    @State private var step2 = false
    @FocusState private var focus: Bool
    @Environment(\.dynamicTypeSize) private var typeSize
    private var ready: Bool { typed == "DELETE" && understood }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text("Then you will confirm it is you.").foregroundStyle(t.textSecondary)
                DeleteField(label: "Type DELETE", focused: focus) {
                    TextField("", text: $typed).font(.bbMono).foregroundStyle(t.dark ? Color.white : Color.black).tint(t.accent).textInputAutocapitalization(.characters)
                        .autocorrectionDisabled().focused($focus).submitLabel(.done).onSubmit { focus = false }
                        .accessibilityLabel("Type DELETE").accessibilityIdentifier("delete-typed")
                        .id(t.dark)   // a live light/dark switch leaves the UIKit field with its old text colour
                        .onChange(of: t.dark) { _, _ in focus = true }
                }
                Button { understood.toggle() } label: {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: understood ? "checkmark.square.fill" : "square").font(.title3)
                            .foregroundStyle(understood ? t.accent : t.textTertiary).accessibilityHidden(true)
                        Text("I understand that after those 30 days nobody can bring my data back, not even Beebeeb.")
                            .font(.footnote).foregroundStyle(t.textSecondary).multilineTextAlignment(.leading)
                    }.frame(minHeight: 44, alignment: .top).contentShape(Rectangle())
                // A tick box: with the toggle trait VoiceOver reads the value 1/0 as on/off.
                }.buttonStyle(.plain).accessibilityAddTraits([.isButton, .isToggle]).accessibilityValue(Text(verbatim: understood ? "1" : "0"))
                    .accessibilityIdentifier("delete-understood")
                // At the accessibility sizes the button scrolls with the rest, so the keyboard never stacks it on the tick box.
                if typeSize.isAccessibilitySize {
                    DeleteButton(id: "delete-account") { focus = false; step2 = true }.disabled(!ready).padding(.top, 8)
                }
            }.padding(.horizontal, 20).padding(.top, 4).padding(.bottom, typeSize.isAccessibilitySize ? 16 : 0)
        }
        .scrollDismissesKeyboard(typeSize.isAccessibilitySize ? .immediately : .interactively)   // the button below the keyboard is reached by scrolling
        .background(t.bg.ignoresSafeArea())
        .navigationTitle("Type DELETE to confirm").navigationBarTitleDisplayMode(.large).toolbar(width == .side ? .automatic : .hidden, for: .tabBar)
        .navigationDestination(isPresented: $step2) { DeletePasswordView(onDone: onDone) }
        .safeAreaInset(edge: .bottom) {
            if !typeSize.isAccessibilitySize {
                DeleteButton(id: "delete-account") { focus = false; step2 = true }.disabled(!ready)
                    .padding(.horizontal, 16).padding(.bottom, 8)
                    .background(t.bg)   // text that scrolls under the button is covered, not drawn through it
            }
        }
        .bbColumn()
        .onAppear { focus = true }
    }
}

/// PI-A60 / A61: password step-up, then the code step for an account with two-factor, then the emailed link.
/// The server only emails a link: nothing is deleted or signed out until it is opened, so the device stays signed in
/// and keeps its keys. PI-A62 is drawn as "Your account was deleted"; that is not true at this point, so its layout
/// carries the emailed text. A web subscription stops the flow at "Cancel your subscription first"; a plan paid through
/// Apple first says that deleting does not stop it, and the person may go on. The server decides both.
/// NEEDS DATA PI-A60: "Confirm with Face ID instead": the app has no step-up by Face ID (stepUp takes the password).
struct DeletePasswordView: View {
    @Environment(\.bbWidth) private var width
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    var onDone: () -> Void = {}
    enum Stage: Equatable { case password, code, subscription(apple: Bool), storeRenewal, emailed }
    @State private var stage = Stage.password
    @State private var password = ""
    @State private var code = ""
    @State private var shown = false
    @State private var err: String?
    @State private var busy = false
    @State private var manage = false
    /// "I know, go on" was tapped: true for the rest of this one delete, false again when the flow is reopened.
    @State private var storeRenewalKnown = false
    /// The store plan is billed through Google Play: the page says so and opens Google Play subscriptions.
    @State private var billedByGoogle = false
    /// The confirm token the server did not use: only its question about the Apple plan leaves one.
    @State private var unusedToken: String?
    @FocusState private var focus: Bool
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        Group {
            switch stage {
            case .password: passwordStep
            case .code: codeStep
            case .subscription(let apple): subscriptionView(apple: apple)
            case .storeRenewal: storeRenewalView
            case .emailed: emailedView
            }
        }
            .background(t.bg.ignoresSafeArea())
            .navigationBarBackButtonHidden(stage == .emailed).toolbar(stage == .emailed ? .hidden : .automatic, for: .navigationBar)
            .toolbar(width == .side ? .automatic : .hidden, for: .tabBar)
            .manageSubscriptionsSheet(isPresented: $manage)
            // Back from Apple's sheet: the flow asks the server again.
            .onChange(of: manage) { _, open in if !open { Task { await go() } } }
    }
    /// A step with a field (A60 / A61, and the code step drawn the same way), the red button pinned at the bottom.
    private func step<F: View>(_ title: LocalizedStringResource, _ lead: LocalizedStringResource, disabled: Bool, @ViewBuilder field: () -> F) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                Text(lead).foregroundStyle(t.textSecondary).padding(.bottom, 8)
                field()
                if let err {
                    Text(verbatim: err).font(.footnote).foregroundStyle(t.redText).padding(.leading, 4).accessibilityIdentifier("delete-error")
                }
                if typeSize.isAccessibilitySize {
                    DeleteButton(id: "delete-confirm-password", busy: busy) { Task { await go() } }.disabled(disabled).padding(.top, 8)
                }
            }.padding(.horizontal, 20).padding(.top, 4).padding(.bottom, typeSize.isAccessibilitySize ? 16 : 0)
        }
        .navigationTitle(Text(title)).navigationBarTitleDisplayMode(.large)
        .safeAreaInset(edge: .bottom) {
            if !typeSize.isAccessibilitySize {
                DeleteButton(id: "delete-confirm-password", busy: busy) { Task { await go() } }.disabled(disabled)
                    .padding(.horizontal, 16).padding(.bottom, 8)
                    .background(t.bg)   // text that scrolls under the button is covered, not drawn through it
            }
        }
        .bbColumn()
        .onAppear { focus = true }
    }
    private var passwordStep: some View {
        step("Confirm it's you", "Enter your password. Then we email you the link to delete your account.",
             disabled: password.isEmpty || busy) {
            DeleteField(label: "Password", focused: focus, failed: err != nil) {
                HStack(spacing: 10) {
                    Image(systemName: "lock").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                    Group {
                        if shown { TextField("", text: $password) } else { SecureField("", text: $password) }
                    }.textInputAutocapitalization(.never).autocorrectionDisabled().focused($focus).submitLabel(.go)
                        .onSubmit { if !password.isEmpty && !busy { Task { await go() } } }
                        .accessibilityLabel("Password").accessibilityIdentifier("delete-password")
                    // The eye is drawn small; its tap area is 44 pt, laid out so the field keeps its height.
                    Button { shown.toggle() } label: {
                        Image(systemName: shown ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                            .frame(width: 44, height: 44).contentShape(Rectangle())
                    }.buttonStyle(.plain).padding(.vertical, -12).padding(.horizontal, -9)
                        .accessibilityLabel(shown ? Text("Hide password") : Text("Show password")).accessibilityIdentifier("delete-reveal")
                }
            }
        }
    }
    /// Two-factor is on: the server asks for the authenticator code (or a backup code) with the request.
    private var codeStep: some View {
        step("Enter your code", "Two-factor authentication is on. Enter the code from your authenticator app, or a backup code.",
             disabled: code.trimmingCharacters(in: .whitespaces).isEmpty || busy) {
            DeleteField(label: "Code", focused: focus, failed: err != nil) {
                HStack(spacing: 10) {
                    Image(systemName: "number").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                    TextField("", text: $code).font(.bbMono).textContentType(.oneTimeCode).textInputAutocapitalization(.never)
                        .autocorrectionDisabled().focused($focus).submitLabel(.go)
                        .onSubmit { if !code.isEmpty && !busy { Task { await go() } } }
                        // pass-ios-launch 125: a pasted "123 456" becomes "123456". A whole six-digit code that arrives at
                        // once (paste, the keyboard's AutoFill) goes on by itself; typed digits wait for Go, since a backup
                        // code has eight.
                        .onChange(of: code) { old, v in
                            guard let d = CodeEntry.compact(v) else { return }
                            if d != v { code = d }
                            if d.count == 6, v.count - old.count > 1, !busy { Task { await go() } }
                        }
                        .accessibilityLabel("Code").accessibilityIdentifier("delete-code")
                }
            }
        }
    }
    /// PI-A62's layout: a tile, a centred title and text, one button (or two) at the bottom.
    private func outcome<B: View>(icon: String, title: LocalizedStringResource, id: String, text: LocalizedStringResource, @ViewBuilder buttons: () -> B) -> some View {
        let page = VStack(spacing: 14) {
            Spacer()
            Image(systemName: icon).font(.title).foregroundStyle(t.textSecondary)
                .frame(width: 72, height: 72).background(t.tile, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .accessibilityHidden(true)
            Text(title).font(.largeTitle.bold()).multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier(id)
            Text(text).font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            if let err {
                Text(verbatim: err).font(.footnote).foregroundStyle(t.redText).multilineTextAlignment(.center).accessibilityIdentifier("delete-error")
            }
            Spacer()
            buttons()
        }.padding(.horizontal, 24).padding(.bottom, 12)
        // As drawn while it fits; it scrolls when the text size makes it taller than the screen.
        return ViewThatFits(in: .vertical) {
            page
            ScrollView { page }.scrollBounceBehavior(.basedOnSize)
        }
        .bbColumn()
    }
    private func cardButton(_ title: LocalizedStringResource, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.headline).foregroundStyle(t.text).frame(maxWidth: .infinity, minHeight: 50)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.main))
                .overlay(RoundedRectangle(cornerRadius: Radius.main).stroke(t.cardBorder, lineWidth: 0.5))
        }.buttonStyle(.plain).accessibilityIdentifier(id)
    }
    private var emailedView: some View {
        outcome(icon: "envelope", title: "We emailed you a link", id: "delete-emailed-title",
                text: "Open it within 24 hours and confirm. Until then nothing is deleted and you stay signed in. After that you have 30 days to change your mind with the same link.") {
            cardButton("Done", id: "delete-done") { onDone() }
        }
    }
    /// The server refuses while a subscription would go on billing. Apple plans: Apple's manage-subscriptions sheet.
    /// Web plans: the text only (no web billing link in the iOS app). Continue asks again with the same password.
    private func subscriptionView(apple: Bool) -> some View {
        outcome(icon: "creditcard", title: "Cancel your subscription first", id: "delete-subscription-title",
                text: apple
                    ? "Your plan is billed by Apple. Cancel it in your App Store subscriptions, then come back here. Nothing was deleted."
                    : "Your plan is managed on the web. Sign in on the web to cancel it, then come back here. Nothing was deleted.") {
            VStack(spacing: 8) {
                if apple {
                    PrimaryButton(title: String(localized: "Manage subscription"), id: "delete-manage-subscription") { manage = true }
                }
                cardButton("Continue", id: "delete-subscription-continue") { Task { await go() } }
                    .disabled(busy)
                Button { onDone() } label: { Text("Cancel").font(.headline).foregroundStyle(t.text).frame(maxWidth: .infinity, minHeight: 44) }
                    .buttonStyle(.plain).accessibilityIdentifier("delete-subscription-cancel")
            }
        }
    }
    /// The plan is paid through a store and goes on after the delete: only the person can stop it.
    private var storeRenewalView: some View {
        outcome(icon: "creditcard", title: "Your account is not deleted yet.", id: "delete-store-title",
                text: billedByGoogle
                    ? "Your plan is paid through Google Play. Deleting your account doesn't stop it: only you can, in your Google Play subscriptions. Until you do, Google keeps charging you."
                    : "Your plan is paid through Apple. Deleting your account doesn't stop it: only you can, in your App Store subscriptions. Until you do, Apple keeps charging you.") {
            VStack(spacing: 8) {
                if billedByGoogle {
                    TextAction(title: String(localized: "Open Google Play subscriptions"), id: "delete-store-open", color: t.accentDeep) {
                        if let u = PlanState.Source.googleStoreURL { UIApplication.shared.open(u) }
                    }
                } else {
                    TextAction(title: String(localized: "Open App Store subscriptions"), id: "delete-store-open", color: t.accentDeep) {
                        if let u = URL(string: "https://apps.apple.com/account/subscriptions") { UIApplication.shared.open(u) }
                    }
                }
                PrimaryButton(title: String(localized: "I know, go on"), busy: busy, danger: true, id: "delete-store-continue") {
                    storeRenewalKnown = true; Task { await go() }
                }
                Button { onDone() } label: { Text("Cancel").font(.headline).foregroundStyle(t.text).frame(maxWidth: .infinity, minHeight: 44) }
                    .buttonStyle(.plain).accessibilityIdentifier("delete-store-cancel")
            }
        }
    }
    /// The core's code for a failure (never the sentence shown for it, which is translated).
    private static func raw(_ e: Error) -> String {
        switch e {
        case PassFfiError.Failed(let m): m
        case FetchError.Network(let m): m
        default: "\(e)"
        }
    }
    /// The step-up's wrong-password error: the same test `AppModel.message` maps to "Wrong email or password."
    private static func isWrongPassword(_ raw: String) -> Bool {
        raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential")
    }
    private func go() async {
        guard !busy, !password.isEmpty else { return }
        busy = true; defer { busy = false }
        let s = app.session, pw = password
        let c: String? = stage == .code ? code.trimmingCharacters(in: .whitespaces) : nil
        let known = storeRenewalKnown, kept = unusedToken
        unusedToken = nil
        var token = ""
        do {
            // The confirm token is single use: every try takes a fresh step-up with the password kept on this screen, except
            // after the question about the Apple plan, which leaves the token unused.
            if let kept { token = kept } else { token = try await Task.detached { try s.stepUp(password: pw) }.value }
            let sent = token
            _ = try await Task.detached { try s.requestAccountDelete(confirmToken: sent, code: c, storeRenewalKnown: known) }.value
            password = ""; code = ""; err = nil; stage = .emailed
        } catch {
            let raw = Self.raw(error)
            if raw.contains("store_renewal_unconfirmed") {
                unusedToken = token; err = nil
                let planState = await Task.detached { try? s.applePlanState() }.value
                billedByGoogle = planState.flatMap(PlanState.parse)?.source == .google
                stage = .storeRenewal
            } else if kept != nil, raw.contains("confirmation_required") {
                // The token ran out while the question was open.
                password = ""; err = String(localized: "Enter your password again. Nothing was deleted."); stage = .password
            } else if raw.contains("second_factor_required") {
                err = nil; stage = .code
            } else if raw.contains("invalid_totp_code") {
                err = String(localized: "That code is not right. Nothing was deleted."); stage = .code
            } else if raw.contains("managed_by_apple") {
                err = nil; stage = .subscription(apple: true)
            } else if raw.contains("delete_subscription_active") {
                err = nil; stage = .subscription(apple: false)
            } else if raw.contains("delete_request_rate_limited") {
                err = String(localized: "We sent a link less than a minute ago. Check your email, or try again in a minute.")
            } else if raw.contains("delete_already_scheduled") {
                err = String(localized: "This account is already scheduled for deletion. Use the link in your email to cancel it.")
            } else if raw.contains("delete_email_failed") {
                err = String(localized: "The email could not be sent. Nothing was deleted. Try again later.")
            } else if Self.isWrongPassword(raw) {
                // A session that was ended elsewhere gives the same answer as a wrong password: the sessions tell them apart.
                let ended = await Task.detached { () -> Bool in
                    do { _ = try s.sessions(); return false } catch { return "\(error)".contains("http 401") }
                }.value
                err = ended ? AppModel.sessionEndedCopy : String(localized: "Incorrect password. Nothing was deleted."); stage = .password
            } else {
                err = AppModel.message(error)
            }
        }
    }
}

/// PI-25b: the items behind one Health row; tapping a row opens the item.
struct HealthItemsView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let title: String, explain: String
    let ids: [String]
    var body: some View {
        let rows = ids.compactMap { id in app.items.first { $0.id == id } }
        List {
            Section {
                VStack(alignment: .leading, spacing: 3) {
                    Label { Text(verbatim: title) } icon: { Image(systemName: "heart") }.font(.subheadline.weight(.semibold))
                    Text(verbatim: explain).font(.footnote).foregroundStyle(t.textSecondary)
                }.padding(.vertical, 4).listRowBackground(t.selection).accessibilityElement(children: .combine)
            }
            Section {
                if rows.isEmpty { Text("Nothing to fix here.").foregroundStyle(t.textSecondary).frame(maxWidth: .infinity).listRowBackground(t.card) }
                ForEach(rows, id: \.id) { r in
                    BBLink { ItemView(row: r) } label: { ItemRow(row: r) }
                        .accessibilityIdentifier("health-item-\(r.item.title)").listRowBackground(t.card)
                }
            }
        }
        .accountList(t).bbColumn(680).navigationTitle(Text(verbatim: title)).navigationBarTitleDisplayMode(.inline)
    }
}
