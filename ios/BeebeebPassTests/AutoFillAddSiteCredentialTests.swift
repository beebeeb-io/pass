import XCTest
import AuthenticationServices
@testable import Beebeeb_Pass

/// 115: the credential an "Add <host> to this login" pick returns carries the user name and the password.
final class AutoFillAddSiteCredentialTests: XCTestCase {
    func testCredentialKeepsUserAndPassword() {
        let c = AutoFillModel.credential(user: "alice@example.com", password: "pw-1")
        XCTAssertEqual(c.user, "alice@example.com")
        XCTAssertEqual(c.password, "pw-1")
    }
    func testLoginReadKeepsUserForAddSite() {
        guard case .found(let u, let p, _) = AutoFillModel.loginRead(user: "alice", password: "pw", totp: nil) else { return XCTFail() }
        XCTAssertEqual(u, "alice"); XCTAssertEqual(p, "pw")
    }
}
