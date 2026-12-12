import XCTest
@testable import Beebeeb_Pass

/// pass-ios-autofill-faceid-04: a sheet dismissed while the unlock loads must not leave the session open, and a second
/// Face ID read must not start while one runs.
final class UnlockGuardTests: XCTestCase {
    private final class FakeSession: Lockable {
        var locks = 0
        func lock() { locks += 1 }
    }

    func testDismissDuringLoadLocksTheSessionInsteadOfAssigning() {
        var g = UnlockGuard()
        let since = g.begin()
        g.drop()   // dropUnlocked() runs while the unlock is still loading
        let s = FakeSession()
        XCTAssertFalse(g.keep(s, since: since))
        XCTAssertEqual(s.locks, 1)
    }

    func testUnlockWithoutDismissKeepsTheSession() {
        var g = UnlockGuard()
        let since = g.begin()
        let s = FakeSession()
        XCTAssertTrue(g.keep(s, since: since))
        XCTAssertEqual(s.locks, 0)
    }

    func testDropBeforeTheNextUnlockDoesNotLockIt() {
        var g = UnlockGuard()
        g.drop()
        let since = g.begin()   // a new unlock after the dismissal is a fresh one
        let s = FakeSession()
        XCTAssertTrue(g.keep(s, since: since))
        XCTAssertEqual(s.locks, 0)
    }

    func testSecondFaceIdReadWhileOneRunsIsRefused() {
        var g = UnlockGuard()
        XCTAssertTrue(g.enter())
        XCTAssertFalse(g.enter())
        g.leave()
        XCTAssertTrue(g.enter())   // after the first ended, the button is a retry again
    }
}
