import XCTest
@testable import BeebeebAccountKit

final class FakePlanBackend: PlanBackend, @unchecked Sendable {
    var catalogResult: Result<String, Error> = .success("{\"server\":true}")
    var submitResult: Result<Void, Error> = .success(())
    var plan: HeldPlan?
    var events: [String] = []
    func catalog() async throws -> String { try catalogResult.get() }
    func defaultCatalog() -> String { "{\"default\":true}" }
    func merge(catalogJSON: String, source: String, app: String, products: [StoreProductInfo]) throws -> Offers {
        Offers(source: source, defaultPlan: catalogJSON, plans: [])
    }
    func accountToken() async throws -> String { UUID().uuidString }
    func heldPlan() async throws -> HeldPlan? { plan }
    func submit(jws: String) async throws {
        events.append("submit-start")
        try await Task.sleep(nanoseconds: 50_000_000)
        events.append("submit-end")
        try submitResult.get()
    }
}

@MainActor
final class StoreClientTests: XCTestCase {
    private func tmp() -> URL { FileManager.default.temporaryDirectory.appendingPathComponent("sc-\(UUID().uuidString).json") }
    private func client(_ b: FakePlanBackend, _ url: URL) -> StoreClient {
        let c = StoreClient(backend: b, app: "pass-ios", cacheURL: url)
        c.productLoader = { _ in ([], []) }
        return c
    }

    func testStartsFromDefaultWhenNoCache() {
        let c = client(FakePlanBackend(), tmp())
        XCTAssertEqual(c.offers.source, "default")
    }

    func testServerAnswerWritesCacheAndNextInitReadsIt() async throws {
        let url = tmp(); defer { try? FileManager.default.removeItem(at: url) }
        let b = FakePlanBackend()
        let c = client(b, url)
        await c.load()
        XCTAssertEqual(c.offers.source, "server")
        XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), "{\"server\":true}")
        XCTAssertEqual(client(b, url).offers.source, "cache")
        XCTAssertEqual(c.load, .failed) // no StoreKit products
    }

    func testServerFailureKeepsDefaultAndWritesNoCache() async {
        let url = tmp()
        let b = FakePlanBackend(); b.catalogResult = .failure(AccountKitError(code: "network"))
        let c = client(b, url)
        await c.load()
        XCTAssertEqual(c.offers.source, "default")
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
    }

    func testJWSIsNeverFinishedBeforeSubmitReturns() async {
        let b = FakePlanBackend()
        let c = client(b, tmp())
        let ok = await c.deliver(jws: "jws") { b.events.append("finish") }
        XCTAssertTrue(ok)
        XCTAssertEqual(b.events, ["submit-start", "submit-end", "finish"])
        XCTAssertEqual(c.delivered, 0) // taken, but it gave no plan
        XCTAssertEqual(c.message, StoreClient.noPlanCopy)
    }

    func testDeliveredCountsAnActivePlan() async {
        let b = FakePlanBackend(); b.plan = HeldPlan(planID: "basic", name: "Basic", note: "", manageURL: nil, boughtInApp: true)
        let c = client(b, tmp())
        _ = await c.deliver(jws: "jws") {}
        XCTAssertEqual(c.delivered, 1)
        XCTAssertEqual(c.outcome, .active("Basic"))
    }

    func testPaidTwiceIsSaidOnTheQuietRoute() async {
        let b = FakePlanBackend(); b.submitResult = .failure(AccountKitError(code: "managed_on_web"))
        let c = client(b, tmp())
        let ok = await c.deliver(jws: "jws", report: false) { b.events.append("finish") }
        XCTAssertFalse(ok)
        XCTAssertFalse(b.events.contains("finish"))
        XCTAssertTrue(c.chargedTwice)
    }

    func testFailedSubmitNeverFinishes() async {
        let b = FakePlanBackend(); b.submitResult = .failure(AccountKitError(code: "boom"))
        let c = client(b, tmp())
        let ok = await c.deliver(jws: "jws") { b.events.append("finish") }
        XCTAssertFalse(ok)
        XCTAssertFalse(b.events.contains("finish"))
        XCTAssertEqual(c.message, StoreClient.chargedCopy)
    }

    func testMaskedOwnerFromError() async {
        let b = FakePlanBackend(); b.submitResult = .failure(AccountKitError(code: "apple_transaction_owned", ownerEmailMasked: "m•••@beebeeb.io"))
        let c = client(b, tmp())
        _ = await c.deliver(jws: "jws") { b.events.append("finish") }
        XCTAssertEqual(c.outcome, .otherAccount)
        XCTAssertEqual(c.ownerMasked, "m•••@beebeeb.io")
        c.clearOutcome(); XCTAssertNil(c.ownerMasked)
    }

    func testOtherAccountOutcome() async {
        let b = FakePlanBackend(); b.submitResult = .failure(AccountKitError(code: "apple_account_mismatch"))
        let c = client(b, tmp())
        _ = await c.deliver(jws: "jws") { b.events.append("finish") }
        XCTAssertEqual(c.outcome, .otherAccount)
    }
}
