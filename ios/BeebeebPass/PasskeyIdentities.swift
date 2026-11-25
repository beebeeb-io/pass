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

    /// Replaces the store's passkey identities with the unlocked vaults'. Does nothing when Pass is not enabled in Settings.
    /// Never throws: a store failure only means QuickType shows no Pass suggestion.
    static func sync(session s: PassSession) async {
        let g = currentGeneration()
        guard await enabled() else { return }
        let items: [VaultItem] = await Task.detached(priority: .utility) {
            var all: [VaultItem] = []
            for v in (try? Decode.vaults(try s.listVaults())) ?? [] {
                if let json = try? s.pullItems(vaultId: v.id, since: 0), let list = try? Decode.items(json, vault: v.id) { all += list }
            }
            return all
        }.value
        await replacePasskeys(build(items), ifGeneration: g)
    }

    /// Voids every sync that started before now. Synchronous, so `lock()` can call it before its clear task even starts.
    static func invalidate() { gate.lock(); generation += 1; gate.unlock() }

    /// On lock, sign-out and remove-vault: nothing of the vault stays in the system store.
    static func clear() async {
        invalidate()
        guard await enabled() else { return }
        await replacePasskeys([], ifGeneration: nil)
    }

    nonisolated(unsafe) static var isEnabled: () async -> Bool = { await ASCredentialIdentityStore.shared.state().isEnabled }
    private static func enabled() async -> Bool { await isEnabled() }

    /// pa-112: one write path. `clear()` bumps `generation` at once (before its write is queued); a sync that started
    /// earlier checks the generation inside the serial write queue and drops its write, so a sync still in flight at lock
    /// can never put identities back after the clear.
    private static let gate = NSLock()
    nonisolated(unsafe) private static var generation = 0
    nonisolated(unsafe) private static var tail: Task<Void, Never>?
    /// The system-store write; a DEBUG check swaps it for a recorder.
    nonisolated(unsafe) static var writer: ([ASPasskeyCredentialIdentity]) async throws -> Void = {
        try await ASCredentialIdentityStore.shared.replaceCredentialIdentities($0)
    }

    private static func currentGeneration() -> Int { gate.lock(); defer { gate.unlock() }; return generation }

    /// Queues a write behind the earlier ones. `ifGeneration` nil = unconditional (clear); else dropped when a clear came since.
    private static func replacePasskeys(_ ids: [ASPasskeyCredentialIdentity], ifGeneration g: Int?) async {
        gate.lock()
        if g == nil { generation += 1 }
        let prev = tail
        let w = writer
        let t = Task {
            await prev?.value
            if let g, currentGeneration() != g { return }
            try? await w(ids)
        }
        tail = t
        gate.unlock()
        await t.value
    }

    static func decode(_ b64u: String) -> Data? {
        var s = b64u.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s += "=" }
        return Data(base64Encoded: s)
    }

#if DEBUG
    /// pa-112 proof: a sync held open at lock must leave the store empty. Returns the identity count the store ends with.
    /// `broken` skips the generation check (the old behaviour) to show the check goes red.
    static func debugLockRaceCheck(broken: Bool = false) async -> Int {
        final class Box: @unchecked Sendable { var n = -1 }
        let box = Box(), oldW = writer, oldE = isEnabled
        defer { writer = oldW; isEnabled = oldE }
        isEnabled = { true }
        writer = { box.n = $0.count }
        let fake = [ASPasskeyCredentialIdentity(relyingPartyIdentifier: "x.test", userName: "u", credentialID: Data([1]),
                                                userHandle: Data([2]), recordIdentifier: "v/i/p")]
        let g = broken ? nil : currentGeneration()
        let held = Task { try? await Task.sleep(nanoseconds: 300_000_000); await replacePasskeys(fake, ifGeneration: g) }  // sync still fetching
        await clear()
        await held.value
        return box.n
    }
#endif
}
