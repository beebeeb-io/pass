import XCTest
@testable import Beebeeb_Pass

/// pass-ios-backup 04: which backups may go (F6, F7, F8) and the file names that decide what counts as ours.
final class BackupPolicyTests: XCTestCase {
    private let day: Int64 = 86_400_000
    private let t0: Int64 = 1_790_000_000_000
    private let a = "0a1b2c3d"
    private let b = "ffee0011"

    private func file(_ ms: Int64, _ lineage: String? = nil, items: Int? = 3, bytes: Int64 = 10_000,
                      uploaded: Bool = true, verified: Bool = true) -> BackupLedger.File {
        let l = lineage ?? a
        return .init(name: BackupPolicy.fileName(ms: ms, lineage: l), ms: ms, bytes: bytes, lineage: l, items: items,
                     uploaded: uploaded, verified: verified)
    }

    /// Adds the files as the engine does, pruning after each one.
    private func run(_ files: [BackupLedger.File], nowMs: Int64? = nil) -> BackupLedger {
        var ledger = BackupLedger(storeId: "s", lineage: a)
        for f in files {
            ledger.add(f)
            let gone = BackupPolicy.toRemove(ledger.files, lineage: a, nowMs: nowMs ?? f.ms)
            ledger.files.removeAll { gone.contains($0.name) }
        }
        return ledger
    }

    func testFileName() {
        let name = BackupPolicy.fileName(ms: 1_790_000_000_999, lineage: a)
        XCTAssertEqual(name, "Pass backup 2026-09-21 141320 0a1b2c3d.bbpass-backup")
        XCTAssertEqual(BackupPolicy.parse(name)?.ms, 1_790_000_000_000)
        XCTAssertEqual(BackupPolicy.parse(name)?.lineage, a)
        for other in ["", "Pass backup.bbpass-backup", name + ".icloud", "x" + name,
                      "Pass backup 2026-09-21 141320 0A1B2C3D.bbpass-backup",
                      "Pass backup 2026-09-21 141320 0a1b2c3d 2.bbpass-backup",
                      "Pass backup 2026-9-21 141320 0a1b2c3d.bbpass-backup",
                      "Pass backup 2026-02-30 141320 0a1b2c3d.bbpass-backup",
                      "Pass backup 2026-09-21 141320 0a1b2c3.bbpass-backup"] {
            XCTAssertNil(BackupPolicy.parse(other), other)
        }
    }

    func testDue() {
        func due(_ fp: String?, last: String?, lastMs: Int64?, bytes: Int64, now: Int64) -> Bool {
            BackupPolicy.due(fingerprint: fp, last: last, lastMs: lastMs, bytes: bytes, nowMs: now)
        }
        XCTAssertFalse(due(nil, last: nil, lastMs: nil, bytes: 1, now: t0))
        XCTAssertFalse(due("x", last: "x", lastMs: t0, bytes: 1, now: t0 + day))
        XCTAssertTrue(due("y", last: "x", lastMs: t0, bytes: 1, now: t0 + 1))
        XCTAssertFalse(due("y", last: "x", lastMs: t0, bytes: 60_000_000, now: t0 + 3_599_999))
        XCTAssertTrue(due("y", last: "x", lastMs: t0, bytes: 60_000_000, now: t0 + 3_600_000))
        XCTAssertTrue(due("y", last: "x", lastMs: t0, bytes: 60_000_000, now: t0 - 1))
        XCTAssertEqual(BackupPolicy.changeDeadline(firstChangeMs: 0, lastChangeMs: 1_000), 21_000)
        XCTAssertEqual(BackupPolicy.changeDeadline(firstChangeMs: 0, lastChangeMs: 299_000), 300_000)
    }

    func testKeepsNewestThreeAndFiveDays() {
        // Two backups a day for 8 days.
        let files = (0..<8).flatMap { d in [file(t0 + Int64(d) * day), file(t0 + Int64(d) * day + 1000)] }
        let left = run(files).files.map(\.ms).sorted()
        let want = [3, 4, 5, 6].map { t0 + Int64($0) * day + 1000 } + [t0 + 7 * day, t0 + 7 * day + 1000]
        XCTAssertEqual(left, want)
    }

    // F6: the vault shrinks and more backups follow.
    func testShrunkVaultKeepsTheFullFileThirtyDays() {
        // The full backup was made long before the items went: the vault had not changed since.
        let full = file(t0 - 40 * day, items: 214)
        let after = (0..<31).flatMap { d in (0..<4).map { file(t0 + Int64(d) * day + Int64($0) * 1000) } }
        let within = run([full] + after.filter { $0.ms <= t0 + 29 * day + 4000 }, nowMs: t0 + 29 * day + 4000)
        XCTAssertTrue(within.files.contains { $0.items == 214 })
        // Also right at 30 days after the first smaller backup.
        var ledger = run([full] + after.filter { $0.ms < t0 + 5 * day })
        XCTAssertFalse(BackupPolicy.toRemove(ledger.files, lineage: a, nowMs: t0 + 30 * day).contains(full.name))
        // Long after, it may go.
        for f in after where f.ms > t0 + 5 * day { ledger.add(f) }
        XCTAssertTrue(BackupPolicy.toRemove(ledger.files, lineage: a, nowMs: t0 + 31 * day).contains(full.name))
    }

    func testLargeFilesKeepTwoAndTheMost() {
        let big: Int64 = 60_000_000
        let files = [file(t0, items: 9, bytes: big)] + (1...6).map { file(t0 + Int64($0) * day, bytes: big) }
        XCTAssertEqual(run(files).files.map(\.ms), [t0, t0 + 5 * day, t0 + 6 * day])
    }

    // F7: offline or full, the newer files never reached iCloud.
    func testNoUploadedFileGoesUntilANewerOneIsUploaded() {
        let old = (0..<3).map { file(t0 + Int64($0) * 1000) }
        let waiting = (1...9).map { file(t0 + Int64($0) * day, uploaded: false) }
        let gone = BackupPolicy.toRemove(old + waiting, lineage: a, nowMs: t0 + 10 * day)
        XCTAssertTrue(Set(gone).isDisjoint(with: old.map(\.name)))
        XCTAssertFalse(gone.isEmpty)  // never-uploaded ones make room
        XCTAssertFalse(gone.contains(waiting.last!.name))
        let after = BackupPolicy.toRemove(old + waiting + [file(t0 + 10 * day)], lineage: a, nowMs: t0 + 10 * day)
        XCTAssertTrue(Set(old.map(\.name)).isSubset(of: after))
    }

    func testUnverifiedFileRemovesNothing() {
        let files = (0..<3).map { file(t0 + Int64($0) * 1000) } + (1...9).map { file(t0 + Int64($0) * day, verified: false) }
        XCTAssertEqual(BackupPolicy.toRemove(files, lineage: a, nowMs: t0 + 10 * day), [])
    }

    // F8: another phone's files, and files without a count, are never named.
    func testOtherLineagesAreNeverRemoved() {
        let theirs = (0..<10).map { file(t0 + Int64($0) * 1000, b, items: nil) }
        let counted = (0..<10).map { file(t0 + Int64($0) * 2000, b) }
        let mine = (0..<10).map { file(t0 + day + Int64($0) * 1000) }
        let uncounted = file(t0 - 50 * day, items: nil)
        let gone = BackupPolicy.toRemove(theirs + counted + [uncounted] + mine, lineage: a, nowMs: t0 + 2 * day)
        XCTAssertEqual(gone, mine.prefix(7).map(\.name))
        // A newer file of another lineage does not count as the newer one.
        XCTAssertEqual(BackupPolicy.toRemove(mine, lineage: b, nowMs: t0), [])
    }

    func testLedgerIsFreshForAnotherStoreOrADamagedFile() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        var ledger = BackupLedger.load(storeId: "one", in: dir)
        XCTAssertTrue(BackupPolicy.isLineage(ledger.lineage))
        ledger.answer = .yes
        ledger.add(file(t0, ledger.lineage))
        try ledger.save(in: dir)
        XCTAssertEqual(BackupLedger.load(storeId: "one", in: dir), ledger)
        XCTAssertEqual(try dir.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)

        let other = BackupLedger.load(storeId: "two", in: dir)
        XCTAssertEqual(other.answer, .unasked)
        XCTAssertNotEqual(other.lineage, ledger.lineage)

        let json = dir.appendingPathComponent("ledger.json")
        try Data("{ not json".utf8).write(to: json)
        let fresh = BackupLedger.load(storeId: "one", in: dir)
        XCTAssertEqual(fresh.answer, .unasked)
        XCTAssertNotEqual(fresh.lineage, ledger.lineage)
        XCTAssertEqual(try Data(contentsOf: json), Data("{ not json".utf8))  // reading removes nothing
    }
}
