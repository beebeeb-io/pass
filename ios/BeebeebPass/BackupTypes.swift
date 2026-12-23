import Foundation

// pass-ios-backup: the names every backup file shares. Swift does no crypto; the file format and its checks are the
// core's (`localBackupWriteFile` and friends).

/// Swift copy of `BackupInfoFfi`. The store id and the counts are nil for a words-only file that was not opened yet.
struct BackupInfo: Equatable, Sendable {
    var createdMs: Int64
    var storeId: String?
    var vaults: UInt32?
    var items: UInt32?
    var attachments: UInt32?
    var device: String?
    var passwordOpens: Bool
    /// After a restore: the vault's fingerprint as it came out of the file.
    var fingerprint: String? = nil
}

/// What opens a backup file. Never stored, logged or put in a file name.
enum BackupSecret: Sendable {
    case password(String)
    case words(String)
}

/// One backup file in a `BackupPlace`.
struct BackupFile: Equatable, Identifiable, Sendable {
    var name: String
    var url: URL
    var ms: Int64
    var bytes: Int64
    var lineage: String
    var info: BackupInfo? = nil
    /// The URL, not the name: two versions of one file are both listed (F14).
    var id: URL { url }
}

enum BackupProblem: Equatable, Sendable { case signedOut, full, offline, tooLarge, other }

/// Where one file is, as the place reports it.
enum CloudState: Equatable, Sendable {
    case local
    case uploading(sent: Int64, total: Int64)
    case uploaded
    case remote
    case downloading(Double)
    case failed(BackupProblem)
}

/// The core's error codes (`PassFfiError.Failed` message).
enum BackupError: String, Error, Equatable, Sendable {
    case notABackup = "not_a_backup"
    case damaged = "backup_damaged"
    case tooNew = "backup_too_new"
    case wrongPassword = "wrong_password"
    case wrongWords = "wrong_words"
    case passwordNotInBackup = "password_not_in_backup"
    case alreadyExists = "already_exists"
    case noLocalVault = "no_local_vault"
    case emptyStore = "empty_store"
    case storeBusy = "store_busy"
    case ioFailed = "io_failed"
    case tooLarge = "backup_too_large"
}

/// What a restore starts from.
enum BackupSource: Equatable, Identifiable, Sendable {
    case cloud(BackupFile)
    case file(URL)
    var id: URL {
        switch self {
        case .cloud(let f): return f.url
        case .file(let u): return u
        }
    }
}

/// What Settings shows. `last` is the last backup iCloud confirmed.
enum BackupStatus: Equatable, Sendable {
    case off(copyKept: BackupInfo?)
    case on(last: Date?, pending: Bool)
    case running(sent: Int64, total: Int64)
    case failed(BackupProblem, last: Date?)
}

/// What iCloud has of the vault that is here (`BackupEngine.inCloud`). People delete their vault on these words, so
/// anything not known for sure counts as `outdated`.
enum BackupInCloud: Equatable, Sendable {
    /// No backup of this vault.
    case nothing
    /// Files were written, and none is known to be in iCloud now.
    case waiting
    /// The newest backup in iCloud is from this date, and the vault may have changed since.
    case outdated(Date)
    /// A backup in iCloud, from this date, holds the vault as it is now.
    case current(Date)
}

/// The folder that holds the backups: iCloud Drive, or a plain folder in tests. `BackupPlaces.current` picks it.
protocol BackupPlace: Sendable {
    /// Why the place cannot be used now; nil when it can.
    func problem() async -> BackupProblem?
    func list() async throws -> [BackupFile]
    /// Moves a finished temp file in. Never replaces an existing name.
    func put(_ temp: URL, name: String) async throws
    func state(name: String) async -> CloudState
    /// A private temp copy, downloaded first when needed.
    func fetch(_ file: BackupFile, progress: @escaping @Sendable (Double) -> Void) async throws -> URL
    func remove(names: [String]) async throws
}
