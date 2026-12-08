import XCTest
@testable import Beebeeb_Pass

/// pass-ios-autofill-faceid 02: turning Face ID on later for an offline vault. A wrong password must not store a
/// secret, and the "face-id" credential added to the vault file must open it (what AutoFill and passkeys do).
@MainActor
final class LocalFaceIdTests: XCTestCase {
    private var dir: URL!
    override func setUp() { dir = FileManager.default.temporaryDirectory.appendingPathComponent("localface-" + UUID().uuidString, isDirectory: true) }
    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    func testWrongPasswordDoesNotEnableFaceId() async throws {
        let st = GroupStorage(root: dir.appendingPathComponent("v", isDirectory: true))
        let s = try PassSession.localCreate(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "localface-pw-1234", nowMs: 0)
        let app = AppModel()
        app.session = s; app.localUnlocked = true
        let before = app.localFaceIdOn()
        let ok = await app.localSetFaceID(on: true, password: "not-the-password")
        XCTAssertFalse(ok)
        XCTAssertEqual(app.localFaceIdOn(), before)
    }

    func testFaceCredentialOpensTheVault() throws {
        let st = GroupStorage(root: dir.appendingPathComponent("v", isDirectory: true))
        let f = URLSessionFetch(base: "http://localhost:1")
        let s = try PassSession.localCreate(storage: st, fetch: f, password: "localface-pw-1234", nowMs: 0)
        let secret = Data((0..<32).map { UInt8($0) })
        try s.localAddSecret(credential: "face-id", secret: secret)
        XCTAssertNoThrow(try PassSession.localOpenSecret(storage: st, fetch: f, credential: "face-id", secret: secret))
        XCTAssertThrowsError(try PassSession.localOpenSecret(storage: st, fetch: f, credential: "face-id", secret: Data(repeating: 9, count: 32)))
    }
}
