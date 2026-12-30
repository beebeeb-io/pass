import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 05: an encrypted export imports back into an empty vault with every field equal. A broken round
/// trip loses data. Both vaults are throwaway offline vaults in scratch directories.
final class ImportExportRoundTripTests: XCTestCase {
    private var dir: URL!

    override func setUp() { dir = FileManager.default.temporaryDirectory.appendingPathComponent("round-trip-" + UUID().uuidString, isDirectory: true) }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    private func session(_ name: String) throws -> (PassSession, String) {
        let st = GroupStorage(root: dir.appendingPathComponent(name, isDirectory: true))
        let s = try PassSession.localCreate(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "round-trip-pw-1234", nowMs: 0)
        return (s, try XCTUnwrap(try Decode.vaults(try s.listVaults()).first).id)
    }

    private func json(_ o: [String: Any]) -> String { String(data: try! JSONSerialization.data(withJSONObject: o), encoding: .utf8)! }

    /// The stored items as dictionaries, without what an import renews on purpose (timestamps), adds (the vault tag) or records about itself (import marker).
    private func items(_ s: PassSession, _ vault: String) throws -> [[String: Any]] {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        let list = try XCTUnwrap(root["items"] as? [[String: Any]])
        return list.compactMap { $0["item"] as? [String: Any] }.map { i in
            var i = i
            for k in ["created", "updated", "tags", "imported_from", "import_tags", "import_source_id", "import_key"] { i.removeValue(forKey: k) }
            return i
        }.sorted { ($0["title"] as? String ?? "") < ($1["title"] as? String ?? "") }
    }

    func testEncryptedExportImportsBackWithEveryFieldEqual() throws {
        let (a, va) = try session("a")
        let seed: [[String: Any]] = [
            ["type": "login", "title": "Alpha", "urls": ["https://alpha.example"], "created": 1, "updated": 1,
             "totp": "otpauth://totp/Alpha:anna?secret=JBSWY3DPEHPK3PXP&issuer=Alpha", "notes": "first",
             "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                        ["id": "p", "name": "password", "kind": "hidden", "value": "pw-alpha-1"]]],
            ["type": "note", "title": "Bravo", "created": 1, "updated": 1, "notes": "line one\nline two"],
            ["type": "passkey", "title": "Charlie", "created": 1, "updated": 1,
             "passkeys": [["id": "pk1", "rp_id": "charlie.example", "user_name": "carol", "user_handle": "dXNlcg",
                           "credential_id": "Y3JlZA", "key": "a2V5LWJ5dGVz", "alg": -7, "created": 1]]],
        ]
        for it in seed { _ = try a.saveItem(vaultId: va, itemId: UUID().uuidString.lowercased(), itemJson: json(it), baseRevision: 0) }
        let before = try items(a, va)
        XCTAssertEqual(before.count, 3)

        let backup = try a.exportEncrypted(vaultIds: [va], filePassword: "Tangerine-Quartz-Lantern-82-Orbit")
        let preview = try importPreview(format: "beebeeb", data: Data(backup), password: "Tangerine-Quartz-Lantern-82-Orbit")
        XCTAssertEqual(preview.total, 3)
        XCTAssertThrowsError(try importPreview(format: "beebeeb", data: Data(backup), password: "Wrong-Quartz-Lantern-82-Orbit"))

        let (b, vb) = try session("b")
        XCTAssertEqual(try items(b, vb).count, 0)
        let out = try b.importCommit(vaultId: vb, format: "beebeeb", data: Data(backup), password: "Tangerine-Quartz-Lantern-82-Orbit")
        XCTAssertEqual(out.imported, 3)
        XCTAssertTrue(out.failed.isEmpty)
        let after = try items(b, vb)
        XCTAssertEqual(after.count, 3)
        for (x, y) in zip(before, after) {
            XCTAssertEqual(NSDictionary(dictionary: x), NSDictionary(dictionary: y), "item \(x["title"] ?? "?")")
        }
    }
}
