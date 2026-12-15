import XCTest
import UIKit
@testable import Beebeeb_Pass

/// pass-ios-launch 92: the field list shows live codes and copies; an item row carries its site; a non-matching login
/// fills at once and the website is only added when asked.
@MainActor
final class AutoFillOtherItemTests: XCTestCase {
    private let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"

    func testCodeRowIsTheLiveSixDigitCodeWithSecondsLeft() throws {
        let now = Date(timeIntervalSince1970: 1_700_000_020)   // 10 s into a 30 s window
        let c = try XCTUnwrap(AutoFillModel.liveCode(secret: secret, now: now))
        XCTAssertEqual(c.code.count, 6)
        XCTAssertTrue(c.code.allSatisfy(\.isNumber))
        XCTAssertEqual(Int(c.period), 30)
        XCTAssertEqual(Int(c.remaining), 20)
        let later = try XCTUnwrap(AutoFillModel.liveCode(secret: secret, now: now.addingTimeInterval(25)))
        XCTAssertNotEqual(later.code, c.code)   // the row ticks over to the next code
        XCTAssertNil(AutoFillModel.liveCode(secret: "", now: now))
    }

    func testCopyingACodeAndAFieldIsLocalOnlyAndExpires() throws {
        let board = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: board.name) }
        let now = Date()   // the pasteboard drops an item whose expiry is already past
        AutoFillModel.copyText("anna@example.com", now: now, board: board)
        XCTAssertEqual(board.string, "anna@example.com")
        AutoFillModel.copyCode(secret: secret, now: now, board: board)
        let code = try XCTUnwrap(AutoFillModel.liveCode(secret: secret, now: now)).code
        XCTAssertEqual(board.string, code)
        AutoFillModel.copyText("", now: now, board: board)
        XCTAssertEqual(board.string, code)   // an empty field copies nothing
        let o = AutoFillModel.codeOptions(now: now)
        XCTAssertEqual(o[.localOnly] as? Bool, true)
        XCTAssertEqual(o[.expirationDate] as? Date, now.addingTimeInterval(60))
    }

    func testItemRowShowsTheSiteWithoutSchemeOrWww() {
        XCTAssertEqual(AutoFillModel.siteLine(["https://www.example.com/login/"]), "example.com/login")
        XCTAssertEqual(AutoFillModel.siteLine(["example.org"]), "example.org")
        XCTAssertNil(AutoFillModel.siteLine([]))
    }

    func testNonMatchingLoginNeedsTheWebsiteButMatchingOneDoesNot() {
        let page = SitePage(host: "shop.example.net", path: "")
        XCTAssertTrue(Site.needsWebsite(urls: ["example.com"], page: page))
        XCTAssertFalse(Site.needsWebsite(urls: ["shop.example.net"], page: page))
    }
}
