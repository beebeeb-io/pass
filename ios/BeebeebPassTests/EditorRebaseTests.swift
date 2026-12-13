import XCTest
@testable import Beebeeb_Pass

/// After a same-field conflict the draft sits on the stored copy: its revision and raw JSON, the user's own changes on top.
@MainActor
final class EditorRebaseTests: XCTestCase {
    private func draft(_ raw: [String: Any], rev: UInt64) -> Draft { EditorDraft.make(raw: raw, itemId: "i", revision: rev, vaultId: "v") }

    func testKeepsOnlyWhatTheUserChangedOnTheStoredCopy() {
        let base = draft(["v": 2, "type": "login", "title": "Mail", "notes": "old"], rev: 3)
        var mine = base
        mine.notes = "mine"
        let fresh = draft(["v": 2, "type": "login", "title": "Mail (work)", "notes": "theirs", "tags": ["x"]], rev: 5)
        let r = EditorDraft.rebased(mine, onto: fresh, from: base)
        XCTAssertEqual(r.notes, "mine")          // changed here: kept
        XCTAssertEqual(r.title, "Mail (work)")   // not changed here: the stored copy's
        XCTAssertEqual(r.revision, 5)
        XCTAssertNotNil(r.raw["tags"])
    }
}
