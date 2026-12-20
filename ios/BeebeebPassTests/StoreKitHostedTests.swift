import Foundation
import StoreKit
import StoreKitTest
import XCTest
@testable import BeebeebAccountKit
@testable import Beebeeb_Pass

/// shared-account-plans 26: what the XCUITest of task 23 could not prove, because the .storekit configuration does not reach
/// the app that XCUIApplication launches. These tests run inside the app (hosted), in the same process as StoreKit, with an
/// SKTestSession on ios/BeebeebPass/BeebeebPass.storekit, against the local stack scripts/realcheck-ios.sh starts (the plan
/// gate on, Xcode-signed transactions accepted). The accounts are made through core, as the app's sign-up does; nothing is
/// mocked: StoreClient, PassPlanBackend, the uniffi session and the server are the shipped ones.
///   test1  18.2  six products load with prices; buy basic yearly -> Plan active; a second StoreClient restores -> active
///   test2  18.5  a purchase made by account B, looked at while signed in as account C on the same Apple ID -> the owner
///                state with the buyer's masked email (m•••@beebeeb.io), never the full address
///   test3  18.1  catalog fetched once, the stack stopped (sidecar), the plans model reloads and a new one opens: last values kept
/// The tests run in name order and test3 stops the stack, so it stays last. Notes go to the xcresult as "hosted-<test>.txt".
@MainActor
final class StoreKitHostedTests: XCTestCase {
    private static let sixIDs = ["starter", "basic", "pro"].flatMap { p in ["monthly", "yearly"].map { "io.beebeeb.pass.\(p).\($0)" } }
    private static let basicYearly = "io.beebeeb.pass.basic.yearly"
    private static let stamp = Int(Date().timeIntervalSince1970)
    private static var ks: SKTestSession?
    private var notes: [String] = []

    private func note(_ s: String) { notes.append(s); NSLog("HOSTED %@", s) }


    /// A plain BeebeebPassTests run has no stack: only realcheck-ios.sh sets BBT_API_LOG (as TEST_RUNNER_BBT_API_LOG).
    override func setUpWithError() throws {
        try XCTSkipUnless(env("API_LOG") != nil, "needs the local stack that scripts/realcheck-ios.sh starts (BBT_API_LOG unset)")
    }

    override func tearDown() async throws {
        let a = XCTAttachment(string: notes.joined(separator: "\n") + "\n")
        a.name = "hosted-\(name.split(separator: " ").last.map { String($0).replacingOccurrences(of: "]", with: "") } ?? "test")"
        a.lifetime = .keepAlways
        add(a)
    }

    // MARK: environment

    private func env(_ k: String) -> String? { ProcessInfo.processInfo.environment["BBT_" + k] }
    private var apiBase: String { env("API_BASE") ?? AppModel.apiBase }

    /// A fresh StoreKit test session: no transactions, no dialogs. One Apple ID for every account of the test.
    private func storeKit() async throws -> SKTestSession {
        if let old = Self.ks {   // a new session per test: the old one's subscription state survives clearTransactions
            let all = (try? old.allTransactions()) ?? []
            note("clearing \(all.count) test transaction(s) of the previous test")
            for t in all { try? old.deleteTransaction(identifier: t.identifier) }
            old.clearTransactions()
            Self.ks = nil
            try await Task.sleep(nanoseconds: 1_000_000_000)
            let s = try newSession()
            s.clearTransactions()
            // The previous test's subscription is still listed for a moment: a purchase made now would end in "already subscribed".
            for _ in 0..<40 {
                var held = 0
                for await _ in StoreKit.Transaction.currentEntitlements { held += 1 }
                if held == 0 { return s }
                try await Task.sleep(nanoseconds: 500_000_000)
            }
            XCTFail("the Apple ID still holds a subscription 20 s after clearTransactions")
            return s
        }
        let s = try newSession()
        s.clearTransactions()
        return s
    }

    private func newSession() throws -> SKTestSession {
        guard let url = Bundle(for: Self.self).url(forResource: "BeebeebPass", withExtension: "storekit") else {
            throw XCTSkip("BLOCKER: BeebeebPass.storekit is not in the test bundle")
        }
        let s = try SKTestSession(contentsOf: url)
        s.resetToDefaultState(); s.disableDialogs = true; s.askToBuyEnabled = false
        Self.ks = s
        return s
    }

    /// For a failure: what StoreKit holds for this Apple ID.
    private func dumpEntitlements() async {
        for await r in StoreKit.Transaction.all {
            if case .verified(let tx) = r { note("  transaction \(tx.id) \(tx.productID) original \(tx.originalID) token \(tx.appAccountToken?.uuidString ?? "nil") revoked \(tx.revocationDate != nil)") }
        }
        for await r in StoreKit.Transaction.currentEntitlements {
            if case .verified(let tx) = r { note("  entitlement \(tx.id) \(tx.productID) token \(tx.appAccountToken?.uuidString ?? "nil")") }
        }
    }

    private func mailCodes() -> [String] {
        guard let path = env("API_LOG") else { return [] }
        let text = (try? String(contentsOfFile: path, encoding: .utf8)) ?? ""
        return text.components(separatedBy: "\n").compactMap { line in
            let plain = line.replacingOccurrences(of: "\u{1B}\\[[0-9;]*m", with: "", options: .regularExpression).trimmingCharacters(in: .whitespaces)
            return plain.range(of: "^[0-9]{8}$", options: .regularExpression) != nil ? plain : nil
        }
    }

    private func nextCode(after n: Int) async throws -> String {
        let end = Date().addingTimeInterval(90)
        while Date() < end {
            let c = mailCodes()
            if c.count > n { return c[c.count - 1] }
            try await Task.sleep(nanoseconds: 500_000_000)
        }
        throw XCTSkip("BLOCKER: no mail code in BBT_API_LOG=\(env("API_LOG") ?? "unset") (TEST_RUNNER_BBT_API_LOG must reach the app)")
    }

    private struct Account { let email: String; let session: PassSession }

    /// An account on the local stack, made as the app's fresh sign-up makes it (a vault on the password, then the account on its
    /// key, with the email code from the API's console log). The plan gate is on, so the server may answer pass_not_enabled
    /// while the account exists and the session is signed in: that is the account we want (it has no plan).
    private func account(_ tag: String) async throws -> Account {
        let base = apiBase
        let email = "mail-sap26-\(tag)-\(Self.stamp)@beebeeb.io"
        let password = env("PASSWORD") ?? "Sap26-\(UUID().uuidString)"
        let fetch = URLSessionFetch(base: base)
        let before = mailCodes().count
        let su = try await Task.detached { try signUpStart(fetch: fetch, email: email) }.value
        let code = try await nextCode(after: before)
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("sap26-\(tag)-\(Self.stamp)", isDirectory: true)
        let storage = GroupStorage(root: dir)
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let s = try await Task.detached { () -> PassSession in
            let c = try LocalCreate.begin()
            _ = try c.words()
            try c.acknowledgeSaved()
            return try c.finish(storage: storage, fetch: fetch, password: password, nowMs: now)
        }.value
        do { try await Task.detached { try s.createAccount(email: email, password: password, emailCode: code, apiBase: base) }.value }
        catch { note("createAccount \(tag): \(error)") }
        withExtendedLifetime(su) {}
        XCTAssertTrue(s.isSignedIn(), "account \(tag) was not created")
        note("account \(tag): \(email)")
        return Account(email: email, session: s)
    }

    private func store(_ a: PassSession, cache: String) -> StoreClient {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("sap26-catalog-\(cache)-\(Self.stamp).json")
        let c = StoreClient(backend: PassPlanBackend(session: { a }), app: "pass-ios", cacheURL: url)
        c.canDeliver = { true }
        return c
    }

    private func planState(_ s: PassSession) async throws -> PlanState? {
        let json = try await Task.detached { try s.applePlanState() }.value
        return PlanState.parse(json)
    }

    /// What the Apple ID holds now; StoreKit takes a moment to list a purchase just made, so it is asked for up to 10 s.
    private func entitlementJWS() async -> [String] {
        for _ in 0..<20 {
            var out: [String] = []
            for await r in StoreKit.Transaction.currentEntitlements { out.append(r.jwsRepresentation) }
            if !out.isEmpty { return out }
            try? await Task.sleep(nanoseconds: 500_000_000)
        }
        return []
    }

    private func describe(_ o: StoreClient.Outcome?) -> String { o.map { "\($0)" } ?? "nil" }

    // MARK: 18.2

    func test1_pricesBuyActiveRestore() async throws {
        _ = try await storeKit()
        let a = try await account("a")
        let store = store(a.session, cache: "a")
        await store.load()
        let periods = store.offers.plans.flatMap(\.periods)
        note("load: \(store.load); source \(store.offers.source); default \(store.offers.defaultPlan)")
        for p in periods { note("  \(p.productID) price=\(p.price ?? "nil") \(p.currency ?? "") display=\(p.displayPrice ?? "nil") trial=\(p.trialDays.map(String.init) ?? "nil")") }
        XCTAssertEqual(store.load, .ready, "products did not load")
        XCTAssertEqual(Set(periods.map(\.productID)), Set(Self.sixIDs), "the catalog does not list the six Pass ids")
        for p in periods {
            XCTAssertTrue(!(p.displayPrice ?? "").isEmpty && !(p.price ?? "").isEmpty, "no price on \(p.productID)")
        }
        XCTAssertTrue(periods.first { $0.productID == Self.basicYearly }?.displayPrice?.contains("46.99") == true, "basic yearly is not the StoreKit configuration's 46.99")

        let basicName = store.offers.plans.first { $0.periods.contains { $0.productID == Self.basicYearly } }?.name
        await store.purchase(productID: Self.basicYearly)
        note("after buy: outcome \(describe(store.outcome)), message \(store.message ?? "nil"), delivered \(store.delivered)")
        XCTAssertEqual(store.outcome, .active(basicName), "no Plan active after the purchase (message: \(store.message ?? "nil"))")
        XCTAssertEqual(store.delivered, 1)
        let state = try await planState(a.session)
        note("server plan state: source \(String(describing: state?.source)), plan \(state?.planName ?? "nil")")
        XCTAssertEqual(state?.source, .apple)
        XCTAssertEqual(state?.planName.lowercased(), "basic")

        // Restore Purchases on a StoreClient that has never seen the purchase (a second iPhone, a reinstall).
        let again = self.store(a.session, cache: "a2")
        await again.load()
        await again.restore()
        note("after restore: outcome \(describe(again.outcome)), message \(again.message ?? "nil"), delivered \(again.delivered)")
        XCTAssertEqual(again.outcome, .active(basicName), "restore did not end in Plan active (message: \(again.message ?? "nil"))")
        XCTAssertGreaterThanOrEqual(again.delivered, 1)
        let afterRestore = try await planState(a.session)
        XCTAssertEqual(afterRestore?.source, .apple)
    }

    // MARK: 18.5

    func test2_otherAccountSeesMaskedOwner() async throws {
        _ = try await storeKit()
        let b = try await account("b"), c = try await account("c")
        let bStore = store(b.session, cache: "b")
        note("B load")
        await bStore.load()
        note("B loaded: \(bStore.load)")
        await bStore.purchase(productID: Self.basicYearly)
        note("B bought: outcome \(describe(bStore.outcome)), message \(bStore.message ?? "nil")")
        if case .active = bStore.outcome {} else { await dumpEntitlements() }
        guard case .active = bStore.outcome else { return XCTFail("account B's purchase did not go through (message: \(bStore.message ?? "nil"))") }
        let jws = await entitlementJWS()
        XCTAssertEqual(jws.count, 1, "the Apple ID should hold B's one subscription")

        // Signed in as C on the same Apple ID. Restore Purchases finds B's subscription.
        let cStore = store(c.session, cache: "c")
        await cStore.load()
        await cStore.restore()
        note("C restore: outcome \(describe(cStore.outcome)), owner \(cStore.ownerMasked ?? "nil"), message \(cStore.message ?? "nil")")
        XCTAssertEqual(cStore.outcome, .otherAccount, "restore as C did not show the other-account state")
        let masked = cStore.ownerMasked ?? ""
        XCTAssertNotNil(masked.range(of: "^m•••@beebeeb\\.io$", options: .regularExpression), "owner not shown as m•••@beebeeb.io: \(masked)")
        XCTAssertFalse(masked.contains(b.email), "the buyer's full address is shown")

        // The same transaction handed to the server as C: the refusal carries the masked owner (server integ aafec713, task 16).
        if let j = jws.first {
            do { try await PassPlanBackend(session: { c.session }).submit(jws: j); XCTFail("the server accepted B's purchase for C") }
            catch let e as AccountKitError {
                note("server refusal for C: \(e.code) owner \(e.ownerEmailMasked ?? "nil")")
                XCTAssertTrue(StoreClient.isOtherAccount(e), "not an other-account refusal: \(e.code)")
                XCTAssertEqual(e.ownerEmailMasked, "m•••@beebeeb.io")
            } catch { XCTFail("unexpected error \(error)") }
            let viaKit = store(c.session, cache: "c3")
            _ = await viaKit.deliver(jws: j, finish: {})
            note("C deliver: outcome \(describe(viaKit.outcome)), owner \(viaKit.ownerMasked ?? "nil")")
            XCTAssertEqual(viaKit.outcome, .otherAccount)
            XCTAssertEqual(viaKit.ownerMasked, "m•••@beebeeb.io")
        }
        let cState = try await planState(c.session)
        XCTAssertNotEqual(cState?.source, .apple, "C must not get B's plan")
    }

    // MARK: 18.1

    func test3_catalogKeptWhenTheStackIsStopped() async throws {
        _ = try await storeKit()
        let fetch = URLSessionFetch(base: apiBase)
        let signedOut = PassSession.signedOut(fetch: fetch)   // the catalog is public
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("sap26-catalog-offline-\(Self.stamp).json")
        let first = StoreClient(backend: PassPlanBackend(session: { signedOut }), app: "pass-ios", cacheURL: url)
        await first.load()
        let seen = first.offers
        note("online: source \(seen.source), load \(first.load), default \(seen.defaultPlan), \(seen.plans.map { "\($0.name) \($0.storageAmount) \($0.storageUnit) \($0.periods.compactMap(\.displayPrice))" })")
        XCTAssertEqual(seen.source, "server")
        XCTAssertEqual(first.load, .ready)
        XCTAssertEqual(seen.plans.count, 3)
        XCTAssertTrue(seen.plans.allSatisfy { $0.periods.allSatisfy { $0.displayPrice != nil } })

        XCTAssertEqual(sidecar("stopstack"), "ok", "the sidecar could not stop the stack")
        let reachable = (try? await PassPlanBackend(session: { signedOut }).catalog()) != nil
        note("catalog reachable after the stop: \(reachable)")
        XCTAssertFalse(reachable, "the stack is still answering")

        // The model that already shows the plans reloads with the stack gone.
        await first.load()
        note("reloaded offline: source \(first.offers.source), load \(first.load)")
        XCTAssertEqual(first.offers, seen, "the reload lost the last values")
        XCTAssertEqual(first.load, .ready)

        // A new model (the app opened again) paints the cached catalog before any fetch, and keeps it after a failed one.
        let reopened = StoreClient(backend: PassPlanBackend(session: { signedOut }), app: "pass-ios", cacheURL: url)
        func shape(_ o: Offers) -> [String] { o.plans.map { "\($0.id)|\($0.name)|\($0.storageBytes)|\($0.storageAmount) \($0.storageUnit)|\($0.periods.map(\.productID))" } + [o.defaultPlan] }
        XCTAssertEqual(shape(reopened.offers), shape(seen), "a reopened app lost the catalog")
        XCTAssertEqual(reopened.offers.source, "cache")
        await reopened.load()
        XCTAssertEqual(shape(reopened.offers), shape(seen))
        XCTAssertTrue(reopened.offers.plans.allSatisfy { $0.periods.allSatisfy { $0.displayPrice != nil } }, "the reopened model lost the prices")
        note("reopened offline: source \(reopened.offers.source), load \(reopened.load), same names, storage, default plan and prices: yes")
    }

    private func sidecar(_ cmd: String, wait: Int = 120) -> String {
        guard let dir = env("SIGNAL_DIR") else { XCTFail("no BBT_SIGNAL_DIR"); return "" }
        let req = dir + "/" + cmd, ack = req + ".ack"
        try? FileManager.default.removeItem(atPath: ack)
        try? "1".write(toFile: req, atomically: true, encoding: .utf8)
        for _ in 0..<(wait * 2) where !FileManager.default.fileExists(atPath: ack) { Thread.sleep(forTimeInterval: 0.5) }
        XCTAssertTrue(FileManager.default.fileExists(atPath: ack), "sidecar did not answer \(cmd)")
        return (try? String(contentsOfFile: req + ".out", encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    }
}
