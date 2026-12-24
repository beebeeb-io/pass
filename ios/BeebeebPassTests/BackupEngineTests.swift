import XCTest
@testable import Beebeeb_Pass

/// pass-ios-backup 07: a wrong step here removes a good backup or says there is one when there is none. The engine runs over a
/// real offline vault, a plain folder as the iCloud and a clock that only moves when the engine sleeps.
@MainActor
final class BackupEngineTests: XCTestCase {
    private final class World {
        var ms: Int64 = 1_790_000_000_000
        var fail: FolderPlace.Fail?
        var account: NSObject? = "anna" as NSString
        var onSleep: (() async -> Void)?
    }

    private var dir: URL!
    private var world: World!
    private let fetch = URLSessionFetch(base: "http://localhost:1")
    private let day: Int64 = 86_400_000

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("engine-" + UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        world = World()
    }
    override func tearDown() async throws { try? FileManager.default.removeItem(at: dir) }

    // MARK: rig

    private var cloud: URL { dir.appendingPathComponent("cloud", isDirectory: true) }
    private func storage(_ phone: String) -> GroupStorage { GroupStorage(root: dir.appendingPathComponent(phone + "/local", isDirectory: true)) }
    private func ledgerFolder(_ phone: String) -> URL { dir.appendingPathComponent(phone + "/backup", isDirectory: true) }
    private func ledger(_ phone: String = "a") throws -> BackupLedger {
        try JSONDecoder().decode(BackupLedger.self, from: Data(contentsOf: ledgerFolder(phone).appendingPathComponent("ledger.json")))
    }

    /// A new one is a new start of the app: only what is on disk is known.
    private func engine(_ phone: String = "a") -> BackupEngine {
        let world = world!, cloud = cloud
        return BackupEngine(.init(storage: storage(phone), place: { FolderPlace(root: cloud, fail: world.fail) }, ledgerFolder: ledgerFolder(phone),
                                  temp: dir.appendingPathComponent(phone + "/temp", isDirectory: true), nowMs: { world.ms },
                                  sleep: { world.ms += Int64($0 * 1000); await world.onSleep?(); await Task.yield() },
                                  identity: { world.account }, device: "iPhone 17"))
    }

    private func vault(_ phone: String = "a", saved: Bool = true) throws -> PassSession {
        let s = try PassSession.localCreate(storage: storage(phone), fetch: fetch, password: "engine-pw-1234", nowMs: 0)
        if saved { try s.localMarkPhraseSaved() }
        return s
    }

    /// What AutoFill does while the app is closed: another session writes to the same store.
    private func addLogin(_ s: PassSession, _ title: String) throws {
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        let item: [String: Any] = ["type": "login", "title": title, "username": "u", "password": "p", "urls": [], "notes": "", "tags": [],
                                   "favorite": false, "created": 1, "updated": 1]
        let json = String(decoding: try JSONSerialization.data(withJSONObject: item), as: UTF8.self)
        _ = try s.saveItem(vaultId: vault.id, itemId: UUID().uuidString.lowercased(), itemJson: json, baseRevision: 0)
    }

    private func files() -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: cloud.path)) ?? []).filter { $0.hasSuffix(".bbpass-backup") }.sorted()
    }
    private func lineage(_ name: String) -> String? { BackupPolicy.parse(name)?.lineage }

    private func open(_ e: BackupEngine) async { e.phase(.active); await e.settled() }

    private func assertOn(_ e: BackupEngine, pending: Bool = false, line: UInt = #line) {
        guard case .on(let last?, pending) = e.status else { return XCTFail("\(e.status)", line: line) }
        XCTAssertLessThanOrEqual(Int64(last.timeIntervalSince1970 * 1000), world.ms, line: line)
    }

    private func copy(_ name: String) throws -> BackupFile {
        let (ms, lineage) = try XCTUnwrap(BackupPolicy.parse(name))
        let url = cloud.appendingPathComponent(name)
        return BackupFile(name: name, url: url, ms: ms, bytes: BackupFolder.size(url), lineage: lineage)
    }

    // MARK: only after a yes

    func testNothingIsWrittenBeforeAYesAndNoYesWithoutSavedWords() async throws {
        let s = try vault(saved: false)
        let e = engine()
        await open(e)
        e.backUpNow()
        e.answer(true)
        await e.settled()
        XCTAssertEqual(files(), [])
        XCTAssertEqual(e.status, .off(copyKept: nil))

        try s.localMarkPhraseSaved()
        e.answer(true)
        await e.settled()
        assertOn(e)
        XCTAssertEqual(files().count, 1)
        XCTAssertTrue(e.reachedICloud)

        // The file opens with the words alone, and its name and size are what the ledger says.
        let name = try XCTUnwrap(files().first)
        let path = cloud.appendingPathComponent(name).path
        let words = try s.localPhraseWords().joined(separator: " ")
        XCTAssertFalse(try localBackupCheckFile(path: path, secret: .words(words: words)).passwordOpens)
        XCTAssertThrowsError(try localBackupCheckFile(path: path, secret: .password(password: "engine-pw-1234")))
        XCTAssertEqual(try localBackupPeekFile(path: path).device, "iPhone 17")
        let l = try ledger()
        XCTAssertEqual(l.files.map(\.name), [name])
        XCTAssertEqual(l.files.first?.bytes, BackupFolder.size(cloud.appendingPathComponent(name)))
    }

    func testAnUnchangedVaultGetsNoSecondFileUnlessAsked() async throws {
        _ = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        await open(e)
        await open(engine())
        XCTAssertEqual(files().count, 1)
        e.backUpNow()   // the same second: the name is taken
        await e.settled()
        XCTAssertEqual(files().count, 2)
        assertOn(e)
    }

    func testChangesBecomeOneBackupAndAChangeDuringARunOneMore() async throws {
        let s = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        let start = world.ms
        for i in 0..<5 {
            try addLogin(s, "site \(i)")
            e.noteChange()
        }
        assertOn(e, pending: true)
        try await until { self.files().count == 2 }
        await e.settled()
        XCTAssertGreaterThanOrEqual(world.ms - start, BackupPolicy.quietMs)
        XCTAssertEqual(files().count, 2)

        try addLogin(s, "before")
        e.phase(.active)
        try addLogin(s, "during")
        e.phase(.active)
        await e.settled()
        await open(e)
        assertOn(e)
        XCTAssertEqual(try ledger().fingerprint, localStoreFingerprint(storage: storage("a")))
    }

    func testALargeVaultWaitsAnHourByItselfButNotForThePerson() async throws {
        let s = try vault()
        try addLogin(s, "Contract")
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        let rows = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(try s.pullItems(vaultId: vault.id, since: 0).utf8)) as? [String: Any])
        let item = try XCTUnwrap((rows["items"] as? [[String: Any]])?.first?["id"] as? String)
        _ = try s.attachUpload(vaultId: vault.id, itemId: item, name: "f.bin", mime: "x/y", bytes: Data(count: 51_000_000), progress: NoAttachProgress())
        let e = engine()
        e.answer(true)
        await e.settled()
        let start = world.ms
        try addLogin(s, "later")
        e.phase(.active)
        try await until { self.files().count == 2 }
        await e.settled()
        XCTAssertGreaterThanOrEqual(world.ms - start, BackupPolicy.largeIntervalMs)
        try addLogin(s, "now")
        let before = world.ms
        e.backUpNow()
        await e.settled()
        XCTAssertEqual(files().count, 2, "the newest two are kept")
        XCTAssertLessThan(world.ms - before, 60_000)
        assertOn(e)
        XCTAssertEqual(try ledger().fingerprint, localStoreFingerprint(storage: storage("a")))
    }

    private func until(_ done: () -> Bool) async throws {
        for _ in 0..<500 where !done() { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertTrue(done())
    }

    // MARK: F4

    func testAHalfErasedVaultIsNotBackedUpAndTouchesNothing() async throws {
        _ = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        let before = files()
        try storage("a").remove(name: "store.json")
        e.backUpNow()
        await e.settled()
        try storage("a").write(name: "store.json", bytes: Data(#"{"v":1,"vaults":[]}"#.utf8))
        e.backUpNow()
        await e.settled()
        XCTAssertEqual(files(), before)
        XCTAssertEqual(try ledger().files.map(\.name), before)
    }

    // MARK: F7, F12

    func testNoUploadedFileGoesWhileNewerOnesWait() async throws {
        let s = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        for i in 0..<3 {
            world.ms += 1000
            try addLogin(s, "up \(i)")
            await open(e)
        }
        let uploaded = files()
        XCTAssertEqual(uploaded.count, 3)
        guard case .on(let last, _) = e.status else { return XCTFail("\(e.status)") }

        for (fail, problem) in [(FolderPlace.Fail.offline, BackupProblem.offline), (.full, .full)] {
            world.fail = fail
            for i in 0..<5 {
                world.ms += day
                try addLogin(s, "\(fail) \(i)")
                await open(e)
                XCTAssertEqual(e.status, .failed(problem, last: last), "never a time iCloud did not confirm")
            }
            let waiting = files()
            await open(engine())   // unchanged: the file that waits is enough
            XCTAssertEqual(files(), waiting)
            XCTAssertTrue(Set(uploaded).isSubset(of: files()))
        }

        // The network returns.
        e.networkChanged(online: false)
        world.fail = nil
        e.networkChanged(online: true)
        await e.settled()
        assertOn(e)
        XCTAssertEqual(try ledger().files.map(\.name).sorted(), files())
        XCTAssertLessThan(files().count, 9)
    }

    func testSignedOutWritesNothingAndTriesAgain() async throws {
        _ = try vault()
        world.fail = .signedOut
        let e = engine()
        e.answer(true)
        await e.settled()
        XCTAssertEqual(e.status, .failed(.signedOut, last: nil))
        XCTAssertEqual(files(), [])
        XCTAssertFalse(e.reachedICloud)
        XCTAssertFalse(e.hasCopies)
        world.fail = nil
        await open(e)
        assertOn(e)
        XCTAssertTrue(e.reachedICloud)
    }

    func testAnUploadThatStandsStillIsPendingAndCountsLater() async throws {
        _ = try vault()
        world.fail = .slow
        let e = engine()
        // FolderPlace uploads for ten real seconds; the engine's clock runs ahead, so it stops waiting first.
        world.onSleep = { [world] in world!.ms += 60_000 }
        e.answer(true)
        await e.settled()
        XCTAssertEqual(e.status, .on(last: nil, pending: true))
        XCTAssertFalse(e.reachedICloud)
        world.fail = nil
        e.placeChanged()
        await e.settled()
        assertOn(e)
        XCTAssertEqual(files().count, 1)
    }

    func testAnotherAppleAccountBacksUpAgainAndDeletesNothing() async throws {
        _ = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        let first = files()
        world.account = nil   // signed out for a moment is not another account
        await open(e)
        world.account = "anna" as NSString
        await open(e)
        XCTAssertEqual(files(), first)

        world.ms += 5000
        world.account = "ben" as NSString
        await open(e)
        assertOn(e)
        XCTAssertEqual(files().count, 2)
        XCTAssertTrue(files().contains(first[0]))
        XCTAssertFalse(try ledger().files.contains { $0.name == first[0] })
    }

    func testACopyDeletedInICloudIsMadeAgain() async throws {
        _ = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        try FileManager.default.removeItem(at: cloud.appendingPathComponent(files()[0]))
        world.ms += 5000
        await open(e)
        assertOn(e)
        XCTAssertEqual(files().count, 1)
        XCTAssertEqual(try ledger().files.map(\.name), files())
    }

    // MARK: F8

    func testTwoPhonesWithTheSameVaultNeverTouchEachOthersFiles() async throws {
        let s = try vault("a")
        let a = engine("a")
        a.answer(true)
        await a.settled()
        // An old phone put back from a device backup: the vault is there, the ledger is not.
        let fm = FileManager.default
        try fm.createDirectory(at: dir.appendingPathComponent("b"), withIntermediateDirectories: true)
        try fm.copyItem(at: dir.appendingPathComponent("a/local"), to: dir.appendingPathComponent("b/local"))
        let b = engine("b")
        await open(b)
        XCTAssertEqual(files().count, 1, "no answer on this phone yet")
        world.ms += 5000
        b.answer(true)
        await b.settled()
        let lineages = [try ledger("a").lineage, try ledger("b").lineage]
        XCTAssertNotEqual(lineages[0], lineages[1])
        let theirs = files().filter { lineage($0) == lineages[0] }
        for i in 0..<12 {
            world.ms += 1000
            try addLogin(try PassSession.localOpenPassword(storage: storage("b"), fetch: fetch, password: "engine-pw-1234"), "b \(i)")
            await open(b)
        }
        XCTAssertLessThan(files().count, 13)
        XCTAssertEqual(files().filter { lineage($0) == lineages[0] }, theirs)
        await b.turnOff(deleteCopies: true)
        XCTAssertEqual(files(), theirs)
        XCTAssertFalse(b.hasCopies)
        withExtendedLifetime(s) {}
    }

    // MARK: F11

    func testALoginSavedWhileTheAppWasClosedIsBackedUpAtTheNextOpen() async throws {
        let s = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        world.ms += 5000
        try addLogin(s, "from AutoFill")
        let next = engine()
        await open(next)
        XCTAssertEqual(files().count, 2)
        assertOn(next)
        XCTAssertEqual(try ledger().files.last?.items, 1)
    }

    // MARK: F13

    func testANewVaultAfterAReinstallHasItsOwnLineageAndTheOldBackupStays() async throws {
        _ = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        let old = files()
        try FileManager.default.removeItem(at: dir.appendingPathComponent("a"))
        world.ms += 5000

        let next = engine()
        await next.lookForBackups()
        XCTAssertEqual(next.found.map(\.name), old)
        XCTAssertEqual(next.found.first?.info?.device, "iPhone 17")
        _ = try vault()
        await open(next)
        XCTAssertEqual(files(), old, "the old yes is not this vault's")
        next.answer(true)
        await next.settled()
        XCTAssertEqual(files().count, 2)
        XCTAssertEqual(Set(files().compactMap(lineage)).count, 2)
        await next.turnOff(deleteCopies: true)
        XCTAssertEqual(files(), old)
    }

    func testARestoredVaultWritesItsOwnFilesAndDeletesWhatItCameFrom() async throws {
        let s = try vault("a")
        let a = engine("a")
        a.answer(true)
        await a.settled()
        let source = try copy(files()[0])
        let words = try s.localPhraseWords().joined(separator: " ")
        _ = try localBackupRestoreFile(storage: storage("b"), path: source.url.path, secret: .words(words: words))
        // A third phone's file must survive every delete.
        let other = BackupPolicy.fileName(ms: world.ms, lineage: "ffee0011")
        try Data("other".utf8).write(to: cloud.appendingPathComponent(other))
        world.ms += 5000

        let b = engine("b")
        b.restored(from: source)
        XCTAssertTrue(b.hasCopies)
        b.answer(true)
        await b.settled()
        assertOn(b)
        let l = try ledger("b")
        XCTAssertTrue(l.restoredFrom.contains(source.lineage))
        XCTAssertNotEqual(l.lineage, source.lineage)
        XCTAssertEqual(files().count, 3)
        await b.vaultGone(deleteCopies: true)
        XCTAssertEqual(files(), [other])
        XCTAssertFalse(b.hasCopies)
    }

    // MARK: F15 and the end of a vault

    func testCopiesThatCouldNotBeDeletedStayListed() async throws {
        _ = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        for fail in [FolderPlace.Fail.offline, .signedOut] {
            world.fail = fail
            await e.turnOff(deleteCopies: true)
            XCTAssertTrue(e.hasCopies)
            XCTAssertEqual(files().count, 1)
            guard case .off(let kept?) = e.status else { return XCTFail("\(e.status)") }
            XCTAssertEqual(kept.device, "iPhone 17")
        }
        world.fail = nil
        await e.turnOff(deleteCopies: true)
        XCTAssertEqual(files(), [])
        XCTAssertEqual(e.status, .off(copyKept: nil))
    }

    func testAnErasedVaultKeepsItsCopiesUnlessAskedAndIsAskedAgain() async throws {
        _ = try vault()
        let e = engine()
        e.answer(true)
        await e.settled()
        try localEraseFromDevice(storage: storage("a"))
        await open(e)
        guard case .off(_?) = e.status else { return XCTFail("\(e.status)") }
        await e.vaultGone(deleteCopies: false)
        XCTAssertEqual(files().count, 1)
        XCTAssertTrue(e.hasCopies)
        XCTAssertEqual(try ledger().answer, .unasked)
        await e.vaultGone(deleteCopies: true)
        XCTAssertEqual(files(), [])
    }

    func testTheDeviceIsTheModelNeverAName() {
        XCTAssertEqual(BackupDevice.name("iPhone17,1"), "iPhone 16 Pro")
        XCTAssertEqual(BackupDevice.name("iPhone99,9"), "iPhone")
        XCTAssertTrue(BackupDevice.model.hasPrefix("iPhone"))
    }
}
