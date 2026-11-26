import XCTest
@testable import Beebeeb_Pass

/// pass-apple-127: the account/local hand-off happens the moment the crate switches, not at the end of the flow.
@MainActor
final class HandoffTests: XCTestCase {
    private let store = KeyStore()

    override func setUp() { store.wipe(); PasskeyIdentities.isEnabled = { false } }
    override func tearDown() { store.wipe() }

    private func accountApp() -> AppModel {
        store.save(sealed: Data([1]), session: Data([2]), email: "a@beebeeb.io")
        return AppModel()
    }

    /// Go offline: `downgradeRun` returned. A kill from here on must find a local vault, never the account lock.
    func testGoOfflineHandsOffAtOnce() async {
        let app = accountApp()
        XCTAssertEqual(app.stage, .locked)
        XCTAssertFalse(app.localUnlocked)
        await app.handOffToLocal()
        XCTAssertTrue(app.localUnlocked, "the new local vault is the open session")
        XCTAssertNil(store.sealed, "account blobs gone: a relaunch must not show the account lock")
        XCTAssertNil(store.sealedSession)
        XCTAssertEqual(app.email, "")
        XCTAssertFalse(app.faceIdEnabled)
        XCTAssertEqual(app.stage, .locked, "the full-screen flow stays up; the stage does not change")
    }

    /// Auto-lock after the hand-off goes to the local lock (PI-O04), not the account lock.
    func testLockAfterGoOfflineIsLocal() async {
        let app = accountApp()
        await app.handOffToLocal()
        app.lock()
        XCTAssertEqual(app.stage, .localLocked)
        XCTAssertFalse(app.localUnlocked)
    }

    /// Turn on sync: `upgradeFinalize` succeeded (the offline vault file is wiped). A lock from here goes to the account lock.
    func testTurnOnSyncClearsLocalAtOnce() async {
        let app = accountApp()
        await app.handOffToLocal()          // an open offline vault
        XCTAssertTrue(app.localUnlocked)
        app.handOffToAccount()
        XCTAssertFalse(app.localUnlocked, "the offline vault file is gone; PI-O04 must never show")
        store.save(sealed: Data([1]), session: Data([2]), email: "a@beebeeb.io")
        app.lock()
        XCTAssertEqual(app.stage, .locked, "the account lock")
    }

    /// A second hand-off (retry) changes nothing.
    func testHandOffIsIdempotent() async {
        let app = accountApp()
        await app.handOffToLocal()
        await app.handOffToLocal()
        XCTAssertTrue(app.localUnlocked)
        app.handOffToAccount(); app.handOffToAccount()
        XCTAssertFalse(app.localUnlocked)
    }
}
