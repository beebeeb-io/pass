import XCTest
@testable import BeebeebAccountKit

final class SignInTests: XCTestCase {
    func testOfflineDoesNotBlockSubmit() {
        XCTAssertTrue(SignInView.canSubmit(email: "a@beebeeb.io", password: "x", working: false))
    }
    func testStillBlockedWhenEmptyOrWorking() {
        XCTAssertFalse(SignInView.canSubmit(email: "", password: "x", working: false))
        XCTAssertFalse(SignInView.canSubmit(email: "a@beebeeb.io", password: "", working: false))
        XCTAssertFalse(SignInView.canSubmit(email: "a@beebeeb.io", password: "x", working: true))
    }
    func testEditClearsOfflineIssue() {
        XCTAssertNil(SignInView.issueAfterEdit(.offline))
        XCTAssertEqual(AuthIssue(AccountKitError(code: "network_offline")), .offline)
    }
}
