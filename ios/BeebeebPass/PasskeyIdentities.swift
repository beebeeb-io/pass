import AuthenticationServices
import Foundation

/// po-i16: the passkeys of the vault, as credential identities in the system store, so QuickType offers Pass for a
/// relying party. Public fields only (relying party, user name, credential id, user handle, a record identifier):
/// the private key of a stored passkey is never decoded (`PassPasskey` has no such property), so it cannot reach the
/// store or a log. Compiled into the app and the AutoFill extension.
enum PasskeyIdentities {
    /// One identity per saved passkey of the given vault items.
    static func build(_ items: [VaultItem]) -> [ASPasskeyCredentialIdentity] {
        var out: [ASPasskeyCredentialIdentity] = []
        for row in items {
            for p in row.item.passkeys {
                guard let cid = decode(p.credentialId), let handle = decode(p.userHandle) else { continue }
                out.append(ASPasskeyCredentialIdentity(relyingPartyIdentifier: p.rpId, userName: p.userName, credentialID: cid,
                                                       userHandle: handle, recordIdentifier: "\(row.vaultId)/\(row.id)/\(p.id)"))
            }
        }
        return out
    }

    /// One password identity per saved login URL: `.domain` = the host (`Site.host(of:)`), the user name, record
    /// `"<vaultId>/<itemId>"`; `rank` from the last use (more recent, higher). Public fields only: the password is never read.
    static func buildPasswords(_ items: [VaultItem], usage: [String: LoginUsage]) -> [ASPasswordCredentialIdentity] {
        var out: [ASPasswordCredentialIdentity] = []
        for row in items where row.item.type == "login" {
            let used = usage[row.vaultId]?.lastUsed(itemId: row.id)
            let rank = used.map { Int($0.timeIntervalSince1970) } ?? 0
            var seen = Set<String>()
            for u in row.item.urls {
                guard let host = Site.host(of: u), seen.insert(host).inserted else { continue }
                let id = ASPasswordCredentialIdentity(serviceIdentifier: ASCredentialServiceIdentifier(identifier: host, type: .domain),
                                                      user: row.item.username ?? "", recordIdentifier: "\(row.vaultId)/\(row.id)")
                id.rank = rank
                out.append(id)
            }
        }
        return out
    }

    /// Replaces the store's identities (passwords next to passkeys, ONE write) with the unlocked vaults'. Does nothing when
    /// Pass is not enabled in Settings. A read that failed (vault list, pull, a lock mid-read) is dropped, never written
    /// as a partial set. Never throws: a store failure only means QuickType shows no Pass suggestion.
    static func sync(session s: PassSession) async {
        let g = currentGeneration()
        guard await enabled() else { return }
        let read: ([VaultItem], [String: LoginUsage])? = await Task.detached(priority: .utility) {
            var all: [VaultItem] = []
            var usage: [String: LoginUsage] = [:]
            do {
                for v in try Decode.vaults(try s.listVaults()) {
                    all += try Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id)
                    usage[v.id] = LoginUsage.load(session: s, vaultId: v.id)
                }
            } catch { return nil }
            return (all, usage)
        }.value
        guard let (items, usage) = read else { return }
        let ids: [any ASCredentialIdentity] = buildPasswords(items, usage: usage) + build(items)
        await enqueue(ids, ifGeneration: g).value
    }

    /// Voids every sync that started before now. Synchronous, so `lock()` can call it before anything else.
    static func invalidate() { gate.lock(); generation += 1; gate.unlock() }

    /// Sign-out, hand-off and remove-vault: nothing of the vault stays in the system store. Not on lock (Guus 2026-11-27).
    /// Returns after the clear is queued (synchronously), so any later write lands behind it; await the task to wait for it.
    @discardableResult static func startClear() -> Task<Void, Never> { enqueue([], ifGeneration: nil) }
    static func clear() async { await startClear().value }

    nonisolated(unsafe) static var isEnabled: () async -> Bool = {
        #if DEBUG
        if ProcessInfo.processInfo.environment["BB_DEBUG_IDENTITY_ENABLED"] == "1" { return true }
        #endif
        return await ASCredentialIdentityStore.shared.state().isEnabled
    }
    private static func enabled() async -> Bool { await isEnabled() }

    /// One write path. `startClear()` bumps `generation` at once; a sync that started earlier checks the generation inside the
    /// serial write queue and drops its write, so a sync still in flight at lock or sign-out can never put identities back.
    private static let gate = NSLock()
    nonisolated(unsafe) private static var generation = 0
    nonisolated(unsafe) private static var tail: Task<Void, Never>?
    /// The system-store write; a DEBUG check swaps it for a recorder.
    nonisolated(unsafe) static var writer: ([any ASCredentialIdentity]) async throws -> Void = {
        try await ASCredentialIdentityStore.shared.replaceCredentialIdentities($0)
    }

    private static func currentGeneration() -> Int { gate.lock(); defer { gate.unlock() }; return generation }

    /// Queues a write behind the earlier ones, synchronously. `ifGeneration` nil = unconditional (clear); else dropped when a
    /// clear or lock came since. The enabled check runs inside the queue.
    private static func enqueue(_ ids: [any ASCredentialIdentity], ifGeneration g: Int?) -> Task<Void, Never> {
        gate.lock()
        if g == nil { generation += 1 }
        let prev = tail
        let w = writer
        let t = Task {
            await prev?.value
            if let g, currentGeneration() != g { return }
            guard await enabled() else { return }
            #if DEBUG
            debugLog("identities passwords=\(ids.filter { $0 is ASPasswordCredentialIdentity }.count) passkeys=\(ids.filter { $0 is ASPasskeyCredentialIdentity }.count)")
            #endif
            try? await w(ids)
        }
        tail = t
        gate.unlock()
        return t
    }

    static func decode(_ b64u: String) -> Data? {
        var s = b64u.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s += "=" }
        return Data(base64Encoded: s)
    }

#if DEBUG
    /// Numbers only. Also appended to the file named by `BB_DEBUG_IDENTITY_LOG` (the UI-test driver reads it).
    static func debugLog(_ line: String) {
        NSLog("%@", line)
        guard let path = ProcessInfo.processInfo.environment["BB_DEBUG_IDENTITY_LOG"], let d = (line + "\n").data(using: .utf8) else { return }
        if let h = FileHandle(forWritingAtPath: path) { h.seekToEndOfFile(); h.write(d); try? h.close() }
        else { FileManager.default.createFile(atPath: path, contents: d) }
    }

    /// pa-112 proof: a sync held open at lock must leave the store empty. Returns the identity count the store ends with.
    /// `broken` skips the generation check (the old behaviour) to show the check goes red.
    static func debugLockRaceCheck(broken: Bool = false) async -> Int {
        final class Box: @unchecked Sendable { var n = -1 }
        let box = Box(), oldW = writer, oldE = isEnabled
        defer { writer = oldW; isEnabled = oldE }
        isEnabled = { true }
        writer = { box.n = $0.count }
        let fake: [any ASCredentialIdentity] = [ASPasskeyCredentialIdentity(relyingPartyIdentifier: "x.test", userName: "u", credentialID: Data([1]),
                                                userHandle: Data([2]), recordIdentifier: "v/i/p")]
        let g = broken ? nil : currentGeneration()
        let held = Task { try? await Task.sleep(nanoseconds: 300_000_000); await enqueue(fake, ifGeneration: g).value }  // sync still fetching
        await clear()
        await held.value
        return box.n
    }
#endif
}
