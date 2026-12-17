import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 106: the save request opens the app's whole item form, prefilled; the write goes where the person picked.
/// Made-up data only.
final class AutoFillSaveFormTests: XCTestCase {
    private let now: Int64 = 1_700_000_000_000

    private func vaults() -> [VaultInfo] {
        [VaultInfo(id: "v1", name: "Personal", icon: nil, role: "owner"),
         VaultInfo(id: "v2", name: "Family", icon: nil, role: "viewer"),
         VaultInfo(id: "v3", name: "Work", icon: nil, role: "owner")]
    }

    func testDraftIsPrefilledFromTheRequest() {
        let req = AFSaveRequest(user: "ana@example.com", password: "pw-made-up-1", title: nil)
        let d = AFSaveDraft.draft(req: req, page: SitePage(host: "login.shop.example.com", path: ""), app: nil, vaultId: "v3", now: now)
        XCTAssertTrue(d.isNew)
        XCTAssertEqual(d.type, "login")
        XCTAssertEqual(d.title, "example.com")          // the site name, no title in the request
        XCTAssertEqual(d.urls, ["login.shop.example.com"])
        XCTAssertEqual(d.vaultId, "v3")
        XCTAssertEqual(d.fields.first { $0.slot == "username" }?.value, "ana@example.com")
        XCTAssertEqual(d.fields.first { $0.slot == "password" }?.value, "pw-made-up-1")
    }

    func testRequestTitleWinsAndAnAppHasNoWebsite() {
        let req = AFSaveRequest(user: "u", password: "p", title: "My shop")
        let d = AFSaveDraft.draft(req: req, page: SitePage(host: "", path: ""), app: AppPage(id: "com.example.shop", name: "Shop"),
                                  vaultId: nil, now: now)
        XCTAssertEqual(d.title, "My shop")
        XCTAssertEqual(d.urls, [""])                     // one empty row to type into, nothing stored
        XCTAssertTrue(EditorDraft.storedUrls(d).isEmpty)
        let apps = EditorDraft.stored(d, now: now)["apps"] as? [[String: Any]]
        XCTAssertEqual(apps?.first?["id"] as? String, "com.example.shop")
    }

    /// The proof's edit: another vault, a note and an extra field all reach the stored item.
    func testEditsAreWrittenAsTyped() {
        let req = AFSaveRequest(user: "ana", password: "pw", title: nil)
        var d = AFSaveDraft.draft(req: req, page: SitePage(host: "example.com", path: ""), app: nil, vaultId: "v1", now: now)
        d.vaultId = "v3"
        d.notes = "made-up note"
        d.totp = "JBSWY3DPEHPK3PXP"
        d.fields.append(DraftField(name: "Security question", kind: "text", value: "blue", standard: false))
        XCTAssertEqual(d.vaultId, "v3")
        let raw = EditorDraft.stored(d, now: now)
        XCTAssertEqual(raw["type"] as? String, "login")
        XCTAssertEqual(raw["notes"] as? String, "made-up note")
        XCTAssertEqual(raw["totp"] as? String, "JBSWY3DPEHPK3PXP")
        let fields = raw["fields"] as? [[String: Any]] ?? []
        XCTAssertEqual(fields.count, 3)
        XCTAssertEqual(fields.last?["name"] as? String, "Security question")
        XCTAssertEqual(fields.first { $0["name"] as? String == "password" }?["value"] as? String, "pw")
    }

    func testOnlyOwnedVaultsAreOffered() {
        XCTAssertEqual(LastSaveVault.writable(vaults()).map(\.id), ["v1", "v3"])
    }

    func testLastUsedVaultIsTheDefault() {
        let w = LastSaveVault.writable(vaults())
        XCTAssertEqual(LastSaveVault.pick(w, remembered: "v3"), "v3")
        XCTAssertEqual(LastSaveVault.pick(w, remembered: "v2"), "v1")      // not offered (shared): the first owned vault
        XCTAssertEqual(LastSaveVault.pick(w, remembered: "gone"), "v1")
        XCTAssertEqual(LastSaveVault.pick(w, remembered: nil), "v1")
        XCTAssertNil(LastSaveVault.pick([], remembered: "v1"))
    }

    func testLastUsedVaultIsRemembered() {
        let name = "AutoFillSaveFormTests.\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        defer { d.removePersistentDomain(forName: name) }
        XCTAssertNil(LastSaveVault.recall(in: d))
        LastSaveVault.remember("v3", in: d)
        XCTAssertEqual(LastSaveVault.recall(in: d), "v3")
    }

    func testOnlyAGeneratedPasswordSavesWithoutTheForm() {
        XCTAssertTrue(AFSaveRequest(user: "", password: "p", title: nil).interactive)
        XCTAssertFalse(AFSaveRequest(user: "", password: "p", title: nil, interactive: false).interactive)
    }
}
