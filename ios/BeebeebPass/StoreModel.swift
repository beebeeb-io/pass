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
}

/// The two server calls of a purchase. They go through the Rust core (`PassSession`), never a Swift HTTP call.
protocol PlanServer: Sendable {
    func accountToken() throws -> String
    func submit(jws: String) throws
}

struct SessionPlanServer: PlanServer, @unchecked Sendable {
    let session: PassSession
    func accountToken() throws -> String { try session.appleAccountToken() }
    func submit(jws: String) throws { try session.appleSubmitTransaction(jws: jws) }
}

/// StoreKit 2 side of "sync needs a plan": products, purchase, restore and the transaction listener.
///
/// A transaction is finished only after the server accepted its JWS. A failed hand-over leaves it unfinished, so
/// StoreKit delivers it again (`Transaction.updates` at the next launch) and the purchase is never lost.
@MainActor
final class StoreModel: ObservableObject {
    enum Load: Equatable { case idle, loading, ready, failed }

    @Published private(set) var products: [Product] = []
    /// Product id -> free-trial days, only for products whose introductory offer this Apple ID can still use.
    @Published private(set) var trialDays: [String: Int] = [:]
    @Published private(set) var load: Load = .idle
    @Published private(set) var buying: String?
    @Published private(set) var restoring = false
    @Published var message: String?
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
        buying = product.id; message = nil
        defer { buying = nil }
        let srv = server()
        let token: UUID
        do {
            let raw = try await Task.detached { try srv.accountToken() }.value
            guard let u = UUID(uuidString: raw) else { message = Self.copy(for: PassFfiError.Failed(message: "bad token")); return }
            token = u
        } catch { message = Self.copy(for: error); return }
        do {
            switch try await product.purchase(options: [.appAccountToken(token)]) {
            case .success(let result): _ = await handle(result)
            case .pending: message = String(localized: "Waiting for approval. Sync turns on once it is approved.")
            case .userCancelled: break
            @unknown default: break
            }
        } catch { message = String(localized: "The purchase didn't go through. Nothing was charged. Try again in a moment.") }
    }

    /// A verified transaction goes to the server; only an OK finishes it. Unverified ones are never sent.
    @discardableResult
    func handle(_ result: VerificationResult<Transaction>, report: Bool = true) async -> Bool {
        switch result {
        case .verified(let tx): return await deliver(jws: result.jwsRepresentation, report: report) { await tx.finish() }
        case .unverified:
            if report { message = String(localized: "Apple couldn't confirm this purchase. Nothing was changed.") }
            return false
        }
    }

    /// Sends the JWS, then (only on the server's OK) `finish`, then lets the caller retry sync.
    @discardableResult
    func deliver(jws: String, report: Bool = true, finish: () async -> Void) async -> Bool {
        let srv = server()
        do { try await Task.detached { try srv.submit(jws: jws) }.value }
        catch { if report { message = Self.copy(for: error, charged: true) }; return false }
        await finish()
        if report { message = nil }
        delivered += 1
        await onDelivered?()
        return true
    }

    // MARK: restore

    /// "Restore Purchases": asks the App Store to sync, then sends every current entitlement again.
    func restore(sync: @escaping () async throws -> Void = { try await AppStore.sync() }) async {
        restoring = true; message = nil
        defer { restoring = false }
        do { try await sync() }
        catch StoreKitError.userCancelled { return }
        catch { message = String(localized: "Couldn't reach the App Store. Check your connection and try again."); return }
        var sent = 0
        for await result in Transaction.currentEntitlements {
            if await handle(result) { sent += 1 }
        }
        if sent == 0, message == nil { message = String(localized: "No earlier purchase was found for this Apple account.") }
    }
}
