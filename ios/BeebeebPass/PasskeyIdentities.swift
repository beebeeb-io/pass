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
        let store = ASCredentialIdentityStore.shared
        guard await store.state().isEnabled else { return }
        let items: [VaultItem] = await Task.detached(priority: .utility) {
            var all: [VaultItem] = []
            for v in (try? Decode.vaults(try s.listVaults())) ?? [] {
                if let json = try? s.pullItems(vaultId: v.id, since: 0), let list = try? Decode.items(json, vault: v.id) { all += list }
            }
            return all
        }.value
        try? await replacePasskeys(build(items))
    }

    /// On lock, sign-out and remove-vault: nothing of the vault stays in the system store.
    static func clear() async {
        let store = ASCredentialIdentityStore.shared
        guard await store.state().isEnabled else { return }
        try? await replacePasskeys([])
    }

    /// The app stores no password identities (AutoFill reads the vault itself), so replacing all is replacing the passkeys.
    private static func replacePasskeys(_ ids: [ASPasskeyCredentialIdentity]) async throws {
        let store = ASCredentialIdentityStore.shared
        try await store.replaceCredentialIdentities(ids)
    }

    static func decode(_ b64u: String) -> Data? {
        var s = b64u.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s += "=" }
        return Data(base64Encoded: s)
    }
}
