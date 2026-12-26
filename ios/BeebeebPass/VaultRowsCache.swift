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
        let g = current()
        guard let d = try? s.vaultRowsExport() else { return false }
        guard let u = fileURL else { return true }
        put(d, at: u, since: g)
        return true
    }

    /// Writes the file, or removes it when `d` is nil; a write from before a sign-out (`clear()`) is dropped.
    fileprivate static func put(_ d: Data?, at u: URL, since g: Int) {
        gate.withLock {
            guard g == generation else { return }
            guard let d else { try? FileManager.default.removeItem(at: u); return }
            guard let root = ItemCache.root else { return }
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
    }

    fileprivate static func current() -> Int { gate.withLock { generation } }

    static func clear() {
        gate.withLock {
            generation += 1
            if let u = fileURL { try? FileManager.default.removeItem(at: u) }
            if let u = PassKnown.fileURL { try? FileManager.default.removeItem(at: u) }
        }
    }

    // MARK: the kept list

    private struct RowList: Decodable { var vaults: [Row] }
    private struct Row: Decodable { var id: String; var role: String }

    /// The vault list that is kept, read from the file; nil: no file.
    static func rows() -> [(id: String, role: String)]? {
        guard let u = fileURL, let d = try? Data(contentsOf: u),
              let l = try? JSONDecoder().decode(RowList.self, from: d) else { return nil }
        return l.vaults.map { (id: $0.id, role: $0.role) }
    }

    /// The vault ids of copies that are still in the kept list; with no list kept: all of them.
    static func mine(_ copies: [String]) -> [String] {
        guard let rows = rows() else { return copies }
        let kept = Set(rows.map(\.id))
        return copies.filter { kept.contains($0) }
    }

    /// A vault of the account the person owns, with its key in this session; no request. The one last saved to comes
    /// first when it is one of them.
    static func ownVault(_ s: PassSession, first: String?) -> String? {
        let own = (rows() ?? []).compactMap { r -> String? in
            guard r.role == "owner" else { return nil }
            let k: String? = try? s.wrappedVaultKey(vaultId: r.id)
            return k == nil ? nil : r.id
        }
        if let first, own.contains(first) { return first }
        return own.first
    }
}

/// What the account may do in Pass, as the server last said it, for the app and AutoFill. No file: nobody said it yet,
/// or an older server: as in full.
nonisolated enum PassKnown {
    static let code = "plan_ended"
    private struct Kept: Codable { var state: String; var sync_ends_at: String? }   // "full" | "read_only" | "offline", any other text = .readOnly
    static var fileURL: URL? { ItemCache.root?.appendingPathComponent("plan.state") }

    private static func text(_ s: PassState) -> String {
        switch s {
        case .full: return "full"
        case .readOnly: return "read_only"
        case .offline: return "offline"
        }
    }

    private static func state(_ t: String) -> PassState {
        switch t {
        case "full": return .full
        case "offline": return .offline
        default: return .readOnly
        }
    }

    /// What the server said when it last spoke, or what a refusal wrote. Nil: nothing is kept.
    static func load() -> PassAccess? {
        guard let u = fileURL, let d = try? Data(contentsOf: u),
              let k = try? JSONDecoder().decode(Kept.self, from: d) else { return nil }
        return PassAccess(state: state(k.state), syncEndsAt: k.sync_ends_at)
    }

    /// Keeps what the server answered. Nil: the server does not know the field, the file goes.
    static func save(_ a: PassAccess?) {
        save(a, since: VaultRowsCache.current())
    }

    private static func save(_ a: PassAccess?, since g: Int) {
        guard let u = fileURL else { return }
        guard let a else { VaultRowsCache.put(nil, at: u, since: g); return }
        let k = Kept(state: text(a.state), sync_ends_at: a.syncEndsAt)
        guard let d = try? JSONEncoder().encode(k) else { return }
        VaultRowsCache.put(d, at: u, since: g)
    }

    /// A refusal came in: keeps that state together with the date that is there.
    static func refused(_ s: PassState) {
        save(PassAccess(state: s, syncEndsAt: load()?.syncEndsAt))
    }

    static var canWrite: Bool {
        guard let st = load()?.state else { return true }
        return st == .full
    }

    /// Asks the server only what the plan allows (no vaults, no items) and keeps the answer for the session. No answer
    /// changes nothing and gives false. Never on the main actor or inside an `HttpFetch`.
    @discardableResult
    static func ask(_ s: PassSession) -> Bool {
        if s.isLocal() { return false }
        let g = VaultRowsCache.current()
        let a: PassAccess?
        do { a = try s.passAccess() } catch { return false }
        let was = load()?.state
        if a == nil, was == .readOnly || was == .offline {
            s.setPassState(state: was)   // an older server: only a refusal wrote it, only the app takes it away
            return false
        }
        save(a, since: g)
        s.setPassState(state: a?.state)
        return true
    }

    /// Asks only when a refusal said the plan ended; after a fill or when the sheet is about to ask for more.
    static func askIfEnded(_ s: PassSession) {
        guard let st = load()?.state, st == .readOnly || st == .offline else { return }
        ask(s)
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
