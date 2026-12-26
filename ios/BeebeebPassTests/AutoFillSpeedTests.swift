import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 145: a fill that names its item reads that item alone. A stale password, a deleted login or a hanging
/// server would be the bug. The session is a throwaway offline vault: the same item seal and the same pull with `since`.
final class AutoFillSpeedTests: XCTestCase {
    private var dir: URL!
    private var oldRoot: URL?

    override func setUp() {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("autofill-speed-tests-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)
    }

    override func tearDown() {
        ItemCache.root = oldRoot
        try? FileManager.default.removeItem(at: dir)
    }

    private func session() throws -> (PassSession, String) {
        let st = GroupStorage(root: dir.appendingPathComponent("local", isDirectory: true))
        let s = try PassSession.localCreate(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "speed-test-pw-1234", nowMs: 0)
        return (s, try Decode.vaults(try s.listVaults()).first?.id ?? s.createVault(name: "Speed", icon: "").id)
    }

    private func login(_ password: String, trashed: Bool = false) -> String {
        var item: [String: Any] = ["type": "login", "title": "Alpha", "urls": ["https://alpha.example"], "created": 1, "updated": 1,
                                   "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                                              ["id": "p", "name": "password", "kind": "hidden", "value": password]]]
        if trashed { item["trashed"] = 5 }
        return String(data: try! JSONSerialization.data(withJSONObject: item), encoding: .utf8)!
    }

    private func id() -> String { UUID().uuidString.lowercased() }

    private func password(_ r: OneItem.Read) -> String? {
        guard case .item(let json) = r else { return nil }
        return OneItem.item(json)?.password
    }
    private func isGone(_ r: OneItem.Read) -> Bool { if case .gone = r { true } else { false } }
    private func isRefused(_ r: OneItem.Read) -> Bool { if case .refused = r { true } else { false } }

    func testRef() {
        XCTAssertEqual(OneItem.Ref(record: "v/i")?.id, "i")
        XCTAssertEqual(OneItem.Ref(record: "v/i/credential")?.id, "i", "a passkey's record names its item too")
        XCTAssertNil(OneItem.Ref(record: "v"))
        XCTAssertNil(OneItem.Ref(record: nil))
    }

    /// Offline vault: the stored item as it is now, also after an edit, a trash and a delete.
    func testOfflineItemIsTheOneStoredNow() throws {
        let (s, vault) = try session()
        let i = id()
        let ref = try XCTUnwrap(OneItem.Ref(record: "\(vault)/\(i)"))
        var rev = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("first"), baseRevision: 0)
        XCTAssertEqual(password(OneItem.local(s, ref)), "first")
        rev = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("second"), baseRevision: rev)
        XCTAssertEqual(password(OneItem.local(s, ref)), "second")
        rev = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("second", trashed: true), baseRevision: rev)
        XCTAssertTrue(isGone(OneItem.local(s, ref)), "a trashed login is not filled")
        _ = try s.deleteItem(vaultId: vault, itemId: i, baseRevision: rev)
        XCTAssertTrue(isGone(OneItem.local(s, ref)))
    }

    /// Synced vault: the copy holds the old password, the server the new one.
    func testNewerCopyWinsAndIsWrittenBack() throws {
        let (s, vault) = try session()
        let i = id(), other = id()
        let rev = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("old"), baseRevision: 0)
        _ = try s.saveItem(vaultId: vault, itemId: other, itemJson: login("other"), baseRevision: 0)
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        let copy = try XCTUnwrap(ItemCache.sealed(vaultId: vault, itemId: i))
        let held = try ItemCache.open(session: s, copy)
        XCTAssertEqual(OneItem.item(held)?.password, "old")

        let same = try s.pullItems(vaultId: vault, since: copy.revision)
        XCTAssertEqual(password(OneItem.decide(held: held, id: i, reply: .success(same))), "old")

        let rev2 = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("new"), baseRevision: rev)
        let delta = try s.pullItems(vaultId: vault, since: copy.revision)
        XCTAssertEqual(password(OneItem.decide(held: held, id: i, reply: .success(delta))), "new")

        // No answer in time: this fill has the copy; the late answer goes into it, so the next fill has the new one.
        XCTAssertEqual(password(OneItem.decide(held: held, id: i, reply: nil)), "old")
        XCTAssertTrue(ItemCache.apply(session: s, vaultId: vault, from: copy.revision, reply: delta))
        let next = try XCTUnwrap(ItemCache.sealed(vaultId: vault, itemId: i))
        XCTAssertEqual(OneItem.item(try ItemCache.open(session: s, next))?.password, "new")
        XCTAssertGreaterThan(next.revision, copy.revision)
        XCTAssertEqual(ItemCache.load(session: s, vaultId: vault)?.items.count, 2, "the other login stays")

        // Deleted elsewhere: not filled, and gone from the copy.
        _ = try s.deleteItem(vaultId: vault, itemId: i, baseRevision: rev2)
        let dead = try s.pullItems(vaultId: vault, since: next.revision)
        XCTAssertTrue(isGone(OneItem.decide(held: held, id: i, reply: .success(dead))))
        XCTAssertTrue(ItemCache.apply(session: s, vaultId: vault, from: next.revision, reply: dead))
        XCTAssertNil(ItemCache.sealed(vaultId: vault, itemId: i))
    }

    /// The copies alone give the list to a session that never listed its vaults; another account's session gets nothing.
    func testCopiesOpenWithoutListingTheVaults() throws {
        let (s, vault) = try session()
        _ = try s.saveItem(vaultId: vault, itemId: id(), itemJson: login("one"), baseRevision: 0)
        _ = try s.saveItem(vaultId: vault, itemId: id(), itemJson: login("two"), baseRevision: 0)
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        XCTAssertEqual(ItemCache.vaults(), [vault])
        XCTAssertEqual(ItemCache.revision(vaultId: vault), ItemCache.load(session: s, vaultId: vault)?.revision)
        let bytes = try Data(contentsOf: XCTUnwrap(ItemCache.fileURL(vault)))
        XCTAssertNil(bytes.range(of: Data("alpha.example".utf8)))

        let st = GroupStorage(root: dir.appendingPathComponent("local", isDirectory: true))
        let fresh = try PassSession.localOpenPassword(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "speed-test-pw-1234")
        XCTAssertEqual(ItemCache.loadAlone(session: fresh, vaultId: vault)?.items.count, 2)
        let other = try PassSession.localCreate(storage: GroupStorage(root: dir.appendingPathComponent("other", isDirectory: true)),
                                                fetch: URLSessionFetch(base: "http://localhost:1"), password: "speed-test-pw-1234", nowMs: 0)
        XCTAssertNil(ItemCache.loadAlone(session: other, vaultId: vault))
        ItemCache.forget(vaultId: vault)
        XCTAssertEqual(ItemCache.vaults(), [])
        XCTAssertNil(ItemCache.loadAlone(session: fresh, vaultId: vault))
    }

    /// Only the unlock's own question is skipped: the same request after it goes to the network.
    func testUnlockDoesNotAskTheServer() {
        let f = FillFetch(base: "http://localhost:1")
        func message() -> String? {
            do { _ = try f.request(method: "GET", path: "/v1/pass/vaults", body: nil, token: nil); return nil }
            catch FetchError.Network(let m) { return m } catch { return nil }
        }
        XCTAssertEqual(f.unlock { message() }, "asked later")
        XCTAssertNotEqual(message(), "asked later")
        XCTAssertNotNil(message())
    }

    /// A reply for an older copy never goes over a newer one.
    func testOldReplyDoesNotOverwriteANewerCopy() throws {
        let (s, vault) = try session()
        let i = id()
        let rev = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("one"), baseRevision: 0)
        let first = try ItemCache.pull(session: s, vaultId: vault, shown: nil)
        first.persist()
        let rev2 = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("two"), baseRevision: rev)
        let late = try s.pullItems(vaultId: vault, since: first.revision)
        _ = try s.saveItem(vaultId: vault, itemId: i, itemJson: login("three"), baseRevision: rev2)
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        XCTAssertFalse(ItemCache.apply(session: s, vaultId: vault, from: first.revision, reply: late))
        let now = try XCTUnwrap(ItemCache.sealed(vaultId: vault, itemId: i))
        XCTAssertEqual(OneItem.item(try ItemCache.open(session: s, now))?.password, "three")
    }

    /// No network fills the copy; a server that says no does not.
    func testErrors() {
        let held = login("held")
        func read(_ m: String) -> OneItem.Read { OneItem.decide(held: held, id: "i", reply: .failure(PassFfiError.Failed(message: m))) }
        XCTAssertEqual(password(read("network: offline")), "held")
        XCTAssertEqual(password(read("http 503: busy")), "held")
        XCTAssertEqual(password(read("http 429: slow down")), "held")
        XCTAssertEqual(password(read("http 402: no plan")), "held")
        XCTAssertEqual(password(read(#"http 403: {"error":"pass_sync_stopped"}"#)), "held")
        XCTAssertEqual(password(read(#"http 403: {"error":"pass_read_only"}"#)), "held")
        XCTAssertTrue(isRefused(read("http 401: signed out")))
        XCTAssertTrue(isGone(read("http 403: not a member")))
        XCTAssertTrue(isGone(read("http 404: no vault")))
        XCTAssertTrue(isGone(OneItem.decide(held: login("held", trashed: true), id: "i", reply: nil)))
    }

    /// The fill waits 300 ms at most for the server.
    func testWaitIsBounded() {
        XCTAssertLessThanOrEqual(OneItem.wait, 0.3)
        let r = OneItem.Reply(), t = Date()
        XCTAssertNil(r.value(within: OneItem.wait))
        XCTAssertLessThan(Date().timeIntervalSince(t), 1.0)
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.05) { r.set(.success("x")) }
        XCTAssertEqual(try r.value(within: 30)?.get(), "x", "an answer ends the wait")
    }
}
