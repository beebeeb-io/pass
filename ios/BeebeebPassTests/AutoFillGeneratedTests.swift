import XCTest
@testable import Beebeeb_Pass

/// A generated password is saved as a new login (page website, no user name) before it is filled. Made-up data only.
final class AutoFillGeneratedTests: XCTestCase {
    func testNewLoginFromGeneratedPassword() {
        let req = AutoFillModel.generatedRequest("made-up-Gen#rated1")
        let item = AutoFillModel.newLoginItem(req: req, page: SitePage(host: "accounts.example.com", path: "/signup"), now: 1)
        XCTAssertEqual(item["type"] as? String, "login")
        XCTAssertEqual(item["title"] as? String, "example.com")
        XCTAssertEqual((item["urls"] as? [String])?.count, 1)
        XCTAssertTrue((item["urls"] as? [String])?.first?.contains("accounts.example.com") == true)
        let fields = item["fields"] as? [[String: Any]] ?? []
        XCTAssertEqual(fields.first { $0["name"] as? String == "password" }?["value"] as? String, "made-up-Gen#rated1")
        XCTAssertEqual(fields.first { $0["name"] as? String == "username" }?["value"] as? String, "")
    }

    func testSubmitAfterGeneratedSaveIsNotADuplicate() {
        let saved = AFItem(id: "1", title: "example.com", user: "", password: "made-up-Gen#rated1", urls: ["example.com"])
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [saved], user: "alice", password: "made-up-Gen#rated1"), .fillUser(saved))
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [saved], user: "", password: "made-up-Gen#rated1"), .done)
        let named = AFItem(id: "2", title: "example.com", user: "alice", password: "made-up-Gen#rated1", urls: ["example.com"])
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [saved, named], user: "alice", password: "made-up-Gen#rated1"), .done)
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [saved], user: "alice", password: "other"), .new)
    }
}
