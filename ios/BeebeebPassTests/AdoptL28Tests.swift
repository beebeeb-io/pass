import XCTest
@testable import Beebeeb_Pass

/// pass-apple-129: the app side of L27/L28 that is testable without the crate.
final class AdoptL28Tests: XCTestCase {
    func testCancelAbortsOnlyBeforeAVerifiedRun() {
        XCTAssertTrue(UpgradeModel.shouldAbortOnCancel(touched: true, finalized: false, verified: false))
        XCTAssertFalse(UpgradeModel.shouldAbortOnCancel(touched: true, finalized: false, verified: true))
        XCTAssertFalse(UpgradeModel.shouldAbortOnCancel(touched: true, finalized: true, verified: true))
        XCTAssertFalse(UpgradeModel.shouldAbortOnCancel(touched: false, finalized: false, verified: false))
    }

    func testChoiceSurvivesUserDefaultsLoss() {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let file = dir.appendingPathComponent("choice.txt")
        let d = UserDefaults(suiteName: UUID().uuidString)!
        defer { try? FileManager.default.removeItem(at: dir) }
        UpgradeModel.saveChoice("merge:abc|newer", defaults: d, file: file)
        XCTAssertEqual(UpgradeModel.savedChoice(defaults: d, file: file), "merge:abc|newer")
        let lost = UserDefaults(suiteName: UUID().uuidString)!   // UserDefaults wiped
        XCTAssertEqual(UpgradeModel.savedChoice(defaults: lost, file: file), "merge:abc|newer")
        UpgradeModel.clearChoice(defaults: d, file: file)
        XCTAssertNil(UpgradeModel.savedChoice(defaults: d, file: file))
    }
}
