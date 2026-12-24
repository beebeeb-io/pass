import XCTest
@testable import Beebeeb_Pass

@MainActor
final class RefusedWritePaywallTests: XCTestCase {
    func testRefusalOnSignedInAccountRaisesPaywallWithoutOfflineCopy() {
        let app = AppModel()
        app.stage = .unlocked
        app.localUnlocked = false
        app.error = AppModel.message(PassFfiError.Failed(message: "http 403: pass_not_enabled"))
        XCTAssertTrue(app.planRefused)
        XCTAssertEqual(app.error, AppModel.planExpiredCopy)
        XCTAssertFalse(AppModel.planExpiredCopy.contains("offline"))
    }

    /// With a sheet open (the editor) the paywall goes on top of that sheet: the root's cover would close it.
    func testRefusalFromASheetPutsThePaywallOnThatSheet() {
        let app = AppModel(), sheet = UUID()
        app.stage = .unlocked
        app.localUnlocked = false
        app.paywallSheets = [sheet]
        app.error = AppModel.message(PassFfiError.Failed(message: "http 403: pass_not_enabled"))
        XCTAssertFalse(app.planRefused)
        XCTAssertEqual(app.paywallSheet, sheet)
        XCTAssertEqual(app.error, AppModel.planExpiredCopy)
    }

    /// The text itself is a refusal too: setting it ends (it once set itself again without end) and the paywall is up.
    func testThePlanTextSetDirectlyRaisesThePaywallOnce() {
        let app = AppModel()
        app.stage = .unlocked
        app.localUnlocked = false
        app.error = AppModel.planExpiredCopy
        XCTAssertTrue(app.planRefused)
        XCTAssertEqual(app.error, AppModel.planExpiredCopy)
    }

    func testOfflineVaultAndOtherStagesNeverGetThePaywall() {
        XCTAssertFalse(AppModel.refusesPlan(AppModel.syncNeedsPlanCopy, stage: .unlocked, local: true))
        XCTAssertFalse(AppModel.refusesPlan(AppModel.syncNeedsPlanCopy, stage: .signedOut, local: false))
        XCTAssertFalse(AppModel.refusesPlan("other", stage: .unlocked, local: false))
    }
}
