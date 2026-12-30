import AuthenticationServices
import XCTest
@testable import Beebeeb_Pass

/// Passkeys, QuickType and a passkey write read the sealed copy and what changed since, never the whole
/// vault; with no network they come from the copies, and a vault that gives no answer writes no identities.
final class PasskeyRowsTests: XCTestCase {
    private var dir: URL!
    private var oldRoot: URL?
    private var oldEnabled: (() async -> Bool)!
    private var oldWriter: (([any ASCredentialIdentity]) async throws -> Void)!
    private var server: FakePassServer!
    private let master = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
    private var vault = ""
    private let bank = UUID().uuidString.lowercased(), mail = UUID().uuidString.lowercased(), trash = UUID().uuidString.lowercased()
    private var bankRev: UInt64 = 0

    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("passkey-rows-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)
        oldEnabled = PasskeyIdentities.isEnabled
        oldWriter = PasskeyIdentities.writer
        PasskeyIdentities.isEnabled = { false }
        server = FakePassServer()
        let other = try PassSession.withMasterKey(fetch: server, masterKey: master)
        vault = try other.createVault(name: "Personal", icon: "").id
        _ = try other.listVaults()
        bankRev = try other.saveItem(vaultId: vault, itemId: bank, itemJson: login("Bank", "first-password"), baseRevision: 0)
        _ = try other.saveItem(vaultId: vault, itemId: mail, itemJson: login("Mail", "mail-password"), baseRevision: 0)
        let trashRev = try other.saveItem(vaultId: vault, itemId: trash, itemJson: login("Old", "old-password"), baseRevision: 0)
        _ = try other.trashItem(vaultId: vault, itemId: trash, baseRevision: trashRev)
        other.lock()
    }

    override func tearDown() {
        PasskeyIdentities.isEnabled = oldEnabled
        PasskeyIdentities.writer = oldWriter
        ItemCache.root = oldRoot
        try? FileManager.default.removeItem(at: dir)
    }

    private func login(_ title: String, _ password: String) -> String {
        let item: [String: Any] = ["type": "login", "title": title, "urls": ["https://example.eu"], "created": 1, "updated": 1,
                                   "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                                              ["id": "p", "name": "password", "kind": "hidden", "value": password]]]
        return String(decoding: try! JSONSerialization.data(withJSONObject: item), as: UTF8.self)
    }

    /// Writes the sealed copy and the kept vault list, as an unlock does, and returns the copy's vault revision.
    @discardableResult
    private func writeCopy() throws -> UInt64 {
        let s = try PassSession.withMasterKey(fetch: server, masterKey: master)
        _ = try s.listVaults()
        VaultRowsCache.save(from: s)
        let pulled = try ItemCache.pull(session: s, vaultId: vault, shown: nil)
        pulled.persist()
        s.lock()
        return pulled.revision
    }

    private func password(_ row: PasskeyModel.Row) -> String {
        (row.item["fields"] as? [[String: Any]])?.first { $0["name"] as? String == "password" }?["value"] as? String ?? ""
    }

    func testRowsAskOnlyForWhatChanged() throws {
        let copyRev = try writeCopy()
        // Another device edits Bank after the copy was written.
        let other = try PassSession.withMasterKey(fetch: server, masterKey: master)
        _ = try other.listVaults()
        _ = try other.saveItem(vaultId: vault, itemId: bank, itemJson: login("Bank", "second-password"), baseRevision: bankRev)
        other.lock()
        let s = try PassSession.withMasterKey(fetch: server, masterKey: master)
        let mark = server.log.count
        let rows = try PasskeyModel.rows(s)
        let made = Array(server.log.dropFirst(mark))
        XCTAssertFalse(made.contains { $0.contains("since=0") }, "no whole vault once there is a copy: \(made)")
        XCTAssertTrue(made.contains("GET /v1/pass/vaults/\(vault)/items?since=\(copyRev)"), "only what changed since the copy: \(made)")
        XCTAssertEqual(rows.map(\.id).sorted(), [bank, mail].sorted(), "the item in Trash is left out")
        let bankRow = try XCTUnwrap(rows.first { $0.id == bank })
        XCTAssertEqual(password(bankRow), "second-password", "the change of another device is in it")
        XCTAssertEqual(bankRow.revision, copyRev + 1)
    }

    func testRowsWithoutANetworkComeFromTheCopies() throws {
        _ = try writeCopy()
        server.mode = .offline
        let s = try PassSession.withMasterKey(fetch: server, masterKey: master)
        VaultRowsCache.load(into: s)
        let rows = try PasskeyModel.rows(s)
        XCTAssertEqual(rows.map(\.id).sorted(), [bank, mail].sorted(), "the copies of the vault, the Trash left out")
        let bankRow = try XCTUnwrap(rows.first { $0.id == bank })
        XCTAssertEqual(password(bankRow), "first-password")
        XCTAssertEqual(bankRow.revision, 0, "a copy's own revision is not known")
    }

    func testSyncWithoutAnAnswerWritesNothing() async throws {
        _ = try writeCopy()
        server.mode = .offline
        final class Box: @unchecked Sendable { var writes = 0 }
        let box = Box()
        PasskeyIdentities.isEnabled = { true }
        PasskeyIdentities.writer = { _ in box.writes += 1 }
        let s = try PassSession.withMasterKey(fetch: server, masterKey: master)
        VaultRowsCache.load(into: s)
        await PasskeyIdentities.sync(session: s)
        XCTAssertEqual(box.writes, 0, "a vault that gives no answer writes no identities")
    }
}
