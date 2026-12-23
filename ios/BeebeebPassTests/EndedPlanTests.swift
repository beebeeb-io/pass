import XCTest
@testable import Beebeeb_Pass

/// An account whose plan ended keeps its passwords: they open (read only) from the plan screen without paying, and no screen
/// says they live on this iPhone only.
@MainActor
final class EndedPlanTests: XCTestCase {
    /// The server's answers for an ended plan: reads work, every write is 403 pass_not_enabled.
    private final class EndedPlanSession: PassSession, @unchecked Sendable {
        private var refused: PassFfiError { .Failed(message: #"http 403: {"error":"pass_not_enabled"}"#) }
        override func applePlanState() throws -> String { #"{"plan":"none","billing_source":"none"}"# }
        override func saveItem(vaultId: String, itemId: String, itemJson: String, baseRevision: UInt64) throws -> UInt64 { throw refused }
        override func sendRevoke(id: String) throws { throw refused }
        override func sendList() throws -> String { "[]" }
    }

    private func app(_ stage: Stage) -> AppModel {
        let a = AppModel()
        // A real, signed-out core session under the answers above: any other call fails as it does without a sign-in.
        a.session = EndedPlanSession(unsafeFromHandle: PassSession.signedOut(fetch: URLSessionFetch(base: "http://localhost:1")).uniffiCloneHandle())
        a.vaults = [VaultInfo(id: "v", name: "Personal", icon: nil)]
        a.stage = stage
        return a
    }

    // MARK: the plan screen after a sign-in

    func testOpenMyPasswordsLeadsFromThePlanScreenToTheKeys() async {
        let a = app(.signedOut)
        await a.enterRecovery()
        XCTAssertTrue(a.planGate, "an ended plan shows the plan screen first")
        PlanGateView.openPasswords(a)
        XCTAssertFalse(a.planGate, "the person is still held at the plan screen")
        XCTAssertEqual(a.stage, .recovery, "the key restore is next, still signed in")
    }

    /// Offered to an account that has vaults, and when the server can't be asked; not to a new account with nothing to open.
    func testOpenMyPasswordsIsOfferedToAnAccountWithVaults() {
        XCTAssertTrue(PlanGateView.offersPasswords(HttpReply(status: 200, body: #"{"vaults":[{"id":"v"}]}"#)))
        XCTAssertFalse(PlanGateView.offersPasswords(HttpReply(status: 200, body: #"{"vaults":[]}"#)))
        XCTAssertTrue(PlanGateView.offersPasswords(HttpReply(status: 503, body: "")))
        XCTAssertTrue(PlanGateView.offersPasswords(nil))
    }

    // MARK: Send links

    func testNewSendLinkSaysThePlanEndedAndShowsThePlans() async {
        let a = app(.unlocked)
        let r = await SendModel().create(app: a, title: "Text", text: "hello", expiry: .day, opens: 1, password: nil)
        guard case .failure(let f) = r else { return XCTFail("a refused write made a link") }
        XCTAssertEqual(f.message, AppModel.planExpiredCopy)
        XCTAssertFalse(f.message.contains("offline"))
        XCTAssertTrue(a.planRefused, "the plans sheet did not open")
    }

    func testRevokeSaysThePlanEndedAndShowsThePlans() async throws {
        let a = app(.unlocked), m = SendModel()
        let row = try JSONDecoder().decode(SendRow.self, from: Data(#"{"id":"s","expires_at":"2099-01-01T00:00:00Z","max_views":1,"views":0,"has_password":false,"status":"active"}"#.utf8))
        let ok = await m.revoke(row, app: a)
        XCTAssertFalse(ok)
        XCTAssertEqual(m.error, AppModel.planExpiredCopy)
        XCTAssertTrue(a.planRefused, "the plans sheet did not open")
    }
}
