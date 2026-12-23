import Foundation
import StoreKit
import SwiftUI
import UIKit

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
    /// The account's plan was bought elsewhere (or here, with another Apple Account): the paywall shows it instead of an offer (read by `load`, `purchase`, `restore`).
    @Published public var held: HeldPlan?
    /// Goes up when the server took a purchase and the plan is active; `onDelivered` is called for every purchase it took.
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
    /// The last purchase the server took and when its hand-over began: StoreKit lists a new one only after a few seconds,
    /// so it counts for `lastDeliveredCounts` and no longer.
    private var lastDelivered: (result: VerificationResult<StoreKit.Transaction>, at: ContinuousClock.Instant)?
    private static let lastDeliveredCounts: Duration = .seconds(60)
    /// The app went to the background, or the storefront changed: the App Store may have another Apple Account since, so a
    /// hand-over that began earlier no longer counts.
    private var appleAccountKnownSince = ContinuousClock.now
    private var storefronts: Task<Void, Never>?
    /// Subscriptions without this account's token that the server took for it ("account token/transaction id").
    private var accepted = Set<String>()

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
    /// The server refused a purchase that Apple renews, because the account has a plan on the web. True in the free weeks too,
    /// and beside a plan that costs nothing.
    nonisolated static var chargedTwiceCopy: String { String(localized: "You also have a plan through Apple, next to the one on the web. Cancel it in your App Store subscriptions, or Apple charges you for it.") }
    /// The server took it, and the account still has no plan: refunded earlier, or the plan was taken away.
    nonisolated static var noPlanCopy: String { String(localized: "Apple confirmed this purchase, but your account has no active plan. Write to support@beebeeb.io before you buy again.") }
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

    public func clearOutcome() { outcome = nil; message = nil; ownerMasked = nil; askedEarlier = false }

    /// Paid, and as far as this iPhone knows not on the account yet.
    public var undelivered: Bool { message == Self.chargedCopy }
    /// Apple renews a plan next to the one on the web: `message` says so, and Apple's subscriptions belong next to it.
    public var chargedTwice: Bool { message == Self.chargedTwiceCopy }
    /// With `.pending`: asked before this screen opened. Apple never says that an approval was declined or dropped, so
    /// buying is possible again.
    @Published public private(set) var askedEarlier = false
    /// The account token of the purchase that waits for approval, was paid and not delivered, or runs next to a web plan.
    private var waitsFor: UUID?
    /// The product that waits for approval (`.pending`).
    private var asked: String?
    /// The purchase `chargedTwice` is about.
    private var second: StoreKit.Transaction?

    /// What an earlier account on this iPhone asked or paid for is not shown to the next one.
    private func forgetOtherAccount() async {
        guard outcome == .pending || undelivered || chargedTwice, let waitsFor, let raw = try? await backend.accountToken(),
              let mine = UUID(uuidString: raw), mine != waitsFor else { return }
        clearOutcome()
    }

    /// A purchase screen opens: how an earlier one ended goes. What still waits stays: an approval, or a paid purchase
    /// that is not on the account yet. `load` drops both when they are another account's.
    public func opened() {
        let asked = outcome == .pending, charged = undelivered
        clearOutcome()
        if asked { outcome = .pending; askedEarlier = true }
        if charged { message = Self.chargedCopy }
    }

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
        storefronts = Task { [weak self] in for await _ in Storefront.updates { self?.forgetLastDelivered() } }
        NotificationCenter.default.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.forgetLastDelivered() }
        }
        NotificationCenter.default.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in await self?.checkChargedTwice() }
        }
    }

    private func forgetLastDelivered() { lastDelivered = nil; appleAccountKnownSince = .now }

    /// Listener / drain path: never posts while signed out, and sets the user-facing `message` only for `chargedTwice`.
    @discardableResult
    func deliverQuietly(_ result: VerificationResult<StoreKit.Transaction>) async -> Bool {
        guard canDeliver?() ?? true else { return false }
        // Another account's token: that account may be deleted and the plan taken over by this one, which only the server
        // knows. When it refuses, the transaction stays unfinished until that account signs in. An ended one is not sent.
        if case .verified(let tx) = result, let owner = tx.appAccountToken, let end = tx.expirationDate, end <= Date() {
            guard let raw = try? await backend.accountToken(), let mine = UUID(uuidString: raw), mine == owner else { return false }
        }
        return await handle(result, report: false)
    }

    /// Unfinished transactions (renewals while closed, a failed first hand-over) go to the server once signed in and unlocked.
    public func deliverUnfinished() async {
        guard canDeliver?() ?? true else { return }
        await forgetOtherAccount()
        // It may be cancelled at Apple by now.
        if chargedTwice, await !Self.renews(second), chargedTwice { message = nil }
        for await result in StoreKit.Transaction.unfinished {
            guard canDeliver?() ?? true else { return }
            _ = await deliverQuietly(result)
        }
    }

    /// Back from Apple's subscriptions: is the second plan still there?
    func checkChargedTwice() async { if chargedTwice { await deliverUnfinished() } }

    /// The running purchases of this account that Apple charged and the server has not taken yet.
    private func undeliveredPurchases(_ token: UUID) async -> [VerificationResult<StoreKit.Transaction>] {
        var out: [VerificationResult<StoreKit.Transaction>] = []
        for await result in StoreKit.Transaction.unfinished {
            if case .verified(let tx) = result, tx.appAccountToken == token, tx.revocationDate == nil,
               tx.expirationDate.map({ $0 > Date() }) ?? true { out.append(result) }
        }
        return out
    }

    // MARK: load

    /// Fetches the catalog and the StoreKit products in parallel and re-merges. A failed fetch keeps the shown offers;
    /// `load` is `.failed` when StoreKit gave no products, or when it is not known whether the account holds a plan already.
    /// `held` keeps its value until the new answer is in. A plan that this iPhone may change is the account's plan: `.active`.
    public func load() async {
        load = .loading
        await forgetOtherAccount()
        async let plan = backend.heldPlan()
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
        do {
            let now = try await plan
            held = try await blocking(now)
            if held == nil, let now { outcome = .active(now.name) }
            if now != nil, undelivered, let waitsFor, await undeliveredPurchases(waitsFor).isEmpty { message = nil }
            load = infos.isEmpty ? .failed : .ready
        } catch { load = .failed }
    }

    private func heldPlan() async throws -> HeldPlan? { try await blocking(backend.heldPlan()) }

    /// `plan` when nothing may be sold next to it here, else nil. A plan bought in this app can be changed (a switch inside
    /// its subscription group) only by the Apple Account that pays for it; any other one would start a second subscription.
    public func blocking(_ plan: HeldPlan?) async throws -> HeldPlan? {
        guard let plan, plan.boughtInApp, !plan.paymentFailed else { return plan }
        guard let mine = UUID(uuidString: try await backend.accountToken()) else { throw AccountKitError(code: "no account token") }
        // One with another account's token can be this plan too: the server may have taken it over from a deleted account.
        for s in await liveSubscriptions() {
            if case .mine = try await claim(s, mine: mine) { return nil }
        }
        return plan
    }

    /// Whose subscription this is. `other`: the server refused it; the masked email when it named the holder.
    private enum Claim { case mine, other(String?) }

    /// This account's token says it at once. Without it (an App Store offer code, a change in Apple's own sheet, another
    /// account) only the server knows: it gets the transaction, and takes it when nobody else holds the subscription.
    /// A refusal without a name is still a refusal: the server also leaves the name out when it could not look it up.
    /// `askServer`: ask also about this account's token. Apple puts it on another account's subscription when that one is
    /// changed while this account is signed in; the server goes by who bought it first.
    /// Throws when the server gave no answer: nothing is sold then.
    private func claim(_ result: VerificationResult<StoreKit.Transaction>, mine: UUID, askServer: Bool = false) async throws -> Claim {
        let tx = try result.payloadValue
        let key = "\(mine)/\(tx.id)"
        if !askServer, tx.appAccountToken == mine || accepted.contains(key) { return .mine }
        do { try await backend.submit(jws: result.jwsRepresentation) }
        catch where Self.isOtherAccount(error) { return .other(Self.maskedOwner(error)) }
        accepted.insert(key)
        await tx.finish()
        return .mine
    }

    /// This app's subscriptions that this iPhone's Apple Account pays for, in grace and billing retry too (`currentEntitlements`
    /// leaves the retry out). Only verified ones.
    private func liveSubscriptions() async -> [VerificationResult<StoreKit.Transaction>] {
        var out: [VerificationResult<StoreKit.Transaction>] = []
        for await group in Product.SubscriptionInfo.Status.all {
            for s in group.statuses where s.state != .expired && s.state != .revoked {
                if case .verified = s.transaction { out.append(s.transaction) }
            }
        }
        if out.isEmpty, let last = lastDelivered, last.at.duration(to: .now) < Self.lastDeliveredCounts,
           case .verified(let tx) = last.result, let end = tx.expirationDate, end > Date() { out.append(last.result) }
        return out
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
        let charged = undelivered
        askedEarlier = outcome == .pending
        buying = productID; message = nil; outcome = nil; ownerMasked = nil
        defer { buying = nil }
        let token: UUID, changing: HeldPlan?
        do {
            let raw = try await backend.accountToken()
            guard let u = UUID(uuidString: raw) else { message = Self.genericCopy; return }
            token = u; waitsFor = u
            // Paid and not handed over yet: that first. The tap goes on only when it was for another product than what
            // waited (a renewal), on an account that has a plan and after the server took everything.
            let waiting = await undeliveredPurchases(token)
            if !waiting.isEmpty {
                let had = try? await backend.heldPlan()
                for paid in waiting { guard await handle(paid) else { return } }
                guard had != nil, message == nil, !waiting.contains(where: { $0.unsafePayloadValue.productID == productID }) else { return }
                outcome = nil
            }
            // Asked again at every purchase: the plan may have been bought elsewhere since the paywall opened.
            let before = try await backend.heldPlan()
            changing = before
            held = try await blocking(before)
            guard held == nil else { return }
            // No plan on the server beside a live subscription: the server decides about every one, this account's token or not.
            for s in await liveSubscriptions() {
                if before != nil, s.unsafePayloadValue.appAccountToken == token { continue }
                switch try await claim(s, mine: token, askServer: before == nil) {
                // This Apple Account pays for another Beebeeb account's plan: Apple would change that one, and charge for it.
                case .other(let who): ownerMasked = who; outcome = .otherAccount; return
                case .mine:
                    let now = try await backend.heldPlan()
                    held = try await blocking(now)
                    guard held == nil else { return }
                    // Paid for already, and only now on this account: that is the plan, nothing more is sold.
                    // Without a plan it is not clear what this Apple Account pays for: nothing is sold next to it.
                    if before == nil {
                        if let now { outcome = .active(now.name); delivered += 1 } else { message = Self.noPlanCopy }
                        onDelivered?(); return
                    }
                }
            }
        } catch {
            message = charged ? Self.chargedCopy : Self.copy(for: error)
            if askedEarlier { outcome = .pending }
            return
        }
        do {
            let result = try await product.purchase(options: [.appAccountToken(token)])
            await settle(result, token: token, changing: changing)
            if outcome == .pending, !askedEarlier { asked = productID }
        } catch {
            message = String(localized: "The purchase didn't go through. Nothing was charged. Try again in a moment.")
            if askedEarlier { outcome = .pending }
        }
    }

    /// Every way a purchase sheet can end, made visible: success, another account's, pending (Ask to Buy), cancelled.
    /// For a cheaper plan Apple can hand back the running transaction, with the token it was bought with: the server says
    /// whose it is, not the token. `changing`: this app's plan that the account has already; a cancel (also Apple's "You're already
    /// subscribed") leaves it active.
    func settle(_ result: Product.PurchaseResult, token: UUID, changing: HeldPlan? = nil) async {
        switch result {
        case .success(let r): _ = await handle(r)
        case .pending: outcome = .pending; askedEarlier = false
        case .userCancelled:
            if changing == nil { await settleExisting(token: token) }
            guard outcome == nil, message == nil else { return }
            // An earlier request still waits.
            if askedEarlier { outcome = .pending } else if let changing { outcome = .active(changing.name) }
        @unknown default: break
        }
    }

    /// After a cancel: Apple ends the sheet with "You're already subscribed" and StoreKit reports a cancel; the plan
    /// this Apple Account already pays for is this account's (sent) or another's (`.otherAccount`).
    private func settleExisting(token: UUID) async {
        let ids = Set(productIDs())
        for await r in StoreKit.Transaction.currentEntitlements {
            guard case .verified(let tx) = r, ids.contains(tx.productID), tx.revocationDate == nil else { continue }
            if let owner = tx.appAccountToken, owner != token {
                guard let whose = try? await claim(r, mine: token) else { continue }
                if case .other(let who) = whose { ownerMasked = who; outcome = .otherAccount; return }
            }
            _ = await handle(r)
            return
        }
    }

    /// A verified transaction goes to the server; only an OK finishes it. Unverified ones are never sent.
    @discardableResult
    func handle(_ result: VerificationResult<StoreKit.Transaction>, report: Bool = true) async -> Bool {
        switch result {
        case .verified(let tx):
            let began = ContinuousClock.now
            return await deliver(jws: result.jwsRepresentation, report: report, tx: tx) {
                if began >= appleAccountKnownSince { lastDelivered = (result, began) }
                await tx.finish()
            }
        case .unverified:
            if report { message = String(localized: "Apple couldn't confirm this purchase. Nothing was changed.") }
            return false
        }
    }

    /// Sends the JWS, then (only after submit returned) `finish`, then reads the plan and tells the caller. True: the server took it.
    @discardableResult
    func deliver(jws: String, report: Bool = true, tx: StoreKit.Transaction? = nil, finish: () async -> Void) async -> Bool {
        do { try await backend.submit(jws: jws) }
        catch {
            if Self.raw(error).contains("managed_on_web") {
                // Two plans (an approval that came after a purchase on the web): said on the quiet route too.
                if await Self.renews(tx) {
                    if let mine = (try? await backend.accountToken()).flatMap({ UUID(uuidString: $0) }) { waitsFor = mine }
                    second = tx; outcome = nil; message = Self.chargedTwiceCopy
                    if let plan = try? await backend.heldPlan(), !plan.boughtInApp { held = plan }
                    return false
                }
                // Cancelled at Apple already: there is nothing left to finish.
                if undelivered { message = nil }
                approved(tx)
            }
            guard report else { return false }
            if Self.isOtherAccount(error) { outcome = .otherAccount; ownerMasked = Self.maskedOwner(error); message = nil } else { message = Self.copy(for: error, charged: true) }
            return false
        }
        await finish()
        let waited = outcome == .pending
        approved(tx)
        if chargedTwice, tx?.id == second?.id { message = nil }
        // The server also takes what gives no plan (an ended renewal, a purchase refunded earlier): only the plan itself says
        // that it is active. No second look at who pays: a purchase of this iPhone was just taken.
        do {
            if let plan = try await planAfterPurchase() {
                let active = plan.boughtInApp && plan.hasSync && !plan.paymentFailed
                held = active ? nil : plan
                // An older renewal says nothing about the plan that runs next to the one on the web.
                if active || !chargedTwice { message = nil }
                if active { outcome = .active(plan.name); delivered += 1 }
            } else if report { message = Self.noPlanCopy }
        } catch { if report || waited && outcome == nil { message = Self.chargedCopy } }
        onDelivered?()
        return true
    }

    /// The server answered for the purchase that waited for approval: it waits no longer, whichever plan the account has now.
    private func approved(_ tx: StoreKit.Transaction?) {
        if outcome == .pending, let tx, tx.productID == asked, tx.expirationDate.map({ $0 > Date() }) ?? true { outcome = nil }
    }

    /// Asked a second time when the first answer fails: the server took the purchase just now.
    private func planAfterPurchase() async throws -> HeldPlan? {
        do { return try await backend.heldPlan() } catch {
            try? await Task.sleep(for: .seconds(1))
            return try await backend.heldPlan()
        }
    }

    /// Apple keeps charging for it: not ended, refunded or replaced, and not cancelled in the App Store yet.
    private static func renews(_ tx: StoreKit.Transaction?) async -> Bool {
        guard let tx else { return true }
        guard tx.revocationDate == nil, !tx.isUpgraded, tx.expirationDate.map({ $0 > Date() }) ?? true else { return false }
        guard let now = await tx.subscriptionStatus else { return true }
        guard now.state != .expired, now.state != .revoked else { return false }
        return (try? now.renewalInfo.payloadValue.willAutoRenew) ?? true
    }

    // MARK: restore

    /// "Restore Purchases": asks the App Store to sync, then sends every current entitlement again.
    public func restore() async { await restore(sync: { try await AppStore.sync() }) }

    func restore(sync: @escaping () async throws -> Void) async {
        // What was paid stays said when this ends early.
        let paid = undelivered || chargedTwice ? message : nil
        restoring = true; message = nil; ownerMasked = nil
        if outcome != .pending { outcome = nil }   // the approval still waits
        defer { restoring = false }
        // A plan bought elsewhere has nothing to restore here: this app's StoreKit does not see it. A purchase made next to
        // it goes to the server, which says what to do with it.
        if let plan = try? await backend.heldPlan(), !plan.boughtInApp { held = plan; message = paid; await deliverUnfinished(); return }
        do { try await sync() }
        catch StoreKitError.userCancelled { message = paid; return }
        catch { message = paid ?? String(localized: "Couldn't reach the App Store. Check your connection and try again."); return }
        let mine = (try? await backend.accountToken()).flatMap { UUID(uuidString: $0) }
        if let mine { waitsFor = mine }
        let ids = Set(productIDs())
        var sent = 0, others = 0
        for await result in StoreKit.Transaction.currentEntitlements {
            if case .verified(let tx) = result, !ids.isEmpty, !ids.contains(tx.productID) { continue }
            // Another account's purchase: the server names the buyer (masked) for the owner state, or takes it.
            if case .verified(let tx) = result, let owner = tx.appAccountToken, let mine, owner != mine {
                do { if case .other(let who) = try await claim(result, mine: mine) { others += 1; ownerMasked = who; continue } }
                catch { message = Self.copy(for: error); continue }
            }
            if await handle(result) { sent += 1 }
        }
        if sent == 0, others > 0 { outcome = .otherAccount; message = nil; return }
        // Bought in this app with another Apple Account: say so instead of offering the plans again.
        if sent == 0, let plan = try? await heldPlan() { held = plan; return }
        if sent == 0, message == nil, outcome == nil { message = String(localized: "No earlier purchase was found for this Apple account.") }
    }
}
