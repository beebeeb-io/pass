import Foundation
import StoreKit
import SwiftUI

/// StoreKit 2 side of "an account needs a plan", for any Beebeeb app: the product ids come from the Offers of `app`.
///
/// A transaction is finished only after `PlanBackend.submit` returned. A failed hand-over leaves it unfinished, so
/// StoreKit delivers it again (`Transaction.updates`, the unfinished drain) and the purchase is never lost.
@MainActor public final class StoreClient: ObservableObject {
    public enum Load: Equatable, Sendable { case idle, loading, ready, failed }
    /// `active`: the server took it (the plan's display name when known). `pending`: Ask to Buy.
    /// `otherAccount`: the purchase belongs to another Beebeeb account.
    public enum Outcome: Equatable, Sendable { case active(String?), pending, otherAccount }

    @Published public var offers = Offers()
    @Published public var load: Load = .idle
    @Published public var buying: String?
    @Published public var restoring = false
    @Published public var message: String?
    @Published public var outcome: Outcome?
    /// With `.otherAccount`: the buyer's masked email (m•••@beebeeb.io) when the server named it; nil otherwise.
    @Published public var ownerMasked: String?
    @Published public var delivered = 0
    /// Yearly product id -> its per-month price in the store's format ("€ 3,92"); core sends a bare decimal.
    @Published public var perMonth: [String: String] = [:]
    public var onDelivered: (() -> Void)?
    /// False while signed out or locked: the listener and the drain then post nothing and leave the transaction
    /// unfinished (a post without a bearer gets 401). Default open.
    public var canDeliver: (() -> Bool)?

    let backend: any PlanBackend
    let app: String
    private let cacheURL: URL
    private var catalogJSON: String
    private var catalogSource: String
    private var products: [String: Product] = [:]
    private var infos: [StoreProductInfo] = []
    private var updates: Task<Void, Never>?

    /// Test hook: the StoreKit side of `load()`. Default asks the App Store.
    var productLoader: ([String]) async -> (products: [Product], infos: [StoreProductInfo]) = { ids in
        await StoreClient.storeProducts(ids)
    }

    public convenience init(backend: any PlanBackend, app: String) {
        self.init(backend: backend, app: app, cacheURL: Self.defaultCacheURL(app: app))
    }

    init(backend: any PlanBackend, app: String, cacheURL: URL) {
        self.backend = backend; self.app = app; self.cacheURL = cacheURL
        if let cached = try? String(contentsOf: cacheURL, encoding: .utf8), !cached.isEmpty,
           let o = try? backend.merge(catalogJSON: cached, source: "cache", app: app, products: []) {
            catalogJSON = cached; catalogSource = "cache"; offers = o
        } else {
            catalogJSON = backend.defaultCatalog(); catalogSource = "default"
            if let o = try? backend.merge(catalogJSON: catalogJSON, source: "default", app: app, products: []) { offers = o }
        }
    }

    static func defaultCacheURL(app: String) -> URL {
        let dir = (try? FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true))
            ?? FileManager.default.temporaryDirectory
        return dir.appendingPathComponent("beebeeb-catalog-\(app).json")
    }

    // MARK: copy

    nonisolated static var managedOnWebCopy: String { String(localized: "Your plan is managed on the web. Sign in there to change it.") }
    nonisolated static var chargedCopy: String { String(localized: "Your purchase went through, but it isn't on your account yet. Tap Restore Purchases to finish it.") }
    nonisolated static var genericCopy: String { String(localized: "Something went wrong. Check your connection and try again in a moment.") }

    private nonisolated static func raw(_ e: Error) -> String { (e as? AccountKitError)?.code ?? "\(e)" }

    /// Calm copy for a failed call; never raw server text.
    nonisolated static func copy(for e: Error, charged: Bool = false) -> String {
        let r = raw(e)
        if r.contains("managed_on_web") { return managedOnWebCopy }
        if isOtherAccount(e) { return String(localized: "This purchase belongs to another Beebeeb account. Sign in with the account you bought it with.") }
        return charged ? chargedCopy : genericCopy
    }

    nonisolated static func isOtherAccount(_ e: Error) -> Bool {
        let r = raw(e)
        return r.contains("apple_account_mismatch") || r.contains("apple_transaction_owned")
    }

    /// The masked buyer email the server sent with an other-account refusal (`m•••@host`), if the error carries one.
    nonisolated static func maskedOwner(_ e: Error) -> String? { (e as? AccountKitError)?.ownerEmailMasked }

    public func clearOutcome() { outcome = nil; message = nil; ownerMasked = nil }

    // MARK: listener

    /// Starts the `Transaction.updates` listener: renewals, Ask to Buy approvals, purchases made elsewhere. Call once at launch.
    public func start() {
        guard updates == nil else { return }
        updates = Task { [weak self] in
            for await result in StoreKit.Transaction.updates {
                guard let self else { return }
                _ = await self.deliverQuietly(result)
            }
        }
    }

    /// Listener / drain path: never posts while signed out, never sets the user-facing `message`.
    @discardableResult
    func deliverQuietly(_ result: VerificationResult<StoreKit.Transaction>) async -> Bool {
        guard canDeliver?() ?? true else { return false }
        // Bought under another account: stays unfinished until that account signs in.
        if case .verified(let tx) = result, let owner = tx.appAccountToken {
            guard let raw = try? await backend.accountToken(), let mine = UUID(uuidString: raw), mine == owner else { return false }
        }
        return await handle(result, report: false)
    }

    /// Unfinished transactions (renewals while closed, a failed first hand-over) go to the server once signed in and unlocked.
    public func deliverUnfinished() async {
        for await result in StoreKit.Transaction.unfinished {
            guard canDeliver?() ?? true else { return }
            _ = await deliverQuietly(result)
        }
    }

    // MARK: load

    /// Fetches the catalog and the StoreKit products in parallel and re-merges. A failed fetch keeps the shown offers;
    /// `load` is `.failed` only when StoreKit gave no products.
    public func load() async {
        load = .loading
        let ids = productIDs()
        async let fetched: String? = try? await backend.catalog()
        async let store = productLoader(ids)
        let (json, found) = await (fetched, store)
        if let json, !json.isEmpty {
            catalogJSON = json; catalogSource = "server"
            try? json.write(to: cacheURL, atomically: true, encoding: .utf8)
        }
        // The server may list ids the cached or default catalog did not: merge first, then ask StoreKit for the new ones.
        var all = found
        if json != nil { products = Dictionary(all.products.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a }); infos = all.infos; remerge() }
        let extra = productIDs().filter { id in !all.products.contains { $0.id == id } }
        if !extra.isEmpty, !ids.isEmpty || json != nil {
            let more = await productLoader(extra)
            all = (all.products + more.products, all.infos + more.infos)
        }
        products = Dictionary(all.products.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        infos = all.infos
        remerge()
        load = infos.isEmpty ? .failed : .ready
    }

    private func productIDs() -> [String] {
        var seen = Set<String>()
        return offers.plans.flatMap { $0.periods.map(\.productID) }.filter { seen.insert($0).inserted }
    }

    private func remerge() {
        if let o = try? backend.merge(catalogJSON: catalogJSON, source: catalogSource, app: app, products: infos) { offers = o }
        var out: [String: String] = [:]
        for p in offers.plans.flatMap(\.periods) {
            guard let bare = p.perMonth, let product = products[p.productID],
                  let s = Self.formatPerMonth(bare, style: product.priceFormatStyle) else { continue }
            out[p.productID] = s
        }
        perMonth = out
    }

    /// Core's bare decimal ("3.92") in the store's currency format and locale ("€ 3,92"); nil when it is not a plain number.
    nonisolated static func formatPerMonth(_ bare: String, style: Decimal.FormatStyle.Currency) -> String? {
        guard let d = Decimal(string: bare, locale: Locale(identifier: "en_US_POSIX")) else { return nil }
        return d.formatted(style)
    }

    nonisolated static func storeProducts(_ ids: [String]) async -> (products: [Product], infos: [StoreProductInfo]) {
        guard !ids.isEmpty, let found = try? await Product.products(for: ids) else { return ([], []) }
        var infos: [StoreProductInfo] = []
        for p in found {
            var trial: Int?
            if let sub = p.subscription, let offer = sub.introductoryOffer, offer.paymentMode == .freeTrial,
               await sub.isEligibleForIntroOffer { trial = days(offer.period) }
            infos.append(StoreProductInfo(productID: p.id, price: "\(p.price)", currency: p.priceFormatStyle.currencyCode,
                                          displayPrice: p.displayPrice, trialDays: trial))
        }
        return (found, infos)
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

    public func purchase(productID: String) async {
        guard buying == nil, let product = products[productID] else { return }
        buying = productID; message = nil; outcome = nil
        defer { buying = nil }
        let token: UUID
        do {
            let raw = try await backend.accountToken()
            guard let u = UUID(uuidString: raw) else { message = Self.genericCopy; return }
            token = u
        } catch { message = Self.copy(for: error); return }
        do {
            let result = try await product.purchase(options: [.appAccountToken(token)])
            await settle(result, token: token)
        } catch { message = String(localized: "The purchase didn't go through. Nothing was charged. Try again in a moment.") }
    }

    /// Every way a purchase sheet can end, made visible: success, another account's, pending (Ask to Buy), cancelled.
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

    /// After a cancel: Apple ends the sheet with "You're already subscribed" and StoreKit reports a cancel; the plan
    /// this Apple Account already pays for is this account's (sent) or another's (`.otherAccount`).
    private func settleExisting(token: UUID) async {
        let ids = Set(productIDs())
        for await r in StoreKit.Transaction.currentEntitlements {
            guard case .verified(let tx) = r, ids.contains(tx.productID), tx.revocationDate == nil else { continue }
            if let owner = tx.appAccountToken, owner != token { outcome = .otherAccount; return }
            _ = await handle(r)
            return
        }
    }

    /// A verified transaction goes to the server; only an OK finishes it. Unverified ones are never sent.
    @discardableResult
    func handle(_ result: VerificationResult<StoreKit.Transaction>, report: Bool = true) async -> Bool {
        switch result {
        case .verified(let tx): return await deliver(jws: result.jwsRepresentation, product: tx.productID, report: report) { await tx.finish() }
        case .unverified:
            if report { message = String(localized: "Apple couldn't confirm this purchase. Nothing was changed.") }
            return false
        }
    }

    /// Sends the JWS, then (only after submit returned) `finish`, then tells the caller.
    @discardableResult
    func deliver(jws: String, product: String? = nil, report: Bool = true, finish: () async -> Void) async -> Bool {
        do { try await backend.submit(jws: jws) }
        catch {
            guard report else { return false }
            if Self.isOtherAccount(error) { outcome = .otherAccount; ownerMasked = Self.maskedOwner(error); message = nil } else { message = Self.copy(for: error, charged: true) }
            return false
        }
        await finish()
        if report { message = nil }
        let name = product.flatMap { id in offers.plans.first { $0.periods.contains { $0.productID == id } }?.name }
        outcome = .active(name)
        delivered += 1
        onDelivered?()
        return true
    }

    // MARK: restore

    /// "Restore Purchases": asks the App Store to sync, then sends every current entitlement again.
    public func restore() async { await restore(sync: { try await AppStore.sync() }) }

    func restore(sync: @escaping () async throws -> Void) async {
        restoring = true; message = nil; outcome = nil; ownerMasked = nil
        defer { restoring = false }
        do { try await sync() }
        catch StoreKitError.userCancelled { return }
        catch { message = String(localized: "Couldn't reach the App Store. Check your connection and try again."); return }
        let mine = (try? await backend.accountToken()).flatMap { UUID(uuidString: $0) }
        let ids = Set(productIDs())
        var sent = 0, others = 0
        for await result in StoreKit.Transaction.currentEntitlements {
            if case .verified(let tx) = result, !ids.isEmpty, !ids.contains(tx.productID) { continue }
            // Another account's purchase: the server is asked anyway, so its refusal names the buyer (masked) for the owner state.
            if case .verified(let tx) = result, let owner = tx.appAccountToken, let mine, owner != mine { others += 1; _ = await handle(result); continue }
            if await handle(result) { sent += 1 }
        }
        if sent == 0, others > 0 { outcome = .otherAccount; message = nil; return }
        if sent == 0, message == nil, outcome == nil { message = String(localized: "No earlier purchase was found for this Apple account.") }
    }
}
