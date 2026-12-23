import Foundation

/// Pure rules of the backup: file names, when one is due, which may go.
enum BackupPolicy {
    /// A change is backed up this long after the last one, and at most `maxWaitMs` after the first while they go on.
    static let quietMs: Int64 = 20_000
    static let maxWaitMs: Int64 = 5 * 60_000
    /// Files over this size are written at most once per `largeIntervalMs` by itself, and fewer of them are kept.
    static let largeBytes: Int64 = 50_000_000
    static let largeIntervalMs: Int64 = 3_600_000
    /// So many own files may wait for their upload at most.
    static let maxWaiting = 3
    private static let dayMs: Int64 = 86_400_000

    private static let prefix = "Pass backup "
    private static let suffix = ".bbpass-backup"

    private static func stamp() -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = Calendar(identifier: .gregorian)
        f.timeZone = TimeZone(secondsFromGMT: 0)
        f.dateFormat = "yyyy-MM-dd HHmmss"
        return f
    }

    static func isLineage(_ s: String) -> Bool {
        s.utf8.count == 8 && s.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }

    /// `Pass backup YYYY-MM-DD HHMMSS <lineage>.bbpass-backup`, UTC, whole seconds.
    static func fileName(ms: Int64, lineage: String) -> String {
        prefix + stamp().string(from: Date(timeIntervalSince1970: TimeInterval(ms / 1000))) + " " + lineage + suffix
    }

    /// Nil for a name that is not exactly ours.
    static func parse(_ name: String) -> (ms: Int64, lineage: String)? {
        guard name.hasPrefix(prefix), name.hasSuffix(suffix) else { return nil }
        // date, time, lineage
        let parts = name.dropFirst(prefix.count).dropLast(suffix.count).split(separator: " ", omittingEmptySubsequences: false)
        guard parts.count == 3, isLineage(String(parts[2])),
              let date = stamp().date(from: "\(parts[0]) \(parts[1])") else { return nil }
        let ms = Int64(date.timeIntervalSince1970) * 1000
        let lineage = String(parts[2])
        // The formatter is lenient about widths and signs: only the exact spelling counts.
        guard fileName(ms: ms, lineage: lineage) == name else { return nil }
        return (ms, lineage)
    }

    /// When to write after changes that have not stopped: the quiet time after the last, capped from the first.
    static func changeDeadline(firstChangeMs: Int64, lastChangeMs: Int64) -> Int64 {
        min(lastChangeMs + quietMs, firstChangeMs + maxWaitMs)
    }

    /// Whether a backup should be written now by itself. `fingerprint` is the store's (nil without a vault),
    /// `last` and `lastMs` belong to the last confirmed backup, `bytes` is the size of a backup of this vault.
    static func due(fingerprint: String?, last: String?, lastMs: Int64?, bytes: Int64, nowMs: Int64) -> Bool {
        guard let fingerprint, fingerprint != last else { return false }
        guard bytes > largeBytes, let lastMs, nowMs >= lastMs else { return true }  // a clock set back never blocks
        return nowMs - lastMs >= largeIntervalMs
    }

    /// Waiting files that must go before one more is written, oldest first.
    static func waitingToRemove(_ files: [BackupLedger.File], lineage: String) -> [String] {
        files.filter { $0.lineage == lineage && !$0.uploaded }.sorted { $0.ms < $1.ms }.dropLast(maxWaiting - 1).map(\.name)
    }

    /// Names of the own lineage's files that may be removed, oldest first. `files` is what the ledger holds.
    ///
    /// Kept: a small file that is among the newest 3, or the newest of one of the last 5 days that had one; a large
    /// file that is among the newest 2; and the one with most items of the last 30 days (a file counts from when it was
    /// made until a newer one replaced it, plus 30 days). Anything else goes only when a newer verified file exists,
    /// and an uploaded file only when the newest verified one is uploaded. A file without a count is never removed.
    static func toRemove(_ files: [BackupLedger.File], lineage: String, nowMs: Int64) -> [String] {
        let own = files.filter { $0.lineage == lineage && parse($0.name)?.lineage == lineage }
        let verified = own.filter(\.verified).sorted { ($0.ms, $0.name) > ($1.ms, $1.name) }  // newest first
        guard let newestVerified = verified.first else { return [] }

        var keep = Set<String>()
        for (i, f) in verified.enumerated() where i < (f.bytes > largeBytes ? 2 : 3) { keep.insert(f.name) }

        var days = Set<Int64>()
        for f in verified where days.count < 5 {
            if days.insert(f.ms / dayMs).inserted, f.bytes <= largeBytes { keep.insert(f.name) }
        }

        // `max` returns the first of equals in a newest-first list only with a strict comparison: the newest wins a tie.
        let recent = verified.filter { ($0.replacedMs ?? $0.ms) >= nowMs - 30 * dayMs && $0.items != nil }
        if let most = recent.max(by: { $0.items! < $1.items! }) { keep.insert(most.name) }

        // Two entries of one name (F14) are kept or removed together.
        for f in own where f.items == nil { keep.insert(f.name) }
        // Nothing goes without a newer verified file; no uploaded file goes while that one is not in iCloud yet (F7).
        for f in own where f.ms >= newestVerified.ms || (f.uploaded && !newestVerified.uploaded) { keep.insert(f.name) }

        var seen = Set<String>()
        return own.sorted { ($0.ms, $0.name) < ($1.ms, $1.name) }
            .map(\.name)
            .filter { !keep.contains($0) && seen.insert($0).inserted }
    }
}
