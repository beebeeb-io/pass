import XCTest
@testable import Beebeeb_Pass

/// `FakePassServer` plus what an account session asks beside the vaults: who it is, the key proof, the members of a vault.
private final class AccountServer: HttpFetch, @unchecked Sendable {
    let vaults = FakePassServer()

    func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply {
        func ok(_ s: String) -> HttpReply { HttpReply(status: 200, body: s) }
        let id = "00000000-0000-4000-8000-000000000001"
        switch path {
        case "/v1/auth/me": return ok(#"{"user_id":"\#(id)","email":"anna@beebeeb.io"}"#)
        case "/v1/auth/key-proof/start":
            let nonce = Data(repeating: 5, count: 32).base64EncodedString(), point = Data([9] + [UInt8](repeating: 0, count: 31)).base64EncodedString()
            return ok(#"{"session_id":"\#(id)","account_id":"\#(id)","nonce":"\#(nonce)","server_public_key":"\#(point)"}"#)
        case "/v1/auth/key-proof/finish": return ok("{}")
        case _ where path.hasSuffix("/members"): return ok(#"{"members":[],"invites":[]}"#)
        default: return try vaults.request(method: method, path: path, body: body, token: token)
        }
    }
    func requestWithHeaders(method: String, path: String, body: String?, token: String?, headers: [String: String]) throws -> HttpReply {
        try request(method: method, path: path, body: body, token: token)
    }
    func requestBytes(method: String, path: String, body: Data?, contentType: String?, token: String?) throws -> HttpBytesReply {
        throw FetchError.Network(message: "unused")
    }
}

/// A real, open account session over `AccountServer`: the entry is really written. Only the calls that need the real sign-in
/// server (OPAQUE, the device link, the upgrade's copy) answer at once.
private final class RoadSession: PassSession, @unchecked Sendable {
    private let lock = NSLock()
    private var written = 0, made: [String] = []
    /// How many times the key entry was written or completed.
    var entryWrites: Int { lock.withLock { written } }
    /// Which account call the sign-up used.
    var accounts: [String] { lock.withLock { made } }

    override func ensureKeyEntry(words: String?, accountPassword: String?) throws -> KeyEntryInfo {
        defer { lock.withLock { written += 1 } }
        return try super.ensureKeyEntry(words: words, accountPassword: accountPassword)
    }
    override func signIn(email: String, password: String) throws -> SignInResult { .signedIn }
    override func unlockPassword(sealed: Data, password: String, sealedSession: Data, deviceId: String) throws {}
    override func unlockSealed(sealed: Data, password: String, addressKnown: Bool) throws {}
    override func sealSession(deviceId: String) throws -> Data { Data([1]) }
    override func linkStart(deviceName: String) throws -> String { #"{"link_id":"l","qr_svg_path":"M0","size":1,"code":"123456"}"# }
    override func linkPoll(linkId: String) throws -> String { "approved" }
    override func linkFinish(linkId: String, password: String) throws -> Data { Data([2]) }
    override func upgradeSignIn(email: String, password: String) throws -> SignInResult { .signedIn }
    override func upgradeFinalize(check: EraseGuard) throws {}
    override func createAccount(email: String, password: String, emailCode: String, apiBase: String) throws { lock.withLock { made.append("typed") } }
    override func createAccountGenerated(email: String, password: String, emailCode: String, apiBase: String) throws { lock.withLock { made.append("generated") } }
}

/// pass-ios-launch 153 (Guus 12-22: "Indeed dont save the password"): a password the person typed is never written into the
/// Beebeeb Pass entry, on any road; the words, the email and the user id still are. What Rust writes at the account's creation
/// is tested in the crate (`beebeeb-pass-uniffi/tests/key_entry_password.rs`).
@MainActor
final class KeyEntryPasswordTests: XCTestCase {
    private let store = KeyStore()
    private let typed = "correct horse battery staple"
    private var dir: URL!
    private var oldRoot: URL?
    private var oldEnabled: (() async -> Bool)!
    private var phrase = "", vault = ""
    private var s: RoadSession!
    private var app: AppModel!

    override func setUp() async throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("simulator only: these tests write and wipe the Pass keychain items")
        #endif
        store.wipe()
        oldEnabled = PasskeyIdentities.isEnabled
        PasskeyIdentities.isEnabled = { false }
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("key-entry-password-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)
        phrase = try LocalCreate.begin().words()
        let signedIn = try PassSession.withMasterKey(fetch: AccountServer(), masterKey: Data(repeating: 7, count: 32))
        try signedIn.unlockWithRecoveryPhrase(phrase: phrase)
        vault = try signedIn.createVault(name: "Personal", icon: "").id
        _ = try signedIn.listVaults()
        s = RoadSession(unsafeFromHandle: signedIn.uniffiCloneHandle())
        app = AppModel()
        app.session = s
    }

    override func tearDown() async throws {
        app = nil; s = nil
        store.wipe()
        ItemCache.root = oldRoot
        PasskeyIdentities.isEnabled = oldEnabled
        try? FileManager.default.removeItem(at: dir)
    }

    /// The fields of the one Beebeeb Pass entry on the server, once the road wrote it.
    private func entry(file: StaticString = #filePath, line: UInt = #line) async throws -> [String: String] {
        for _ in 0..<200 where s.entryWrites == 0 { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertGreaterThan(s.entryWrites, 0, "the road wrote no entry", file: file, line: line)
        let all = try Decode.items(try s.pullItems(vaultId: vault, since: 0), vault: vault).filter { $0.item.type == "account" }
        XCTAssertEqual(all.count, 1, "one entry", file: file, line: line)
        return Dictionary(uniqueKeysWithValues: (all.first?.item.fields ?? []).map { ($0.name, $0.value) })
    }

    private func assertNoTypedPassword(file: StaticString = #filePath, line: UInt = #line) async throws {
        let e = try await entry(file: file, line: line)
        XCTAssertNil(e["Password"], "the typed password is in the entry", file: file, line: line)
        XCTAssertEqual(e["Email"], "anna@beebeeb.io", file: file, line: line)
        XCTAssertFalse((e["User ID"] ?? "").isEmpty, file: file, line: line)
    }

    private func keepAccount() { store.save(sealed: Data([1]), session: Data([1]), email: "anna@beebeeb.io") }

    func testSignInOnAnIPhoneThatKeptTheKey() async throws {
        keepAccount()
        await app.signIn(email: "anna@beebeeb.io", password: typed)
        XCTAssertEqual(app.stage, .unlocked)
        try await assertNoTypedPassword()
    }

    func testSignInWithTheTwelveWords() async throws {
        app.email = "anna@beebeeb.io"; app.password = typed; app.stage = .recovery
        await app.finishWithPhrase(phrase)
        XCTAssertEqual(app.stage, .faceIdOffer)
        try await assertNoTypedPassword()
        let e = try await entry()
        XCTAssertEqual(e["Master key"], phrase, "the words are still written")
    }

    /// Back while the words are still checked: nothing of the account stays on this iPhone.
    func testBackWhileTheTwelveWordsAreCheckedKeepsNothing() async throws {
        app.email = "anna@beebeeb.io"; app.password = typed; app.stage = .recovery
        let check = Task { await app.finishWithPhrase(phrase) }
        while !app.busy { await Task.yield() }
        app.dropRunningSignIn()
        await check.value
        XCTAssertFalse(store.hasAccount)
        XCTAssertNil(app.error)
        XCTAssertEqual(app.stage, .recovery)
    }

    func testPasswordUnlock() async throws {
        keepAccount()
        app.stage = .locked
        await app.unlock(password: typed)
        XCTAssertEqual(app.stage, .unlocked)
        try await assertNoTypedPassword()
    }

    func testSignInWithAnotherDevice() async throws {
        await app.signInViaDevice(email: "anna@beebeeb.io", password: typed)
        try await assertNoTypedPassword()
        XCTAssertEqual(app.link?.phase, .approved)
    }

    func testTurnOnSyncWithAnExistingAccount() async throws {
        app.localUnlocked = true
        let m = UpgradeModel(app: app)
        await m.signIn(email: "anna@beebeeb.io", password: typed)
        await m.finalize()
        XCTAssertEqual(m.step, .done)
        try await assertNoTypedPassword()
    }

    /// Back while the sign-in of Turn on sync still runs: its answer moves no page. From then on only Cancel closes the page.
    func testBackDuringTheSignInOfTurnOnSyncStaysBack() async throws {
        app.localUnlocked = true
        let m = UpgradeModel(app: app)
        XCTAssertTrue(m.swipeCloses)
        m.start()
        let answer = Task { await m.signIn(email: "anna@beebeeb.io", password: typed) }
        while !m.busy { await Task.yield() }
        m.step = .intro
        await answer.value
        XCTAssertEqual(m.step, .intro)
        XCTAssertFalse(m.swipeCloses)
    }

    func testTurnOnSyncWithANewAccountAndATypedPassword() async throws {
        app.localUnlocked = true
        let m = UpgradeModel(app: app)
        m.startCreate()
        m.email = "anna@beebeeb.io"
        try await m.kitSetPassword(typed)
        await m.createRun()
        XCTAssertEqual(m.step, .done)
        XCTAssertEqual(s.accounts, ["typed"], "a typed password is never handed over as one Pass made")
        try await assertNoTypedPassword()
    }

    /// Until Guus says otherwise: a password that is in an entry already is neither removed nor replaced.
    func testAPasswordAlreadyInTheEntryStaysAsItIs() async throws {
        let base = PassSession(unsafeFromHandle: s.uniffiCloneHandle())
        _ = try base.ensureKeyEntry(words: nil, accountPassword: "saved-before")
        keepAccount()
        app.stage = .locked
        await app.unlock(password: typed)
        let e = try await entry()
        XCTAssertEqual(e["Password"], "saved-before")
    }
}
