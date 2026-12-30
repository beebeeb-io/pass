import XCTest
@testable import Beebeeb_Pass

final class InviteTests: XCTestCase {
    private func row(_ status: String, name: String? = nil) -> InviteRow { InviteRow(id: "i", vaultId: "v", vaultName: name, status: status) }

    func testStatusMapping() {
        XCTAssertEqual(InviteMap.stage(row("pending")), .invited)
        XCTAssertEqual(InviteMap.stage(row("accepted")), .accepted)
        XCTAssertEqual(InviteMap.stage(row("approved")), .ready)
        XCTAssertEqual(InviteMap.stage(row("ready")), .ready)
    }

    func testTitleWhenVaultNameIsNull() {
        XCTAssertEqual(InviteMap.rowTitle(row("pending"), sender: "ann@beebeeb.io"), "Shared vault from ann@beebeeb.io")
        XCTAssertEqual(InviteMap.rowTitle(row("pending", name: "Family"), sender: "ann@beebeeb.io"), "Family")
    }

    func testPeerPinSaveLoadRoundTrip() {
        var dirty = true, disk: String?, loaded: String?
        XCTAssertTrue(PeerPersist.save(dirty: { dirty }, blob: { "BLOB" }, write: { disk = $0 }, saved: { dirty = false }))
        XCTAssertEqual(disk, "BLOB"); XCTAssertFalse(dirty)
        XCTAssertFalse(PeerPersist.save(dirty: { dirty }, blob: { "X" }, write: { disk = $0 }, saved: {}))
        XCTAssertTrue(PeerPersist.load(blob: disk, into: { loaded = $0 }))
        XCTAssertEqual(loaded, "BLOB")
        XCTAssertFalse(PeerPersist.load(blob: nil, into: { _ in loaded = "bad" }))
    }

    func testLeftMarkerOnlyForSharedVault() {
        let v = VaultInfo(id: "v1", name: "Family", icon: nil)
        XCTAssertEqual(AppModel.leftMarker(vanished: v, shared: ["v1"]), v)
        XCTAssertNil(AppModel.leftMarker(vanished: v, shared: []))
    }
}

final class UpgradeTests: XCTestCase {
    func testNeedsAccountIsCalm() {
        XCTAssertEqual(UpgradeModel.calm(code: "failed: needs_account"), "Sign-in for sync isn't available yet. Your local vault is untouched.")
    }

    func testProveStepId() {
        // UpgradeViews tags the screen "upgrade-\(step)"; the Maestro flows look for these ids.
        XCTAssertEqual("upgrade-\(String(describing: UpgradeStep.prove))", "upgrade-prove")
        XCTAssertEqual("upgrade-\(String(describing: UpgradeStep.secondFactor))", "upgrade-secondFactor")
    }
}

final class ShareWhoTests: XCTestCase {
    func testASharedItemNamesWhoSharedIt() throws {
        let without = try SentShare.list("""
        [{"share_id":"s1","vault_id":"v1","item_id":"i1","role":"viewer","recipient_id":"u2","recipient_email":"anna@example.eu"}]
        """)
        XCTAssertEqual(without.count, 1)
        XCTAssertNil(without[0].sharedBy)

        let with = try SentShare.list("""
        [{"share_id":"s2","vault_id":"v1","item_id":"i1","role":"viewer","recipient_id":"u2","recipient_email":"anna@example.eu","shared_by":"u9"}]
        """)
        XCTAssertEqual(with.count, 1)
        XCTAssertEqual(with[0].sharedBy, "u9")
    }

    func testTheNumberIsReadFromTheRawAnswer() {
        let raw = "compare_required:{\"digits\":\"12345\",\"key_fp\":\"ab\"}"
        guard case .compare(let info)? = CompareCodec.outcome(for: raw, pin: nil) else {
            return XCTFail("expected a compare from the raw answer")
        }
        XCTAssertEqual(info.digits, "12345")
        XCTAssertEqual(info.keyFp, "ab")
        XCTAssertFalse(info.changed)
    }
}
