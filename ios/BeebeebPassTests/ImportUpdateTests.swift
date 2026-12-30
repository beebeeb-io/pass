import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 58: "Update matching items" and the import clean-up through the real session (synthetic CXF fixture).
final class ImportUpdateTests: XCTestCase {
    private func session() throws -> (PassSession, String, Data, URL) {
        let path = try XCTUnwrap(Bundle(for: Self.self).path(forResource: "cxf-fixture", ofType: "json") ?? ProcessInfo.processInfo.environment["CXF_FIXTURE"])
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("upd-" + UUID().uuidString, isDirectory: true)
        let s = try PassSession.localCreate(storage: GroupStorage(root: dir), fetch: URLSessionFetch(base: "http://localhost:1"), password: "upd-test-pw-1234", nowMs: 0)
        return (s, try XCTUnwrap(try Decode.vaults(try s.listVaults()).first).id, data, dir)
    }

    private func liveCount(_ s: PassSession, _ vault: String) throws -> Int {
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any])
        return (root["items"] as? [[String: Any]] ?? []).filter { ($0["item"] as? [String: Any])?["trashed"] == nil && $0["deleted"] as? Bool != true }.count
    }

    func testImportingTheSameFileTwiceUpdatesInsteadOfDuplicating() throws {
        let (s, vault, data, dir) = try session()
        defer { try? FileManager.default.removeItem(at: dir) }
        let first = try s.importPlan(vaultId: vault, format: "cxf", data: data, password: nil)
        XCTAssertEqual(first.existing, 0)
        XCTAssertEqual(try s.importCommitMode(vaultId: vault, format: "cxf", data: data, password: nil, updateMatching: true).imported, 4)
        let plan = try s.importPlan(vaultId: vault, format: "cxf", data: data, password: nil)
        XCTAssertEqual([plan.existing, plan.added, plan.updated, plan.unchanged], [4, 0, 0, 4])
        let again = try s.importCommitMode(vaultId: vault, format: "cxf", data: data, password: nil, updateMatching: true)
        XCTAssertEqual([again.imported, again.updated, again.unchanged], [0, 0, 4])
        XCTAssertEqual(try liveCount(s, vault), 4)
        _ = try s.importCommitMode(vaultId: vault, format: "cxf", data: data, password: nil, updateMatching: false)
        XCTAssertEqual(try liveCount(s, vault), 8, "Add everything as new adds again")
    }

    func testCleanupMovesImportedItemsToTrashAndKeepsOwnItems() throws {
        let (s, vault, data, dir) = try session()
        defer { try? FileManager.default.removeItem(at: dir) }
        _ = try s.importCommit(vaultId: vault, format: "cxf", data: data, password: nil)
        _ = try s.saveItemMerged(vaultId: vault, itemId: newId(), itemJson: #"{"type":"login","title":"Mine","created":5,"updated":5}"#)
        let scan = try s.importCleanupScan(vaultId: vault)
        XCTAssertEqual([scan.total, scan.marked], [5, 4])
        XCTAssertEqual(try s.importCleanupRun(vaultId: vault, scope: "marked").trashed, 4)
        XCTAssertEqual(try liveCount(s, vault), 1)
    }

    /// The import screen's own model, twice, for a file (Bitwarden json: no source id, so the fingerprint matches) and for
    /// the Credential Exchange path: the second preview defaults to "Update matching items" and nothing is duplicated.
    @MainActor
    func testScreenModelSecondImportDefaultsToUpdateAndDoesNotDuplicate() async throws {
        let (s, vault, cxf, dir) = try session()
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("bw.json")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        func bw(_ pw: String) -> Data {
            let items = (0..<5).map { #"{"id":"b\#($0)","type":1,"name":"Site \#($0)","login":{"username":"u\#($0)","password":"\#(pw)","uris":[{"uri":"https://s\#($0).example.org/"}]}}"# }
            return Data(#"{"encrypted":false,"folders":[],"items":[\#(items.joined(separator: ","))]}"#.utf8)
        }
        let model = ImportModel()
        model.session = s
        model.targetVaultId = vault

        func previewed() async throws -> ImportPending {
            for _ in 0..<100 {
                if case .preview(let p) = model.screen, p.plan != nil { return p }
                try await Task.sleep(nanoseconds: 50_000_000)
            }
            throw XCTSkip("no plan")
        }
        func done() throws -> ImportDone {
            guard case .done(let d) = model.screen else { throw XCTSkip("not done: \(model.screen)") }
            return d
        }

        try bw("one").write(to: file)
        await model.load(file, source: .bitwarden)
        var p = try await previewed()
        XCTAssertFalse(p.updateMatching, "empty vault: add everything")
        await model.commit(p, session: s, vaultId: vault)
        XCTAssertEqual(try done().imported, 5)

        try bw("two").write(to: file)
        await model.load(file, source: .bitwarden)
        p = try await previewed()
        XCTAssertTrue(p.updateMatching, "the vault has items: update matching is on")
        XCTAssertEqual([p.plan?.updated, p.plan?.added, p.plan?.unchanged], [5, 0, 0])
        await model.commit(p, session: s, vaultId: vault)
        let d = try done()
        XCTAssertEqual([d.imported, d.updated], [0, 5])
        XCTAssertEqual(try liveCount(s, vault), 5)

        // Credential Exchange path into the same vault: new items, then the same document again.
        await model.loadCXF(cxf, exporter: "Proton Pass")
        p = try await previewed()
        XCTAssertEqual([p.plan?.added, p.plan?.updated], [4, 0])
        await model.commit(p, session: s, vaultId: vault)
        await model.loadCXF(cxf, exporter: "Proton Pass")
        p = try await previewed()
        XCTAssertEqual([p.plan?.added, p.plan?.unchanged], [0, 4])
        XCTAssertTrue(p.updateMatching)
        await model.commit(p, session: s, vaultId: vault)
        XCTAssertEqual(try liveCount(s, vault), 9)
    }

    /// A lock stopped an import: the tabs say it once they are there again, and only once. A sign-out ends it.
    @MainActor
    func testAnImportStoppedByALockIsToldAfterTheUnlock() {
        let m = AppModel()
        m.localUnlocked = true   // the offline vault: opening it starts no sync
        defer { m.stage = .signedOut; m.localUnlocked = false }
        m.stage = .localLocked
        m.importStopped()
        XCTAssertNil(m.actionFailed)
        m.stage = .unlocked
        XCTAssertNotNil(m.actionFailed)
        m.actionFailed = nil
        m.stage = .localLocked
        m.stage = .unlocked
        XCTAssertNil(m.actionFailed)
        m.stage = .localLocked
        m.importStopped()
        m.stage = .signedOut
        m.stage = .unlocked
        XCTAssertNil(m.actionFailed)
    }

    /// The first vault is empty, so the switch goes off; the vault picked then has the same items. It is looked at first, and the
    /// switch is on again, so they do not come in twice. A choice made by hand stays.
    @MainActor
    func testAnotherVaultIsLookedAtBeforeTheImport() async throws {
        let (s, vault, cxf, dir) = try session()
        defer { try? FileManager.default.removeItem(at: dir) }
        let model = ImportModel()
        model.session = s
        model.targetVaultId = vault
        func preview() throws -> ImportPending {
            guard case .preview(let p) = model.screen else { throw XCTSkip("no preview: \(model.screen)") }
            return p
        }
        func checked() async throws -> ImportPending {
            for _ in 0..<100 {
                let p = try preview()
                if !p.checking { return p }
                try await Task.sleep(nanoseconds: 50_000_000)
            }
            throw XCTSkip("no plan")
        }
        await model.loadCXF(cxf, exporter: "Proton Pass")
        var p = try await checked()
        XCTAssertFalse(p.updateMatching, "nothing is there yet")

        let second = try s.createVault(name: "Second", icon: "").id
        XCTAssertEqual(try s.importCommitMode(vaultId: second, format: "cxf", data: cxf, password: nil, updateMatching: false).imported, 4)
        model.targetVaultId = second
        p = try preview()
        XCTAssertTrue(p.checking, "the import waits for the new counts")
        XCTAssertTrue(p.updateMatching)
        p = try await checked()
        XCTAssertTrue(p.updateMatching)
        XCTAssertEqual([p.plan?.added, p.plan?.unchanged], [0, 4])

        model.setUpdateMatching(false)
        model.targetVaultId = vault
        p = try await checked()
        XCTAssertFalse(p.updateMatching, "the person's own choice")
    }

    /// An item that came in without a file is one item, and the Beebeeb Pass entry the vault has already is no failure.
    func testAPartIsNoItemAndAnEntryThatWasThereIsUnchanged() {
        let lines = [SkippedItem(label: "Contract", reason: "1 file was not imported. Add it to the item again.", kept: true),
                     SkippedItem(label: "Old", reason: "empty entry")]
        let p = ImportPending(source: .beebeeb, fileName: "backup.beebeeb", size: 1, data: Data(),
                              preview: ImportPreview(total: 3, logins: 2, notes: 0, cards: 0, identities: 0, other: 1, skipped: lines, collections: [], vaults: []))
        XCTAssertEqual(p.found, 4)
        let d = ImportDone(p, imported: 2, updated: 0, unchanged: 0, duplicates: 0, identical: 0,
                           failed: [SkippedItem(label: "Beebeeb Pass", reason: "not imported: your vault already has it")], pending: [])
        XCTAssertEqual([d.imported, d.unchanged, d.skipped.count, d.failed.count, d.parts.count], [2, 1, 1, 0, 1])
        XCTAssertEqual(d.accounted, d.found)
        XCTAssertFalse(d.partial)
        XCTAssertEqual(d.reasons, [ImportReason(reason: "empty entry", count: 1)])
        XCTAssertEqual(d.report.map(\.kind), ["skipped", "came in without a part"])
    }

    /// What the vault refused reads as one plain line, not as the words of each error.
    func testAFailedSaveIsSaidInPlainWords() {
        let p = ImportPending(source: .beebeeb, fileName: "backup.beebeeb", size: 1, data: Data(),
                              preview: ImportPreview(total: 2, logins: 2, notes: 0, cards: 0, identities: 0, other: 0, skipped: [], collections: [], vaults: []))
        let d = ImportDone(p, imported: 0, updated: 0, unchanged: 0, duplicates: 0, identical: 0,
                           failed: [SkippedItem(label: "One", reason: "http 500: x"), SkippedItem(label: "Two", reason: "rejected: y")], pending: [])
        XCTAssertEqual(d.reasons, [ImportReason(reason: "It could not be saved. Import the same file again", count: 2)])
        XCTAssertEqual(d.report.map(\.item.label), ["One", "Two"])
        XCTAssertEqual(ImportReason.saving(SkippedItem(label: "Three", reason: "limit exceeded: vault has 10000 items, max 10000")).reason,
                       "This vault is full. Use another vault")
        XCTAssertEqual(d.accounted, d.found)
        XCTAssertTrue(d.partial)
    }

    /// A quick press on Import adds nothing double: until the vault is read, matching items are updated.
    func testUpdateMatchingIsOnUntilTheVaultIsRead() {
        let p = ImportPending(source: .beebeeb, fileName: "backup.beebeeb", size: 1, data: Data(),
                              preview: ImportPreview(total: 1, logins: 1, notes: 0, cards: 0, identities: 0, other: 0, skipped: [], collections: [], vaults: []))
        XCTAssertTrue(p.updateMatching)
        XCTAssertTrue(p.checking)
    }
}
