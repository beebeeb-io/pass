import XCTest
import Security
@testable import Beebeeb_Pass

/// Simulator only: writes Drive-shaped items into the shared group and removes them again. On a device that group
/// holds the real Drive sign-in, so every test is skipped there before anything is written or deleted.
final class DriveKeychainTests: XCTestCase {
    private let pass = URL(string: "https://api.beebeeb.io")!
    private let g = DriveKeychain.group

    private func put(service: String, account: String, _ value: Data) {
        let q: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service,
                                  kSecAttrAccount: account, kSecAttrAccessGroup: g]
        SecItemDelete(q as CFDictionary)
        var a = q
        a[kSecValueData] = value
        a[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        XCTAssertEqual(SecItemAdd(a as CFDictionary, nil), errSecSuccess)
    }

    private func putStr(_ account: String, _ v: String) {
        put(service: DriveKeychain.stringsService, account: account, Data(v.utf8))
    }

    private func wipe() {
        for (svc, acc) in [(DriveKeychain.stringsService, DriveKeychain.tokenAccount),
                           (DriveKeychain.stringsService, DriveKeychain.apiBaseAccount),
                           (DriveKeychain.stringsService, DriveKeychain.userIdAccount),
                           (DriveKeychain.stringsService, DriveKeychain.ownerAccount),
                           (DriveKeychain.simulatorRawService, DriveKeychain.wrappedAccount)] {
            SecItemDelete([kSecClass: kSecClassGenericPassword, kSecAttrService: svc, kSecAttrAccount: acc,
                           kSecAttrAccessGroup: g] as CFDictionary)
        }
    }

    private func fill(owner: String = "u1", base: String = "https://api.beebeeb.io") {
        putStr(DriveKeychain.tokenAccount, "tok")
        putStr(DriveKeychain.apiBaseAccount, base)
        putStr(DriveKeychain.userIdAccount, "u1")
        putStr(DriveKeychain.ownerAccount, owner)
        put(service: DriveKeychain.simulatorRawService, account: DriveKeychain.wrappedAccount,
            Data(repeating: 7, count: 32))
    }

    private func count() -> Int {
        var n = 0
        for cls in [kSecClassGenericPassword, kSecClassKey] {
            let q: [CFString: Any] = [kSecClass: cls, kSecAttrAccessGroup: g, kSecReturnAttributes: true,
                                      kSecMatchLimit: kSecMatchLimitAll]
            var r: CFTypeRef?
            if SecItemCopyMatching(q as CFDictionary, &r) == errSecSuccess, let a = r as? [Any] { n += a.count }
        }
        return n
    }

    override func setUpWithError() throws {
        #if targetEnvironment(simulator)
        wipe()
        #else
        throw XCTSkip("simulator only: these tests write and delete items in the keychain group shared with Drive")
        #endif
    }

    // tearDown also runs after a skipped setUp, so the wipe is guarded here too.
    override func tearDown() {
        #if targetEnvironment(simulator)
        wipe()
        #endif
    }

    func testAbsentIsNil() { XCTAssertNil(DriveKeychain.detect(passApiBase: pass)) }

    func testOwnerMismatchIsNil() {
        fill(owner: "other")
        XCTAssertNil(DriveKeychain.detect(passApiBase: pass))
    }

    func testOtherHostIsNil() {
        fill(base: "https://api.example.com")
        XCTAssertNil(DriveKeychain.detect(passApiBase: pass))
    }

    func testAllPresentGivesAccount() {
        fill()
        let a = DriveKeychain.detect(passApiBase: pass)
        XCTAssertEqual(a?.userId, "u1")
        XCTAssertEqual(a?.token, "tok")
    }

    func testDetectAndUnwrapLeaveItemCountUnchanged() async {
        fill()
        let before = count()
        _ = DriveKeychain.detect(passApiBase: pass)
        let r = await DriveKeychain.unwrapMasterKey(reason: "test")
        if case .key(let k) = r { XCTAssertEqual(k.count, 32) } else { XCTFail("expected key") }
        XCTAssertEqual(count(), before)
    }
}
