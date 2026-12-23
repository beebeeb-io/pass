import Security
import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 152: the offline vault when the iPhone cannot store a file, and after a reinstall. A folder without write
/// permission stands in for a full iPhone: the same failing `Data.write` in `GroupStorage`.
@MainActor
final class LocalFailureTests: XCTestCase {
    private var dir: URL!
    private let fetch = URLSessionFetch(base: "http://localhost:1")
    private let pw = "localfail-pw-1234"
    private var shared: URL { URL(fileURLWithPath: GroupStorage.shared.folder()!) }

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("localfail-" + UUID().uuidString, isDirectory: true)
        clean()
    }
    override func tearDown() async throws { clean(); try? FileManager.default.removeItem(at: dir) }

    private func clean() {
        try? writable(shared, true)
        try? FileManager.default.removeItem(at: shared)
        KeyStore().localFaceIdDisable()
    }

    private func writable(_ u: URL, _ on: Bool) throws {
        try FileManager.default.setAttributes([.posixPermissions: on ? 0o755 : 0o555], ofItemAtPath: u.path)
    }

    /// The Face ID secret an earlier install left in the Keychain.
    private func leaveFaceSecret() {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "io.beebeeb.pass.vault",
                                kSecAttrAccount as String: "local-bio-secret", kSecUseDataProtectionKeychain as String: true,
                                kSecValueData as String: Data(repeating: 7, count: 32)]
        XCTAssertEqual(SecItemAdd(q as CFDictionary, nil), errSecSuccess)
    }
    private func faceSecretStored() -> Bool {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "io.beebeeb.pass.vault",
                                kSecAttrAccount as String: "local-bio-secret", kSecUseDataProtectionKeychain as String: true]
        return SecItemCopyMatching(q as CFDictionary, nil) != errSecItemNotFound
    }

    private func login(_ title: String) -> String {
        "{\"type\":\"login\",\"title\":\"\(title)\",\"username\":\"u\",\"password\":\"p\",\"urls\":[],\"notes\":\"\",\"tags\":[],\"favorite\":false,\"created\":1,\"updated\":1}"
    }
    private func titles(_ s: PassSession, _ vault: String) throws -> [String] {
        let o = try JSONSerialization.jsonObject(with: Data(s.pullItems(vaultId: vault, since: 0).utf8)) as? [String: Any]
        return (o?["items"] as? [[String: Any]] ?? []).compactMap { ($0["item"] as? [String: Any])?["title"] as? String }
    }

    func testFailedSaveLeavesTheOldItemAndTheRetryWorks() throws {
        let st = GroupStorage(root: dir)
        let s = try PassSession.localCreate(storage: st, fetch: fetch, password: pw, nowMs: 0)
        let vault = try XCTUnwrap(Decode.vaults(try s.listVaults()).first).id, id = newId()
        let rev = try s.saveItem(vaultId: vault, itemId: id, itemJson: login("old"), baseRevision: 0)
        try writable(dir, false)
        XCTAssertThrowsError(try s.saveItem(vaultId: vault, itemId: id, itemJson: login("new"), baseRevision: rev)) {
            XCTAssertEqual(AppModel.message($0), "Something went wrong. Nothing was changed. Try again in a moment.")
        }
        XCTAssertEqual(try titles(s, vault), ["old"], "the open session shows what is stored")
        try writable(dir, true)
        _ = try s.saveItem(vaultId: vault, itemId: id, itemJson: login("new"), baseRevision: rev)
        s.lock()
        let again = try PassSession.localOpenPassword(storage: st, fetch: fetch, password: pw)
        XCTAssertEqual(try Decode.vaults(try again.listVaults()).map(\.id), [vault])
        XCTAssertEqual(try titles(again, vault), ["new"])
    }

    func testFailedCreateIsRetriedWithTheSameWords() async throws {
        try FileManager.default.createDirectory(at: shared, withIntermediateDirectories: true)
        try writable(shared, false)
        let app = AppModel()
        app.startLocalSetup()
        let words = app.localWords
        app.localMasterSaved()
        for _ in 0..<2 {
            await app.localFinish(password: pw)
            XCTAssertEqual(app.stage, .localSetup(.password))
            XCTAssertEqual(app.error, "Pass couldn't save your vault. Check that this iPhone has free space, then tap Continue again. Your master key stays the same.")
        }
        app.localSetupBack(to: .master)
        XCTAssertTrue(app.localWords == words, "other words after the failure")
        app.localMasterSaved()
        XCTAssertNil(app.error)
        XCTAssertEqual(app.stage, .localSetup(.password))
        try writable(shared, true)
        await app.localFinish(password: "another-pw-5678")
        XCTAssertNil(app.error)
        XCTAssertEqual(app.stage, .localSetup(.faceId))
        XCTAssertTrue(try localMasterKeyMatches(words.joined(separator: " ")), "the saved words do not open the vault")
        XCTAssertEqual(app.vaults.count, 1)
    }

    /// A vault made meanwhile (or half made and not removable): the lock screen and a sentence, no code.
    func testCreateOverAVaultGoesToTheLockScreen() async throws {
        let app = AppModel()
        app.startLocalSetup()
        app.localMasterSaved()
        _ = try PassSession.localCreate(storage: GroupStorage.shared, fetch: fetch, password: pw, nowMs: 0)
        await app.localFinish(password: "another-pw-5678")
        XCTAssertEqual(app.stage, .localLocked)
        XCTAssertEqual(app.error, "This iPhone already has an offline vault.")
    }

    func testNewVaultAfterAReinstallStartsWithFaceIdOff() async throws {
        leaveFaceSecret()
        let app = AppModel()
        app.startLocalSetup()
        app.localMasterSaved()
        await app.localFinish(password: pw)
        app.localSkipFaceID()
        XCTAssertFalse(app.localFaceIdOn())
        XCTAssertFalse(faceSecretStored(), "AutoFill would still ask for Face ID")
        app.lock()
        XCTAssertFalse(app.localFaceIdOn())
    }

    /// Someone who already made such a vault with an earlier version: the lock screen turns it off.
    func testLeftFaceSecretOfAnotherVaultIsOff() throws {
        let s = try PassSession.localCreate(storage: GroupStorage.shared, fetch: fetch, password: pw, nowMs: 0)
        leaveFaceSecret()
        let app = AppModel()
        XCTAssertEqual(app.stage, .localLocked)
        XCTAssertFalse(app.localFaceIdOn())
        XCTAssertFalse(faceSecretStored())
        // The vault's own secret counts.
        try s.localAddSecret(credential: "face-id", secret: Data(repeating: 7, count: 32))
        leaveFaceSecret()
        XCTAssertTrue(app.localFaceIdOn())
    }

    /// The first start on a full iPhone: the folder cannot be made, and there is no vault.
    func testNoVaultWhenTheFolderCannotBeMade() throws {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try writable(dir, false)
        defer { try? writable(dir, true) }
        XCTAssertFalse(localExists(storage: GroupStorage(root: dir.appendingPathComponent("local", isDirectory: true))))
    }
}
