import XCTest
@testable import Beebeeb_Pass

@MainActor
final class ContinueModelTests: XCTestCase {
    private let acct = DriveAccount(token: "drive-token", apiBase: URL(string: "https://api.beebeeb.io/api")!, userId: "u1")

    private func seam(key: DriveKeyResult = .key([1, 2, 3]), result: Result<ContinueResult, Error> = .success(.signedIn),
                      email: String = "noor@beebeeb.io", calls: CallLog = CallLog()) -> ContinueSeam {
        ContinueSeam(
            detect: { _ in self.acct },
            email: { _ in email },
            unwrap: { _ in calls.unwrapped += 1; return key },
            continueCall: { _, base, token, k, _ in calls.host = (base, token, k); return try result.get() },
            faceIDAvailable: { true },
            persist: { _, e in calls.persisted = e },
            openVault: { calls.opened = true })
    }

    func testDetectSetsCard() async {
        let m = AppModel(); m.seam = seam()
        await m.detectDrive()
        XCTAssertEqual(m.driveCard, DriveCard(email: "noor@beebeeb.io", initial: "N", faceID: true))
    }

    func testDetectWithoutDriveClearsCard() async {
        let m = AppModel(); var s = seam(); s.detect = { _ in nil }; m.seam = s
        await m.detectDrive()
        XCTAssertNil(m.driveCard)
    }

    func testFirstLaunchOpensSignInOnce() async {
        let m = AppModel(); m.seam = seam()
        await m.detectDrive()
        XCTAssertTrue(m.showSignIn)
        m.showSignIn = false   // Back to the Welcome
        await m.detectDrive()
        XCTAssertFalse(m.showSignIn)
    }

    func testContinueSignedInUnlocks() async {
        let calls = CallLog()
        let m = AppModel(); m.seam = seam(calls: calls)
        await m.detectDrive()
        await m.continueAsDrive()
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertEqual(calls.persisted, "noor@beebeeb.io")
        XCTAssertEqual(calls.host?.1, "drive-token")
        XCTAssertTrue(calls.opened)
        XCTAssertEqual(m.continueState, .idle)
        XCTAssertNil(m.driveCard)
    }

    func testPersistFailureRevokesOnceAndFails() async {
        let calls = CallLog()
        let m = AppModel(); var s = seam(calls: calls)
        s.persist = { _, _ in throw PassFfiError.Failed(message: "keychain") }
        s.revoke = { calls.revoked += 1 }
        m.seam = s
        await m.detectDrive()
        await m.continueAsDrive()
        XCTAssertEqual(calls.revoked, 1)
        XCTAssertEqual(m.continueState, .failed)
        XCTAssertNotEqual(m.stage, .unlocked)
        XCTAssertFalse(m.session.isSignedIn())
        XCTAssertFalse(m.store.hasAccount)
        XCTAssertFalse(calls.opened)
    }

    func testCancelledAndFailedKeyMapToState() async {
        let m = AppModel(); m.seam = seam(key: .cancelled)
        await m.continueAsDrive()
        XCTAssertEqual(m.continueState, .cancelled)
        XCTAssertNotEqual(m.stage, .unlocked)
        m.seam = seam(key: .failed)
        await m.continueAsDrive()
        XCTAssertEqual(m.continueState, .failed)
    }

    func testNotEnabled() async {
        let m = AppModel(); m.seam = seam(result: .success(.notEnabled))
        await m.continueAsDrive()
        XCTAssertEqual(m.continueState, .notEnabled)
        XCTAssertNotEqual(m.stage, .unlocked)
    }

    func testOfflineAndFailed() async {
        let m = AppModel(); m.seam = seam(result: .failure(FetchError.Network(message: "The Internet connection appears to be offline")))
        await m.continueAsDrive()
        XCTAssertEqual(m.continueState, .offline)
        m.seam = seam(result: .failure(PassFfiError.Failed(message: "boom")))
        await m.continueAsDrive()
        XCTAssertEqual(m.continueState, .failed)
    }

    func testHostSignedOutClearsCard() async {
        let m = AppModel(); m.seam = seam(result: .failure(PassFfiError.Failed(message: "host_signed_out")))
        await m.detectDrive()
        XCTAssertNotNil(m.driveCard)
        await m.continueAsDrive()
        XCTAssertNil(m.driveCard)
        XCTAssertNotEqual(m.stage, .unlocked)
    }

    func testCallerNotProvenAndAppSessionOffClearCardAndGoIdle() async {
        for code in ["caller_not_proven", "app_session_off"] {
            let m = AppModel(); m.seam = seam(result: .failure(PassFfiError.Failed(message: code)))
            await m.detectDrive()
            XCTAssertNotNil(m.driveCard)
            await m.continueAsDrive()
            XCTAssertNil(m.driveCard, code)
            XCTAssertEqual(m.continueState, .idle, code)
            XCTAssertNotEqual(m.stage, .unlocked)
        }
    }

    func testRateLimitedIsFailed() async {
        let m = AppModel(); m.seam = seam(result: .failure(PassFfiError.Failed(message: "rate_limited")))
        await m.detectDrive()
        await m.continueAsDrive()
        XCTAssertEqual(m.continueState, .failed)
        XCTAssertNotNil(m.driveCard)
    }

    /// Drive's token goes to the host side only; Pass's app fetch (the one `signOut` revokes with) is not used for it.
    func testHostSideNeverUsesAppFetch() async {
        let m = AppModel()
        var s = seam()
        let appFetch = m.appFetch
        s.continueCall = { _, base, token, _, _ in
            XCTAssertEqual(token, "drive-token")
            XCTAssertNotNil(URL(string: base))
            return .signedIn
        }
        m.seam = s
        await m.continueAsDrive()
        // the app fetch never saw a token, so revoke() has nothing of Drive's to send
        XCTAssertTrue(appFetch === m.appFetch)
    }
}

final class CallLog: @unchecked Sendable {
    var unwrapped = 0
    var host: (String, String, Data)?
    var persisted: String?
    var opened = false
    var revoked = 0
}
