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

    func testOfflineVaultAndOtherStagesNeverGetThePaywall() {
        XCTAssertFalse(AppModel.refusesPlan(AppModel.syncNeedsPlanCopy, stage: .unlocked, local: true))
        XCTAssertFalse(AppModel.refusesPlan(AppModel.syncNeedsPlanCopy, stage: .signedOut, local: false))
        XCTAssertFalse(AppModel.refusesPlan("other", stage: .unlocked, local: false))
    }
}
