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

    // pass-ios-autofill-save-07: generate -> generatedPasswordFilled -> submit(username) is one login
    func testGeneratedSequenceIsOneLogin() {
        let d = UserDefaults(suiteName: "bb.test.ledger.\(UUID().uuidString)")!
        let p = "made-up-Gen#rated1"
        // first write: nothing remembered, no match -> new, then remembered
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [], user: "", password: p), .new)
        AutoFillModel.GeneratedLedger.remember(host: "example.com", password: p, vault: "v", id: "1", in: d)
        let g = AutoFillModel.GeneratedLedger.recall(host: "example.com", password: p, in: d)
        XCTAssertEqual(g?.id, "1")
        let stub = AFItem(id: "1", title: "", user: "", password: p, urls: [], vaultId: "v", hasCode: false)
        // the filled event, stale list without the login: nothing written
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [], user: "", password: p, remembered: stub), .done)
        // the submit with a user name: updates that login
        XCTAssertEqual(AutoFillModel.saveChoice(matches: [], user: "alice", password: p, remembered: stub), .fillUser(stub))
        XCTAssertNil(AutoFillModel.GeneratedLedger.recall(host: "other.com", password: p, in: d))
        XCTAssertNil(AutoFillModel.GeneratedLedger.recall(host: "example.com", password: p, now: Date().addingTimeInterval(7200), in: d))
    }
}
