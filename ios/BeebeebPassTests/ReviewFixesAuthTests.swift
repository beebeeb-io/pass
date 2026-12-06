import XCTest
@testable import Beebeeb_Pass

final class ReviewFixesAuthTests: XCTestCase {
    /// The Pass-made password is never stored: that account entry opens with the device secret (Face ID or passcode).
    func testGeneratedPasswordSealsLinked() {
        XCTAssertEqual(AppModel.sealPlan(faceOn: true, generated: true), .linked)
        XCTAssertEqual(AppModel.sealPlan(faceOn: false, generated: true), .linked)
    }

    /// A typed password keeps the offline vault's Face ID: without it the first lock leaves only the password.
    func testTypedPasswordCarriesFaceId() {
        XCTAssertEqual(AppModel.sealPlan(faceOn: true, generated: false), .passwordAndFaceId)
        XCTAssertEqual(AppModel.sealPlan(faceOn: false, generated: false), .password)
    }

    func testPassNotEnabledSaysPlanNoPriceNoLink() {
        let m = UpgradeModel.calm(code: "pass_not_enabled")
        XCTAssertEqual(m, AppModel.syncNeedsPlanCopy)
        XCTAssertTrue(m?.contains("Sync comes with a Beebeeb plan") == true)
        let low = (m ?? "").lowercased()
        XCTAssertFalse(low.contains("http") || low.contains("€") || low.contains("buy"))
        XCTAssertEqual(AppModel.message(PassFfiError.Failed(message: "http 403: pass_not_enabled")), AppModel.syncNeedsPlanCopy)
    }

    func testKeyBindingMissingAsksForPasswordSignIn() {
        let m = AppModel.message(PassFfiError.Failed(message: "key_binding_missing"))
        XCTAssertTrue(m.contains("Sign in with your password once"))
    }

    func testApproveLookupErrorsAreHonest() {
        let forbidden = ApproveModel.findError(PassFfiError.Failed(message: "http 403: forbidden"))
        XCTAssertNotEqual(forbidden, ApproveModel.noMatchCopy)
        XCTAssertTrue(forbidden.contains("password once"))
        XCTAssertEqual(ApproveModel.findError(PassFfiError.Failed(message: "http 404: not_found")), ApproveModel.noMatchCopy)
        XCTAssertFalse(ApproveModel.approveError("confirmation_failed").contains("confirmation_failed"))
    }
}
