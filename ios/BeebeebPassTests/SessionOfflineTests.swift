import CryptoKit
import XCTest
@testable import Beebeeb_Pass

/// A Pass server in memory: vaults, items with revisions and tombstones. It can lose the network or refuse the session.
final class FakePassServer: HttpFetch, @unchecked Sendable {
    enum Mode { case online, offline, refused(String) }
    private struct Item { var revision: Int; var ciphertext: String? }
    private struct Vault { var wrapped: String; var meta: String; var revision: Int; var items: [String: Item] }
    private let lock = NSLock()
    private var state: Mode = .online
    private var vaults: [String: Vault] = [:]
    private var calls: [String] = []
    private var nextLater = 0

    var mode: Mode { get { lock.withLock { state } } set { lock.withLock { state = newValue } } }
    var log: [String] { lock.withLock { calls } }
    /// That many next `GET /v1/pass/vaults` answer "no network".
    var later: Int { get { lock.withLock { nextLater } } set { lock.withLock { nextLater = newValue } } }

    func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply {
        try lock.withLock {
            calls.append(method + " " + path)
            if method == "GET", URLComponents(string: path)?.path == "/v1/pass/vaults", nextLater > 0 {
                nextLater -= 1
                throw FetchError.Network(message: "The Internet connection appears to be offline.")
            }
            switch state {
            case .offline: throw FetchError.Network(message: "The Internet connection appears to be offline.")
            case .refused(let b): return HttpReply(status: 401, body: b)
            case .online: return try answer(method, path, body)
            }
        }
    }

    private func answer(_ method: String, _ path: String, _ body: String?) throws -> HttpReply {
        func ok(_ o: Any) throws -> HttpReply { HttpReply(status: 200, body: String(decoding: try JSONSerialization.data(withJSONObject: o), as: UTF8.self)) }
        let b = body.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] } ?? [:]
        let url = URLComponents(string: path)!
        let parts = url.path.split(separator: "/").map(String.init)   // v1 pass vaults <vault> items <item>
        guard parts.starts(with: ["v1", "pass", "vaults"]) else { return HttpReply(status: 404, body: "{}") }
        if parts.count == 3, method == "GET" {
            return try ok(["vaults": vaults.sorted { $0.key < $1.key }.map { ["id": $0.key, "role": "owner", "wrapped_key": $0.value.wrapped, "encrypted_meta": $0.value.meta, "revision": $0.value.revision] as [String: Any] }])
        }
        if parts.count == 3, method == "POST", let id = b["id"] as? String {
            vaults[id] = Vault(wrapped: b["wrapped_key"] as! String, meta: b["encrypted_meta"] as! String, revision: 1, items: [:])
            return try ok(["revision": 1])
        }
        guard parts.count >= 5, parts[4] == "items", var v = vaults[parts[3]] else { return HttpReply(status: 404, body: "{}") }
        if parts.count == 5, method == "GET" {
            let since = url.queryItems?.first { $0.name == "since" }?.value.flatMap(Int.init) ?? 0
            let rows = v.items.filter { $0.value.revision > since }.map { i -> [String: Any] in
                ["id": i.key, "revision": i.value.revision, "deleted": i.value.ciphertext == nil, "ciphertext": i.value.ciphertext ?? NSNull()]
            }
            return try ok(["revision": v.revision, "items": rows])
        }
        guard parts.count == 6 else { return HttpReply(status: 404, body: "{}") }
        v.revision += 1
        v.items[parts[5]] = Item(revision: v.revision, ciphertext: method == "DELETE" ? nil : b["ciphertext"] as? String)
        vaults[parts[3]] = v
        return try ok(["revision": v.revision])
    }

    func requestWithHeaders(method: String, path: String, body: String?, token: String?, headers: [String: String]) throws -> HttpReply {
        try request(method: method, path: path, body: body, token: token)
    }
    func requestBytes(method: String, path: String, body: Data?, contentType: String?, token: String?) throws -> HttpBytesReply {
        throw FetchError.Network(message: "unused")
    }
}

/// pass-ios-launch 146: what an ended session, a lost network and a lock leave on the iPhone. A wiped key or an old password
/// here costs the person their passwords. Simulator only: the tests write and wipe the Pass keychain items.
@MainActor
final class SessionOfflineTests: XCTestCase {
    private let store = KeyStore()
    private let password = "correct horse battery staple"
    private var dir: URL!
    private var oldRoot: URL?
    private var oldEnabled: (() async -> Bool)!
    private var server: FakePassServer!
    private var other: PassSession!    // the same account on another device
    private var vault = ""
    private let bank = UUID().uuidString.lowercased(), mail = UUID().uuidString.lowercased()

    override func setUp() async throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("simulator only: these tests write and wipe the Pass keychain items")
        #endif
        store.wipe()
        oldEnabled = PasskeyIdentities.isEnabled
        PasskeyIdentities.isEnabled = { false }
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("session-offline-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)

        server = FakePassServer()
        let master = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
        other = try PassSession.withMasterKey(fetch: server, masterKey: master)
        vault = try other.createVault(name: "Personal", icon: "").id
        _ = try other.listVaults()
        _ = try other.saveItem(vaultId: vault, itemId: bank, itemJson: login("Bank", "first-password"), baseRevision: 0)
        _ = try other.saveItem(vaultId: vault, itemId: mail, itemJson: login("Mail", "mail-password"), baseRevision: 0)
        // The session seal (persist.rs `seal_session`): AES-256-GCM, key = HKDF-SHA256(master, info), aad = device id.
        let key = HKDF<SHA256>.deriveKey(inputKeyMaterial: SymmetricKey(data: master), salt: Data(),
                                         info: Data("beebeeb/pass/web-session/v1".utf8), outputByteCount: 32)
        let sealed = try AES.GCM.seal(Data("token-1".utf8), using: key, authenticating: Data(store.deviceId.utf8)).combined!
        store.save(sealed: try other.sealMasterKey(password: password), session: sealed, email: "anna@beebeeb.io")
    }

    override func tearDown() async throws {
        store.wipe()
        ItemCache.root = oldRoot
        PasskeyIdentities.isEnabled = oldEnabled
        try? FileManager.default.removeItem(at: dir)
        AttachmentFiles.discardAll()
    }

    private func login(_ title: String, _ password: String) -> String {
        let item: [String: Any] = ["type": "login", "title": title, "urls": ["https://example.eu"], "created": 1, "updated": 1,
                                   "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                                              ["id": "p", "name": "password", "kind": "hidden", "value": password]]]
        return String(decoding: try! JSONSerialization.data(withJSONObject: item), as: UTF8.self)
    }

    /// The app as after a relaunch: a new model with nothing in memory, over the fake server.
    private func launch() -> AppModel {
        VaultIndex.shared.clear()
        let m = AppModel()
        m.session = PassSession.signedOut(fetch: server)
        return m
    }

    private func passwords(_ m: AppModel) -> [String: String] {
        Dictionary(uniqueKeysWithValues: m.items.map { ($0.item.title, $0.item.password ?? "") })
    }

    /// Waits for the writes the list starts after it is on screen.
    private func settle(_ what: String, _ done: () -> Bool) async throws {
        for _ in 0..<100 where !done() { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertTrue(done(), what)
    }

    private func unlockedOnline() async throws -> AppModel {
        let m = launch()
        await m.unlock(password: password)
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertEqual(passwords(m), ["Bank": "first-password", "Mail": "mail-password"])
        let cache = try XCTUnwrap(ItemCache.fileURL(vault))
        try await settle("the item copy is written") { FileManager.default.fileExists(atPath: cache.path) }
        return m
    }

    // MARK: "About 30 days after sign-in, the next unlock silently signs the person out"

    func testAnExpiredSessionKeepsTheKeyAndThePasswordsOpen() async throws {
        let first = try await unlockedOnline()
        first.lock()
        server.mode = .refused(#"{"error":"unauthorized"}"#)
        let m = launch()
        await m.unlock(password: password)
        XCTAssertNotNil(store.sealed, "the sealed master key stays")
        XCTAssertNotNil(store.sealedSession)
        XCTAssertEqual(m.stage, .unlocked, "the vault opens")
        XCTAssertEqual(passwords(m), ["Bank": "first-password", "Mail": "mail-password"])
        XCTAssertNotNil(ItemCache.fileURL(vault).flatMap { try? Data(contentsOf: $0) }, "the offline copy stays")
    }

    func testARevokedDeviceIsWiped() async throws {
        let first = try await unlockedOnline()
        first.lock()
        server.mode = .refused(#"{"error":"device_revoked"}"#)
        let m = launch()
        await m.unlock(password: password)
        XCTAssertEqual(m.stage, .signedOut)
        XCTAssertFalse(store.hasAccount)
        XCTAssertFalse(FileManager.default.fileExists(atPath: try XCTUnwrap(ItemCache.root).path), "no copy stays")
    }

    func testAnEndedSessionIsReadOnlyAndAsksToSignIn() async throws {
        let first = try await unlockedOnline()
        first.lock()
        server.mode = .refused(#"{"error":"unauthorized"}"#)
        let m = launch()
        await m.unlock(password: password)
        XCTAssertTrue(m.readOnly && m.askSignIn && store.sessionEnded)
        XCTAssertNil(m.error)
        server.mode = .online   // even with a server that would take it, this session writes nothing
        let calls = server.log.count, s = m.session, v = vault, id = bank, json = login("Bank", "changed")
        let saved: UInt64? = await m.run { _ = try s.saveItem(vaultId: v, itemId: id, itemJson: json, baseRevision: 2); return 1 }
        XCTAssertNil(saved)
        XCTAssertEqual(m.error, AppModel.sessionEndedCopy)
        XCTAssertEqual(server.log.count, calls)
        m.lock()
        XCTAssertEqual(m.stage, .locked)
        XCTAssertTrue(m.sessionEnded, "the lock screen says it")
        XCTAssertFalse(m.readOnly)
        let again = launch()
        XCTAssertTrue(again.sessionEnded, "after a relaunch too")
        await again.unlock(password: password)   // the server takes the session after all: a normal vault again
        XCTAssertEqual(again.stage, .unlocked)
        XCTAssertFalse(again.readOnly || again.askSignIn || again.sessionEnded || store.sessionEnded)
    }

    func testARefusalWhileOpenKeepsTheVaultAndAsksOnce() async throws {
        let m = try await unlockedOnline()
        server.mode = .refused(#"{"error":"unauthorized"}"#)
        await m.loadVaults()
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertTrue(m.askSignIn && m.sessionEnded && store.sessionEnded)
        XCTAssertNil(m.error)
        XCTAssertEqual(passwords(m), ["Bank": "first-password", "Mail": "mail-password"])
        m.askSignIn = false   // "Not now"
        await m.loadVaults()
        XCTAssertFalse(m.askSignIn)
        XCTAssertNil(m.error)
        m.lock()
        XCTAssertTrue(m.sessionEnded, "the lock screen says it")
        await m.unlock(password: password)
        XCTAssertTrue(m.readOnly)
        XCTAssertEqual(passwords(m), ["Bank": "first-password", "Mail": "mail-password"])
    }

    func testARevocationWhileOpenWipes() async throws {
        let m = try await unlockedOnline()
        server.mode = .refused(#"{"error":"device_revoked"}"#)
        await m.loadVaults()
        XCTAssertEqual(m.stage, .signedOut)
        XCTAssertFalse(store.hasAccount)
        XCTAssertFalse(FileManager.default.fileExists(atPath: try XCTUnwrap(ItemCache.root).path))
    }

    func testLeavingTheNewSignInKeepsTheAccount() async throws {
        let first = try await unlockedOnline()
        first.lock()
        server.mode = .refused(#"{"error":"unauthorized"}"#)
        let m = launch()
        m.seam.detect = { _ in nil }
        await m.unlock(password: password)
        m.signInAgain()
        XCTAssertEqual(m.stage, .signedOut)
        XCTAssertTrue(m.showSignIn)
        m.stage = .recovery
        await m.signOut()   // Back on the 12-word step
        XCTAssertEqual(m.stage, .locked)
        XCTAssertTrue(m.sessionEnded && store.sessionEnded)
        XCTAssertNotNil(store.sealed)
        await m.unlock(password: password)
        XCTAssertEqual(passwords(m), ["Bank": "first-password", "Mail": "mail-password"])
        await m.signOut()   // a real sign-out wipes, on an ended session too
        XCTAssertEqual(m.stage, .signedOut)
        XCTAssertFalse(store.hasAccount || store.sessionEnded)
        XCTAssertFalse(FileManager.default.fileExists(atPath: try XCTUnwrap(ItemCache.root).path))
    }

    func testAnotherAccountTakesNothingOver() async throws {
        let m = try await unlockedOnline()
        m.lock()
        try store.linkedEnable { _ in Data([1]) }
        store.markSessionEnded()
        let sealed = try XCTUnwrap(store.sealed), session = try XCTUnwrap(store.sealedSession)
        store.savePeers(Data([2]))
        store.save(sealed: sealed, session: session, email: "Anna@beebeeb.io")
        XCTAssertFalse(store.sessionEnded, "a new sign-in ends it")
        XCTAssertNil(store.sealedLinked, "one way in")
        XCTAssertNotNil(store.peers, "the same account keeps its pins")
        XCTAssertTrue(FileManager.default.fileExists(atPath: try XCTUnwrap(VaultRowsCache.fileURL).path))
        store.save(sealed: sealed, session: session, email: "bob@beebeeb.io")
        XCTAssertNil(store.peers)
        XCTAssertFalse(FileManager.default.fileExists(atPath: try XCTUnwrap(ItemCache.root).path), "no copy of the first account stays")
    }

    // MARK: "Synced account with no network: unlock shows no passwords and AutoFill fails"

    func testNoNetworkAfterARelaunchStillShowsTheVaults() async throws {
        let first = try await unlockedOnline()
        first.lock()
        server.mode = .offline
        let m = launch()
        await m.unlock(password: password)
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertEqual(m.vaults.map(\.name), ["Personal"])
        XCTAssertEqual(passwords(m), ["Bank": "first-password", "Mail": "mail-password"])
    }

    func testTheKeptVaultRowsHoldNoName() async throws {
        let m = try await unlockedOnline()
        let file = try XCTUnwrap(VaultRowsCache.fileURL)
        let text = String(decoding: try Data(contentsOf: file), as: UTF8.self)
        XCTAssertTrue(text.contains(vault), "it is the vault list")
        XCTAssertFalse(text.contains("Personal"), "with the names sealed")
        await m.signOut()
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))
    }

    // MARK: "Going offline while unlocked puts old passwords and deleted items back"

    func testGoingOfflineKeepsTheNewerPasswordAndTheDeletion() async throws {
        let m = try await unlockedOnline()
        _ = try m.session.syncVault(vaultId: vault)   // what the health report does: the session's own copy is now at this revision
        _ = try other.saveItem(vaultId: vault, itemId: bank, itemJson: login("Bank", "second-password"), baseRevision: 2)
        _ = try other.deleteItem(vaultId: vault, itemId: mail, baseRevision: 3)
        await m.loadVaults()
        XCTAssertEqual(passwords(m), ["Bank": "second-password"])
        let s = m.session, v = vault
        try await settle("the item copy has the change") { ItemCache.load(session: s, vaultId: v)?.items.map(\.item.password) == ["second-password"] }

        server.mode = .offline
        await m.loadVaults()
        XCTAssertEqual(passwords(m), ["Bank": "second-password"], "on screen")
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertEqual(ItemCache.load(session: s, vaultId: v)?.items.map(\.item.password), ["second-password"], "in the copy AutoFill reads")
    }

    // MARK: "Drive-linked or device-link account is stuck on the lock screen once the iPhone passcode is turned off"

    func testLinkedAccountWithThePasscodeTurnedOffSignsInAgain() {
        guard case .gone = KeyStore.linkedOutcome(.passcodeNotSet) else { return XCTFail("the lock screen would only say Face ID failed") }
        guard case .cancelled = KeyStore.linkedOutcome(.userCancel) else { return XCTFail("a cancel is a cancel") }
        guard case .failed = KeyStore.linkedOutcome(.biometryLockout) else { return XCTFail("a lockout can be tried again") }
    }

    // MARK: "A pending purchase approved during account creation or Turn on sync never turns sync on"

    func testAPurchaseApprovedDuringSignUpIsDelivered() throws {
        store.wipe()
        let m = AppModel()
        m.stage = .signUp
        XCTAssertEqual(m.plans.canDeliver?(), false, "nobody is signed in yet")
        _ = try? m.fetch.request(method: "GET", path: "/v1/none", body: nil, token: "token-1")   // the new account's session spoke to the server
        XCTAssertEqual(m.plans.canDeliver?(), true, "while the account is being created")
        m.localUnlocked = true; m.stage = .unlocked
        XCTAssertEqual(m.plans.canDeliver?(), true, "while the offline vault waits for its plan")
        m.lock()
        XCTAssertEqual(m.plans.canDeliver?(), false, "a locked app has no session to send it with")
    }

    // MARK: "A decrypted attachment stays on the iPhone after auto-lock, app kill and sign-out"

    private func openedAttachment() throws -> URL { try AttachmentFiles.write(Data("passport".utf8), name: "passport.pdf") }

    func testLockRemovesAnOpenedAttachment() async throws {
        let m = try await unlockedOnline()
        let f = try openedAttachment()
        m.lock()
        XCTAssertFalse(FileManager.default.fileExists(atPath: f.path))
    }

    func testLaunchSignOutAndVaultRemovalRemoveAnOpenedAttachment() async throws {
        var f = try openedAttachment()   // left by a killed app
        let m = launch()
        XCTAssertFalse(FileManager.default.fileExists(atPath: f.path), "launch")
        f = try openedAttachment()
        await m.signOut()
        XCTAssertFalse(FileManager.default.fileExists(atPath: f.path), "sign-out")
        m.localUnlocked = true; m.stage = .unlocked
        f = try openedAttachment()
        m.didRemoveLocalVault()
        XCTAssertFalse(FileManager.default.fileExists(atPath: f.path), "offline vault removed")
        f = try openedAttachment()
        await m.handOffToLocal()
        XCTAssertFalse(FileManager.default.fileExists(atPath: f.path), "go offline")
    }

    // MARK: "The list is there right after Face ID, on any line"

    func testAnUnlockShowsTheKeptListAndThenTheNews() async throws {
        let first = try await unlockedOnline()
        first.lock()
        _ = try other.saveItem(vaultId: vault, itemId: bank, itemJson: login("Bank", "second-password"), baseRevision: 2)
        server.later = 2
        let m = launch()
        await m.unlock(password: password)
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertNil(m.error)
        try await settle("the server's news is on screen") { passwords(m) == ["Bank": "second-password", "Mail": "mail-password"] }
        XCTAssertEqual(passwords(m), ["Bank": "second-password", "Mail": "mail-password"])
    }

    func testAKeptListOfAnEndedSessionAsksToSignIn() async throws {
        let first = try await unlockedOnline()
        first.lock()
        server.mode = .refused(#"{"error":"unauthorized"}"#)
        server.later = 2
        let m = launch()
        await m.unlock(password: password)
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertTrue(m.askSignIn)
        XCTAssertEqual(passwords(m), ["Bank": "first-password", "Mail": "mail-password"], "the kept list stands")
    }

    func testAKeptListOfASignedOutDeviceIsWiped() async throws {
        let first = try await unlockedOnline()
        first.lock()
        server.mode = .refused(#"{"error":"device_revoked"}"#)
        server.later = 2
        let m = launch()
        await m.unlock(password: password)
        XCTAssertEqual(m.stage, .signedOut)
        XCTAssertFalse(store.hasAccount)
        XCTAssertFalse(FileManager.default.fileExists(atPath: try XCTUnwrap(ItemCache.root).path), "no copy stays")
    }

    func testUnlockingAsksNothing() {
        let f = URLSessionFetch(base: "http://localhost:1")
        func refusal(_ work: () throws -> HttpReply) -> String? {
            do { _ = try work(); return nil }
            catch let e as FetchError {
                if case .Network(let m) = e { return m }
                return nil
            } catch { return nil }
        }
        let list = { try f.request(method: "GET", path: "/v1/pass/vaults", body: nil, token: "token-1") }
        XCTAssertNotEqual(refusal(list), "asked later", "outside the unlock the list is asked")
        XCTAssertEqual(f.unlock { refusal(list) }, "asked later", "inside the unlock the list is not asked")
        XCTAssertNotEqual(try f.unlock { refusal { try f.request(method: "GET", path: "/v1/pass/vaults/" + vault + "/items", body: nil, token: "token-1") } }, "asked later", "an item read goes out")
        XCTAssertNotEqual(try f.unlock { refusal { try f.request(method: "POST", path: "/v1/pass/vaults", body: "{}", token: "token-1") } }, "asked later", "a write goes out")
        XCTAssertEqual(f.unlock { 7 }, 7)
    }
}
