import XCTest
@testable import Beebeeb_Pass

final class CredentialFieldsTests: XCTestCase {
    private func item(_ type: String, _ fields: [(String, String, String)], urls: [String] = []) -> PassItem {
        let fs = fields.enumerated().map { ["id": "f\($0.offset)", "name": $0.element.0, "kind": $0.element.1, "value": $0.element.2] }
        let o: [String: Any] = ["type": type, "title": "T", "fields": fs, "urls": urls, "created": 0, "updated": 0]
        return try! JSONDecoder().decode(PassItem.self, from: try! JSONSerialization.data(withJSONObject: o))
    }

    func testLowercaseIosFields() {
        let i = item("login", [("username", "text", "anna"), ("password", "hidden", "pw")])
        XCTAssertEqual(i.username, "anna"); XCTAssertEqual(i.password, "pw")
    }
    func testImportedUsernamePassword() {
        let i = item("login", [("Username", "text", "anna"), ("Password", "hidden", "pw")])
        XCTAssertEqual(i.username, "anna"); XCTAssertEqual(i.password, "pw")
        XCTAssertEqual(i.field("USERNAME"), "anna")
    }
    func testEmailOnly() {
        let i = item("login", [("Email", "email", "a@example.com"), ("Password", "hidden", "pw")])
        XCTAssertEqual(i.username, "a@example.com"); XCTAssertEqual(i.identityLabel, "a@example.com")
    }
    func testCardNumberIsNotPassword() {
        let i = item("card", [("Number", "hidden", "4111"), ("Holder", "text", "A")])
        XCTAssertNil(i.password)
        XCTAssertNil(CredentialFields.passwordIndex(names: ["Number"], kinds: ["hidden"], type: "card"))
        XCTAssertEqual(CredentialFields.passwordIndex(names: ["Number"], kinds: ["hidden"], type: "login"), 0)
    }
    func testTwoHiddenFieldsPassWins() {
        let i = item("login", [("PIN", "hidden", "1"), ("Password", "hidden", "pw")])
        XCTAssertEqual(i.password, "pw")
    }
    func testIdentityLabel() {
        XCTAssertEqual(item("login", [("Password", "hidden", "pw")]).identityLabel, "T")
        XCTAssertEqual(item("login", [("username", "text", "")]).identityLabel, "T")
        XCTAssertEqual(item("login", [("username", "text", "anna")]).identityLabel, "anna")
    }
    func testIsLoginBearing() {
        XCTAssertTrue(item("login", []).isLoginBearing)
        XCTAssertTrue(item("passkey", []).isLoginBearing)
        XCTAssertTrue(item("server", [("Password", "hidden", "pw")], urls: ["https://h.example.com"]).isLoginBearing)
        XCTAssertFalse(item("server", [("Password", "hidden", "pw")]).isLoginBearing)
        XCTAssertFalse(item("note", [], urls: ["https://h.example.com"]).isLoginBearing)
    }
}
