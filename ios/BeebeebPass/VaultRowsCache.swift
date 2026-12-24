import Foundation

/// The account's vault list as the server sends it, kept on this iPhone so an unlock with no network (or on an ended
/// session) still lists the vaults; their items come from `ItemCache`. Ciphertext only: vault ids, roles, revisions, the
/// vault keys wrapped under the account key and the sealed names (`PassSession.vaultRowsExport`). It lies in
/// `ItemCache.root` (app group, so AutoFill reads it too), so whatever clears that cache takes this file along.
///
/// After an unlock call `load(into:)`, then `listVaults()` answers with or without a network.
enum VaultRowsCache {
    private static let gate = NSLock()
    /// Bumped by `clear()`: a write that started before a sign-out is dropped.
    nonisolated(unsafe) private static var generation = 0

    static var fileURL: URL? { ItemCache.root?.appendingPathComponent("vaults.rows") }

    /// Gives a freshly unlocked session the kept vault rows. A session that listed its vaults already keeps its own; a
    /// missing or foreign file changes nothing.
    static func load(into s: PassSession) {
        guard let u = fileURL, let d = try? Data(contentsOf: u) else { return }
        try? s.vaultRowsLoad(bytes: d)
    }

    /// Keeps the list the session just got. True when that list came from the server: the session token still works.
    @discardableResult
    static func save(from s: PassSession) -> Bool {
        let g = gate.withLock { generation }
        guard let d = try? s.vaultRowsExport() else { return false }
        guard let root = ItemCache.root, let u = fileURL else { return true }
        gate.withLock {
            guard g == generation else { return }
            let fm = FileManager.default
            if !fm.fileExists(atPath: root.path) {
                try? fm.createDirectory(at: root, withIntermediateDirectories: true,
                                        attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
                var dir = root, v = URLResourceValues(); v.isExcludedFromBackup = true
                try? dir.setResourceValues(v)
            }
            if (try? Data(contentsOf: u)) != d {
                try? d.write(to: u, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
            }
        }
        return true
    }

    static func clear() {
        gate.withLock {
            generation += 1
            if let u = fileURL { try? FileManager.default.removeItem(at: u) }
        }
    }
}

/// The host side of a session the server ended: every call fails as if there were no network. A `PassSession` over it opens
/// with the sealed key on this iPhone (`unlockPassword` / `unlockSecret`: their probe gets no answer) and reads the sealed
/// copies; nothing can be written.
final class EndedSessionFetch: HttpFetch {
    static let code = "session_ended"
    private func none() -> FetchError { FetchError.Network(message: Self.code) }
    func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply { throw none() }
    func requestWithHeaders(method: String, path: String, body: String?, token: String?, headers: [String: String]) throws -> HttpReply { throw none() }
    func requestBytes(method: String, path: String, body: Data?, contentType: String?, token: String?) throws -> HttpBytesReply { throw none() }
}
