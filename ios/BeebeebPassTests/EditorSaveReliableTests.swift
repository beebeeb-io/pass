import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 91: an edit typed before the stored copy arrived, on an item changed elsewhere, must still be savable.
@MainActor
final class EditorSaveReliableTests: XCTestCase {
    private func draft(_ raw: [String: Any], rev: UInt64) -> Draft { EditorDraft.make(raw: raw, itemId: "i", revision: rev, vaultId: "v") }

    func testEditBeforeLoadOnChangedItemBecomesLoadedAndRebased() {
        var opened = draft(["v": 2, "type": "login", "title": "Mail", "notes": "old"], rev: 3)
        opened.loaded = false
        var mine = opened
        mine.notes = "mine"
        let fresh = draft(["v": 2, "type": "login", "title": "Mail (work)", "notes": "old"], rev: 5)
        let r = EditorDraft.adopt(stored: fresh, draft: mine, original: opened)
        XCTAssertTrue(r.draft.loaded, "Save must not answer 'Couldn't read this item' for good")
        XCTAssertEqual(r.draft.revision, 5)
        XCTAssertEqual(r.draft.notes, "mine")
        XCTAssertEqual(r.draft.title, "Mail (work)")
        XCTAssertEqual(r.original.revision, 5)
    }

    /// A failed save always says why (it used to return false with no message when no vault was open); the draft is the caller's, so it stays.
    func testSaveWithoutAVaultShowsAnError() async {
        let m = AppModel()
        var d = AppModel.newDraft(.login)
        d.title = "No vault"
        let ok = await m.save(d)
        XCTAssertFalse(ok)
        XCTAssertNotNil(m.error, "a failed save must show an error")
        XCTAssertEqual(d.title, "No vault")
    }

    func testUntouchedDraftTakesTheStoredCopy() {
        var opened = draft(["v": 2, "type": "login", "title": "Mail"], rev: 3)
        opened.loaded = false
        let fresh = draft(["v": 2, "type": "login", "title": "Mail 2"], rev: 4)
        let r = EditorDraft.adopt(stored: fresh, draft: opened, original: opened)
        XCTAssertTrue(r.draft.loaded)
        XCTAssertEqual(r.draft.title, "Mail 2")
    }

    func testSameContentKeepsTheEditAndTakesRevision() {
        var opened = draft(["v": 2, "type": "login", "title": "Mail"], rev: 3)
        opened.loaded = false
        var mine = opened
        mine.title = "Mail!"
        let fresh = draft(["v": 2, "type": "login", "title": "Mail"], rev: 3)
        let r = EditorDraft.adopt(stored: fresh, draft: mine, original: opened)
        XCTAssertTrue(r.draft.loaded)
        XCTAssertEqual(r.draft.title, "Mail!")
    }
}
