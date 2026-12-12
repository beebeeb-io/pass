import XCTest
@testable import Beebeeb_Pass

/// The editor holds every website: Draft <-> stored urls round trip.
final class EditorWebsitesTests: XCTestCase {
    private func roundTrip(_ urls: [String], edit: (inout Draft) -> Void = { _ in }) -> [String] {
        var d = EditorDraft.make(raw: ["type": "login", "title": "x", "urls": urls], itemId: "i", revision: 1, vaultId: nil)
        XCTAssertEqual(d.urls, urls)
        edit(&d)
        return EditorDraft.stored(d, now: 0)["urls"] as? [String] ?? ["<missing>"]
    }

    func testZeroOneThree() {
        XCTAssertEqual(roundTrip([]), [])
        XCTAssertEqual(roundTrip(["a.com"]), ["a.com"])
        XCTAssertEqual(roundTrip(["a.com", "https://b.com", "c.com/x"]), ["a.com", "https://b.com", "c.com/x"])
    }

    func testRemoveMiddleKeepsOrder() {
        XCTAssertEqual(roundTrip(["a.com", "b.com", "c.com"]) { $0.urls.remove(at: 1) }, ["a.com", "c.com"])
    }

    func testAddAndEmptyRowsDropped() {
        XCTAssertEqual(roundTrip(["a.com"]) { $0.urls.append(" d.com "); $0.urls.append("") }, ["a.com", "d.com"])
    }
}
