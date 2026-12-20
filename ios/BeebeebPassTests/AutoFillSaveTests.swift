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

    // pass-ios-autofill-save-10
    func testSameSiteLoginRule() {
        XCTAssertEqual(AutoFillModel.sameSiteLogin(users: ["Anna"], requestUser: "anna"), 0)
        XCTAssertEqual(AutoFillModel.sameSiteLogin(users: ["admin", "anna"], requestUser: "ANNA"), 1)
        XCTAssertEqual(AutoFillModel.sameSiteLogin(users: ["anna"], requestUser: ""), 0)
        XCTAssertNil(AutoFillModel.sameSiteLogin(users: ["anna", "admin"], requestUser: ""))
        XCTAssertNil(AutoFillModel.sameSiteLogin(users: ["anna"], requestUser: "bob"))
        XCTAssertNil(AutoFillModel.sameSiteLogin(users: [], requestUser: "anna"))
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

    private final class MemStore: AutoFillModel.GeneratedLedger.Store {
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
        // writeNew only remembers when generated: true (useGenerated); saveNew passes false. Pure check of the request shape:
        XCTAssertEqual(AutoFillModel.generatedRequest("x").user, "")
    }
}

/// 130: a duplicate save request for one sign-up completes without UI. Made-up data only.
final class SaveMarkerTests: XCTestCase {
    private func suite() -> UserDefaults {
        let name = "savemarker-test-\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        d.removePersistentDomain(forName: name)
        return d
    }

    func testMarkedSignUpIsRecentForTwoMinutesOnly() {
        let d = suite(), t0 = Date(timeIntervalSince1970: 1_000_000)
        SaveMarker.mark(origin: "https://q-park.example", password: "pw-one", now: t0, in: d)
        XCTAssertTrue(SaveMarker.isRecent(origin: "https://q-park.example", password: "pw-one", now: t0.addingTimeInterval(119), in: d))
        XCTAssertFalse(SaveMarker.isRecent(origin: "https://q-park.example", password: "pw-one", now: t0.addingTimeInterval(121), in: d))
    }

    /// The marker has no user name: a request with an empty user and one with a name are the same sign-up.
    func testDuplicateMatchesWhateverTheUserName() {
        let d = suite(), t0 = Date()
        SaveMarker.mark(origin: "https://a.example", password: "pw-one", now: t0, in: d)
        XCTAssertTrue(SaveMarker.isRecent(origin: "https://a.example", password: "pw-one", now: t0, in: d))
    }

    func testAnotherPasswordOrSiteIsNotADuplicate() {
        let d = suite(), t0 = Date()
        SaveMarker.mark(origin: "https://a.example", password: "pw-one", now: t0, in: d)
        XCTAssertFalse(SaveMarker.isRecent(origin: "https://a.example", password: "pw-two", now: t0, in: d))
        XCTAssertFalse(SaveMarker.isRecent(origin: "https://b.example", password: "pw-one", now: t0, in: d))
        XCTAssertFalse(SaveMarker.isRecent(origin: "https://a.example", password: "", now: t0, in: d))
    }

    func testNoPasswordIsStored() {
        let d = suite()
        SaveMarker.mark(origin: "https://a.example", password: "pw-secret-xyz", in: d)
        XCTAssertFalse(String(describing: d.dictionaryRepresentation()).contains("pw-secret-xyz"))
    }

    func testSaltChangesTheDigest() {
        XCTAssertNotEqual(SaveMarker.digest(salt: "s1", origin: "o", password: "p"),
                          SaveMarker.digest(salt: "s2", origin: "o", password: "p"))
    }
}
