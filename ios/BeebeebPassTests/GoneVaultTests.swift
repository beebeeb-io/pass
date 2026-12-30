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
}
