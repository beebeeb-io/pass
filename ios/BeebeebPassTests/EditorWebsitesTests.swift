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

    /// An address another kind of item holds (a card or a note, or an import) never stops a save.
    @MainActor
    func testAStoredAddressOfAnotherKindDoesNotStopASave() {
        let bad = "crm northwind"
        XCTAssertNil(EditorForm<AppModel>.badWebsite([bad], stored: [bad]))
        XCTAssertNil(EditorForm<AppModel>.badWebsite(["https://crm.northwind.example", bad], stored: ["https://crm.northwind.example", bad]))
    }

    /// An address typed now is still checked, and the message is the Website rule's own.
    @MainActor
    func testATypedAddressIsStillChecked() {
        let copy = "Enter the full address, for example https://crm.northwind.studio."
        XCTAssertEqual(EditorForm<AppModel>.badWebsite(["crm northwind"], stored: []), copy)
        XCTAssertEqual(EditorForm<AppModel>.badWebsite(["https://crm.northwind.example", "northwind"], stored: ["https://crm.northwind.example"]), copy)
        XCTAssertNil(EditorForm<AppModel>.badWebsite(["https://crm.northwind.example", "github.com"], stored: ["https://crm.northwind.example"]))
    }
}
