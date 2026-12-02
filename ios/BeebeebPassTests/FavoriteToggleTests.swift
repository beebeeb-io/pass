import XCTest
@testable import Beebeeb_Pass

/// pass-ios-design-1pw 09: the favorite toggle saves the stored item with only `favorite` and `updated` changed. A toggle
/// that dropped tags, sections, passkeys or attachments would lose the user's data. The vault is a throwaway offline one.
@MainActor
final class FavoriteToggleTests: XCTestCase {
    private var dir: URL!

    override func setUp() { dir = FileManager.default.temporaryDirectory.appendingPathComponent("favorite-" + UUID().uuidString, isDirectory: true) }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    private func stored(_ s: PassSession, _ vault: String, _ id: String) throws -> [String: Any] {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        let list = try XCTUnwrap(root["items"] as? [[String: Any]])
        return try XCTUnwrap(list.first { ($0["id"] as? String) == id }?["item"] as? [String: Any])
    }

    func testToggleKeepsTagsSectionsPasskeysAndAttachments() async throws {
        let st = GroupStorage(root: dir.appendingPathComponent("v", isDirectory: true))
        let s = try PassSession.localCreate(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "favorite-pw-1234", nowMs: 0)
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        let seed: [String: Any] = [
            "type": "login", "title": "Alpha", "urls": ["https://alpha.example"], "created": 1, "updated": 1, "favorite": false,
            "tags": ["work", "ops"],
            "sections": [["id": "s1", "name": "Recovery", "fields": [["id": "f1", "name": "code", "kind": "hidden", "value": "1234"]]]],
            "passkeys": [["id": "pk1", "rp_id": "alpha.example", "user_name": "anna", "user_handle": "dXNlcg",
                          "credential_id": "Y3JlZA", "key": "a2V5LWJ5dGVz", "alg": -7, "created": 1]],
            "attachments": [["id": "a1", "name": "scan.pdf", "size": 12, "mime": "application/pdf", "chunks": 1, "key": "YXR0LWtleQ"]],
            "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                       ["id": "p", "name": "password", "kind": "hidden", "value": "pw-alpha-1"]],
        ]
        let id = UUID().uuidString.lowercased()
        _ = try s.saveItem(vaultId: vault.id, itemId: id, itemJson: String(data: JSONSerialization.data(withJSONObject: seed), encoding: .utf8)!, baseRevision: 0)

        let app = AppModel()
        app.session = s; app.localUnlocked = true; app.selected = vault; app.vaults = [vault]
        let row = VaultItem(id: id, vaultId: vault.id, item: try JSONDecoder().decode(PassItem.self, from: JSONSerialization.data(withJSONObject: try stored(s, vault.id, id))))

        let keep = ["tags", "sections", "passkeys", "attachments"]
        let before = try stored(s, vault.id, id)
        for on in [true, false] {
            let ok = await app.setFavorite(row, on: on)
            XCTAssertTrue(ok)
            let after = try stored(s, vault.id, id)
            XCTAssertEqual(after["favorite"] as? Bool, on)
            for k in keep {
                XCTAssertEqual(NSDictionary(dictionary: [k: after[k] as Any]), NSDictionary(dictionary: [k: before[k] as Any]), "\(k) changed when favorite was \(on)")
            }
            XCTAssertEqual(after["title"] as? String, "Alpha")
            XCTAssertEqual(after["urls"] as? [String], ["https://alpha.example"])
            XCTAssertGreaterThan((after["updated"] as? NSNumber)?.int64Value ?? 0, 1)
        }
    }
}
