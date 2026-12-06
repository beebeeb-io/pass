import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 19: a fictional CXF document (3 logins, 1 passkey) goes through the same parse and commit the
/// Credential Exchange import uses; all 4 items land and the passkey is stored. Losing the passkey loses a login.
final class CredentialExchangeTests: XCTestCase {
    func testCxfFixtureImportsFourItemsWithThePasskey() throws {
        let path = try XCTUnwrap(Bundle(for: Self.self).path(forResource: "cxf-fixture", ofType: "json") ?? ProcessInfo.processInfo.environment["CXF_FIXTURE"])
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("cxf-" + UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let s = try PassSession.localCreate(storage: GroupStorage(root: dir), fetch: URLSessionFetch(base: "http://localhost:1"), password: "cxf-test-pw-1234", nowMs: 0)
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first).id
        let p = try importPreview(format: "cxf", data: data, password: nil)
        XCTAssertEqual(p.total, 4)
        let o = try s.importCommit(vaultId: vault, format: "cxf", data: data, password: nil)
        XCTAssertEqual(o.imported, 4)
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        let items = (root["items"] as? [[String: Any]] ?? []).compactMap { $0["item"] as? [String: Any] }
        XCTAssertEqual(items.count, 4)
        XCTAssertTrue(items.contains { !(($0["passkeys"] as? [Any]) ?? []).isEmpty }, "the passkey survived")
    }

    /// The system's typed document goes back to CXF JSON the crate reads: fixture -> ASExportedCredentialData -> JSON keeps all 4 items.
    func testSystemDocumentRoundTripsIntoTheImporter() throws {
        let path = try XCTUnwrap(Bundle(for: Self.self).path(forResource: "cxf-fixture", ofType: "json") ?? ProcessInfo.processInfo.environment["CXF_FIXTURE"])
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        let doc = try CredentialExchange.decode(data)
        let again = try CredentialExchange.encode(doc)
        XCTAssertEqual(try importPreview(format: "cxf", data: again, password: nil).total, 4)
    }

    func testWipeZeroesTheBuffer() {
        var b: [UInt8] = [1, 2, 3]
        ExportFiles.wipe(&b)
        XCTAssertTrue(b.isEmpty)
    }

    /// The exchange path is titled with the sending app, never "Apple Passwords (direct)"; a file import keeps its name.
    func testExchangeTitleNamesTheSendingApp() {
        let prev = ImportPreview(total: 1, logins: 1, notes: 0, cards: 0, identities: 0, other: 0, skipped: [], collections: [], vaults: [])
        let cx = ImportPending(source: .appleDirect, fileName: "Proton Pass", size: 1, data: Data(), preview: prev)
        XCTAssertEqual(cx.title, "Import from Proton Pass")
        let file = ImportPending(source: .apple, fileName: "Passwords.csv", size: 1, data: Data(), preview: prev)
        XCTAssertEqual(file.title, "Import from Apple Passwords")
    }
}
