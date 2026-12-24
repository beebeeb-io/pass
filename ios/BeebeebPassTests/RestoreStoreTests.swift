import XCTest
@testable import Beebeeb_Pass

/// pass-ios-backup 06: a restore over a vault must never cost that vault. F5 (fails halfway), F9 (killed after every step)
/// and F10 (wrong secret, damaged file), on real folders and real backup files.
final class RestoreStoreTests: XCTestCase {
    private let oldPassword = "the-old-vault-pw-1"
    private let password = "the-backup-pw-2345"
    private let newPassword = "a-new-restored-pw-6"
    private let fetch = URLSessionFetch(base: "http://localhost:1")
    private var dir: URL!
    private var base: URL!
    private var passwordFile: URL!
    private var wordsFile: URL!
    private var words = ""
    private var forgot = 0

    /// `local/` holds the old vault: one item, Face ID on. The two files hold another one with two items.
    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("restore-" + UUID().uuidString, isDirectory: true)
        base = dir.appendingPathComponent("group", isDirectory: true)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        let old = try makeVault(GroupStorage(root: base.appendingPathComponent("local")), oldPassword, ["Old login"])
        try old.localAddSecret(credential: "face-id", secret: Data(repeating: 7, count: 32))

        let source = GroupStorage(root: dir.appendingPathComponent("source"))
        words = try makeVault(source, password, ["Northwind CRM", "Contoso mail"]).localPhraseWords().joined(separator: " ")
        passwordFile = dir.appendingPathComponent("normal.bbpass-backup")
        wordsFile = dir.appendingPathComponent("words.bbpass-backup")
        _ = try localBackupWriteFile(storage: source, path: passwordFile.path, nowMs: 9, device: nil, wordsOnly: false)
        _ = try localBackupWriteFile(storage: source, path: wordsFile.path, nowMs: 9, device: nil, wordsOnly: true)
        forgot = 0
    }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    // MARK: helpers

    @discardableResult private func makeVault(_ st: GroupStorage, _ pw: String, _ titles: [String]) throws -> PassSession {
        let s = try PassSession.localCreate(storage: st, fetch: fetch, password: pw, nowMs: 0)
        let vault = try XCTUnwrap(vaultIds(s).first)
        for t in titles {
            let item: [String: Any] = [
                "v": 2, "type": "login", "title": t, "urls": [], "notes": "", "created": 1, "updated": 1, "tags": [], "passkeys": [],
                "attachments": [], "sections": [], "favorite": false, "pinned": false,
                "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna@northwind.studio"]],
            ]
            let json = String(decoding: try JSONSerialization.data(withJSONObject: item), as: UTF8.self)
            _ = try s.saveItem(vaultId: vault, itemId: UUID().uuidString.lowercased(), itemJson: json, baseRevision: 0)
        }
        return s
    }

    private func vaultIds(_ s: PassSession) throws -> [String] {
        let v = try JSONSerialization.jsonObject(with: Data(try s.listVaults().utf8)) as? [[String: Any]]
        return (v ?? []).compactMap { $0["id"] as? String }
    }

    /// The titles in the vault at `root`/local, opened with this password; nil when it does not open.
    private func titles(_ root: URL, _ pw: String) -> [String]? {
        guard FileManager.default.fileExists(atPath: root.appendingPathComponent("local").path),
              let s = try? PassSession.localOpenPassword(storage: GroupStorage(root: root.appendingPathComponent("local")), fetch: fetch, password: pw),
              let ids = try? vaultIds(s) else { return nil }
        return ids.flatMap { id -> [String] in
            guard let page = try? s.pullItems(vaultId: id, since: 0),
                  let rows = (try? JSONSerialization.jsonObject(with: Data(page.utf8)) as? [String: Any])?["items"] as? [[String: Any]] else { return [] }
            return rows.compactMap { ($0["item"] as? [String: Any])?["title"] as? String }
        }.sorted()
    }

    private func places(_ root: URL, at: @escaping (RestorePlaces.Step) -> Void = { _ in }) -> RestorePlaces {
        RestorePlaces(base: root, temp: root.appendingPathComponent("temp", isDirectory: true), forgetFaceId: { self.forgot += 1 }, at: at)
    }

    private func tree(_ root: URL) throws -> [String: Data] {
        var out: [String: Data] = [:]
        for p in try FileManager.default.subpathsOfDirectory(atPath: root.path) {
            var folder: ObjCBool = false
            let u = root.appendingPathComponent(p)
            if FileManager.default.fileExists(atPath: u.path, isDirectory: &folder), !folder.boolValue { out[p] = try Data(contentsOf: u) }
        }
        return out
    }

    private func assertNothingLeft(_ root: URL, _ what: String = "", line: UInt = #line) throws {
        let names = try FileManager.default.contentsOfDirectory(atPath: root.path).filter { $0 != "local.lock" }
        XCTAssertEqual(names, ["local"], what, line: line)
    }

    private func assertFails(_ code: BackupError, _ p: RestorePlaces, _ file: URL, _ secret: BackupSecret, _ newPassword: String? = nil, line: UInt = #line) throws {
        let before = try tree(base.appendingPathComponent("local"))
        XCTAssertThrowsError(try p.restore(file: file, secret: secret, newPassword: newPassword), line: line) {
            XCTAssertEqual($0 as? BackupError, code, line: line)
        }
        XCTAssertEqual(try tree(base.appendingPathComponent("local")), before, "the old vault changed", line: line)
        try assertNothingLeft(base, line: line)
        XCTAssertEqual(forgot, 0, "the old Face ID secret went", line: line)
    }

    // MARK: F9

    /// Every step of a restore, as a kill there would leave the folders; the next launch looks at each.
    private func killAtEveryStep(_ file: URL, _ secret: BackupSecret, _ newPassword: String?, opensWith pw: String) throws {
        var left: [(RestorePlaces.Step, URL)] = []
        let p = places(base) { step in
            let copy = self.dir.appendingPathComponent("killed-" + step.rawValue, isDirectory: true)
            do { try FileManager.default.copyItem(at: self.base, to: copy) } catch { XCTFail("\(step): \(error)") }
            left.append((step, copy))
        }
        let info = try p.restore(file: file, secret: secret, newPassword: newPassword)
        XCTAssertEqual(info.items, 2)
        XCTAssertEqual(titles(base, pw), ["Contoso mail", "Northwind CRM"])
        try assertNothingLeft(base)
        XCTAssertEqual(forgot, 1)
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path), "the picked file went")

        XCTAssertEqual(left.map(\.0), RestorePlaces.Step.allCases)
        let swapped = try XCTUnwrap(RestorePlaces.Step.allCases.firstIndex(of: .swapped))
        for (i, (step, root)) in left.enumerated() {
            forgot = 0
            places(root).recover()
            try assertNothingLeft(root, step.rawValue)
            if i < swapped {
                XCTAssertEqual(titles(root, oldPassword), ["Old login"], step.rawValue)
                XCTAssertEqual(forgot, 0, step.rawValue)
            } else {
                XCTAssertEqual(titles(root, pw), ["Contoso mail", "Northwind CRM"], step.rawValue)
                XCTAssertNil(titles(root, oldPassword), step.rawValue)
                XCTAssertEqual(forgot, step == .done ? 0 : 1, step.rawValue)   // done: no folder is left to look at
            }
        }
    }

    func testKilledAtEveryStepWithThePassword() throws {
        try killAtEveryStep(passwordFile, .password(password), nil, opensWith: password)
    }
    func testKilledAtEveryStepWithTheWords() throws {
        try killAtEveryStep(wordsFile, .words(words), newPassword, opensWith: newPassword)
    }

    /// Killed while the file was still being unpacked, and while the replaced vault was being deleted.
    func testKilledHalfwayThroughAStep() throws {
        var half: URL?, deleting: URL?
        let p = places(base) { step in
            let copy = self.dir.appendingPathComponent("half-" + step.rawValue, isDirectory: true)
            if step == .restored { try? FileManager.default.copyItem(at: self.base, to: copy); half = copy }
            if step == .faceIdForgotten { try? FileManager.default.copyItem(at: self.base, to: copy); deleting = copy }
        }
        _ = try p.restore(file: passwordFile, secret: .password(password), newPassword: nil)
        let a = try XCTUnwrap(half), b = try XCTUnwrap(deleting)
        try FileManager.default.removeItem(at: a.appendingPathComponent("local-incoming/root.json"))
        try FileManager.default.removeItem(at: b.appendingPathComponent("local-replaced/store.json"))
        places(a).recover(); places(b).recover()
        XCTAssertEqual(titles(a, oldPassword), ["Old login"])
        XCTAssertEqual(titles(b, password), ["Contoso mail", "Northwind CRM"])
        try assertNothingLeft(a); try assertNothingLeft(b)
    }

    func testRecoverBringsTheReplacedVaultBackWhenLocalIsNotWhole() throws {
        let fm = FileManager.default
        try fm.moveItem(at: base.appendingPathComponent("local"), to: base.appendingPathComponent("local-replaced"))
        places(base).recover()
        XCTAssertEqual(titles(base, oldPassword), ["Old login"])
        try fm.moveItem(at: base.appendingPathComponent("local"), to: base.appendingPathComponent("local-replaced"))
        try fm.createDirectory(at: base.appendingPathComponent("local"), withIntermediateDirectories: true)
        places(base).recover()
        XCTAssertEqual(titles(base, oldPassword), ["Old login"])
        try assertNothingLeft(base)
        XCTAssertEqual(forgot, 0)
    }

    func testRecoverWithoutLeftoversTouchesNothing() throws {
        let before = try tree(base)
        places(base).recover()
        XCTAssertEqual(try tree(base), before)
        XCTAssertEqual(forgot, 0)
    }

    // MARK: F10

    func testWrongSecretOrDamagedFileLeavesTheVaultAsItWas() throws {
        let p = places(base)
        try assertFails(.wrongPassword, p, passwordFile, .password("not-the-password"))
        try assertFails(.wrongWords, p, wordsFile, .words("these are not the words"), newPassword)
        try assertFails(.passwordNotInBackup, p, wordsFile, .password(password))
        try assertFails(.ioFailed, p, wordsFile, .words(words))   // no new password: nothing would open it later
        try assertFails(.ioFailed, p, wordsFile, .words(words), "short")
        try assertFails(.ioFailed, p, dir.appendingPathComponent("absent"), .password(password))

        let whole = try Data(contentsOf: passwordFile)
        let bad = dir.appendingPathComponent("bad")
        try whole.prefix(whole.count / 2).write(to: bad)
        try assertFails(.damaged, p, bad, .password(password))
        var flipped = whole
        flipped[whole.count / 2] ^= 1
        try flipped.write(to: bad)
        try assertFails(.damaged, p, bad, .password(password))
        try Data("no backup".utf8).write(to: bad)
        try assertFails(.notABackup, p, bad, .password(password))
        XCTAssertEqual(titles(base, oldPassword), ["Old login"])
    }

    // MARK: F5

    /// No write reaches `local-incoming/`, as with a full disk; then there is room again.
    func testFailedWriteLeavesTheVaultAndARetryWorks() throws {
        let p = places(base) { step in
            if step == .copied { chmod(self.base.appendingPathComponent("local-incoming").path, 0o500) }
        }
        try assertFails(.ioFailed, p, passwordFile, .password(password))
        XCTAssertEqual(try places(base).restore(file: passwordFile, secret: .password(password), newPassword: nil).items, 2)
        XCTAssertEqual(titles(base, password), ["Contoso mail", "Northwind CRM"])
        try assertNothingLeft(base)
    }

    /// The new vault is damaged between the swap and its first opening: the old one comes back.
    func testOldVaultComesBackWhenTheNewOneDoesNotOpenInPlace() throws {
        let p = places(base) { step in
            if step == .setAside { try? Data("{}".utf8).write(to: self.base.appendingPathComponent("local/root.json")) }
        }
        try assertFails(.ioFailed, p, passwordFile, .password(password))
        XCTAssertEqual(titles(base, oldPassword), ["Old login"])
    }

    // MARK: no vault yet

    func testRestoreWithoutAVault() throws {
        try FileManager.default.removeItem(at: base.appendingPathComponent("local"))
        XCTAssertThrowsError(try places(base).restore(file: wordsFile, secret: .words("these are not the words"), newPassword: newPassword))
        XCTAssertFalse(localExists(storage: GroupStorage(root: base.appendingPathComponent("local"))))
        _ = try places(base).restore(file: wordsFile, secret: .words(words), newPassword: newPassword)
        XCTAssertEqual(titles(base, newPassword), ["Contoso mail", "Northwind CRM"])
        try assertNothingLeft(base)
    }

    // MARK: the lock

    /// `FolderLock` and the core's store lock are one lock: a core writer waits while it is held.
    func testTheSwapHoldsTheLockOfTheCore() throws {
        let local = base.appendingPathComponent("local")
        let s = try PassSession.localOpenPassword(storage: GroupStorage(root: local), fetch: fetch, password: oldPassword)
        let lock = try FolderLock(local, wait: 1)
        let wrote = expectation(description: "the core wrote")
        var free = false
        let guardFree = NSLock()
        DispatchQueue.global().async {
            do { try s.localMarkPhraseSaved() } catch { XCTFail("\(error)") }
            guardFree.withLock { XCTAssertTrue(free, "written while the lock was held") }
            wrote.fulfill()
        }
        Thread.sleep(forTimeInterval: 0.5)
        guardFree.withLock { free = true }
        lock.release()
        wait(for: [wrote], timeout: 5)
    }
}
