import Foundation

/// Restores a backup file into the offline vault's place, so that a killed restore never leaves a phone without a vault.
///
/// The file is restored and really opened in `local-incoming/`, which then changes places with `local/` in one step. The
/// replaced vault waits as `local-replaced/` until the new one has opened from its real place.
enum RestoreStore {
    /// Called from `AppModel.init`, before it looks for a vault.
    static func recoverAtLaunch() { live?.recover() }

    /// `newPassword`: the one to set after the words opened the file; nil when its password opened it.
    /// On an error the vault that was there is untouched. The vault is locked afterwards. `file` stays, for another try.
    static func restore(file: URL, secret: BackupSecret, newPassword: String?) async throws -> BackupInfo {
        guard let live else { throw BackupError.ioFailed }
        return try await Task.detached(priority: .userInitiated) {
            let info = try live.restore(file: file, secret: secret, newPassword: newPassword)
            TrashWatchFile.forget([.offline])   // what is in this Trash gets its 30 days here
            UnsavedLogins.forgetLockedInCopy()   // this vault was not made by a copy
            return info
        }.value
    }

    private static let live: RestorePlaces? = GroupStorage.shared.folder().map {
        RestorePlaces(base: URL(fileURLWithPath: $0, isDirectory: true).deletingLastPathComponent(),
                      temp: FileManager.default.temporaryDirectory.appendingPathComponent("restore-incoming", isDirectory: true),
                      forgetFaceId: { KeyStore().localFaceIdDisable() },
                      at: { step in
                          #if DEBUG
                          // Real check: `SIMCTL_CHILD_BB_RESTORE_KILL_AT=swapped` kills the app at that step.
                          if ProcessInfo.processInfo.environment["BB_RESTORE_KILL_AT"] == step.rawValue { kill(getpid(), SIGKILL) }
                          #endif
                      })
    }
}

/// The folders of one restore: `base` is the app group container, `temp` holds the private copy of the file.
struct RestorePlaces: @unchecked Sendable {
    /// Where a restore is, in order. `at` hears each one; tests look at the folders there.
    enum Step: String, CaseIterable { case started, copied, restored, opened, swapped, setAside, openedInPlace, faceIdForgotten, done }

    let base: URL
    let temp: URL
    let forgetFaceId: () -> Void
    var at: (Step) -> Void = { _ in }

    var local: URL { base.appendingPathComponent("local", isDirectory: true) }
    var incoming: URL { base.appendingPathComponent("local-incoming", isDirectory: true) }
    var replaced: URL { base.appendingPathComponent("local-replaced", isDirectory: true) }

    /// One restore or recovery at a time in this process.
    private static let turn = NSLock()
    private static let faceCredential = "face-id"
    private var fm: FileManager { .default }

    // MARK: after a kill

    /// Decides from the folders alone. Without leftovers it is two lookups.
    func recover() {
        guard exists(incoming) || exists(replaced) else { return }
        guard Self.turn.try() else { return }   // a restore is running: those folders are its own
        defer { Self.turn.unlock() }
        settle(wait: 2)
    }

    /// The swap is one step, so `local/` is always a whole vault here: the old one before it, the new one, already opened
    /// once, after it. So what is beside it can go. Only if `local/` is not whole does the replaced vault come back.
    private func settle(wait: TimeInterval) {
        guard let lock = try? FolderLock(local, wait: wait) else { return }
        defer { lock.release() }
        // Before the first unlock after a restart no file can be read, and a whole vault looks broken: next launch decides.
        guard readable(local), readable(replaced) else { return }
        if !whole(local), whole(replaced) {
            guard (try? moveIn(replaced)) != nil else { return }
        }
        // Killed after the swap: the secret of the replaced vault opens nothing any more.
        if whole(local), faceIdSealed(local) == false { forgetFaceId() }
        clearIncoming()
        if whole(local) { remove(replaced) }
    }

    // MARK: restore

    func restore(file: URL, secret: BackupSecret, newPassword: String?) throws -> BackupInfo {
        let password: String
        switch (secret, newPassword) {
        case (.password(let p), _): password = p
        case (.words, .some(let p)): password = p
        case (.words, .none): throw BackupError.ioFailed   // a words-only file has no password: nothing would open the vault later
        }
        guard Self.turn.try() else { throw BackupError.storeBusy }
        defer { Self.turn.unlock() }
        if exists(incoming) || exists(replaced) {
            settle(wait: 10)
            if exists(incoming) { throw BackupError.storeBusy }
        }

        let info: BackupInfoFfi, fingerprint: String?
        do {
            try makeFolder(incoming)   // first: whatever a kill leaves from here on, the next launch sees it
            at(.started)
            try copyIn(file)
            at(.copied)
            let storage = GroupStorage(root: incoming)
            info = try localBackupRestoreFile(storage: storage, path: tempFile.path, secret: Self.ffi(secret))
            at(.restored)
            try openForReal(storage, secret: secret, password: password, items: info.items)
            at(.opened)
            // Here, with its new password and before anything else can write to it.
            fingerprint = localStoreFingerprint(storage: storage)
            try flush(incoming)
        } catch {
            clearIncoming()
            throw Self.code(error)
        }
        remove(temp)
        remove(FolderLock.file(incoming))

        let hadFolder: Bool
        do { hadFolder = try takePlace() } catch { throw Self.code(error) }

        do {
            _ = try Self.items(PassSession.localOpenPassword(storage: GroupStorage(root: local), fetch: Self.noNetwork, password: password))
        } catch {
            putBack(hadFolder: hadFolder)
            throw Self.code(error)
        }
        at(.openedInPlace)
        forgetFaceId()   // before the replaced vault goes: while that is there, a kill is still put right at launch
        at(.faceIdForgotten)
        remove(replaced)
        at(.done)
        var restored = Self.info(info)
        restored.fingerprint = fingerprint
        return restored
    }

    /// The vault in `local-incoming/` opens and lists as many items as the file says. The words also set the new password.
    private func openForReal(_ storage: GroupStorage, secret: BackupSecret, password: String, items: UInt32?) throws {
        let session: PassSession
        switch secret {
        case .password: session = try PassSession.localOpenPassword(storage: storage, fetch: Self.noNetwork, password: password)
        case .words(let w): session = try PassSession.localRecover(storage: storage, fetch: Self.noNetwork, phrase: w, newPassword: password)
        }
        guard try Self.items(session) == items.map(Int.init) else { throw BackupError.damaged }
    }

    /// `local-incoming/` becomes `local/`, and what was there `local-replaced/`. True when something was there. On an error
    /// `local/` is what it was and `local-incoming/` is gone.
    private func takePlace() throws -> Bool {
        let lock: FolderLock
        do { lock = try FolderLock(local, wait: 10) } catch { clearIncoming(); throw error }
        defer { lock.release() }
        let hadFolder: Bool
        do {
            remove(replaced)   // only there when neither it nor `local/` is a whole vault
            hadFolder = try moveIn(incoming)
        } catch { clearIncoming(); throw error }
        at(.swapped)
        if hadFolder {
            do { try rename(incoming, replaced, RENAME_EXCL) } catch {
                // `local-incoming/` is the old vault now: only a second swap may make it the one to clear.
                try moveIn(incoming)
                clearIncoming()
                throw error
            }
        }
        flushFolder(base)
        at(.setAside)
        return hadFolder
    }

    /// The new vault did not open from its real place: the old one goes back. Without the lock if it cannot be had: the
    /// swap is one step either way.
    private func putBack(hadFolder: Bool) {
        let lock = try? FolderLock(local, wait: 10)
        defer { lock?.release() }
        if hadFolder {
            guard (try? moveIn(replaced)) != nil else { return }
            remove(replaced)
        } else if (try? rename(local, incoming, RENAME_EXCL)) != nil {
            clearIncoming()
        }
        flushFolder(base)
    }

    // MARK: files

    private var tempFile: URL { temp.appendingPathComponent("backup") }

    /// A picked file may be outside the sandbox or still in iCloud: the coordinated read fetches it.
    private func copyIn(_ file: URL) throws {
        remove(temp)
        try makeFolder(temp)
        let scoped = file.startAccessingSecurityScopedResource()
        defer { if scoped { file.stopAccessingSecurityScopedResource() } }
        var refused: NSError?
        var copied = Result<Void, Error>.failure(BackupError.ioFailed)
        NSFileCoordinator().coordinate(readingItemAt: file, options: .withoutChanges, error: &refused) { u in
            copied = Result { try fm.copyItem(at: u, to: tempFile) }
        }
        if let refused { throw refused }
        try copied.get()
        // The copy brings its own attributes along: a locked or read-only file must still be removable, and protected as ours.
        try fm.setAttributes([.immutable: false], ofItemAtPath: tempFile.path)
        try fm.setAttributes([.posixPermissions: 0o600, .protectionKey: FileProtectionType.completeUntilFirstUserAuthentication],
                             ofItemAtPath: tempFile.path)
    }

    /// The same protection as `local/` (`GroupStorage`).
    private func makeFolder(_ u: URL) throws {
        try fm.createDirectory(at: u, withIntermediateDirectories: true,
                               attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
    }

    private func clearIncoming() {
        remove(incoming)
        remove(FolderLock.file(incoming))   // the core's lock beside the folder, from `localRecover`
        remove(temp)
    }

    private func exists(_ u: URL) -> Bool { fm.fileExists(atPath: u.path) }
    private func remove(_ u: URL) { if exists(u) { try? fm.removeItem(at: u) } }

    /// `from` takes the place of `local/` in one step. True when they changed places, false when nothing was there.
    @discardableResult private func moveIn(_ from: URL) throws -> Bool {
        let there = exists(local)
        try rename(from, local, there ? RENAME_SWAP : RENAME_EXCL)
        return there
    }

    private func rename(_ from: URL, _ to: URL, _ how: Int32) throws {
        guard renamex_np(from.path, to.path, UInt32(how)) == 0 else { throw BackupError.ioFailed }
    }

    /// Has a root and a store with a vault in it. Needs no secret.
    private func whole(_ folder: URL) -> Bool {
        exists(folder) && localStoreFingerprint(storage: GroupStorage(root: folder)) != nil
    }

    private func readable(_ folder: URL) -> Bool {
        ["root.json", "store.json"].allSatisfy { name in
            let u = folder.appendingPathComponent(name)
            return !exists(u) || (try? Data(contentsOf: u, options: .alwaysMapped)) != nil
        }
    }

    /// Whether this vault still has its Face ID seal; nil when that cannot be read. A restored vault has none.
    private func faceIdSealed(_ folder: URL) -> Bool? {
        guard let bytes = try? Data(contentsOf: folder.appendingPathComponent("root.json")),
              let root = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any],
              let seals = root["seals"] as? [String: Any] else { return nil }
        return seals[Self.faceCredential] != nil
    }

    /// Everything in the folder is on the disk itself, so that a power cut after the swap finds a whole vault too.
    private func flush(_ folder: URL) throws {
        guard let all = fm.enumerator(at: folder, includingPropertiesForKeys: nil) else { throw BackupError.ioFailed }
        for case let u as URL in all {
            let fd = open(u.path, O_RDONLY)
            guard fd >= 0 else { throw BackupError.ioFailed }
            defer { close(fd) }
            guard fsync(fd) == 0 else { throw BackupError.ioFailed }
        }
        flushFolder(folder)
    }

    private func flushFolder(_ folder: URL) {
        let fd = open(folder.path, O_RDONLY)
        guard fd >= 0 else { return }
        defer { close(fd) }
        if fcntl(fd, F_FULLFSYNC) != 0 { fsync(fd) }
    }

    // MARK: core

    /// An offline vault never calls the network.
    private static var noNetwork: URLSessionFetch { URLSessionFetch(base: "http://localhost:1") }

    /// The items of every vault, each one read and opened.
    private static func items(_ session: PassSession) throws -> Int {
        guard let vaults = try JSONSerialization.jsonObject(with: Data(session.listVaults().utf8)) as? [[String: Any]], !vaults.isEmpty
        else { throw BackupError.damaged }
        var n = 0
        for v in vaults {
            guard let id = v["id"] as? String,
                  let page = try JSONSerialization.jsonObject(with: Data(session.pullItems(vaultId: id, since: 0).utf8)) as? [String: Any],
                  let rows = page["items"] as? [[String: Any]] else { throw BackupError.damaged }
            n += rows.filter { $0["deleted"] as? Bool != true }.count
        }
        return n
    }

    private static func ffi(_ s: BackupSecret) -> BackupSecretFfi {
        switch s {
        case .password(let p): return .password(password: p)
        case .words(let w): return .words(words: w)
        }
    }

    private static func info(_ i: BackupInfoFfi) -> BackupInfo {
        BackupInfo(createdMs: i.createdMs, storeId: i.storeId, vaults: i.vaults, items: i.items, attachments: i.attachments,
                   device: i.device, passwordOpens: i.passwordOpens)
    }

    private static func code(_ e: Error) -> BackupError {
        if let e = e as? BackupError { return e }
        if case PassFfiError.Failed(let message) = e { return BackupError(rawValue: message) ?? .ioFailed }
        return .ioFailed
    }
}

/// The lock every writer of a store holds (core `lock_folder`): `flock` on `<folder>.lock` beside it. The system frees it
/// when the process dies. Never call a core writer on the same folder while holding it.
final class FolderLock {
    private var fd: Int32

    static func file(_ folder: URL) -> URL { folder.deletingLastPathComponent().appendingPathComponent(folder.lastPathComponent + ".lock") }

    init(_ folder: URL, wait: TimeInterval) throws {
        fd = open(Self.file(folder).path, O_CREAT | O_WRONLY | O_CLOEXEC, 0o600)
        guard fd >= 0 else { throw BackupError.ioFailed }
        let end = Date(timeIntervalSinceNow: wait)
        while flock(fd, LOCK_EX | LOCK_NB) != 0 {
            guard errno == EWOULDBLOCK || errno == EINTR, Date() < end else {
                release()
                throw BackupError.storeBusy
            }
            usleep(5000)
        }
    }

    func release() { if fd >= 0 { close(fd); fd = -1 } }
    deinit { release() }
}
