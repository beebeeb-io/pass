import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 94: a login without a password still fills from AutoFill (user name, empty password); only an item
/// with neither a user name nor a password has nothing to fill, and that is an item message, not a vault failure.
final class AutoFillPasskeyItemPickTests: XCTestCase {
    private func fills(_ r: AutoFillModel.LoginRead, _ user: String, _ password: String) -> Bool {
        if case .found(let u, let p, _) = r { return u == user && p == password }
        return false
    }

    func testPasskeyOnlyItemOnAPasswordRequestFillsTheUserNameWithAnEmptyPassword() {
        XCTAssertTrue(fills(AutoFillModel.loginRead(user: "anna", password: nil, totp: nil), "anna", ""))
        XCTAssertTrue(fills(AutoFillModel.loginRead(user: "anna", password: "", totp: nil), "anna", ""))
    }

    func testPasswordOnlyBothAndTwoFactorItemsFill() {
        XCTAssertTrue(fills(AutoFillModel.loginRead(user: nil, password: "pw", totp: nil), "", "pw"))
        XCTAssertTrue(fills(AutoFillModel.loginRead(user: "anna", password: "pw", totp: nil), "anna", "pw"))
        XCTAssertTrue(fills(AutoFillModel.loginRead(user: "anna", password: nil, totp: "GEZDGNBVGY3TQOJQ"), "anna", ""))
    }

    func testItemWithNeitherUserNameNorPasswordHasNothingToFill() {
        if case .noPassword = AutoFillModel.loginRead(user: nil, password: nil, totp: "GEZDGNBVGY3TQOJQ") {} else { XCTFail("expected noPassword") }
        if case .noPassword = AutoFillModel.loginRead(user: "", password: "", totp: nil) {} else { XCTFail("expected noPassword") }
    }
}
