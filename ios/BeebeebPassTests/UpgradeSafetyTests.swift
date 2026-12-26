import XCTest
@testable import Beebeeb_Pass

/// Turn on sync: which vaults are offered, when the person is asked, and what the screen promises.
final class UpgradeSafetyTests: XCTestCase {
    private func plan(_ vaults: [AccountVaultFfi], already: [String] = [], name: String = "Personal (iPhone)") -> UpgradePlanFfi {
        UpgradePlanFfi(vaults: [PlanVaultFfi(id: "phone", name: "Personal", items: 3, passkeys: 0, totp: 0, attachments: 0, attachmentBytes: 0, historyDropped: 0)],
                       accountVaults: vaults, sameRoot: false, duplicates: [], alreadyInAccount: already, separateNames: [name])
    }
    private func vault(_ id: String, _ name: String, role: String = "owner", shared: Bool = false) -> AccountVaultFfi {
        AccountVaultFfi(id: id, name: name, role: role, shared: shared, items: 1)
    }

    func testOnlyOwnVaultsAreMergeTargets() {
        let p = plan([vault("a", "Personal"), vault("b", "Personal", role: "editor"), vault("c", "Team", role: "manager"), vault("d", "Read", role: "viewer")])
        XCTAssertEqual(UpgradeModel.mergeTargets(p).map(\.id), ["a"])
        XCTAssertTrue(UpgradeModel.mergeTargets(plan([vault("b", "Personal", role: "editor")])).isEmpty)
        XCTAssertTrue(UpgradeModel.mergeTargets(nil).isEmpty)
    }

    func testAnOwnVaultWithMembersAsksFirst() {
        let p = plan([vault("a", "Personal"), vault("b", "Studio team", shared: true), vault("phone", "Family", shared: true)], already: ["phone"])
        XCTAssertNil(UpgradeModel.sharedVault(.merge("a"), p))
        XCTAssertEqual(UpgradeModel.sharedVault(.merge("b"), p), "Studio team")
        XCTAssertEqual(UpgradeModel.sharedVault(.separate, p), "Family", "Keep separate goes back into the kept vault")
        XCTAssertNil(UpgradeModel.sharedVault(.separate, plan([vault("b", "Studio team", shared: true)])), "a new vault has nobody in it")
    }

    func testKeepSeparateSaysWhatHappens() {
        XCTAssertEqual(UpgradeModel.separateDetail(plan([vault("a", "Personal")])),
                       "Adds it as its own vault, 'Personal (iPhone)', next to the account's vaults.")
        let kept = UpgradeModel.separateDetail(plan([vault("phone", "Personal")], already: ["phone"], name: "Personal"))
        XCTAssertFalse(kept.contains("its own vault"))
        XCTAssertTrue(kept.contains("already in your account") && kept.contains("Nothing there is removed"), kept)
    }

    func testMergeSaysTwiceOnlyWhenThatIsTrue() {
        let p = plan([vault("phone", "Personal"), vault("a", "Work")], already: ["phone"])
        XCTAssertTrue(UpgradeModel.mergeDetail(p, .merge("a")).contains("twice"))
        XCTAssertFalse(UpgradeModel.mergeDetail(p, .merge("phone")).contains("twice"), "the same vault: its items are matched")
        XCTAssertFalse(UpgradeModel.mergeDetail(p).contains("twice"), "nothing picked yet, and that vault can be picked")
        XCTAssertFalse(UpgradeModel.mergeDetail(plan([vault("a", "Work")]), .merge("a")).contains("twice"))
    }

    func testDoneNamesTheVaultTheItemsWentInto() {
        let p = plan([vault("a", "Work")])
        XCTAssertEqual(UpgradeModel.doneVault(.merge("a"), p), "Work")
        XCTAssertEqual(UpgradeModel.doneVault(.separate, p), "Personal (iPhone)")
        XCTAssertEqual(UpgradeModel.doneVault(nil, nil), "Personal")
    }

    func testSomeoneElsesVaultReadsCalm() {
        XCTAssertTrue(UpgradeModel.calm(code: "not_your_vault")?.contains("belongs to someone else") ?? false)
    }
}
