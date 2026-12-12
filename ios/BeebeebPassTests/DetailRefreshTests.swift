import XCTest
@testable import Beebeeb_Pass

/// The open item detail follows the reloaded list: a website added elsewhere (AutoFill) shows without reopening.
final class DetailRefreshTests: XCTestCase {
    private func row(_ urls: [String], vault: String = "v1") throws -> VaultItem {
        let u = urls.map { "\"\($0)\"" }.joined(separator: ",")
        let j = #"{"type":"login","title":"Example","created":1,"updated":2,"urls":["# + u + #"]}"#
        return VaultItem(id: "i1", vaultId: vault, item: try JSONDecoder().decode(PassItem.self, from: Data(j.utf8)))
    }

    func testSelectedVaultListWins() throws {
        let open = try row(["a.com"])
        let got = VaultItem.latest(of: open, in: [try row(["a.com", "b.com"])], then: [])
        XCTAssertEqual(got.item.urls, ["a.com", "b.com"])
    }

    func testOtherVaultItemComesFromTheIndex() throws {
        let open = try row(["a.com"], vault: "v2")
        let got = VaultItem.latest(of: open, in: [try row(["x.com"], vault: "v1")], then: [try row(["a.com", "b.com"], vault: "v2")])
        XCTAssertEqual(got.item.urls, ["a.com", "b.com"])
    }

    func testFallsBackToTheOpenedRow() throws {
        let open = try row(["a.com"])
        XCTAssertEqual(VaultItem.latest(of: open, in: [], then: []).item.urls, ["a.com"])
    }
}
