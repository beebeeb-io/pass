import XCTest
@testable import Beebeeb_Pass

/// The item was deleted on another device while its editor was open: the typed edit can still be kept, as a new item.
/// A throwaway offline vault stands in for the account: the save, the conflict and the read are core's own.
@MainActor
final class EditorDeletedItemTests: XCTestCase {
    private var dir: URL!
    override func setUp() { dir = FileManager.default.temporaryDirectory.appendingPathComponent("gone-" + UUID().uuidString, isDirectory: true) }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    func testTheEditOfADeletedItemCanBeSavedAsANewItem() async throws {
        let s = try PassSession.localCreate(storage: GroupStorage(root: dir), fetch: URLSessionFetch(base: "http://localhost:1"), password: "gone-pw-1234", nowMs: 0)
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        let app = AppModel()
        app.session = s; app.localUnlocked = true; app.selected = vault; app.vaults = [vault]

        let id = newId()
        let item: [String: Any] = [
            "v": 2, "type": "login", "title": "Northwind CRM", "urls": ["https://crm.northwind.studio"], "notes": "", "created": 1, "updated": 1,
            "tags": ["work"], "passkeys": [Any](), "sections": [Any](), "favorite": true, "pinned": false, "attachments": [Any](),
            "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna@northwind.studio"]],
        ]
        _ = try s.saveItem(vaultId: vault.id, itemId: id, itemJson: String(data: JSONSerialization.data(withJSONObject: item), encoding: .utf8)!, baseRevision: 0)
        try await EditorAttachments.upload(session: s, vaultId: vault.id, itemId: id, file: PendingFile(name: "a.txt", mime: "text/plain", data: Data("a".utf8)))
        let stored = try XCTUnwrap(EditorStore.storedCopy(session: s, vaultId: vault.id, itemId: id))
        var draft = EditorDraft.make(raw: stored.raw, itemId: id, revision: stored.revision, vaultId: vault.id)
        draft.notes = "typed here"

        _ = try s.deleteItem(vaultId: vault.id, itemId: id, baseRevision: stored.revision)   // the other device
        let first = await app.save(draft)
        XCTAssertFalse(first)
        XCTAssertEqual(app.error, AppModel.conflictCopy)

        guard case .gone = EditorStore.read(session: s, vaultId: vault.id, itemId: id) else { return XCTFail("the editor can't tell that the item was deleted") }
        let new = EditorDraft.asNewItem(draft)
        XCTAssertNotEqual(new.itemId, id)
        let kept = await app.save(new)
        XCTAssertTrue(kept, "the edit can never be saved: \(app.error ?? "")")
        guard case .copy(let c) = EditorStore.read(session: s, vaultId: vault.id, itemId: new.itemId) else { return XCTFail("the new item is not in the vault") }
        XCTAssertEqual(c.raw["notes"] as? String, "typed here")
        XCTAssertEqual(c.raw["title"] as? String, "Northwind CRM")
        XCTAssertEqual(c.raw["tags"] as? [String], ["work"])
        XCTAssertTrue(EditorAttachments.stored(c.raw).isEmpty, "the deleted item's files went with it; the new item must not point at them")
    }

    /// A read that failed is not a deletion: the message stays "changed on another device", nothing offers a second copy.
    func testAFailedReadIsNotADeletion() throws {
        let s = try PassSession.localCreate(storage: GroupStorage(root: dir), fetch: URLSessionFetch(base: "http://localhost:1"), password: "gone-pw-1234", nowMs: 0)
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        let id = newId()
        _ = try s.saveItem(vaultId: vault.id, itemId: id, itemJson: #"{"v":2,"type":"note","title":"N","fields":[],"urls":[],"notes":"n","tags":[],"passkeys":[],"attachments":[],"sections":[],"favorite":false,"pinned":false,"created":1,"updated":1}"#, baseRevision: 0)
        s.lock()
        guard case .unreadable = EditorStore.read(session: s, vaultId: vault.id, itemId: id) else { return XCTFail("a locked vault read as a deleted item") }
    }
}
