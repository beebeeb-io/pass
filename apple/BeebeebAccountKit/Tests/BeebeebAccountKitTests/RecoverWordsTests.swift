import XCTest
@testable import BeebeebAccountKit

final class RecoverWordsTests: XCTestCase {
    /// A failed "Set new password" is never a dead end.
    func testEveryStepHasAWayOut() {
        XCTAssertEqual(RecoverWordsView.before(.password), .words)
        XCTAssertEqual(RecoverWordsView.before(.code), .changed, "the password is changed by then")
        XCTAssertEqual(RecoverWordsView.before(.words), .options)
        XCTAssertEqual(RecoverWordsView.before(.lost), .options)
    }

    func testEveryPasswordFailureHasItsOwnMessage() {
        func trouble(_ code: String) -> PasswordTrouble { PasswordTrouble(AccountKitError(code: code)) }
        XCTAssertEqual(trouble("network"), .offline)
        XCTAssertEqual(trouble("password_breached"), .breached)
        XCTAssertEqual(trouble("weak_password"), .short)
        XCTAssertEqual(trouble("breach_check_failed"), .unchecked)
        XCTAssertEqual(trouble("rate_limited"), .rateLimited)
        XCTAssertEqual(trouble("recovery_unsure"), .unsure)
        XCTAssertEqual(trouble("failed"), .other)
    }
}
