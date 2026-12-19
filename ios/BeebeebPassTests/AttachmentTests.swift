import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 124: files on an item. A file is the user's data and its key lives only in the item JSON, so a save
/// that dropped the entry, or a read that returned other bytes, loses it for good. The vault is a throwaway offline one;
/// the calls are the ones the editor and the item view make (core `attach_upload` / `attach_download` / `attach_delete`).
@MainActor
final class AttachmentTests: XCTestCase {
    private var dir: URL!

    override func setUp() { dir = FileManager.default.temporaryDirectory.appendingPathComponent("attach-" + UUID().uuidString, isDirectory: true) }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    private func stored(_ s: PassSession, _ vault: String, _ id: String) throws -> [String: Any] {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        let list = try XCTUnwrap(root["items"] as? [[String: Any]])
        return try XCTUnwrap(list.first { ($0["id"] as? String) == id }?["item"] as? [String: Any])
    }

    private func offline() throws -> (PassSession, VaultInfo) {
        let st = GroupStorage(root: dir.appendingPathComponent("v", isDirectory: true))
        let s = try PassSession.localCreate(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "attach-pw-1234", nowMs: 0)
        return (s, try XCTUnwrap(try Decode.vaults(try s.listVaults()).first))
    }

    private func login(_ s: PassSession, _ vault: String) throws -> String {
        let seed: [String: Any] = [
            "v": 2, "type": "login", "title": "Northwind CRM", "urls": ["https://crm.northwind.studio"], "notes": "", "created": 1, "updated": 1,
            "tags": [], "passkeys": [], "attachments": [], "sections": [], "favorite": false, "pinned": false,
            "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna@northwind.studio"],
                       ["id": "p", "name": "password", "kind": "hidden", "value": "pw-northwind-1"]],
        ]
        let id = UUID().uuidString.lowercased()
        _ = try s.saveItem(vaultId: vault, itemId: id, itemJson: String(data: JSONSerialization.data(withJSONObject: seed), encoding: .utf8)!, baseRevision: 0)
        return id
    }

    /// A PDF and a photo go on a login; both read back byte for byte; an editor save of the login keeps both entries
    /// (with their keys); removing one leaves the other.
    func testAddReadEditRemoveOnOfflineVault() async throws {
        let (s, vault) = try offline()
        let id = try login(s, vault.id)
        var pdf = Data("%PDF-1.4 test attachment\n".utf8)
        for i in 0..<5000 { pdf.append(UInt8(i % 251)) }
        var photo = Data()
        for i in 0..<(4 * 1024 * 1024 + 17) { photo.append(UInt8(truncatingIfNeeded: i &* 7)) }   // two chunks
        let files = [PendingFile(name: "contract.pdf", mime: EditorAttachments.mime(forName: "contract.pdf"), data: pdf),
                     PendingFile(name: "Photo 2026-12-19 14.20.05.jpg", mime: "image/jpeg", data: photo)]
        for f in files { try await EditorAttachments.upload(session: s, vaultId: vault.id, itemId: id, file: f) }

        var raw = try stored(s, vault.id, id)
        let entries = EditorAttachments.stored(raw)
        XCTAssertEqual(entries.map(\.name), ["contract.pdf", "Photo 2026-12-19 14.20.05.jpg"])
        XCTAssertEqual(entries.map(\.size), [Int64(pdf.count), Int64(photo.count)])
        XCTAssertEqual(entries.first?.mime, "application/pdf")
        for (e, f) in zip(entries, files) {
            XCTAssertEqual(try s.attachDownload(vaultId: vault.id, itemId: id, attachmentId: e.id), f.data, "\(e.name) did not read back")
        }

        // The item view decodes the entries (public fields only).
        let item = try JSONDecoder().decode(PassItem.self, from: JSONSerialization.data(withJSONObject: raw))
        XCTAssertEqual(item.attachments.map(\.id), entries.map(\.id))

        // An edit of the login through the app's save keeps both entries as stored.
        let app = AppModel()
        app.session = s; app.localUnlocked = true; app.selected = vault; app.vaults = [vault]
        let before = raw["attachments"] as? [[String: Any]]
        let rev = try XCTUnwrap(EditorStore.storedCopy(session: s, vaultId: vault.id, itemId: id)).revision
        var d = EditorDraft.make(raw: raw, itemId: id, revision: rev, vaultId: vault.id)
        d.title = "Northwind CRM (staging)"
        let saved = await app.save(d)
        XCTAssertTrue(saved, app.error ?? "")
        raw = try stored(s, vault.id, id)
        XCTAssertEqual(raw["title"] as? String, "Northwind CRM (staging)")
        XCTAssertEqual(NSArray(array: raw["attachments"] as? [[String: Any]] ?? []), NSArray(array: before ?? []))
        XCTAssertEqual(try s.attachDownload(vaultId: vault.id, itemId: id, attachmentId: entries[1].id), photo)

        // Remove the PDF: the photo stays and still opens; the PDF is gone.
        try await EditorAttachments.remove(session: s, vaultId: vault.id, itemId: id, attachmentId: entries[0].id)
        raw = try stored(s, vault.id, id)
        XCTAssertEqual(EditorAttachments.stored(raw).map(\.id), [entries[1].id])
        XCTAssertEqual(try s.attachDownload(vaultId: vault.id, itemId: id, attachmentId: entries[1].id), photo)
        XCTAssertThrowsError(try s.attachDownload(vaultId: vault.id, itemId: id, attachmentId: entries[0].id))
    }

    /// A file over core's limit is refused before anything is stored, with the size message.
    func testOverLimitIsRefusedWithTheSizeMessage() async throws {
        let (s, vault) = try offline()
        let id = try login(s, vault.id)
        let big = PendingFile(name: "big.bin", mime: "application/octet-stream", data: Data(count: Int(EditorAttachments.maxBytes) + 1))
        do {
            try await EditorAttachments.upload(session: s, vaultId: vault.id, itemId: id, file: big)
            XCTFail("a file over 100 MB was stored")
        } catch {
            XCTAssertEqual(EditorAttachments.message(error), EditorAttachments.tooBigCopy)
        }
        XCTAssertTrue(EditorAttachments.stored(try stored(s, vault.id, id)).isEmpty)
    }

    func testItemDecodeSkipsMalformedFilesAndNeverTheKey() throws {
        let json = #"{"type":"login","title":"T","created":1,"updated":2,"attachments":[{"id":"a1","name":"scan.pdf","mime":"application/pdf","size":12,"chunks":1,"key":"AAAA"},{"name":"no id"},7]}"#
        let item = try JSONDecoder().decode(PassItem.self, from: Data(json.utf8))
        XCTAssertEqual(item.attachments, [PassAttachment(id: "a1", name: "scan.pdf", mime: "application/pdf", size: 12)])
        let none = try JSONDecoder().decode(PassItem.self, from: Data(#"{"type":"note","title":"N","created":1,"updated":2}"#.utf8))
        XCTAssertTrue(none.attachments.isEmpty)
        XCTAssertEqual(EditorAttachments.stored(["attachments": [["id": "a1", "name": "x", "mime": "", "size": 1], 3, ["id": ""]]]).map(\.id), ["a1"])
    }

    func testMessagesLimitsAndNames() {
        XCTAssertEqual(EditorAttachments.maxBytes, 100 * 1024 * 1024)
        XCTAssertEqual(EditorAttachments.message(PassFfiError.Failed(message: "limit: attachments can be at most 100 MiB in this version")), EditorAttachments.tooBigCopy)
        let quota = EditorAttachments.message(PassFfiError.Failed(message: #"http 413: {"error":"quota_exceeded","message":"not enough storage left for this attachment"}"#))
        XCTAssertEqual(quota, EditorAttachments.noRoomCopy(size: 0, left: nil))
        XCTAssertFalse(quota.contains("{"))
        XCTAssertFalse(EditorAttachments.message(PassFfiError.Failed(message: "http 500: {\"error\":\"internal error\"}")).contains("http"))
        XCTAssertTrue(EditorAttachments.noRoomCopy(size: 2_000_000, left: 1_000_000).contains(EditorAttachments.sizeText(1_000_000)))
        XCTAssertEqual(EditorAttachments.room(#"{"used":10,"quota":100}"#)?.quota, 100)
        XCTAssertNil(EditorAttachments.room("{}"))
        XCTAssertEqual(EditorAttachments.mime(forName: "photo.jpg"), "image/jpeg")
        XCTAssertEqual(EditorAttachments.mime(forName: "noext"), "application/octet-stream")
        let at = Date(timeIntervalSince1970: 0)
        XCTAssertTrue(EditorAttachments.photoName(ext: "heic", at: at).hasSuffix(".heic"))
        XCTAssertNotEqual(EditorAttachments.photoName(ext: "jpg", at: at, index: 0), EditorAttachments.photoName(ext: "jpg", at: at, index: 1))
        XCTAssertEqual(AttachmentFiles.safeName("../../etc/passwd"), "..-..-etc-passwd")
        XCTAssertEqual(AttachmentFiles.safeName(" .. "), "file")
    }

    /// The decrypted copy for Quick Look is protected, named as stored, and removed with its folder.
    func testOpenCopyIsWrittenAndDiscarded() throws {
        let url = try AttachmentFiles.write(Data("hello".utf8), name: "a/b.txt")
        XCTAssertEqual(url.lastPathComponent, "a-b.txt")
        XCTAssertEqual(try Data(contentsOf: url), Data("hello".utf8))
        AttachmentFiles.discard(url)
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.deletingLastPathComponent().path))
    }

    /// The form reaches the app's attachment hooks (a signature mismatch would silently fall back to the defaults: no section).
    func testAppModelProvidesTheEditorHooks() {
        func canAttach<B: EditorBackend>(_ b: B) -> Bool { b.editorCanAttach }
        XCTAssertTrue(canAttach(AppModel()))
    }
}
