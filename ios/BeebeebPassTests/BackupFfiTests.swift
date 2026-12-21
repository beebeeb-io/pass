import XCTest
@testable import Beebeeb_Pass

/// pass-ios-backup 01: a backup file that does not open again is a lost vault. An offline vault on `GroupStorage` goes to
/// a words-only file and to a normal file while it is locked; both come back into an empty folder and open. The rules
/// and failure cases are tested in Rust (`beebeeb-pass` backup.rs); this proves them through the Swift bindings.
final class BackupFfiTests: XCTestCase {
    private let password = "backup-pw-1234"
    private let fetch = URLSessionFetch(base: "http://localhost:1")
    private var dir: URL!

    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("backup-" + UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    private func storage(_ name: String) -> GroupStorage { GroupStorage(root: dir.appendingPathComponent(name, isDirectory: true)) }
    private func path(_ name: String) -> String { dir.appendingPathComponent(name).path }

    private func items(_ s: PassSession, _ vault: String) throws -> [[String: Any]] {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        return try XCTUnwrap(root["items"] as? [[String: Any]])
    }

    /// A vault with one login and one attached file of two chunks. The session ends here, so the vault is locked after it.
    private func makeVault(_ st: GroupStorage, file: Data) throws -> String {
        let s = try PassSession.localCreate(storage: st, fetch: fetch, password: password, nowMs: 0)
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        let seed: [String: Any] = [
            "v": 2, "type": "login", "title": "Northwind CRM", "urls": ["https://crm.northwind.studio"], "notes": "", "created": 1, "updated": 1,
            "tags": [], "passkeys": [], "attachments": [], "sections": [], "favorite": false, "pinned": false,
            "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna@northwind.studio"],
                       ["id": "p", "name": "password", "kind": "hidden", "value": "pw-northwind-1"]],
        ]
        let json = try XCTUnwrap(String(data: JSONSerialization.data(withJSONObject: seed), encoding: .utf8))
        let id = UUID().uuidString.lowercased()
        _ = try s.saveItem(vaultId: vault.id, itemId: id, itemJson: json, baseRevision: 0)
        _ = try s.attachUpload(vaultId: vault.id, itemId: id, name: "contract.pdf", mime: "application/pdf", bytes: file, progress: NoAttachProgress())
        return try s.localPhraseWords().joined(separator: " ")
    }

    private func assertWhole(_ s: PassSession, file: Data, line: UInt = #line) throws {
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first, line: line)
        let rows = try items(s, vault.id)
        XCTAssertEqual(rows.count, 1, line: line)
        let row = try XCTUnwrap(rows.first, line: line)
        let id = try XCTUnwrap(row["id"] as? String, line: line)
        let item = try XCTUnwrap(row["item"] as? [String: Any], line: line)
        XCTAssertEqual(item["title"] as? String, "Northwind CRM", line: line)
        let att = try XCTUnwrap((item["attachments"] as? [[String: Any]])?.first?["id"] as? String, line: line)
        XCTAssertTrue(try s.attachDownload(vaultId: vault.id, itemId: id, attachmentId: att) == file, "the file did not read back", line: line)
    }

    private func assertCode<T>(_ code: String, line: UInt = #line, _ call: () throws -> T) {
        XCTAssertThrowsError(try call(), line: line) { e in
            guard case PassFfiError.Failed(let message) = e else { return XCTFail("\(e)", line: line) }
            XCTAssertEqual(message, code, line: line)
        }
    }

    func testWordsOnlyAndNormalFilesRestoreAndOpen() throws {
        let file = Data((0..<(4 * 1024 * 1024 + 17)).map { UInt8(truncatingIfNeeded: $0 &* 7) })
        let live = storage("live")
        let words = try makeVault(live, file: file)
        XCTAssertNotNil(localStoreFingerprint(storage: live))
        XCTAssertNil(localStoreFingerprint(storage: storage("none")))

        // Words only: nothing about the vault in clear, the password is no way in, the words and then a new password are.
        let wordsFile = path("words.bbpass-backup")
        let written = try localBackupWriteFile(storage: live, path: wordsFile, nowMs: 9, device: "iPhone 17", wordsOnly: true)
        XCTAssertEqual([written.vaults, written.items, written.attachments], [1, 1, 1])
        let closed = try localBackupPeekFile(path: wordsFile)
        XCTAssertEqual(closed, BackupInfoFfi(createdMs: 9, storeId: nil, vaults: nil, items: nil, attachments: nil,
                                             device: "iPhone 17", passwordOpens: false))
        let restored = storage("from-words")
        assertCode("password_not_in_backup") {
            try localBackupRestoreFile(storage: restored, path: wordsFile, secret: .password(password: password))
        }
        assertCode("wrong_words") { try localBackupCheckFile(path: wordsFile, secret: .words(words: "these are not the words")) }
        XCTAssertEqual(try restored.list(prefix: ""), [])
        XCTAssertEqual(try localBackupCheckFile(path: wordsFile, secret: .words(words: words)), written)
        XCTAssertEqual(try localBackupRestoreFile(storage: restored, path: wordsFile, secret: .words(words: words)), written)
        XCTAssertThrowsError(try PassSession.localOpenPassword(storage: restored, fetch: fetch, password: password))
        let new = "a-new-backup-pw-5678"
        try assertWhole(try PassSession.localRecover(storage: restored, fetch: fetch, phrase: words, newPassword: new), file: file)
        try assertWhole(try PassSession.localOpenPassword(storage: restored, fetch: fetch, password: new), file: file)

        // A normal file: the password of the vault.
        let normalFile = path("normal.bbpass-backup")
        let normal = try localBackupWriteFile(storage: live, path: normalFile, nowMs: 9, device: nil, wordsOnly: false)
        XCTAssertTrue(normal.passwordOpens)
        XCTAssertEqual(try localBackupPeekFile(path: normalFile), normal)
        let second = storage("from-password")
        assertCode("wrong_password") {
            try localBackupRestoreFile(storage: second, path: normalFile, secret: .password(password: "not-the-password"))
        }
        XCTAssertEqual(try localBackupRestoreFile(storage: second, path: normalFile, secret: .password(password: password)), normal)
        try assertWhole(try PassSession.localOpenPassword(storage: second, fetch: fetch, password: password), file: file)

        // A second backup never replaces the first, and a restore never lands on a vault.
        assertCode("already_exists") { try localBackupWriteFile(storage: live, path: normalFile, nowMs: 10, device: nil, wordsOnly: false) }
        assertCode("already_exists") { try localBackupRestoreFile(storage: second, path: wordsFile, secret: .words(words: words)) }
    }
}
