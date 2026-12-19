import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 119: Find duplicates over a throwaway offline vault. Merge all exact, merge a "differs" group keeping
/// the older item (its password stays, the newer one is kept as "Old password"), Undo restores. Synthetic data.
@MainActor
final class DuplicatesTests: XCTestCase {
    private var dir: URL!

    override func setUp() { dir = FileManager.default.temporaryDirectory.appendingPathComponent("dups-" + UUID().uuidString, isDirectory: true) }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    private func all(_ s: PassSession, _ vault: String) throws -> [[String: Any]] {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        return try XCTUnwrap(root["items"] as? [[String: Any]])
    }

    private func live(_ s: PassSession, _ vault: String) throws -> [[String: Any]] {
        try all(s, vault).filter { (($0["item"] as? [String: Any])?["trashed"]) == nil && (($0["item"] as? [String: Any])?["type"] as? String) != nil
            && (($0["item"] as? [String: Any])?["bb_account"]) == nil }
    }

    private func stored(_ s: PassSession, _ vault: String, _ id: String) throws -> [String: Any] {
        try XCTUnwrap(try all(s, vault).first { ($0["id"] as? String) == id }?["item"] as? [String: Any])
    }

    private func save(_ s: PassSession, _ vault: String, title: String, url: String, user: String, pass: String, updated: Int) throws -> String {
        let seed: [String: Any] = [
            "type": "login", "title": title, "urls": [url], "created": updated, "updated": updated,
            "fields": [["id": UUID().uuidString, "name": "Username", "kind": "text", "value": user],
                       ["id": UUID().uuidString, "name": "Password", "kind": "hidden", "value": pass]],
        ]
        let id = UUID().uuidString.lowercased()
        _ = try s.saveItem(vaultId: vault, itemId: id, itemJson: String(data: JSONSerialization.data(withJSONObject: seed), encoding: .utf8)!, baseRevision: 0)
        return id
    }

    private func values(_ item: [String: Any], _ name: String) -> [String] {
        ((item["fields"] as? [[String: Any]]) ?? []).filter { ($0["name"] as? String) == name }.compactMap { $0["value"] as? String }
    }

    func testMergeExactDiffersAndUndo() async throws {
        let st = GroupStorage(root: dir.appendingPathComponent("v", isDirectory: true))
        let s = try PassSession.localCreate(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "duplicates-pw-1234", nowMs: 0)
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        for i in 0..<3 {
            _ = try save(s, vault.id, title: "Site \(i)", url: "https://site\(i).example", user: "anna", pass: "pw-\(i)", updated: 10)
            _ = try save(s, vault.id, title: "site \(i)", url: "https://www.site\(i).example/login", user: "Anna", pass: "pw-\(i)", updated: 20)
        }
        let older = try save(s, vault.id, title: "Mail", url: "https://mail.example", user: "anna", pass: "old", updated: 10)
        let newer = try save(s, vault.id, title: "Mail", url: "mail.example", user: "anna", pass: "new", updated: 20)
        _ = try save(s, vault.id, title: "Other", url: "https://other.example", user: "anna", pass: "x", updated: 10)
        XCTAssertEqual(try live(s, vault.id).count, 9)

        let app = AppModel()
        app.session = s; app.localUnlocked = true; app.selected = vault; app.vaults = [vault]
        let m = DuplicatesModel()
        await m.scan(app)
        XCTAssertEqual(m.exact.count, 3)
        XCTAssertEqual(m.differs.count, 1)

        await m.merge(app, m.exact.map { (group: $0, keep: $0.items.first?.itemId ?? "") })
        XCTAssertNil(m.error)
        XCTAssertEqual(m.summary?.items, 6)
        XCTAssertEqual(m.summary?.into, 3)
        XCTAssertEqual(try live(s, vault.id).count, 6)
        XCTAssertEqual(m.exact.count, 0)

        let g = try XCTUnwrap(m.differs.first)
        XCTAssertEqual(g.items.first?.itemId, newer, "the most recently edited is the default keep")
        await m.merge(app, [(group: g, keep: older)])
        XCTAssertEqual(try live(s, vault.id).count, 5)
        let kept = try stored(s, vault.id, older)
        XCTAssertEqual(values(kept, "Password"), ["old"])
        XCTAssertEqual(values(kept, "Old password"), ["new"])
        XCTAssertEqual(m.groups?.count, 0)

        await m.undo(app)
        XCTAssertNil(m.summary)
        XCTAssertEqual(try live(s, vault.id).count, 6)
        XCTAssertEqual(values(try stored(s, vault.id, older), "Old password"), [])
        XCTAssertEqual(m.differs.count, 1)
    }

    func testWritableLeavesViewerVaultsOut() {
        let v = [VaultInfo(id: "a", name: "A", icon: nil), VaultInfo(id: "b", name: "B", icon: nil, role: "viewer"),
                 VaultInfo(id: "c", name: "C", icon: nil, role: "editor")]
        XCTAssertEqual(DuplicatesModel.writable(v), ["a", "c"])
    }
}
