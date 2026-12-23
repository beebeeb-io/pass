import Foundation

/// The backup's small state file, `<app group>/backup/ledger.json`: outside `local/` and excluded from device backup, so
/// a phone restored from a device backup starts its own lineage. It holds no secret.
struct BackupLedger: Codable, Equatable {
    enum Answer: String, Codable { case unasked, yes, no }

    struct File: Codable, Equatable {
        var name: String
        var ms: Int64
        var bytes: Int64
        var lineage: String
        /// Nil for a file of another installation: it has no count here.
        var items: Int?
        var uploaded: Bool
        /// The file was read back and checked. Only such a file lets an older one go.
        var verified: Bool
        /// When a newer verified file of the same lineage took its place; set by `add`.
        var replacedMs: Int64? = nil
        /// The vault's fingerprint this file holds; nil when not known (an older ledger, or a file found in iCloud).
        var fingerprint: String? = nil
    }

    var storeId: String
    var answer: Answer = .unasked
    var lineage: String = ""
    /// Where this vault came from. Only a record: another phone may still write files of these lineages.
    var restoredFrom: [String] = []
    var fingerprint: String? = nil
    var lastMs: Int64? = nil
    var files: [File] = []
    var cloudIdentity: Data? = nil
    /// Files that iCloud stopped listing. Its list can be incomplete for a while, so one that shows up again counts again.
    var gone: [File]? = nil

    /// A new random lineage: 8 hex digits.
    static func newLineage() -> String {
        String(format: "%08x", UInt32.random(in: .min ... .max))
    }

    /// Records a file this installation wrote.
    mutating func add(_ file: File) {
        if file.verified {
            for i in files.indices where files[i].lineage == file.lineage && files[i].ms < file.ms && files[i].replacedMs == nil {
                files[i].replacedMs = file.ms
            }
        }
        files.append(file)
    }

    /// A file this installation wrote, or the one it was restored from. Only these are ever deleted.
    func isOurs(_ file: BackupFile) -> Bool {
        file.lineage == lineage || files.contains { $0.name == file.name }
    }

    static var defaultDirectory: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId)?
            .appendingPathComponent("backup", isDirectory: true)
    }

    private static let fileName = "ledger.json"

    /// The stored ledger of this store. Without one, for another store id, or when the file cannot be read: a fresh
    /// ledger with a new lineage and no answer. Reading writes and deletes nothing, so keep the result and `save` it.
    static func load(storeId: String, in directory: URL? = defaultDirectory) -> BackupLedger {
        if let url = directory?.appendingPathComponent(fileName),
           let data = try? Data(contentsOf: url),
           let ledger = try? JSONDecoder().decode(BackupLedger.self, from: data),
           ledger.storeId == storeId, BackupPolicy.isLineage(ledger.lineage) {
            return ledger
        }
        return BackupLedger(storeId: storeId, lineage: newLineage())
    }

    func save(in directory: URL? = defaultDirectory) throws {
        guard var dir = directory else { throw BackupError.ioFailed }
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true,
                                                attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        var excluded = URLResourceValues()
        excluded.isExcludedFromBackup = true
        try dir.setResourceValues(excluded)  // covers what is in it, also the new file of an atomic write
        try JSONEncoder().encode(self)
            .write(to: dir.appendingPathComponent(Self.fileName), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}
