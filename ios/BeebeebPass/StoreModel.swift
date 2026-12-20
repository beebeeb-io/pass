import Foundation
import StoreKit

/// The six Pass plans sold through the App Store: `io.beebeeb.pass.{starter,basic,pro}.{monthly,yearly}`.
/// The server maps a verified product id to the plan; the app never sends a plan or a price.
enum PassPlans {
    static let plans = ["starter", "basic", "pro"]
    static let periods = ["monthly", "yearly"]
    static let productIDs: [String] = plans.flatMap { p in periods.map { "io.beebeeb.pass.\(p).\($0)" } }
    static func plan(of id: String) -> String? { plans.first { id.contains(".\($0).") } }
    static func period(of id: String) -> String? { periods.first { id.hasSuffix(".\($0)") } }
    static let termsURL = URL(string: "https://beebeeb.io/terms")!
    static let privacyURL = URL(string: "https://beebeeb.io/privacy")!
    /// The plan the paywall opens on (pass-ios-launch 126).
    static let defaultPlan = "basic"
    /// Storage each plan gives, shared by every Beebeeb app: the amount and its unit, as the paywall card draws them.
    static let storage: [String: (amount: String, unit: String)] = ["starter": ("100", "GB"), "basic": ("200", "GB"), "pro": ("1", "TB")]
    static func storageText(_ plan: String) -> String { storage[plan].map { "\($0.amount) \($0.unit)" } ?? "" }

    /// Whole percent a yearly price saves against twelve monthly ones; nil when the year is not cheaper.
    static func savingsPercent(monthly: Decimal, yearly: Decimal) -> Int? {
        guard monthly > 0, yearly > 0 else { return nil }
        let ratio = NSDecimalNumber(decimal: yearly / (monthly * 12)).doubleValue
        let pct = Int(((1 - ratio) * 100).rounded())
        return pct >= 1 ? pct : nil
    }
}

/// The plans the server lists (`GET /v1/billing/plans`, read through the Rust core): name, storage and the plan the
/// paywall opens on. Product ids and prices are not in it; those come from PassPlans and StoreKit.
struct PlanCatalog: Equatable, Sendable {
    struct Plan: Equatable, Sendable {
        let id: String, name: String, amount: String, unit: String
        var storageText: String { "\(amount) \(unit)" }
    }
    let plans: [Plan]
    let defaultPlan: String

    func plan(_ id: String) -> Plan? { plans.first { $0.id == id } }

    /// Today's plans from the Rust default (starter 100 GB, basic 200 GB, pro 1 TB, default basic).
    static let builtIn: PlanCatalog = parse(defaultCatalog()) ?? PlanCatalog(plans: [], defaultPlan: PassPlans.defaultPlan)

    /// nil when the JSON is not a plan list. A missing or unknown `default_plan` reads as basic.
    static func parse(_ json: String) -> PlanCatalog? {
        guard let obj = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any],
              let list = obj["plans"] as? [[String: Any]] else { return nil }
        let plans: [Plan] = list.compactMap { p in
            guard let id = p["id"] as? String, PassPlans.plans.contains(id), let name = p["name"] as? String else { return nil }
            let (amount, unit) = storage(label: p["storage_label"] as? String, bytes: (p["storage_bytes"] as? NSNumber)?.int64Value)
            guard !amount.isEmpty else { return nil }
            return Plan(id: id, name: name, amount: amount, unit: unit)
        }
        guard !plans.isEmpty else { return nil }
        let d = obj["default_plan"] as? String
        return PlanCatalog(plans: plans, defaultPlan: d.flatMap { x in plans.contains { $0.id == x } ? x : nil } ?? (plans.contains { $0.id == "basic" } ? "basic" : plans[0].id))
    }

    private static func storage(label: String?, bytes: Int64?) -> (String, String) {
        if let parts = label?.split(separator: " "), parts.count == 2 { return (String(parts[0]), String(parts[1])) }
        guard let bytes, bytes > 0 else { return ("", "") }
        return bytes >= 1_000_000_000_000 && bytes % 1_000_000_000_000 == 0 ? ("\(bytes / 1_000_000_000_000)", "TB") : ("\(bytes / 1_000_000_000)", "GB")
    }
}

/// The two server calls of a purchase. They go through the Rust core (`PassSession`), never a Swift HTTP call.
protocol PlanServer: Sendable {
    func accountToken() throws -> String
    func submit(jws: String) throws
    /// The plan catalog JSON (public route, through the Rust core).
    func catalog() throws -> String
}

extension PlanServer {
    func catalog() throws -> String { throw PassFfiError.Failed(message: "no catalog") }
}

struct SessionPlanServer: PlanServer, @unchecked Sendable {
    let session: PassSession
    func accountToken() throws -> String { try session.appleAccountToken() }
    func submit(jws: String) throws { try session.appleSubmitTransaction(jws: jws) }
    func catalog() throws -> String { try billingCatalog(fetch: URLSessionFetch(base: AppModel.apiBase)) }
}

/// StoreKit 2 side of "sync needs a plan": products, purchase, restore and the transaction listener.
///
/// A transaction is finished only after the server accepted its JWS. A failed hand-over leaves it unfinished, so
/// StoreKit delivers it again (`Transaction.updates` at the next launch) and the purchase is never lost.
@MainActor
final class StoreModel: ObservableObject {
    enum Load: Equatable { case idle, loading, ready, failed }
    /// A purchase outcome the person sees (pass-ios-launch 122): every one ends visibly.
    /// `active`: the server took it (the plan's display name when known). `pending`: Ask to Buy, waiting for approval.
    /// `otherAccount`: this Apple Account already pays for a Pass plan that belongs to another Beebeeb account.
    enum Outcome: Equatable { case active(String?), pending, otherAccount }

    @Published private(set) var products: [Product] = []
    /// Product id -> free-trial days, only for products whose introductory offer this Apple ID can still use.
    @Published private(set) var trialDays: [String: Int] = [:]
    @Published private(set) var load: Load = .idle
    /// Names, storage and default plan: the built-in catalog first, then the last server answer (kept for the app's life).
    @Published private(set) var catalog: PlanCatalog = .builtIn
    @Published private(set) var buying: String?
    @Published private(set) var restoring = false
    @Published var message: String?
    /// How the last purchase or restore ended, when it is more than an error line: the paywall shows each one.
    @Published private(set) var outcome: Outcome?
    /// Bumped each time the server accepted a transaction.
    @Published private(set) var delivered = 0
    /// Runs after the server accepted a transaction and it was finished: the caller retries sync.
    var onDelivered: (() async -> Void)?
    /// False while signed out or locked: the listener and the unfinished drain then post nothing and leave the
    /// transaction unfinished (a post without a bearer gets 401). The owner sets it; default open.
    var canDeliver: () -> Bool = { true }

    private let server: () -> PlanServer
    private var updates: Task<Void, Never>?

    init(server: @escaping () -> PlanServer) { self.server = server }

    nonisolated static var managedOnWebCopy: String { String(localized: "Your plan is managed on the web. Sign in there to change it.") }

    /// Calm copy for a failed call; never raw server text.
    nonisolated static func copy(for e: Error, charged: Bool = false) -> String {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        default: raw = "\(e)"
        }
        if raw.contains("managed_on_web") { return managedOnWebCopy }
        if raw.contains("apple_account_mismatch") || raw.contains("apple_transaction_owned") { return String(localized: "This purchase belongs to another Beebeeb account. Sign in with the account you bought it with.") }
        if charged { return chargedCopy }
        return UpgradeModel.calm(e)
    }

    /// The server's answer for a transaction bound to another Beebeeb account: its token names another account
    /// (`apple_account_mismatch`) or its original transaction is already that account's (`apple_transaction_owned`).
    nonisolated static func isOtherAccount(_ e: Error) -> Bool {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        default: raw = "\(e)"
        }
        return raw.contains("apple_account_mismatch") || raw.contains("apple_transaction_owned")
    }

    /// The paywall opened again: an outcome or error of an earlier visit is not shown as if it were new.
    func clearOutcome() { outcome = nil; message = nil }

    /// Apple took the payment but the hand-over to the server failed: the purchase is kept, Restore sends it again.
    nonisolated static var chargedCopy: String { String(localized: "Your purchase went through, but it isn't on your account yet. Tap Restore Purchases to finish it.") }

    /// Starts the `Transaction.updates` listener: renewals, Ask to Buy approvals and purchases made elsewhere. Call once at launch.
    func start() {
        guard updates == nil else { return }
        updates = Task { [weak self] in
            for await result in Transaction.updates {
                guard let self else { return }
                _ = await self.deliverQuietly(result)
            }
        }
    }

    /// Listener / drain path: never posts while signed out, never sets the user-facing `message`.
    @discardableResult
    func deliverQuietly(_ result: VerificationResult<Transaction>) async -> Bool {
        guard canDeliver() else { return false }
        // A transaction bought under another account stays unfinished until that account signs in: skip it quietly.
        if case .verified(let tx) = result, let owner = tx.appAccountToken {
            let srv = server()
            guard let raw = try? await Task.detached(operation: { try srv.accountToken() }).value,
                  let mine = UUID(uuidString: raw), mine == owner else { return false }
        }
        return await handle(result, report: false)
    }

    /// Unfinished transactions (renewals while closed, a failed first hand-over) go to the server once the session
    /// is signed in and unlocked. Call at `.startAccount`.
    func deliverUnfinished() async {
        for await result in Transaction.unfinished {
            guard canDeliver() else { return }
            _ = await deliverQuietly(result)
        }
    }

    // MARK: catalog

    /// Asks the server for the plan list when the paywall opens. A failed or unreadable answer keeps what is shown.
    func loadCatalog() async {
        let srv = server()
        guard let json = try? await Task.detached(operation: { try srv.catalog() }).value,
              let fresh = PlanCatalog.parse(json), fresh != catalog else { return }
        catalog = fresh
    }

    // MARK: products

    func loadProducts() async {
        load = .loading
        do {
            let found = try await Product.products(for: PassPlans.productIDs)
            let order = PassPlans.productIDs
            products = found.sorted { (order.firstIndex(of: $0.id) ?? 99) < (order.firstIndex(of: $1.id) ?? 99) }
            var trials: [String: Int] = [:]
            for p in products {
                guard let sub = p.subscription, let offer = sub.introductoryOffer, offer.paymentMode == .freeTrial else { continue }
                if await sub.isEligibleForIntroOffer { trials[p.id] = Self.days(offer.period) }
            }
            trialDays = trials
            load = products.isEmpty ? .failed : .ready
        } catch {
            load = .failed
        }
    }

    nonisolated static func days(_ p: Product.SubscriptionPeriod) -> Int {
        switch p.unit {
        case .day: p.value
        case .week: p.value * 7
        case .month: p.value * 30
        case .year: p.value * 365
        @unknown default: p.value
        }
    }

    // MARK: purchase

    func purchase(_ product: Product) async {
        guard buying == nil else { return }
        buying = product.id; message = nil; outcome = nil
        defer { buying = nil }
        let srv = server()
        let token: UUID
        do {
            let raw = try await Task.detached { try srv.accountToken() }.value
            guard let u = UUID(uuidString: raw) else { message = Self.copy(for: PassFfiError.Failed(message: "bad token")); return }
            token = u
        } catch { message = Self.copy(for: error); return }
        do {
            let result = try await product.purchase(options: [.appAccountToken(token)])
            await settle(result, token: token)
        } catch { message = String(localized: "The purchase didn't go through. Nothing was charged. Try again in a moment.") }
    }

    /// Every way a purchase sheet can end, made visible (pass-ios-launch 122):
    /// - success: the server takes it (`outcome = .active`), or says it is another account's (`.otherAccount`);
    ///   a transaction StoreKit hands back that is bound to another account (the Apple Account already pays for a plan
    ///   bought under it) is shown as `.otherAccount` without posting it.
    /// - pending (Ask to Buy): `.pending`.
    /// - cancelled: quiet, unless the Apple Account already holds a Pass plan. Apple then ends the sheet with "You're
    ///   already subscribed" and StoreKit reports a cancel: that plan is this account's (sent to the server) or
    ///   another account's (`.otherAccount`).
    func settle(_ result: Product.PurchaseResult, token: UUID) async {
        switch result {
        case .success(let r):
            if case .verified(let tx) = r, let owner = tx.appAccountToken, owner != token { outcome = .otherAccount; return }
            _ = await handle(r)
        case .pending: outcome = .pending
        case .userCancelled: await settleExisting(token: token)
        @unknown default: break
        }
    }

    /// After a cancel: the Pass plan this Apple Account already pays for, if any.
    private func settleExisting(token: UUID) async {
        for await r in Transaction.currentEntitlements {
            guard case .verified(let tx) = r, PassPlans.productIDs.contains(tx.productID), tx.revocationDate == nil else { continue }
            if let owner = tx.appAccountToken, owner != token { outcome = .otherAccount; return }
            _ = await handle(r)
            return
        }
    }

    /// A verified transaction goes to the server; only an OK finishes it. Unverified ones are never sent.
    @discardableResult
    func handle(_ result: VerificationResult<Transaction>, report: Bool = true) async -> Bool {
        switch result {
        case .verified(let tx): return await deliver(jws: result.jwsRepresentation, product: tx.productID, report: report) { await tx.finish() }
        case .unverified:
            if report { message = String(localized: "Apple couldn't confirm this purchase. Nothing was changed.") }
            return false
        }
    }

    /// Sends the JWS, then (only on the server's OK) `finish`, then lets the caller retry sync.
    @discardableResult
    func deliver(jws: String, product: String? = nil, report: Bool = true, finish: () async -> Void) async -> Bool {
        let srv = server()
        do { try await Task.detached { try srv.submit(jws: jws) }.value }
        catch {
            guard report else { return false }
            if Self.isOtherAccount(error) { outcome = .otherAccount; message = nil } else { message = Self.copy(for: error, charged: true) }
            return false
        }
        await finish()
        if report { message = nil }
        // A plan the server took for THIS account replaces any earlier "another account" state.
        outcome = .active(product.flatMap { id in products.first { $0.id == id }?.displayName })
        delivered += 1
        await onDelivered?()
        return true
    }

    // MARK: restore

    /// "Restore Purchases": asks the App Store to sync, then sends every current entitlement again.
    func restore(sync: @escaping () async throws -> Void = { try await AppStore.sync() }) async {
        restoring = true; message = nil; outcome = nil
        defer { restoring = false }
        do { try await sync() }
        catch StoreKitError.userCancelled { return }
        catch { message = String(localized: "Couldn't reach the App Store. Check your connection and try again."); return }
        let srv = server()
        let mine = (try? await Task.detached { try srv.accountToken() }.value).flatMap { UUID(uuidString: $0) }
        var sent = 0, others = 0
        for await result in Transaction.currentEntitlements {
            // Bound to another Beebeeb account: not posted with this account's sign-in; the paywall says whose it is not.
            if case .verified(let tx) = result, let owner = tx.appAccountToken, let mine, owner != mine { others += 1; continue }
            if await handle(result) { sent += 1 }
        }
        if sent == 0, others > 0 { outcome = .otherAccount; message = nil; return }
        if sent == 0, message == nil, outcome == nil { message = String(localized: "No earlier purchase was found for this Apple account.") }
    }
}
