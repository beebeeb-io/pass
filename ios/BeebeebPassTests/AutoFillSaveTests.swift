import AuthenticationServices
import XCTest
@testable import Beebeeb_Pass

/// Wave 10 review fixes A1 and A3: a login or passkey the extension saves goes into a vault the account owns, and a
/// save request never overwrites a login with another user name. Made-up data only.
final class AutoFillSaveTests: XCTestCase {
    // MARK: A1, the role listVaults carries

    func testRoleDecodes() throws {
        let json = """
        [{"id":"v1","name":"Personal","icon":null,"role":"owner"},
         {"id":"v2","name":"Team","icon":"users","role":"viewer"},
         {"id":"v3","name":"Old"}]
        """
        let vaults = try Decode.vaults(json)
        XCTAssertEqual(vaults.map(\.role), ["owner", "viewer", nil])
        XCTAssertEqual(vaults.map(\.id), ["v1", "v2", "v3"])
    }

    func testRoleDefaultsToNilInCode() {
        XCTAssertNil(VaultInfo(id: "v", name: "n", icon: nil).role)
    }

    func testOwnedVaultSkipsASharedVaultListedFirst() throws {
        let json = """
        [{"id":"shared-1","name":"Their vault","role":"manager"},
         {"id":"shared-2","name":"Their other vault","role":"editor"},
         {"id":"mine","name":"Personal","role":"owner"},
         {"id":"mine-2","name":"Work","role":"owner"}]
        """
        XCTAssertEqual(try Decode.ownedVault(json)?.id, "mine")
    }

    func testNoOwnedVaultIsNilNeverAShared() throws {
        let shared = """
        [{"id":"s1","name":"A","role":"manager"},{"id":"s2","name":"B","role":"editor"},
         {"id":"s3","name":"C","role":"viewer"},{"id":"s4","name":"D"}]
        """
        XCTAssertNil(try Decode.ownedVault(shared))
        XCTAssertNil(try Decode.ownedVault("[]"))
    }

    func testOwnedVaultThrowsOnBadJson() {
        XCTAssertThrowsError(try Decode.ownedVault("not json"))
    }

    // MARK: A3, which login a save request touches

    private func login(_ id: String, _ user: String, _ password: String = "old-made-up") -> AFItem {
        AFItem(id: id, title: "Example \(id)", user: user, password: password, urls: ["example.com"])
    }

    func testUnknownUserWithSeveralLoginsIsANewLogin() {
        let matches = [login("1", "anna"), login("2", "admin")]
        XCTAssertEqual(AutoFillModel.saveChoice(matches: matches, user: "bram", password: "new-made-up"), .new)
    }

    func testUnknownUserWithOneLoginIsANewLogin() {
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [login("1", "anna")], user: "bram", password: "new-made-up"), .new)
    }

    func testEmptyUserWithSeveralLoginsKeepsThePickList() {
        let matches = [login("1", "anna"), login("2", "admin")]
        XCTAssertEqual(AutoFillModel.saveChoice(matches: matches, user: "", password: "new-made-up"), .pick(matches))
    }

    func testMatchingUserKeepsTheConfirmStep() {
        let matches = [login("1", "anna"), login("2", "admin")]
        XCTAssertEqual(AutoFillModel.saveChoice(matches: matches, user: "Admin", password: "new-made-up"), .confirm(matches[1]))
    }

    func testEmptyUserWithOneLoginConfirms() {
        let only = login("1", "anna")
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [only], user: "", password: "new-made-up"), .confirm(only))
    }

    func testNoLoginForTheSiteIsANewLogin() {
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [], user: "anna", password: "new-made-up"), .new)
    }

    func testSamePasswordAlreadySavedWritesNothing() {
        let matches = [login("1", "anna", "new-made-up"), login("2", "admin")]
        XCTAssertEqual(AutoFillModel.saveChoice(matches: matches, user: "anna", password: "new-made-up"), .done)
        // The same password under another user name is not "already saved" for this one.
        XCTAssertEqual(AutoFillModel.saveChoice(matches: matches, user: "admin", password: "new-made-up"), .confirm(matches[1]))
    }

    final class MemStore: AutoFillModel.GeneratedLedger.Store {
        var data: Data?
        var writes = 0
        func load() -> Data? { data }
        func save(_ d: Data?) { data = d; writes += 1 }
    }

    // pass-ios-autofill-save-07: generate -> generatedPasswordFilled -> submit(username) is one login
    func testGeneratedSequenceIsOneLogin() {
        let st = MemStore()
        let page = SitePage(host: "example.com", path: "")
        let p = "made-up-Gen#rated1"
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [], user: "", password: p), .new)
        AutoFillModel.GeneratedLedger.remember(page: page, password: p, vault: "v", id: "1", in: st)
        XCTAssertEqual(AutoFillModel.GeneratedLedger.recall(page: page, password: p, in: st)?.id, "1")
        let stub = AFItem(id: "1", title: "", user: "", password: p, urls: [], vaultId: "v", hasCode: false)
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [], user: "", password: p, remembered: stub), .done)
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [], user: "alice", password: p, remembered: stub), .fillUser(stub))
        XCTAssertNil(AutoFillModel.GeneratedLedger.recall(page: SitePage(host: "other.com", path: ""), password: p, in: st))
        XCTAssertNil(AutoFillModel.GeneratedLedger.recall(page: page, password: p, now: Date().addingTimeInterval(7200), in: st))
    }

    // pass-ios-autofill-save-09
    func testSecondUserNameWithSamePasswordIsAnotherLogin() {
        let p = "made-up-Gen#rated1"
        let alice = AFItem(id: "1", title: "", user: "alice", password: p, urls: [], vaultId: "v", hasCode: false)
        // alice's login was named by her submit; bob with the same password never rewrites it
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [alice], user: "bob", password: p, remembered: alice), .new)
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [alice], user: "alice", password: p, remembered: alice), .done)
    }

    func testLedgerKeysOnOriginAndSkipsEmptyHost() {
        let st = MemStore()
        let p = "made-up-Gen#rated1"
        let a = SitePage(host: "example.com", path: "", scheme: "https", port: 443)
        let b = SitePage(host: "example.com", path: "", scheme: "https", port: 8443)
        AutoFillModel.GeneratedLedger.remember(page: a, password: p, vault: "v", id: "1", in: st)
        AutoFillModel.GeneratedLedger.remember(page: b, password: p, vault: "v", id: "2", in: st)
        XCTAssertEqual(AutoFillModel.GeneratedLedger.recall(page: a, password: p, in: st)?.id, "1")
        XCTAssertEqual(AutoFillModel.GeneratedLedger.recall(page: b, password: p, in: st)?.id, "2")
        let none = MemStore()
        let app = SitePage(host: "", path: "")
        AutoFillModel.GeneratedLedger.remember(page: app, password: p, vault: "v", id: "3", in: none)
        XCTAssertNil(none.data)
        XCTAssertNil(AutoFillModel.GeneratedLedger.recall(page: app, password: p, in: none))
    }

    func testLedgerPurgesExpiredAndForgets() {
        let st = MemStore()
        let a = SitePage(host: "a.com", path: ""), b = SitePage(host: "b.com", path: "")
        let t0 = Date()
        AutoFillModel.GeneratedLedger.remember(page: a, password: "p1", vault: "v", id: "1", now: t0, in: st)
        AutoFillModel.GeneratedLedger.remember(page: b, password: "p2", vault: "v", id: "2", now: t0.addingTimeInterval(7200), in: st)
        let raw = String(data: st.data ?? Data(), encoding: .utf8) ?? ""
        XCTAssertFalse(raw.contains("\"" + AutoFillModel.GeneratedLedger.key(origin: a.origin, password: "p1") + "\""))   // purged on the write
        XCTAssertNotNil(AutoFillModel.GeneratedLedger.recall(page: b, password: "p2", now: t0.addingTimeInterval(7200), in: st))
        AutoFillModel.GeneratedLedger.forget(page: b, password: "p2", now: t0.addingTimeInterval(7200), in: st)
        XCTAssertNil(st.data)
    }

    func testTypedPasswordMakesNoLedgerEntry() {
        // Only useGenerated remembers a password in the ledger. Pure check of the request shape:
        XCTAssertEqual(AutoFillModel.generatedRequest("x").user, "")
    }
}

/// 130, 147: which login a sign-up was just saved as. Made-up data only.
final class SaveMarkerTests: XCTestCase {
    private func suite() -> AutoFillSaveTests.MemStore { AutoFillSaveTests.MemStore() }
    private func isRecent(origin: String, password: String, user: String = "", now: Date = Date(), in d: AutoFillSaveTests.MemStore) -> Bool {
        SaveMarker.saved(origin: origin, password: password, user: user, now: now, in: d)?.same == true
    }

    func testMarkedSignUpIsRecentForTenMinutesOnly() {
        let d = suite(), t0 = Date(timeIntervalSince1970: 1_000_000)
        SaveMarker.mark(origin: "https://q-park.example", password: "pw-one", now: t0, in: d)
        XCTAssertTrue(isRecent(origin: "https://q-park.example", password: "pw-one", now: t0.addingTimeInterval(599), in: d))
        XCTAssertFalse(isRecent(origin: "https://q-park.example", password: "pw-one", now: t0.addingTimeInterval(601), in: d))
    }

    /// 141: the same or no user name is a duplicate; a user name the login does not have yet is not.
    func testUserNameDecidesWhatIsADuplicate() {
        let d = suite(), o = "https://a.example", p = "pw-one"
        func dup(_ user: String) -> Bool { isRecent(origin: o, password: p, user: user, in: d) }
        SaveMarker.mark(origin: o, password: p, vault: "v", id: "1", in: d)
        XCTAssertTrue(dup(""))
        XCTAssertFalse(dup("anna"))
        XCTAssertEqual(SaveMarker.saved(origin: o, password: p, in: d)?.named, false)
        SaveMarker.mark(origin: o, password: p, user: "anna", vault: "v", id: "1", in: d)
        XCTAssertTrue(dup("Anna"))
        XCTAssertTrue(dup(""))
        XCTAssertFalse(dup("bob"))
        // The same login marked again by a request without a user name still has its name.
        SaveMarker.mark(origin: o, password: p, vault: "v", id: "1", in: d)
        XCTAssertTrue(dup("anna"))
        XCTAssertEqual(SaveMarker.saved(origin: o, password: p, in: d)?.id, "1")
        XCTAssertEqual(SaveMarker.saved(origin: o, password: p, in: d)?.named, true)
    }

    func testAnotherPasswordOrSiteIsNotADuplicate() {
        let d = suite(), t0 = Date()
        SaveMarker.mark(origin: "https://a.example", password: "pw-one", now: t0, in: d)
        XCTAssertFalse(isRecent(origin: "https://a.example", password: "pw-two", now: t0, in: d))
        XCTAssertFalse(isRecent(origin: "https://b.example", password: "pw-one", now: t0, in: d))
        XCTAssertFalse(isRecent(origin: "https://a.example", password: "", now: t0, in: d))
    }

    func testNoPasswordIsStored() {
        let d = suite()
        SaveMarker.mark(origin: "https://a.example", password: "pw-secret-xyz", in: d)
        XCTAssertFalse(String(decoding: d.data ?? Data(), as: UTF8.self).contains("pw-secret-xyz"))
    }

    func testSaltChangesTheDigest() {
        XCTAssertNotEqual(SaveMarker.digest(salt: "s1", origin: "o", password: "p"),
                          SaveMarker.digest(salt: "s2", origin: "o", password: "p"))
    }
}

/// 141: one website sign-up as iOS sends it (the generated password filled, then the submit), run through the extension's own
/// model over a throwaway offline vault. Every request opens the vault afresh, as every launch of the extension does.
/// A sign-up that is not saved, saved twice, or that loses a user name is lost data. Made-up data only.
@available(iOS 26.2, *)
@MainActor
final class SaveSignUpTests: XCTestCase {
    private var dir: URL!
    private var oldRoot: URL?
    private var storage: GroupStorage!
    private var vault = ""
    /// A site of its own per test: the just-saved marker is shared by the whole app group.
    private var host = ""
    private let password = "made-up-Gen#rated1"
    private static let vaultPassword = "save-sign-up-pw-1234"

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("save-sign-up-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)
        host = "s" + UUID().uuidString.lowercased().prefix(8) + ".example"
        storage = GroupStorage(root: dir.appendingPathComponent("v", isDirectory: true))
        let s = try PassSession.localCreate(storage: storage, fetch: URLSessionFetch(base: "http://localhost:1"), password: Self.vaultPassword, nowMs: 0)
        vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first).id
        s.lock()
    }

    override func tearDown() async throws {
        ItemCache.root = oldRoot
        try? FileManager.default.removeItem(at: dir)
    }

    // MARK: what iOS sends, and what the extension then does

    private func request(_ user: String, event: ASSavePasswordRequest.Event = .formDidDisappear, path: String = "/signup") -> ASSavePasswordRequest {
        ASSavePasswordRequest(serviceIdentifier: ASCredentialServiceIdentifier(identifier: "https://\(host)\(path)", type: .URL),
                              credential: ASPasswordCredential(user: user, password: password), title: nil, sessionID: "s", event: event)
    }

    private func open() throws -> PassSession {
        let s = try PassSession.localOpenPassword(storage: storage, fetch: URLSessionFetch(base: "http://localhost:1"), password: Self.vaultPassword)
        _ = try s.listVaults()   // the session learns its vaults' keys
        return s
    }

    private final class Run { var ended = 0; var model: AutoFillModel! }

    /// The sheet of one request after its unlock, until it shows the outcome or a question. `cached`: the list comes from the
    /// app's sealed copy, as it does for an account, and that copy can be older than the vault.
    private func sheet(_ r: ASSavePasswordRequest, cached: Bool = false) async throws -> Run {
        let run = Run()
        let m = AutoFillModel(host: host, pick: { _, _ in }, cancel: {})
        m.path = "/signup"
        m.mode = .save
        m.saveRequest = AFSaveRequest(user: r.credential.user, password: r.credential.password, title: r.title,
                                      interactive: r.event != .generatedPasswordFilled, origin: r.serviceIdentifier.identifier)
        m.completeSave = { run.ended += 1 }
        run.model = m
        await m.adopt(try open(), cached: cached)
        try await settled(run)
        return run
    }

    private func settled(_ run: Run) async throws {
        for _ in 0..<200 where run.ended == 0 && run.model.phase == .loading { try await Task.sleep(for: .milliseconds(50)) }
    }

    private func logins() throws -> [(id: String, title: String, user: String, password: String)] {
        let s = try open()
        defer { s.lock() }
        return try PasskeyModel.rows(s).map { r in
            let f = r.item["fields"] as? [[String: Any]] ?? []
            func value(_ n: String) -> String { f.first { $0["name"] as? String == n }?["value"] as? String ?? "" }
            return (r.id, r.item["title"] as? String ?? "", value("username"), value("password"))
        }
    }

    private func assertSavedMoment(_ run: Run, user: String, line: UInt = #line) async throws {
        XCTAssertEqual(run.model.phase, .ready, line: line)
        XCTAssertEqual(run.model.saveStep, .saved, "the sheet must show Saved", line: line)
        XCTAssertEqual(run.model.savedEntry?.title, host, line: line)
        XCTAssertEqual(run.model.savedEntry?.user, user, line: line)
        XCTAssertEqual(run.ended, 0, "the request ends when the Saved moment closes, not before it shows", line: line)
        run.model.endSave()
        // The work after the save gets until 3 seconds after its start; then the request ends, once.
        for _ in 0..<100 where run.ended == 0 { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertEqual(run.ended, 1, line: line)
    }

    // MARK: (f) the user name left empty

    func testEmptyUserNameSignUpShowsSavedOnceAndAsksNothingAgain() async throws {
        let filled = request("", event: .generatedPasswordFilled)
        try await assertSavedMoment(sheet(filled), user: "")
        try await assertSavedMoment(sheet(request("")), user: "")
        try await assertSavedMoment(sheet(request("", path: "/welcome")), user: "")   // the page moved on after the submit
        let l = try logins()
        XCTAssertEqual(l.map(\.user), [""])
        XCTAssertEqual(l.map(\.password), [password])
    }

    /// The site has a login already. A generated password with no user name is a new login: nothing is asked, and the login that
    /// was there keeps its password, also when the list is old and only the vault itself holds it.
    private func emptyUserNameBesideAnotherLogin(cached: Bool) async throws {
        let s = try open()
        if cached { try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist() }
        let item = AutoFillModel.newLoginItem(req: AFSaveRequest(user: "anna", password: "anna-old-made-up", title: nil), page: SitePage(host: host, path: ""), now: 1)
        _ = try s.saveItemMerged(vaultId: vault, itemId: newId(), itemJson: try XCTUnwrap(PasskeyModel.json(item)))
        s.lock()
        try await assertSavedMoment(sheet(request("", event: .generatedPasswordFilled), cached: cached), user: "")
        let l = try logins().sorted { $0.user < $1.user }
        XCTAssertEqual(l.map(\.user), ["", "anna"])
        XCTAssertEqual(l.map(\.password), [password, "anna-old-made-up"], "anna's password is not overwritten")
        try await assertSavedMoment(sheet(request("bob"), cached: cached), user: "bob")
        XCTAssertEqual(try logins().map(\.user).sorted(), ["anna", "bob"])
    }

    func testEmptyUserNameBesideAnotherLoginIsANewLogin() async throws { try await emptyUserNameBesideAnotherLogin(cached: false) }
    func testEmptyUserNameNeverOverwritesALoginTheListLacks() async throws { try await emptyUserNameBesideAnotherLogin(cached: true) }

    // MARK: (a) a password that is saved already

    func testAlreadySavedShowsSavedWithTheLogin() async throws {
        let s = try open()
        let item = AutoFillModel.newLoginItem(req: AFSaveRequest(user: "anna", password: password, title: nil), page: SitePage(host: host, path: ""), now: 1)
        _ = try s.saveItemMerged(vaultId: vault, itemId: newId(), itemJson: try XCTUnwrap(PasskeyModel.json(item)))
        s.lock()
        try await assertSavedMoment(sheet(request("anna")), user: "anna")
        XCTAssertEqual(try logins().count, 1)
    }

    // MARK: (c) the user name comes later

    /// `cached`: the app's sealed copy of the list was made before the sign-up, so the login is not in it.
    private func userNameLater(cached: Bool) async throws {
        if cached {
            let s = try open()
            try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
            s.lock()
        }
        let first = try await sheet(request("", event: .generatedPasswordFilled), cached: cached)
        first.model.endSave()
        try await assertSavedMoment(sheet(request("anna@example.com"), cached: cached), user: "anna@example.com")
        let l = try logins()
        XCTAssertEqual(l.map(\.user), ["anna@example.com"], "one login, with the user name")
        XCTAssertEqual(l.map(\.password), [password])
    }

    func testUserNameSubmittedLaterIsAddedToTheLogin() async throws { try await userNameLater(cached: false) }
    func testUserNameSubmittedLaterIsAddedWhenTheListIsOld() async throws { try await userNameLater(cached: true) }

    /// The first save went through the item form (a typed password), the list is old: still one login.
    func testUserNameAfterASaveFromTheFormIsAddedWhenTheListIsOld() async throws {
        let s = try open()
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        s.lock()
        let first = try await sheet(request(""), cached: true)
        XCTAssertEqual(first.model.saveStep, .form)
        let form = try XCTUnwrap(first.model.saveForm), draft = try XCTUnwrap(first.model.saveDraft)
        let ok = await form.editorSave(draft)
        XCTAssertTrue(ok)
        try await assertSavedMoment(first, user: "")
        try await assertSavedMoment(sheet(request("anna"), cached: true), user: "anna")
        XCTAssertEqual(try logins().map(\.user), ["anna"])
    }

    /// The person typed another user name into the login in Pass before the submit: it is never overwritten.
    func testAUserNameAddedMeanwhileIsNotOverwritten() async throws {
        let s = try open()
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        s.lock()
        try await sheet(request("", event: .generatedPasswordFilled), cached: true).model.endSave()
        let e = try open()
        var row = try XCTUnwrap(try PasskeyModel.rows(e).first)
        var f = row.item["fields"] as? [[String: Any]] ?? []
        for i in f.indices where f[i]["name"] as? String == "username" { f[i]["value"] = "typed-in-pass" }
        row.item["fields"] = f
        row.item["updated"] = Int64(Date().timeIntervalSince1970 * 1000) + 1
        _ = try e.saveItemMerged(vaultId: vault, itemId: row.id, itemJson: try XCTUnwrap(PasskeyModel.json(row.item)))
        e.lock()
        XCTAssertEqual(try logins().map(\.user), ["typed-in-pass"])
        try await sheet(request("anna"), cached: true).model.endSave()
        XCTAssertEqual(try logins().map(\.user).sorted(), ["anna", "typed-in-pass"])
    }

    /// The login this sign-up was saved as was deleted: the person is asked to save again, never told it is saved.
    func testADeletedLoginIsNotShownAsSaved() async throws {
        AutoFillModel.GeneratedLedger.remember(page: SitePage(host: host, path: "/signup"), password: password, vault: vault, id: newId())
        XCTAssertNotNil(AutoFillModel.GeneratedLedger.recall(page: SitePage(host: host, path: "/signup"), password: password))
        let run = try await sheet(request(""))
        XCTAssertEqual(run.model.saveStep, .form)
        run.model.dropUnlocked()
    }

    // MARK: nothing readable outside the vault

    func testMarkerHoldsNoPasswordAndNoUserName() async throws {
        try await sheet(request("", event: .generatedPasswordFilled)).model.endSave()
        try await sheet(request("zz-user-name")).model.endSave()
        let all = String(describing: UserDefaults(suiteName: GroupStorage.groupId)?.dictionaryRepresentation() ?? [:])
        XCTAssertFalse(all.contains(password))
        XCTAssertFalse(all.contains("zz-user-name"))
    }
}

/// How many requests a save makes after the tap: a new login 3, an update 4, none of them the whole vault.
@MainActor
final class SaveRequestCountTests: XCTestCase {
    /// `FakePassServer` plus what an account session asks beside the vaults: who it is, the key proof, the members of a
    /// vault, and the past versions of a login.
    fileprivate final class Server: HttpFetch, @unchecked Sendable {
        let vaults = FakePassServer()

        func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply {
            func ok(_ s: String) -> HttpReply { HttpReply(status: 200, body: s) }
            let id = "00000000-0000-4000-8000-000000000001"
            if method == "GET", path.hasSuffix("/history") { return ok("[]") }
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

    private var dir: URL!
    private var oldRoot: URL?
    private var srv: Server!
    private var vault = ""
    private let host = "save-count.example"
    private let master = Data(repeating: 7, count: 32)

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("save-request-count-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)
        srv = Server()
        let s = try PassSession.withMasterKey(fetch: srv, masterKey: master)
        vault = try s.createVault(name: "Count", icon: "").id
        _ = try s.listVaults()
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        s.lock()
    }

    override func tearDown() async throws {
        ItemCache.root = oldRoot
        try? FileManager.default.removeItem(at: dir)
    }

    private func session() throws -> PassSession {
        let s = try PassSession.withMasterKey(fetch: srv, masterKey: master)
        _ = try s.listVaults()
        return s
    }

    private func itemJSON(password: String, updated: Int64) -> String {
        let item: [String: Any] = ["type": "login", "title": host, "urls": ["https://\(host)"], "created": 1, "updated": updated,
                                   "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                                              ["id": "p", "name": "password", "kind": "hidden", "value": password]]]
        return String(data: try! JSONSerialization.data(withJSONObject: item), encoding: .utf8)!
    }

    private func newLoginJSON(_ req: AFSaveRequest) throws -> String {
        let item = AutoFillModel.newLoginItem(req: req, page: SitePage(host: host, path: ""), now: Int64(Date().timeIntervalSince1970 * 1000))
        return try XCTUnwrap(PasskeyModel.json(item))
    }

    private func request(_ password: String) -> AFSaveRequest {
        AFSaveRequest(user: "anna", password: password, title: nil, interactive: true, origin: "https://\(host)")
    }

    private func serverPassword(_ s: PassSession, _ id: String) throws -> String {
        let items = try Decode.items(try s.pullItems(vaultId: vault, since: 0), vault: vault)
        let item = try XCTUnwrap(items.first { $0.id == id }?.item)
        return try XCTUnwrap(item.password)
    }

    // MARK: what a save asks the server

    func testANewLoginTakesThreeRequests() throws {
        let s = try session()
        defer { s.lock() }
        let req = request("new-made-up-pw")
        let login = try XCTUnwrap(UnsavedLogins.keep(session: s, vaultId: vault, itemId: newId(), json: try newLoginJSON(req), before: nil, asked: true))
        let mark = srv.vaults.log.count
        let id = try UnsavedLogins.write(session: s, vaultId: vault, login: login)
        let made = Array(srv.vaults.log.dropFirst(mark))
        XCTAssertEqual(made.count, 3, "one pull, the write, one read back: \(made)")
        XCTAssertEqual(made.filter { $0.hasPrefix("PUT ") }.count, 1)
        XCTAssertFalse(made.contains { $0.contains("since=0") }, "no whole vault: \(made)")
        XCTAssertEqual(try serverPassword(s, id), "new-made-up-pw")
    }

    func testAnUpdateTakesFourRequestsAndNoWholeVault() throws {
        let s = try session()
        defer { s.lock() }
        let id = newId(), now = Int64(Date().timeIntervalSince1970 * 1000)
        let old = itemJSON(password: "one-made-up-pw", updated: now)
        _ = try s.saveItemMerged(vaultId: vault, itemId: id, itemJson: old)
        let login = try XCTUnwrap(UnsavedLogins.keep(session: s, vaultId: vault, itemId: id,
                                                     json: itemJSON(password: "two-made-up-pw", updated: now + 1), before: old, asked: true))
        let mark = srv.vaults.log.count
        _ = try ItemCache.row(session: s, vaultId: vault, itemId: id)   // what the change reads before the write
        _ = try UnsavedLogins.write(session: s, vaultId: vault, login: login)
        let made = Array(srv.vaults.log.dropFirst(mark))
        XCTAssertEqual(made.count, 4, "read, read, write, read back: \(made)")
        XCTAssertEqual(made.filter { $0.hasPrefix("PUT ") }.count, 1)
        XCTAssertFalse(made.contains { $0.contains("since=0") }, "no whole vault: \(made)")
        XCTAssertEqual(try serverPassword(s, id), "two-made-up-pw")
    }

    func testAPasswordSetElsewhereMeanwhileStaysTheNewest() throws {
        let s = try session()
        defer { s.lock() }
        let id = newId(), now = Int64(Date().timeIntervalSince1970 * 1000)
        let old = itemJSON(password: "one-made-up-pw", updated: now)
        let rev = try s.saveItemMerged(vaultId: vault, itemId: id, itemJson: old)
        let login = try XCTUnwrap(UnsavedLogins.keep(session: s, vaultId: vault, itemId: id,
                                                     json: itemJSON(password: "form-made-up-pw", updated: now + 1), before: old, asked: true))
        // Another device sets a newer password while the form waits.
        let other = try session()
        _ = try other.saveItemEdit(vaultId: vault, itemId: id, itemJson: itemJSON(password: "elsewhere-made-up-pw", updated: now + 5000),
                                   baseJson: old, baseRevision: rev.revision)
        other.lock()
        _ = try? UnsavedLogins.write(session: s, vaultId: vault, login: login)
        XCTAssertEqual(try serverPassword(s, id), "elsewhere-made-up-pw", "the newer password set elsewhere is not overwritten")
    }

    func testAnEntryStaysWhenTheReadBackFails() throws {
        let s = try session()
        defer { s.lock() }
        let login = try XCTUnwrap(UnsavedLogins.keep(session: s, vaultId: vault, itemId: newId(),
                                                     json: try newLoginJSON(request("kept-made-up-pw")), before: nil, asked: true))
        srv.vaults.mode = .offline
        XCTAssertThrowsError(try UnsavedLogins.write(session: s, vaultId: vault, login: login))
        XCTAssertFalse(UnsavedLogins.waiting(session: s, vaultId: vault, login: login).isEmpty,
                       "the entry is kept until the password was read back from the vault")
    }
}

/// The question of a save is asked from the copies on this iPhone when the server says nothing, and what it says later still counts:
/// no login is written twice, and none is lost. Made-up data only.
@MainActor
final class SaveLateAnswerTests: XCTestCase {
    /// A line that answers nothing until it is opened; then everything that waited goes through.
    private final class SlowLine: HttpFetch, @unchecked Sendable {
        private let server: any HttpFetch
        private let gate = NSCondition()
        private var isOpen = false
        init(_ server: any HttpFetch) { self.server = server }
        func open() { gate.lock(); isOpen = true; gate.broadcast(); gate.unlock() }
        private func wait() { gate.lock(); while !isOpen { gate.wait() }; gate.unlock() }

        func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply {
            wait()
            return try server.request(method: method, path: path, body: body, token: token)
        }
        func requestWithHeaders(method: String, path: String, body: String?, token: String?, headers: [String: String]) throws -> HttpReply {
            wait()
            return try server.requestWithHeaders(method: method, path: path, body: body, token: token, headers: headers)
        }
        func requestBytes(method: String, path: String, body: Data?, contentType: String?, token: String?) throws -> HttpBytesReply {
            wait()
            return try server.requestBytes(method: method, path: path, body: body, contentType: contentType, token: token)
        }
    }

    private var dir: URL!
    private var oldRoot: URL?
    private var srv: SaveRequestCountTests.Server!
    private var line: SlowLine!
    private var vault = ""
    private var host = ""
    private let master = Data(repeating: 7, count: 32)

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("save-late-answer-" + UUID().uuidString, isDirectory: true)
        oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache", isDirectory: true)
        host = "l" + UUID().uuidString.lowercased().prefix(8) + ".example"
        srv = SaveRequestCountTests.Server()
        line = SlowLine(srv)
        let s = try PassSession.withMasterKey(fetch: srv, masterKey: master)
        vault = try s.createVault(name: "Late", icon: "").id
        s.lock()
    }

    override func tearDown() async throws {
        line.open()   // no request stays behind
        ItemCache.root = oldRoot
        try? FileManager.default.removeItem(at: dir)
    }

    private func session() throws -> PassSession {
        let s = try PassSession.withMasterKey(fetch: srv, masterKey: master)
        _ = try s.listVaults()
        return s
    }

    /// The copy of the vault and the vault list, as the app leaves them on the iPhone.
    private func keepCopies() throws {
        let s = try session()
        defer { s.lock() }
        try ItemCache.pull(session: s, vaultId: vault, shown: nil).persist()
        XCTAssertTrue(VaultRowsCache.save(from: s))
    }

    /// Another device saves this password for anna, in the login `id`.
    private func saveElsewhere(_ id: String, _ password: String) throws {
        let s = try session()
        defer { s.lock() }
        let item: [String: Any] = ["type": "login", "title": host, "urls": ["https://\(host)"], "created": 1,
                                   "updated": Int64(Date().timeIntervalSince1970 * 1000),
                                   "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                                              ["id": "p", "name": "password", "kind": "hidden", "value": password]]]
        _ = try s.saveItemMerged(vaultId: vault, itemId: id, itemJson: try XCTUnwrap(PasskeyModel.json(item)))
    }

    private func logins() throws -> [(id: String, user: String, password: String)] {
        let s = try session()
        defer { s.lock() }
        return try Decode.items(try s.pullItems(vaultId: vault, since: 0), vault: vault).map { ($0.id, $0.item.username ?? "", $0.item.password ?? "") }
    }

    /// The sheet of a save of anna's `password`, as it stands when the server did not answer in time.
    private func sheet(_ password: String, wait: TimeInterval = 15) async throws -> AutoFillModel {
        let m = AutoFillModel(host: host, pick: { _, _ in }, cancel: {})
        m.isLocal = false
        m.mode = .save
        m.saveWait = wait
        m.saveRequest = AFSaveRequest(user: "anna", password: password, title: nil, interactive: true, origin: "https://\(host)")
        m.completeSave = {}
        await m.adopt(try session(), cached: true, server: try PassSession.withMasterKey(fetch: line, masterKey: master))
        try await until { m.phase != .loading }
        return m
    }

    private func until(_ done: () -> Bool) async throws {
        for _ in 0..<200 where !done() { try await Task.sleep(for: .milliseconds(50)) }
    }

    private var writes: Int { srv.vaults.log.filter { $0.hasPrefix("PUT ") }.count }

    /// No answer: the question is there all the same, and the save waits on this iPhone, in the login it is for.
    func testNoAnswerAsksFromTheCopiesAndKeepsThePasswordHere() async throws {
        let id = newId()
        try saveElsewhere(id, "one-made-up-pw")
        try keepCopies()
        let m = try await sheet("two-made-up-pw", wait: 0.5)
        XCTAssertEqual(m.phase, .ready)
        XCTAssertEqual(m.saveStep, .confirm)
        XCTAssertEqual(m.saveTarget?.id, id)
        let before = writes
        try await Task.sleep(for: .milliseconds(600))
        await m.updateSaved()
        XCTAssertTrue(m.saveKept, "the sheet says that the password is kept here")
        XCTAssertEqual(m.keptCause, .offline)
        XCTAssertEqual(writes, before, "nothing is written without the server's word")
        let s = try session()
        defer { s.lock() }
        XCTAssertEqual(UnsavedLogins.list(session: s).map(\.login), [id], "one entry, for the login it changes")
        XCTAssertEqual(UnsavedLogins.waiting(session: s, vaultId: vault, login: id).last?.item.password, "two-made-up-pw")
    }

    /// The sheet closes while the tapped save still waits for the server: the password stays on this iPhone.
    func testASheetThatClosesWhileItWaitsLosesNothing() async throws {
        let id = newId()
        try saveElsewhere(id, "one-made-up-pw")
        try keepCopies()
        let m = try await sheet("two-made-up-pw")
        let save = Task { await m.updateSaved() }
        try await until { !UnsavedLogins.ids().isEmpty }
        m.close()
        line.open()
        await save.value
        let s = try session()
        defer { s.lock() }
        XCTAssertEqual(UnsavedLogins.waiting(session: s, vaultId: vault, login: id).last?.item.password, "two-made-up-pw")
        XCTAssertEqual(UnsavedLogins.list(session: s).count, 1)
    }

    /// The same login was saved on another device meanwhile: nothing is written, and the sheet says Saved.
    func testALateAnswerWithTheSameLoginWritesNothing() async throws {
        try keepCopies()
        let m = try await sheet("two-made-up-pw")
        XCTAssertEqual(m.saveStep, .form, "the copies have no login for this site")
        let id = newId()
        try saveElsewhere(id, "two-made-up-pw")
        let before = writes
        line.open()
        try await Task.sleep(for: .seconds(1))
        XCTAssertEqual(m.saveStep, .form, "an open form stays")
        let form = try XCTUnwrap(m.saveForm), draft = try XCTUnwrap(m.saveDraft)
        let ok = await form.editorSave(draft)
        XCTAssertTrue(ok)
        XCTAssertEqual(m.saveStep, .saved)
        XCTAssertEqual(m.savedEntry?.id, id)
        XCTAssertEqual(writes, before)
        XCTAssertEqual(try logins().map(\.id), [id])
        m.endSave()
    }

    /// A login with this user name and another password turned up meanwhile: Save in the form asks about that one.
    func testALateAnswerWithTheSameUserNameMakesItAnUpdate() async throws {
        try keepCopies()
        let m = try await sheet("two-made-up-pw")
        XCTAssertEqual(m.saveStep, .form)
        let id = newId()
        try saveElsewhere(id, "one-made-up-pw")
        line.open()
        let form = try XCTUnwrap(m.saveForm), draft = try XCTUnwrap(m.saveDraft)
        let ok = await form.editorSave(draft)
        XCTAssertFalse(ok)
        XCTAssertEqual(m.saveStep, .confirm)
        XCTAssertEqual(m.saveTarget?.id, id)
        await m.updateSaved()
        XCTAssertEqual(m.saveStep, .saved)
        let l = try logins()
        XCTAssertEqual(l.map(\.id), [id], "one login")
        XCTAssertEqual(l.map(\.password), ["two-made-up-pw"])
        m.endSave()
    }

    /// The login got a newer password on another device, and the answer comes after the tap: the update is made from the login as it
    /// is now, once, and nothing waits any more.
    func testALateAnswerWithANewerPasswordIsStillOneLogin() async throws {
        let id = newId()
        try saveElsewhere(id, "one-made-up-pw")
        try keepCopies()
        let m = try await sheet("form-made-up-pw")
        XCTAssertEqual(m.saveTarget?.id, id)
        try saveElsewhere(id, "elsewhere-made-up-pw")
        let save = Task { await m.updateSaved() }
        try await until { !UnsavedLogins.ids().isEmpty }
        line.open()
        await save.value
        XCTAssertEqual(m.saveStep, .saved)
        let l = try logins()
        XCTAssertEqual(l.map(\.id), [id], "one login")
        XCTAssertEqual(l.map(\.password), ["form-made-up-pw"])
        XCTAssertTrue(UnsavedLogins.ids().isEmpty)
        m.endSave()
    }

    /// Save tapped in the form before the server answered, and another device made a login with this user name and another password:
    /// the form seals what was typed, asks about that login, and Update leaves one login, holding the form's password.
    func testSaveTappedInTheFormWithTheSameUserNameMakesItAnUpdate() async throws {
        try keepCopies()
        let m = try await sheet("two-made-up-pw")
        XCTAssertEqual(m.saveStep, .form)
        let form = try XCTUnwrap(m.saveForm), draft = try XCTUnwrap(m.saveDraft)
        let id = newId()
        try saveElsewhere(id, "one-made-up-pw")
        let save = Task { await form.editorSave(draft) }
        try await until { !UnsavedLogins.ids().isEmpty }
        line.open()
        let ok = await save.value
        XCTAssertFalse(ok)
        try await until { m.saveStep == .confirm }
        XCTAssertEqual(m.saveStep, .confirm)
        XCTAssertEqual(m.saveTarget?.id, id)
        await m.updateSaved()
        XCTAssertEqual(m.saveStep, .saved)
        let l = try logins()
        XCTAssertEqual(l.map(\.id), [id], "one login")
        XCTAssertEqual(l.map(\.password), ["two-made-up-pw"])
        XCTAssertTrue(UnsavedLogins.ids().isEmpty)
        m.endSave()
    }

    /// Save tapped in the form, and another device saved this very password meanwhile: nothing is written, one login, Saved.
    func testSaveTappedInTheFormWithTheSamePasswordSavedElsewhereWritesNothing() async throws {
        try keepCopies()
        let m = try await sheet("two-made-up-pw")
        XCTAssertEqual(m.saveStep, .form)
        let form = try XCTUnwrap(m.saveForm), draft = try XCTUnwrap(m.saveDraft)
        let id = newId()
        try saveElsewhere(id, "two-made-up-pw")
        let before = writes
        let save = Task { await form.editorSave(draft) }
        try await until { !UnsavedLogins.ids().isEmpty }
        line.open()
        let ok = await save.value
        XCTAssertTrue(ok)
        try await until { m.saveStep == .saved }
        XCTAssertEqual(m.saveStep, .saved)
        XCTAssertEqual(m.savedEntry?.id, id)
        XCTAssertEqual(writes, before)
        XCTAssertEqual(try logins().map(\.id), [id])
        XCTAssertTrue(UnsavedLogins.ids().isEmpty)
        m.endSave()
    }

    /// Save tapped in the form while the server stays quiet: the typed login waits on this iPhone, nothing is written.
    func testSaveTappedInTheFormWithNoAnswerKeepsThePasswordHere() async throws {
        try keepCopies()
        let m = try await sheet("two-made-up-pw", wait: 0.5)
        XCTAssertEqual(m.saveStep, .form)
        let form = try XCTUnwrap(m.saveForm), draft = try XCTUnwrap(m.saveDraft)
        let id = newId()
        try saveElsewhere(id, "one-made-up-pw")
        let before = writes
        let ok = await form.editorSave(draft)
        XCTAssertFalse(ok)
        XCTAssertTrue(m.saveKept)
        XCTAssertEqual(m.keptCause, .offline)
        XCTAssertEqual(writes, before)
        let s = try session()
        defer { s.lock() }
        let waiting = UnsavedLogins.list(session: s)
        XCTAssertEqual(waiting.count, 1)
        XCTAssertEqual(waiting.first?.item.password, "two-made-up-pw")
    }
}
