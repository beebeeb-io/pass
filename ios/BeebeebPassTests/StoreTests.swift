import StoreKit
import StoreKitTest
import XCTest
@testable import Beebeeb_Pass

/// StoreKit 2 purchase flow against the BeebeebPass.storekit test configuration (SKTestSession): the JWS goes to the
/// server, the transaction is finished only after the server said OK, and nothing is lost when it did not.
private final class FakeServer: PlanServer, @unchecked Sendable {
    private let lock = NSLock()
    private var _submitted: [String] = []
    private var _failure: Error?
    private var _token = UUID().uuidString
    var token: String {
        get { lock.lock(); defer { lock.unlock() }; return _token }
        set { lock.lock(); _token = newValue; lock.unlock() }
    }
    var submitted: [String] { lock.lock(); defer { lock.unlock() }; return _submitted }
    var failure: Error? {
        get { lock.lock(); defer { lock.unlock() }; return _failure }
        set { lock.lock(); _failure = newValue; lock.unlock() }
    }
    func clear() { lock.lock(); _submitted = []; lock.unlock() }
    func accountToken() throws -> String { token }
    func submit(jws: String) throws {
        lock.lock(); _submitted.append(jws); let f = _failure; lock.unlock()
        if let f { throw f }
    }
}

@MainActor
final class StoreTests: XCTestCase {
    private var session: SKTestSession!
    private var server: FakeServer!
    private var model: StoreModel!

    override func setUp() async throws {
        let url = try XCTUnwrap(Bundle(for: StoreTests.self).url(forResource: "BeebeebPass", withExtension: "storekit"))
        // SKTestSession saves the configuration next to the file it was given; the test bundle is read-only
        // ("Error saving configuration file", SKInternalErrorDomain 3), so it gets a writable copy.
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("storekit-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let copy = dir.appendingPathComponent("BeebeebPass.storekit")
        try FileManager.default.copyItem(at: url, to: copy)
        session = try SKTestSession(contentsOf: copy)
        session.resetToDefaultState()
        session.clearTransactions()
        session.disableDialogs = true
        server = FakeServer()
        let s = server!
        model = StoreModel(server: { s })
        await model.loadProducts()
    }

    override func tearDown() async throws {
        for await result in Transaction.unfinished { if case .verified(let t) = result { await t.finish() } }
        session.clearTransactions()
    }

    private func unfinished() async -> Int {
        var n = 0
        for await _ in Transaction.unfinished { n += 1 }
        return n
    }

    /// The test StoreKit service shows a new purchase to Transaction.unfinished / currentEntitlements a moment later.
    private func waitFor(_ what: String, _ count: () async -> Int) async {
        for _ in 0..<50 { if await count() > 0 { return }; try? await Task.sleep(nanoseconds: 100_000_000) }
        XCTFail("StoreKit never showed the \(what)")
    }
    private func entitlements() async -> Int {
        var n = 0
        for await _ in Transaction.currentEntitlements { n += 1 }
        return n
    }

    private func starterMonthly() throws -> Product {
        try XCTUnwrap(model.products.first { $0.id == "io.beebeeb.pass.starter.monthly" })
    }

    private func payload(_ jws: String) throws -> [String: Any] {
        var b64 = String(jws.split(separator: ".")[1]).replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while b64.count % 4 != 0 { b64 += "=" }
        let data = try XCTUnwrap(Data(base64Encoded: b64))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    func testSixProductsWithTrial() {
        XCTAssertEqual(model.products.map(\.id), PassPlans.productIDs)
        XCTAssertEqual(model.load, .ready)
        for p in model.products {
            XCTAssertFalse(p.displayPrice.isEmpty)
            XCTAssertEqual(model.trialDays[p.id], 14, p.id)
        }
    }

    func testPurchaseSendsJWSAndFinishesAfterOK() async throws {
        var activated = 0
        model.onDelivered = { await MainActor.run { activated += 1 } }
        await model.purchase(try starterMonthly())
        XCTAssertEqual(server.submitted.count, 1)
        let p = try payload(server.submitted[0])
        XCTAssertEqual(p["productId"] as? String, "io.beebeeb.pass.starter.monthly")
        XCTAssertEqual((p["appAccountToken"] as? String)?.lowercased(), server.token.lowercased(), "bound to the server's account token")
        let unfinished = await unfinished()
        XCTAssertEqual(unfinished, 0, "finished after the server said OK")
        XCTAssertEqual(model.delivered, 1)
        XCTAssertEqual(activated, 1, "sync is retried after the OK")
        XCTAssertNil(model.message)
    }

    func testServerFailureLeavesTransactionUnfinished() async throws {
        server.failure = PassFfiError.Failed(message: "http 500: {}")
        await model.purchase(try starterMonthly())
        XCTAssertEqual(server.submitted.count, 1)
        await waitFor("unfinished transaction") { await self.unfinished() }
        let unfinished = await unfinished()
        XCTAssertEqual(unfinished, 1, "an unconfirmed purchase stays for the next delivery")
        XCTAssertEqual(model.delivered, 0)
        XCTAssertNotNil(model.message)
        XCTAssertFalse(model.message?.contains("500") ?? true, "no raw server text")
    }

    func testManagedOnWebShowsTheWebMessage() async throws {
        server.failure = PassFfiError.Failed(message: "http 409: {\"error\":\"managed_on_web\",\"message\":\"x\"}")
        await model.purchase(try starterMonthly())
        XCTAssertEqual(model.message, "Your plan is managed on the web. Sign in there to change it.")
        await waitFor("unfinished transaction") { await self.unfinished() }
        let unfinished = await unfinished()
        XCTAssertEqual(unfinished, 1)
    }

    func testRestoreResendsCurrentEntitlements() async throws {
        await model.purchase(try starterMonthly())
        XCTAssertEqual(server.submitted.count, 1)
        server.clear()
        await waitFor("entitlement") { await self.entitlements() }
        await model.restore(sync: {})
        XCTAssertEqual(server.submitted.count, 1, "the active entitlement is sent again")
        XCTAssertEqual(try payload(server.submitted[0])["productId"] as? String, "io.beebeeb.pass.starter.monthly")
        XCTAssertNil(model.message)
    }

    func testUnfinishedWhileSignedOutIsNotPostedThenPostedAndFinishedAfterStartAccount() async throws {
        server.failure = PassFfiError.Failed(message: "http 500: {}")
        await model.purchase(try starterMonthly())
        await waitFor("unfinished transaction") { await self.unfinished() }
        server.failure = nil
        server.clear()
        model.message = nil
        var signedIn = false
        model.canDeliver = { signedIn }
        await model.deliverUnfinished()
        XCTAssertTrue(server.submitted.isEmpty, "nothing is posted without a session")
        var left = await unfinished()
        XCTAssertEqual(left, 1, "kept unfinished")
        XCTAssertNil(model.message, "the listener path never sets a message")
        signedIn = true
        await model.deliverUnfinished()
        XCTAssertEqual(server.submitted.count, 1)
        left = await unfinished()
        XCTAssertEqual(left, 0, "finished after the server said OK")
        XCTAssertEqual(model.delivered, 1)
    }

    func testUnfinishedOfAnotherAccountIsNotPostedUntilItsOwnerSignsIn() async throws {
        server.failure = PassFfiError.Failed(message: "http 500: {}")
        await model.purchase(try starterMonthly())   // bought as account A (server.token)
        await waitFor("unfinished transaction") { await self.unfinished() }
        server.failure = nil
        server.clear()
        model.message = nil                          // the failed first hand-over set the "charged" copy
        let a = server.token
        server.token = UUID().uuidString             // account B is signed in
        await model.deliverUnfinished()
        XCTAssertTrue(server.submitted.isEmpty, "A's transaction is not posted with B's bearer")
        var left = await unfinished()
        XCTAssertEqual(left, 1)
        XCTAssertNil(model.message)
        server.token = a                             // A signs in again
        await model.deliverUnfinished()
        XCTAssertEqual(server.submitted.count, 1)
        left = await unfinished()
        XCTAssertEqual(left, 0)
    }

    func testQuietDeliveryNeverSetsMessage() async throws {
        server.failure = PassFfiError.Failed(message: "http 401: {}")
        await model.purchase(try starterMonthly())
        await waitFor("unfinished transaction") { await self.unfinished() }
        model.message = nil
        await model.deliverUnfinished()
        XCTAssertNil(model.message)
    }

    func testTransactionOwnedUsesTheMismatchCopy() {
        let owned = StoreModel.copy(for: PassFfiError.Failed(message: "http 409: {\"error\":\"apple_transaction_owned\"}"))
        let mismatch = StoreModel.copy(for: PassFfiError.Failed(message: "http 409: {\"error\":\"apple_account_mismatch\"}"))
        XCTAssertEqual(owned, mismatch)
        XCTAssertTrue(owned.contains("another Beebeeb account"))
    }

    func testFailedHandOverAfterChargeMentionsRestore() {
        let m = StoreModel.copy(for: PassFfiError.Failed(message: "http 500: {}"), charged: true)
        XCTAssertTrue(m.contains("Restore Purchases"))
        XCTAssertFalse(m.contains("Nothing"))
    }

    // MARK: pass-ios-launch 122: every purchase outcome ends visibly

    private var mine: UUID { UUID(uuidString: server.token)! }

    func testSuccessEndsInPlanActive() async throws {
        await model.purchase(try starterMonthly())
        guard case .active(let name) = model.outcome else { return XCTFail("success shows Plan active, got \(String(describing: model.outcome))") }
        XCTAssertNotNil(name, "the plan's display name")
        XCTAssertNil(model.message)
    }

    func testAskToBuyEndsInPending() async throws {
        session.askToBuyEnabled = true
        await model.purchase(try starterMonthly())
        XCTAssertEqual(model.outcome, .pending)
        XCTAssertTrue(server.submitted.isEmpty, "nothing to hand over until it is approved")
        XCTAssertNil(model.message)
    }

    func testCancelWithNoPlanStaysQuiet() async {
        await model.settle(.userCancelled, token: mine)
        XCTAssertNil(model.outcome)
        XCTAssertNil(model.message)
        XCTAssertTrue(server.submitted.isEmpty)
    }

    /// Guus 12-19: the Apple Account already pays for a plan bought under another Beebeeb account; Apple ends the new
    /// purchase with "already subscribed" (a cancel to StoreKit). The paywall says so at once, and posts nothing.
    func testCancelWhileAppleAccountPaysForAnotherAccountShowsOtherAccount() async throws {
        await model.purchase(try starterMonthly())       // account A bought it
        await waitFor("entitlement") { await self.entitlements() }
        server.clear()
        server.token = UUID().uuidString                 // account B is signed in now
        await model.settle(.userCancelled, token: mine)
        XCTAssertEqual(model.outcome, .otherAccount)
        XCTAssertNil(model.message)
        XCTAssertTrue(server.submitted.isEmpty, "A's transaction is never posted with B's sign-in")
    }

    func testCancelWhileAppleAccountPaysForThisAccountHandsItOver() async throws {
        await model.purchase(try starterMonthly())
        await waitFor("entitlement") { await self.entitlements() }
        server.clear()
        await model.settle(.userCancelled, token: mine)
        XCTAssertEqual(server.submitted.count, 1, "the plan this account already has goes to the server")
        guard case .active = model.outcome else { return XCTFail("ends in Plan active") }
    }

    func testServerSaysOtherAccountShowsTheCardNotTheChargedCopy() async throws {
        server.failure = PassFfiError.Failed(message: "http 403: {\"error\":\"apple_transaction_owned\"}")
        await model.purchase(try starterMonthly())
        XCTAssertEqual(model.outcome, .otherAccount)
        XCTAssertNil(model.message)
    }

    func testRestoreOfAnotherAccountsPlanShowsOtherAccountWithoutPosting() async throws {
        await model.purchase(try starterMonthly())
        await waitFor("entitlement") { await self.entitlements() }
        server.clear()
        server.token = UUID().uuidString
        await model.restore(sync: {})
        XCTAssertTrue(server.submitted.isEmpty)
        XCTAssertEqual(model.outcome, .otherAccount)
        XCTAssertNil(model.message, "not 'No earlier purchase was found'")
    }

    func testAFreshPurchaseForThisAccountReplacesOtherAccount() async throws {
        server.failure = PassFfiError.Failed(message: "http 403: {\"error\":\"apple_account_mismatch\"}")
        await model.purchase(try starterMonthly())
        XCTAssertEqual(model.outcome, .otherAccount)
        server.failure = nil
        let ok = await model.deliver(jws: "a.b.c", product: "io.beebeeb.pass.starter.monthly") {}
        XCTAssertTrue(ok)
        guard case .active = model.outcome else { return XCTFail("never the other-account state after this account's own purchase") }
        model.clearOutcome()
        XCTAssertNil(model.outcome)
        XCTAssertNil(model.message)
    }

    /// pass-ios-launch 127: an existing account signed in through Turn on sync, paywall answered "Not now".
    func testSignedInPendingAccountResumesWithoutAVaultEntryAndSurvivesRelaunch() {
        let d = UserDefaults(suiteName: "pil127-\(UUID().uuidString)")!
        PendingAccount.saveSignedIn("old@beebeeb.io", defaults: d)
        XCTAssertEqual(PendingAccount.email(entryEmail: nil, defaults: d), "old@beebeeb.io", "no account entry in the vault")
        XCTAssertTrue(PendingAccount.isSignIn(defaults: d))
        // A relaunch is a new process over the same UserDefaults: the state is only what was saved.
        XCTAssertEqual(PendingAccount.email(entryEmail: "x@beebeeb.io", defaults: d), "old@beebeeb.io")
        PendingAccount.save("new@beebeeb.io", defaults: d)   // the create path resets the kind
        XCTAssertFalse(PendingAccount.isSignIn(defaults: d))
        XCTAssertNil(PendingAccount.email(entryEmail: nil, defaults: d))
        PendingAccount.saveSignedIn("  ", defaults: d)
        PendingAccount.clear(defaults: d)
        XCTAssertNil(PendingAccount.email(entryEmail: nil, defaults: d))
        XCTAssertFalse(PendingAccount.isSignIn(defaults: d))
    }

    func testFinishSetupStart() {
        XCTAssertEqual(FinishSetupStart.start(signedIn: true, planActive: false), .plans)
        XCTAssertEqual(FinishSetupStart.start(signedIn: true, planActive: true), .sync)
        XCTAssertEqual(FinishSetupStart.start(signedIn: false, planActive: false), .signIn)
        XCTAssertEqual(FinishSetupStart.start(signedIn: false, planActive: true), .signIn)
    }

    func testPendingAccountShowsOnlyForTheVaultsOwnEntry() {
        let d = UserDefaults(suiteName: "pending-\(UUID().uuidString)")!
        XCTAssertNil(PendingAccount.email(entryEmail: "new@beebeeb.io", defaults: d))
        PendingAccount.save("new@beebeeb.io", defaults: d)
        XCTAssertEqual(PendingAccount.email(entryEmail: "New@beebeeb.io", defaults: d), "new@beebeeb.io")
        XCTAssertNil(PendingAccount.email(entryEmail: "other@beebeeb.io", defaults: d), "a later vault never inherits it")
        XCTAssertNil(PendingAccount.email(entryEmail: nil, defaults: d))
        PendingAccount.clear(defaults: d)
        XCTAssertNil(PendingAccount.email(entryEmail: "new@beebeeb.io", defaults: d))
    }

    func testRestoreWithNothingSaysSo() async {
        await model.restore(sync: {})
        XCTAssertTrue(server.submitted.isEmpty)
        XCTAssertNotNil(model.message)
    }
}
