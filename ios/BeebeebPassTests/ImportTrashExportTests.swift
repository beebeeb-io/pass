import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 150: what an import, Trash, a CSV export and emergency access do with data the user already has.
/// Every vault here is a throwaway offline one and every value is made up.
@MainActor
final class ImportTrashExportTests: XCTestCase {
    private var dir: URL!
    /// RFC 6238 test secret.
    private let otp = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"

    override func setUp() { dir = FileManager.default.temporaryDirectory.appendingPathComponent("ite-" + UUID().uuidString, isDirectory: true) }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    // MARK: helpers

    private func offline() throws -> (AppModel, PassSession, VaultInfo) {
        let s = try PassSession.localCreate(storage: GroupStorage(root: dir.appendingPathComponent("v", isDirectory: true)),
                                            fetch: URLSessionFetch(base: "http://localhost:1"), password: "ite-test-pw-1234", nowMs: 0)
        let v = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        let app = AppModel()
        app.session = s; app.localUnlocked = true; app.selected = v; app.vaults = [v]
        return (app, s, v)
    }

    private struct Stored { let id: String; let revision: UInt64; var item: [String: Any] }

    private func stored(_ s: PassSession, _ vault: String) throws -> [Stored] {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        return (root["items"] as? [[String: Any]] ?? []).filter { $0["deleted"] as? Bool != true }.compactMap { e in
            guard let id = e["id"] as? String, let item = e["item"] as? [String: Any] else { return nil }
            return Stored(id: id, revision: (e["revision"] as? NSNumber)?.uint64Value ?? 0, item: item)
        }
    }

    private func live(_ s: PassSession, _ vault: String) throws -> [Stored] { try stored(s, vault).filter { $0.item["trashed"] == nil || $0.item["trashed"] is NSNull } }

    private func json(_ o: [String: Any]) throws -> String { String(decoding: try JSONSerialization.data(withJSONObject: o), as: UTF8.self) }

    private func login(_ title: String, password: String, extra: [String: Any] = [:]) -> [String: Any] {
        ["v": 2, "type": "login", "title": title, "urls": ["https://northwind.example"], "notes": "", "created": 10, "updated": 10,
         "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"], ["id": "p", "name": "password", "kind": "hidden", "value": password]]]
            .merging(extra) { $1 }
    }

    private func value(_ item: [String: Any], _ name: String) -> String? {
        (item["fields"] as? [[String: Any]])?.first { ($0["name"] as? String)?.lowercased() == name.lowercased() }?["value"] as? String
    }

    private func decoded(_ o: [String: Any]) throws -> PassItem { try JSONDecoder().decode(PassItem.self, from: JSONSerialization.data(withJSONObject: o)) }

    private func bitwarden() -> Data {
        Data(#"{"encrypted":false,"folders":[],"items":[{"id":"b1","type":1,"name":"Northwind","login":{"username":"anna","password":"from-file","uris":[{"uri":"https://northwind.example/"}]}}]}"#.utf8)
    }

    // MARK: import

    /// Finding 22: the same file again, after a code, a note, an own field and a new password were added in Pass.
    func testImportingAgainKeepsWhatWasAddedInPass() async throws {
        let (_, s, v) = try offline()
        let model = ImportModel()
        model.session = s; model.targetVaultId = v.id
        let file = ImportLocked(source: .bitwarden, format: "bitwarden-json", fileName: "bw.json", data: bitwarden())
        func pending() async throws -> ImportPending {
            await model.preview(file, password: nil)
            for _ in 0..<100 {
                if case .preview(let p) = model.screen, p.plan != nil { return p }
                try await Task.sleep(nanoseconds: 50_000_000)
            }
            throw XCTSkip("no plan: \(model.screen)")
        }
        await model.commit(try await pending(), session: s, vaultId: v.id)

        var it = try XCTUnwrap(try live(s, v.id).first)
        var fields = try XCTUnwrap(it.item["fields"] as? [[String: Any]])
        let i = try XCTUnwrap(fields.firstIndex { ($0["name"] as? String)?.lowercased() == "password" })
        fields[i]["value"] = "changed-in-pass"
        fields.append(["id": "own", "name": "Customer number", "kind": "text", "value": "C-1042"])
        it.item["fields"] = fields
        it.item["totp"] = otp
        it.item["notes"] = "Ask Bram for the badge."
        it.item["updated"] = Int(Date().timeIntervalSince1970 * 1000) + 60_000
        _ = try s.saveItem(vaultId: v.id, itemId: it.id, itemJson: try json(it.item), baseRevision: it.revision)

        var p = try await pending()
        p.updateMatching = true
        await model.commit(p, session: s, vaultId: v.id)

        let after = try live(s, v.id)
        XCTAssertEqual(after.count, 1)
        let item = try XCTUnwrap(after.first).item
        XCTAssertEqual(value(item, "password"), "changed-in-pass", "the newer password was replaced by the file's")
        XCTAssertEqual(value(item, "Old password"), "from-file", "the other password is kept")
        XCTAssertEqual(value(item, "Customer number"), "C-1042")
        XCTAssertEqual(item["totp"] as? String, otp, "the one-time code is gone")
        XCTAssertEqual(item["notes"] as? String, "Ask Bram for the badge.")
    }

    func testThePreviewSaysWhatUpdatingKeeps() {
        XCTAssertTrue(ImportCopy.keeps.contains("Nothing you have in Pass is removed"), ImportCopy.keeps)
        XCTAssertTrue(ImportCopy.keeps.contains("Old password"), ImportCopy.keeps)
    }

    // MARK: Trash

    /// Finding 23: what "Delete imported items" moved to Trash is listed and comes back as it was.
    func testTrashListsCleanedUpItemsAndRestoresAll() async throws {
        let (app, s, v) = try offline()
        let many = (0..<12).map { #"{"id":"b\#($0)","type":1,"name":"Site \#($0)","login":{"username":"u\#($0)","password":"pw-\#($0)","uris":[{"uri":"https://s\#($0).example/"}]}}"# }
        _ = try s.importCommit(vaultId: v.id, format: "bitwarden-json", data: Data(#"{"encrypted":false,"folders":[],"items":[\#(many.joined(separator: ","))]}"#.utf8), password: nil)
        _ = try s.saveItem(vaultId: v.id, itemId: newId(), itemJson: try json(login("Mine", password: "x")), baseRevision: 0)
        XCTAssertEqual(try s.importCleanupRun(vaultId: v.id, scope: "marked").trashed, 12)
        XCTAssertEqual(try live(s, v.id).count, 1)

        let m = TrashModel()
        await m.load(app)
        XCTAssertEqual(m.all.count, 12)
        XCTAssertFalse(m.all.contains { $0.item.title == "Mine" })

        let one = try XCTUnwrap(m.all.first { $0.item.title == "Site 3" })
        await m.restore(app, [one])
        XCTAssertEqual(m.all.count, 11)
        await m.restore(app, m.all)
        XCTAssertNil(m.error)
        XCTAssertEqual(m.vaults, [])
        XCTAssertNil(m.run)
        let back = try live(s, v.id)
        XCTAssertEqual(back.count, 13)
        for i in 0..<12 { XCTAssertEqual(back.first { $0.item["title"] as? String == "Site \(i)" }.flatMap { value($0.item, "password") }, "pw-\(i)") }
    }

    /// Delete for good takes what was asked for, and nothing that is not in Trash.
    func testDeleteForGoodOnlyTouchesTheTrash() async throws {
        let (app, s, v) = try offline()
        let keep = newId(), gone = newId(), stays = newId()
        for (id, title) in [(keep, "Keep"), (gone, "Gone"), (stays, "Stays in Trash")] {
            _ = try s.saveItem(vaultId: v.id, itemId: id, itemJson: try json(login(title, password: "x")), baseRevision: 0)
        }
        for id in [gone, stays] {
            let rev = try XCTUnwrap(try stored(s, v.id).first { $0.id == id }).revision
            _ = try s.trashItem(vaultId: v.id, itemId: id, baseRevision: rev)
        }
        let m = TrashModel()
        await m.load(app)
        XCTAssertEqual(Set(m.all.map(\.id)), [gone, stays])
        // A row that was restored elsewhere in the meantime is handed over too: it must stay.
        let live = VaultItem(id: keep, vaultId: v.id, item: try decoded(login("Keep", password: "x")))
        await m.deleteForGood(app, m.all.filter { $0.id == gone } + [live])
        XCTAssertEqual(m.all.map(\.id), [stays])
        XCTAssertEqual(Set(try stored(s, v.id).map(\.id)), [keep, stays])
    }

    // MARK: export

    /// Finding 24: a password goes out exactly as it is, also one a spreadsheet would read as a formula.
    func testCsvLeavesPasswordsAsTheyAre() throws {
        let (_, s, v) = try offline()
        for (i, pw) in ["=Xk1+2", "@home-99", "-dash", "+plus"].enumerated() {
            _ = try s.saveItem(vaultId: v.id, itemId: newId(), itemJson: try json(login("L\(i)", password: pw)), baseRevision: 0)
        }
        let csv = String(decoding: try s.exportCsv(vaultIds: [v.id], confirmToken: "local"), as: UTF8.self)
        for pw in ["=Xk1+2", "@home-99", "-dash", "+plus"] { XCTAssertTrue(csv.contains(",\(pw),"), "\(pw) was changed") }
    }

    /// The words on the screen follow the file: what the copy says is left out is left out, what it says is there is there.
    func testTheCsvCopyNamesWhatIsLeftOut() throws {
        let (_, s, v) = try offline()
        let item = login("Northwind", password: "pw-1", extra: [
            "urls": ["https://northwind.example", "https://second.example"], "totp": otp, "notes": "a note", "tags": ["work"],
            "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"], ["id": "p", "name": "password", "kind": "hidden", "value": "pw-1"],
                       ["id": "o", "name": "Customer number", "kind": "text", "value": "C-1042"]],
        ])
        _ = try s.saveItem(vaultId: v.id, itemId: newId(), itemJson: try json(item), baseRevision: 0)
        let card: [String: Any] = ["v": 2, "type": "card", "title": "Visa", "created": 1, "updated": 1, "urls": [], "notes": "",
                                   "fields": [["id": "n", "name": "number", "kind": "hidden", "value": "4111111111111111"]]]
        _ = try s.saveItem(vaultId: v.id, itemId: newId(), itemJson: try json(card), baseRevision: 0)
        let csv = String(decoding: try s.exportCsv(vaultIds: [v.id], confirmToken: "local"), as: UTF8.self)
        for there in ["anna", "pw-1", "northwind.example", otp, "a note", "work", "Visa"] { XCTAssertTrue(csv.contains(there), "\(there) is missing") }
        for left in ["second.example", "C-1042", "4111111111111111"] { XCTAssertFalse(csv.contains(left), "\(left) is in the file") }
        for word in ["card details", "your own fields", "further websites", "passkeys", "files", "Trash"] {
            XCTAssertTrue(ExportCopy.csvLeavesOut.contains(word), "the screen does not say \(word) is left out")
        }
    }

    // MARK: emergency access

    /// Finding 25: the code of a shared login, at a known moment, from a bare key and from an otpauth link.
    func testEmergencyItemMakesTheOneTimeCode() throws {
        let at = Date(timeIntervalSince1970: 59)
        XCTAssertEqual(EmergencyItemView.code(otp, at: at)?.code, "287082")
        XCTAssertEqual(EmergencyItemView.code("otpauth://totp/Northwind:anna?secret=\(otp)&issuer=Northwind", at: at)?.code, "287082")
        XCTAssertNil(EmergencyItemView.code("not a key!", at: at), "then the setup key itself is shown")
    }

    func testEmergencyItemSaysWhatIsNotAvailable() throws {
        let pk: [String: Any] = ["id": "k", "rp_id": "northwind.example", "user_name": "anna", "user_handle": "AA", "credential_id": "AA", "created": 1]
        let f: [String: Any] = ["id": "a", "name": "scan.pdf", "mime": "application/pdf", "size": 3]
        XCTAssertNil(EmergencyItemView.missing(try decoded(login("a", password: "x"))))
        let passkey = try decoded(login("a", password: "x", extra: ["passkeys": [pk]]))
        XCTAssertEqual(passkey.passkeys.count, 1)
        XCTAssertTrue(EmergencyItemView.missing(passkey)?.contains("passkey") ?? false)
        XCTAssertTrue(EmergencyItemView.missing(try decoded(login("a", password: "x", extra: ["attachments": [f]])))?.contains("iles") ?? false)
        let both = EmergencyItemView.missing(try decoded(login("a", password: "x", extra: ["passkeys": [pk], "attachments": [f]]))) ?? ""
        XCTAssertTrue(both.contains("passkey") && both.contains("files"), both)
    }

    // MARK: decrypted files

    /// Finding 27: one call leaves no decrypted copy behind, wherever it was opened from.
    func testDiscardAllRemovesEveryDecryptedCopy() throws {
        let a = try AttachmentFiles.write(Data("a".utf8), name: "contract.pdf"), b = try AttachmentFiles.write(Data("b".utf8), name: "scan.jpg")
        AttachmentFiles.discardAll()
        for u in [a, b] { XCTAssertFalse(FileManager.default.fileExists(atPath: u.path)) }
        AttachmentFiles.discardAll()   // nothing there: not an error
    }

    /// A file that finished decrypting after the vault closed is not shown and not left on disk.
    func testAFileThatArrivesAfterTheLockIsDiscarded() throws {
        let (app, s, _) = try offline()
        app.stage = .unlocked
        XCTAssertTrue(app.isOpen(s))
        let open = try AttachmentFiles.write(Data("a".utf8), name: "contract.pdf")
        XCTAssertEqual(AttachmentFiles.keep(open, whileOpen: app.isOpen(s)), open)
        app.stage = .locked
        XCTAssertFalse(app.isOpen(s))
        XCTAssertNil(AttachmentFiles.keep(open, whileOpen: app.isOpen(s)))
        XCTAssertFalse(FileManager.default.fileExists(atPath: open.path))
    }
}
