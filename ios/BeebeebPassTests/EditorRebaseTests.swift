import XCTest
@testable import Beebeeb_Pass

/// After a same-field conflict the draft sits on the stored copy: its revision and raw JSON, the user's own changes on top.
@MainActor
final class EditorRebaseTests: XCTestCase {
    private func draft(_ raw: [String: Any], rev: UInt64) -> Draft { EditorDraft.make(raw: raw, itemId: "i", revision: rev, vaultId: "v") }

    /// 114: the laptop changed the username, this device only the password: both survive the rebase.
    func testFieldsMergeByIdNotWholeArray() {
        func f(_ id: String, _ name: String, _ v: String) -> [String: Any] { ["id": id, "name": name, "kind": "text", "value": v] }
        let base = draft(["v": 2, "type": "login", "title": "Mail", "fields": [f("u", "username", "old"), f("p", "password", "pw0")]], rev: 3)
        var mine = base
        mine.fields[1].value = "pw-mine"
        let fresh = draft(["v": 2, "type": "login", "title": "Mail", "fields": [f("u", "username", "new-from-laptop"), f("p", "password", "pw0")]], rev: 5)
        let r = EditorDraft.rebased(mine, onto: fresh, from: base)
        XCTAssertEqual(r.fields.first { $0.id == "u" }?.value, "new-from-laptop")
        XCTAssertEqual(r.fields.first { $0.id == "p" }?.value, "pw-mine")
        // removed here: gone; added here: kept
        var m2 = base
        m2.fields.removeAll { $0.id == "u" }
        m2.fields.append(DraftField(id: "n", name: "pin", kind: "text", value: "1", standard: false))
        let r2 = EditorDraft.rebased(m2, onto: fresh, from: base)
        XCTAssertNil(r2.fields.first { $0.id == "u" })
        // empty template placeholders are not stored (kept() drops them), so they are not part of the merge
        XCTAssertEqual(r2.fields.filter { !$0.fromTemplate }.map(\.id), ["p", "n"])
    }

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
