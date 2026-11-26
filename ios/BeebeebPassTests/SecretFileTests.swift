import XCTest
@testable import Beebeeb_Pass

final class SecretFileTests: XCTestCase {
    private var dir: URL!
    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("secretfile-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: dir) }

    func testWrittenFileHasCompleteProtection() throws {
        let u = try XCTUnwrap(SecretFile.write("beebeeb-master-key.txt", "alpha bravo charlie", in: dir))
        XCTAssertEqual(try String(contentsOf: u, encoding: .utf8), "alpha bravo charlie")
        let p = try FileManager.default.attributesOfItem(atPath: u.path)[.protectionKey] as? FileProtectionType
        // The simulator may not report the attribute (nil); the device leg of pass-apple-122 covers that case.
        if let p { XCTAssertEqual(p, .complete) } else { print("SIM-NO-PROTECTION-ATTR") }
    }

    func testSweepDeletesKnownLeftoversOnly() throws {
        for n in SecretFile.leftoverNames + ["keep-me.txt"] {
            try "made-up words".write(to: dir.appendingPathComponent(n), atomically: true, encoding: .utf8)
        }
        SecretFile.sweepLeftovers(in: dir)
        for n in SecretFile.leftoverNames { XCTAssertFalse(FileManager.default.fileExists(atPath: dir.appendingPathComponent(n).path), n) }
        XCTAssertTrue(FileManager.default.fileExists(atPath: dir.appendingPathComponent("keep-me.txt").path))
    }
}
