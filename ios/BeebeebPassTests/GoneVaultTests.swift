import XCTest
@testable import Beebeeb_Pass

/// The page of one vault says so when that vault is not in the list any more, and never while Pass is locked.
final class GoneVaultTests: XCTestCase {
    func testAVaultThatLeftTheListIsGone() {
        XCTAssertFalse(VaultListView.isGone(shown: "a", vaults: ["a", "b"], unlocked: true))
        XCTAssertTrue(VaultListView.isGone(shown: "a", vaults: ["b"], unlocked: true))
        XCTAssertTrue(VaultListView.isGone(shown: "a", vaults: [], unlocked: true))
        XCTAssertFalse(VaultListView.isGone(shown: "a", vaults: ["b"], unlocked: false))
        XCTAssertFalse(VaultListView.isGone(shown: nil, vaults: ["b"], unlocked: true))
    }

    /// Only an owner and a manager share an item; an editor, a viewer and a vault with no role do not.
    func testOnlyOwnerAndManagerShareAnItem() {
        func share(_ role: String?) -> Bool { VaultInfo(id: "v", name: "V", icon: nil, role: role).canShareItems }
        XCTAssertTrue(share("owner"))
        XCTAssertTrue(share("manager"))
        XCTAssertFalse(share("editor"))
        XCTAssertFalse(share("viewer"))
        XCTAssertTrue(share(nil))
    }
}
