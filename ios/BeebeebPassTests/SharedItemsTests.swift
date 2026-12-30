import XCTest
@testable import Beebeeb_Pass

/// Items shared one by one are found by Search in "All vaults" only, and do not outlive a lock.
@MainActor
final class SharedItemsTests: XCTestCase {
    private func entry() throws -> SharedItems.Entry {
        let share = #"{"share_id":"s1","vault_id":"vx","item_id":"shared-1","role":"viewer","from_email":"alex@beebeeb.io","created_at":1766000000}"#
        let item = #"{"type":"login","title":"Router","created":1,"updated":1,"fields":[{"id":"u","name":"username","kind":"text","value":"admin"}]}"#
        return SharedItems.Entry(share: try JSONDecoder().decode(SharedItemRow.self, from: Data(share.utf8)),
                                 item: try JSONDecoder().decode(PassItem.self, from: Data(item.utf8)))
    }

    func testASharedItemIsFoundInAllVaultsOnly() throws {
        let x = SharedItems()
        x.put([try entry()])
        XCTAssertEqual(x.hits("ROUTER adm", types: [], hasCode: false, scope: .all).map(\.id), ["s1"])
        XCTAssertTrue(x.hits("router", types: [], hasCode: false, scope: .vault("x")).isEmpty)
        XCTAssertTrue(x.hits("router", types: ["note"], hasCode: false, scope: .all).isEmpty)
        XCTAssertTrue(x.hits("router", types: [], hasCode: true, scope: .all).isEmpty)
    }

    /// A lock and a sign-out call `VaultIndex.shared.clear()`, and that drops these too.
    func testClearDropsSharedItems() throws {
        SharedItems.shared.put([try entry()])
        XCTAssertFalse(SharedItems.shared.entries.isEmpty)
        VaultIndex.shared.clear()
        XCTAssertTrue(SharedItems.shared.entries.isEmpty)
        XCTAssertTrue(SharedItems.shared.hits("router", types: [], hasCode: false, scope: .all).isEmpty)
    }

    /// A share that was left, taken back or hidden by travel mode goes from Search at once.
    func testAShareThatEndedIsNotFound() throws {
        let x = SharedItems()
        x.put([try entry()])
        x.keepOnly(["s1", "s2"])
        XCTAssertEqual(x.entries.map(\.id), ["s1"])
        x.keepOnly(["s2"])
        XCTAssertTrue(x.entries.isEmpty)
    }

    /// The vault filter of a vault that is not listed any more reads as all vaults, so shared items are found again.
    func testTheFilterOfAVaultThatIsGoneIsAllVaults() {
        let i = VaultIndex()
        i.scope = .vault("gone")
        XCTAssertEqual(i.listedScope, .all)
    }
}
