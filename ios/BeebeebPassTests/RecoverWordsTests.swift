import XCTest
@testable import Beebeeb_Pass

/// Forgot password with the 12 words: core's answers reach the screen as the code that says whether the password changed.
/// The flow itself is tested in the crate (`tests/recover.rs`).
final class RecoverWordsTests: XCTestCase {
    private func code(_ raw: String) -> String { PassAuthBackend.kitError(PassFfiError.Failed(message: raw)).code }

    func testWrongWordsAreCalledWrongWords() {
        XCTAssertEqual(code("auth: phrase_not_accepted"), "wrong_words")
        XCTAssertEqual(code("auth: invalid_phrase"), "wrong_words")
        XCTAssertEqual(code("wrong_words:3"), "wrong_words:3")
    }

    func testARefusedPasswordSaysWhy() {
        XCTAssertEqual(code("auth: password_breached"), "password_breached")
        XCTAssertEqual(code("auth: password_too_short"), "weak_password")
        XCTAssertEqual(code("auth: breach_check_blocked"), "breach_check_failed")
        XCTAssertEqual(code("network: no connection"), "network")
        XCTAssertEqual(code("rate_limited"), "rate_limited")
    }

    func testAChangedPasswordIsNeverAPlainFailure() {
        XCTAssertEqual(code("second_factor_required"), "second_factor_required")
        XCTAssertEqual(code("password_changed"), "password_changed")
        XCTAssertEqual(code("recovery_unsure"), "recovery_unsure")
    }
}
