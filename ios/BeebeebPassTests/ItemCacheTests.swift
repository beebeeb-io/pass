import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 25: the sealed item cache. A wrong list after unlock or a clear field on disk would be a data bug.
/// The session is a throwaway offline vault in a scratch directory: the same item seal and the same pull with `since`.
final class ItemCacheTests: XCTestCase {
    private var dir: URL!
    private var oldRoot: URL?

    override func setUp() {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("item-cache-tests-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)
    }

    override func tearDown() {
        ItemCache.root = oldRoot
        try? FileManager.default.removeItem(at: dir)
    }

    private func session(_ name: String = "local") throws -> (PassSession, String) {
        let st = GroupStorage(root: dir.appendingPathComponent(name, isDirectory: true))
        let s = try PassSession.localCreate(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "cache-test-pw-1234", nowMs: 0)
        let vault = try Decode.vaults(try s.listVaults()).first?.id ?? s.createVault(name: "Cache", icon: "").id
        return (s, vault)
    }

    private func login(_ title: String, user: String, password: String) -> String {
        let item: [String: Any] = ["type": "login", "title": title, "urls": ["https://\(title.lowercased()).example"], "created": 1, "updated": 1,
                                   "fields": [["id": "u", "name": "username", "kind": "text", "value": user],
                                              ["id": "p", "name": "password", "kind": "hidden", "value": password]]]
        return String(data: try! JSONSerialization.data(withJSONObject: item), encoding: .utf8)!
    }

    private func id() -> String { UUID().uuidString.lowercased() }
    private func server(_ s: PassSession, _ vault: String) throws -> [VaultItem] {
        ItemCache.sorted(try Decode.items(try s.pullItems(vaultId: vault, since: 0), vault: vault))
    }

    /// A change, a new item and a tombstone applied over the cached list give exactly the server's list, on screen and
    /// in the file the next unlock reads.
    func testChangeAndTombstoneOverCachedListGiveTheServersList() throws {
        let (s, vault) = try session()
        let keep = id(), edit = id(), drop = id()
        _ = try s.saveItem(vaultId: vault, itemId: keep, itemJson: login("Alpha", user: "anna", password: "pw-alpha-1"), baseRevision: 0)
        let editRev = try s.saveItem(vaultId: vault, itemId: edit, itemJson: login("Bravo", user: "bob", password: "pw-bravo-1"), baseRevision: 0)
        let dropRev = try s.saveItem(vaultId: vault, itemId: drop, itemJson: login("Charlie", user: "carol", password: "pw-charlie-1"), baseRevision: 0)

        XCTAssertNil(ItemCache.load(session: s, vaultId: vault), "no cache before the first pull")
        let first = try ItemCache.pull(session: s, vaultId: vault, shown: nil)
        first.persist()
        XCTAssertEqual(first.items.map(\.item.title), ["Alpha", "Bravo", "Charlie"])
        let cached = try XCTUnwrap(ItemCache.load(session: s, vaultId: vault))
        XCTAssertEqual(cached.items, first.items)
        XCTAssertEqual(cached.revision, first.revision)

        // Nothing new on the server: the shown list stays, no row comes back.
        let same = try ItemCache.pull(session: s, vaultId: vault, shown: cached)
        XCTAssertFalse(same.changed)
        XCTAssertEqual(try ItemCache.rows(try s.pullItems(vaultId: vault, since: cached.revision)).rows.count, 0)

        // A second client: one edit, one delete, one new item.
        let added = id()
        _ = try s.saveItem(vaultId: vault, itemId: edit, itemJson: login("Zulu", user: "bob-2", password: "pw-bravo-2"), baseRevision: editRev)
        _ = try s.deleteItem(vaultId: vault, itemId: drop, baseRevision: dropRev)
        _ = try s.saveItem(vaultId: vault, itemId: added, itemJson: login("Delta", user: "dave", password: "pw-delta-1"), baseRevision: 0)

        let delta = try ItemCache.rows(try s.pullItems(vaultId: vault, since: cached.revision))
        XCTAssertEqual(Set(delta.rows.map(\.id)), [edit, drop, added], "only the changed rows are pulled")
        let next = try ItemCache.pull(session: s, vaultId: vault, shown: cached)
        next.persist()
        let truth = try server(s, vault)
        XCTAssertTrue(next.changed)
        XCTAssertEqual(next.items, truth)
        XCTAssertEqual(next.items.map(\.item.title), ["Alpha", "Delta", "Zulu"])
        XCTAssertEqual(next.items.first { $0.id == edit }?.item.password, "pw-bravo-2")
        XCTAssertFalse(next.items.contains { $0.id == drop })

        // The file now holds the same list at the new revision (what the next unlock shows before any pull).
        let reread = try XCTUnwrap(ItemCache.load(session: s, vaultId: vault))
        XCTAssertEqual(reread.items, truth)
        XCTAssertEqual(reread.revision, next.revision)
        // And a pull with no list in memory (another vault, the identity write) gives the same.
        XCTAssertEqual(try ItemCache.pull(session: s, vaultId: vault, shown: nil).items, truth)
    }

    /// The file on disk has no title, user name, password or website in clear.
    func testCacheFileHoldsNoItemFieldInClear() throws {
        let (s, vault) = try session()
        _ = try s.saveItem(vaultId: vault, itemId: id(), itemJson: login("Zebrabank", user: "wilhelmina.visser", password: "S3cret-hunter-42"), baseRevision: 0)
        _ = try s.saveItem(vaultId: vault, itemId: id(), itemJson: login("Quokkamail", user: "quentin.okafor", password: "Tr0ub4dor-horse"), baseRevision: 0)
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        let url = try XCTUnwrap(ItemCache.fileURL(vault))
        let bytes = try Data(contentsOf: url)
        XCTAssertGreaterThan(bytes.count, 200)
        for clear in ["Zebrabank", "zebrabank", "wilhelmina", "S3cret-hunter-42", "Quokkamail", "quentin.okafor", "Tr0ub4dor-horse", "username", "password", "login", "example"] {
            XCTAssertNil(bytes.range(of: Data(clear.utf8)), "\(clear) is readable in the cache file")
            XCTAssertNil(bytes.range(of: clear.data(using: .utf16LittleEndian)!), "\(clear) is readable (UTF-16) in the cache file")
            XCTAssertNil(bytes.range(of: clear.data(using: .utf16BigEndian)!), "\(clear) is readable (UTF-16) in the cache file")
        }
        XCTAssertEqual(ItemCache.load(session: s, vaultId: vault)?.items.count, 2, "and it still opens")
    }

    /// A cache another key sealed, a damaged file and a locked session all give nil (the caller pulls everything);
    /// sign-out leaves no file, and a write that was still running at sign-out is dropped.
    func testForeignDamagedAndClearedCache() throws {
        let (s, vault) = try session()
        _ = try s.saveItem(vaultId: vault, itemId: id(), itemJson: login("Alpha", user: "anna", password: "pw-alpha-1"), baseRevision: 0)
        let pulled = try ItemCache.pull(session: s, vaultId: vault, shown: nil)
        pulled.persist()
        let url = try XCTUnwrap(ItemCache.fileURL(vault))

        let (other, _) = try session("other")
        XCTAssertNil(ItemCache.load(session: other, vaultId: vault), "another account's key does not open it")
        s.lock()
        XCTAssertNil(ItemCache.load(session: s, vaultId: vault), "a locked session does not open it")

        try Data("not a cache".utf8).write(to: url)
        XCTAssertNil(ItemCache.load(session: other, vaultId: vault))

        ItemCache.clear()
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.deletingLastPathComponent().path), "no cache directory after sign-out")
        pulled.persist()   // started before the sign-out
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path), "a late write does not bring the file back")
    }
}
