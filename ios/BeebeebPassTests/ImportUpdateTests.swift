import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 58: "Update matching items" and the import clean-up through the real session (synthetic CXF fixture).
final class ImportUpdateTests: XCTestCase {
    private func session() throws -> (PassSession, String, Data, URL) {
        let path = try XCTUnwrap(Bundle(for: Self.self).path(forResource: "cxf-fixture", ofType: "json") ?? ProcessInfo.processInfo.environment["CXF_FIXTURE"])
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("upd-" + UUID().uuidString, isDirectory: true)
        let s = try PassSession.localCreate(storage: GroupStorage(root: dir), fetch: URLSessionFetch(base: "http://localhost:1"), password: "upd-test-pw-1234", nowMs: 0)
        return (s, try XCTUnwrap(try Decode.vaults(try s.listVaults()).first).id, data, dir)
    }

    private func liveCount(_ s: PassSession, _ vault: String) throws -> Int {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        return (root["items"] as? [[String: Any]] ?? []).filter { ($0["item"] as? [String: Any])?["trashed"] == nil && $0["deleted"] as? Bool != true }.count
    }

    func testImportingTheSameFileTwiceUpdatesInsteadOfDuplicating() throws {
        let (s, vault, data, dir) = try session()
        defer { try? FileManager.default.removeItem(at: dir) }
        let first = try s.importPlan(vaultId: vault, format: "cxf", data: data, password: nil)
        XCTAssertEqual(first.existing, 0)
        XCTAssertEqual(try s.importCommitMode(vaultId: vault, format: "cxf", data: data, password: nil, updateMatching: true).imported, 4)
        let plan = try s.importPlan(vaultId: vault, format: "cxf", data: data, password: nil)
        XCTAssertEqual([plan.existing, plan.added, plan.updated, plan.unchanged], [4, 0, 0, 4])
        let again = try s.importCommitMode(vaultId: vault, format: "cxf", data: data, password: nil, updateMatching: true)
        XCTAssertEqual([again.imported, again.updated, again.unchanged], [0, 0, 4])
        XCTAssertEqual(try liveCount(s, vault), 4)
        _ = try s.importCommitMode(vaultId: vault, format: "cxf", data: data, password: nil, updateMatching: false)
        XCTAssertEqual(try liveCount(s, vault), 8, "Add everything as new adds again")
    }

    func testCleanupMovesImportedItemsToTrashAndKeepsOwnItems() throws {
        let (s, vault, data, dir) = try session()
        defer { try? FileManager.default.removeItem(at: dir) }
        _ = try s.importCommit(vaultId: vault, format: "cxf", data: data, password: nil)
        _ = try s.saveItemMerged(vaultId: vault, itemId: newId(), itemJson: #"{"type":"login","title":"Mine","created":5,"updated":5}"#)
        let scan = try s.importCleanupScan(vaultId: vault)
        XCTAssertEqual([scan.total, scan.marked], [5, 4])
        XCTAssertEqual(try s.importCleanupRun(vaultId: vault, scope: "marked").trashed, 4)
        XCTAssertEqual(try liveCount(s, vault), 1)
    }
}
