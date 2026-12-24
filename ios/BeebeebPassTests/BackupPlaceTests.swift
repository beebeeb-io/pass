import XCTest
@testable import Beebeeb_Pass

/// pass-ios-backup 05: a place that says "uploaded" too early, replaces a file or drops a version loses a vault (F12, F14).
/// Real iCloud is only on a real iPhone; here its answers are mapped, and the file work runs over a plain folder.
final class BackupPlaceTests: XCTestCase {
    private var root: URL!
    private let old = BackupPolicy.fileName(ms: 1_790_000_000_000, lineage: "0a1b2c3d")
    private let new = BackupPolicy.fileName(ms: 1_790_000_100_000, lineage: "0a1b2c3d")

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("place-" + UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }
    override func tearDown() { try? FileManager.default.removeItem(at: root) }

    private func temp(_ text: String) throws -> URL {
        let url = root.appendingPathComponent("out-" + UUID().uuidString)
        try Data(text.utf8).write(to: url)
        return url
    }
    private var cloud: URL { root.appendingPathComponent("cloud", isDirectory: true) }
    private func place(_ fail: FolderPlace.Fail? = nil) -> FolderPlace { FolderPlace(root: cloud, fail: fail) }
    private func text(_ url: URL) throws -> String { String(decoding: try Data(contentsOf: url), as: UTF8.self) }

    private func assertThrows<E: Error & Equatable>(_ want: E, line: UInt = #line, _ call: () async throws -> Void) async {
        do { try await call(); XCTFail("no error", line: line) } catch { XCTAssertEqual(error as? E, want, "\(error)", line: line) }
    }

    // MARK: F12, what iOS says

    func testUploadedOnlyWhenIOSSaysSo() {
        XCTAssertEqual(CloudFacts(bytes: 200).state(online: true), .local)
        XCTAssertEqual(CloudFacts(bytes: 200, uploading: true, uploadPercent: 100).state(online: true), .uploading(sent: 200, total: 200))
        XCTAssertEqual(CloudFacts(bytes: 200, uploading: true, uploadPercent: 25).state(online: true), .uploading(sent: 50, total: 200))
        XCTAssertEqual(CloudFacts(bytes: 200).state(online: false), .failed(.offline))
        XCTAssertEqual(CloudFacts(bytes: 200, uploaded: true).state(online: true), .uploaded)
        XCTAssertEqual(CloudFacts(bytes: 200, uploaded: true).state(online: false), .uploaded)
        XCTAssertEqual(CloudFacts(uploaded: true, here: false).state(online: true), .remote)
        XCTAssertEqual(CloudFacts(uploaded: true, here: false, downloading: true, downloadPercent: 40).state(online: true), .downloading(0.4))
    }

    func testErrorsBecomeProblems() {
        let quota = NSError(domain: NSCocoaErrorDomain, code: NSUbiquitousFileNotUploadedDueToQuotaError)
        let wrapped = NSError(domain: "BRCloudDocsErrorDomain", code: 1, userInfo: [NSUnderlyingErrorKey: quota])
        let server = NSError(domain: NSCocoaErrorDomain, code: NSUbiquitousFileUbiquityServerNotAvailable)
        let disk = NSError(domain: NSCocoaErrorDomain, code: NSFileWriteOutOfSpaceError)
        for online in [true, false] {
            XCTAssertEqual(CloudFacts(uploadError: quota).state(online: online), .failed(.full))
            XCTAssertEqual(CloudFacts(uploadError: wrapped).state(online: online), .failed(.full))
        }
        XCTAssertEqual(CloudFacts(uploadError: server).state(online: false), .failed(.offline))
        XCTAssertEqual(CloudFacts(uploadError: server).state(online: true), .failed(.other))
        XCTAssertEqual(CloudFacts(uploadError: disk).state(online: true), .failed(.other), "a full iPhone is not a full iCloud")
    }

    func testNoAccountIsSignedOutAndNotAnEmptyList() async throws {
        try XCTSkipIf(FileManager.default.ubiquityIdentityToken != nil, "this device has an iCloud account")
        let place = ICloudPlace()
        let problem = await place.problem()
        XCTAssertEqual(problem, .signedOut)
        let state = await place.state(name: old)
        XCTAssertEqual(state, .failed(.signedOut))
        await assertThrows(BackupProblem.signedOut) { _ = try await place.list() }
        let file = try temp("new")
        await assertThrows(BackupProblem.signedOut) { try await place.put(file, name: self.new) }
        XCTAssertEqual(try text(file), "new")
    }

    // MARK: F12, the folder

    func testPutMovesAndNeverReplaces() async throws {
        let first = try temp("first"), second = try temp("second")
        try await place().put(first, name: old)
        XCTAssertFalse(FileManager.default.fileExists(atPath: first.path))
        await assertThrows(BackupError.alreadyExists) { try await self.place().put(second, name: self.old) }
        XCTAssertEqual(try text(cloud.appendingPathComponent(old)), "first")
        XCTAssertEqual(try text(second), "second")
        let state = await place().state(name: old)
        XCTAssertEqual(state, .uploaded)
        await assertThrows(BackupError.ioFailed) { try await self.place().put(second, name: "../" + self.new) }
    }

    func testFullAndOfflineKeepTheOldFileAndUploadLater() async throws {
        try await place().put(try temp("old"), name: old)
        for (fail, problem) in [(FolderPlace.Fail.full, BackupProblem.full), (.offline, .offline)] {
            let p = place(fail)
            let said = await p.problem()
            XCTAssertEqual(said, problem)
            try await p.put(try temp("new"), name: new)
            let states = [await p.state(name: old), await p.state(name: new)]
            XCTAssertEqual(states, [.uploaded, .failed(problem)])
            let later = await place().state(name: new)
            XCTAssertEqual(later, .uploaded)
            try await place().remove(names: [new])
        }
        await assertThrows(BackupProblem.offline) { try await self.place(.offline).remove(names: [self.old]) }
        await assertThrows(BackupProblem.signedOut) { try await self.place(.signedOut).remove(names: [self.old]) }
        await assertThrows(BackupProblem.signedOut) { _ = try await self.place(.signedOut).list() }
        XCTAssertEqual(try text(cloud.appendingPathComponent(old)), "old")
    }

    func testSlowUploadIsNotUploaded() async throws {
        var p = place(.slow)
        p.slowSeconds = 1
        try await p.put(try temp("0123456789"), name: new)
        guard case .uploading(_, 10) = await p.state(name: new) else { return XCTFail("not uploading") }
        try await Task.sleep(for: .seconds(1.2))
        let state = await p.state(name: new)
        XCTAssertEqual(state, .uploaded)
    }

    func testListRemoveAndFetch() async throws {
        let none = try await place().list()
        XCTAssertEqual(none, [])
        try await place().put(try temp("old"), name: old)
        try await place().put(try temp("newer"), name: new)
        try Data("x".utf8).write(to: cloud.appendingPathComponent("holiday.bbpass-backup"))
        let files = try await place().list()
        XCTAssertEqual(files.map(\.name), [new, old])
        XCTAssertEqual(files.map(\.bytes), [5, 3])
        XCTAssertEqual(files.map(\.ms), [1_790_000_100_000, 1_790_000_000_000])
        XCTAssertEqual(files.map(\.lineage), ["0a1b2c3d", "0a1b2c3d"])
        let copy = try await place().fetch(files[0]) { _ in }
        XCTAssertEqual(try text(copy), "newer")
        try FileManager.default.removeItem(at: copy.deletingLastPathComponent())
        try await place().remove(names: [old, old])
        let left = try await place().list()
        XCTAssertEqual(left.map(\.name), [new])
    }

    // MARK: F14

    func testTwoVersionsOfOneFileAreBothListedAndStay() async throws {
        try await place().put(try temp("mine"), name: old)
        let versions = cloud.appendingPathComponent(".versions/" + old, isDirectory: true)
        try FileManager.default.createDirectory(at: versions, withIntermediateDirectories: true)
        try Data("theirs".utf8).write(to: versions.appendingPathComponent("1"))
        // Two files made with one name: iCloud Drive numbers the second.
        let numbered = old.replacingOccurrences(of: ".bbpass-backup", with: " 2.bbpass-backup")
        try Data("third".utf8).write(to: cloud.appendingPathComponent(numbered))

        for _ in 0..<2 {
            let files = try await place().list()
            XCTAssertEqual(files.count, 3)
            XCTAssertEqual(Set(files.map(\.id)).count, 3)
            XCTAssertEqual(files.map(\.name).sorted(), [old, old, numbered].sorted())
            var texts: Set<String> = []
            for file in files {
                let copy = try await place().fetch(file) { _ in }
                texts.insert(try text(copy))
                try FileManager.default.removeItem(at: copy.deletingLastPathComponent())
            }
            XCTAssertEqual(texts, ["mine", "theirs", "third"])
        }
    }

    // MARK: which place

    func testTheFolderComesFromTheLaunchEnvironment() {
        XCTAssertNil(FolderPlace.fromEnvironment([:]))
        XCTAssertNil(FolderPlace.fromEnvironment(["BB_BACKUP_FAIL": "full"]))
        let p = FolderPlace.fromEnvironment(["BB_BACKUP_DIR": "/x", "BB_BACKUP_FAIL": "signedOut"])
        XCTAssertEqual(p?.root.path, "/x")
        XCTAssertEqual(p?.fail, .signedOut)
    }
}
