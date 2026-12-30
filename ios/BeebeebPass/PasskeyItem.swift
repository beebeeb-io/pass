import Foundation

extension PassItem {
    /// The "passkey" type filter key (epic Interfaces): the item holds passkeys, or is of type `passkey` (CXF and Proton imports).
    var hasPasskey: Bool { !passkeys.isEmpty || type == "passkey" }
}

/// po-i16 (app only): delete a passkey from its login, plus the DEBUG helpers for the evidence run.
extension AppModel {
    /// Removes one passkey from the login and saves it; the other keys of the stored item stay (the editor's raw copy).
    /// The system identities refresh through `loadItems` after the save.
    func deletePasskey(_ row: VaultItem, passkeyId: String) async -> Bool {
        guard var d = await draft(for: row) else { return sayGone() }
        let was = d.raw
        let list = (d.raw["passkeys"] as? [[String: Any]] ?? []).filter { ($0["id"] as? String) != passkeyId }
        d.raw["passkeys"] = list
        return await save(d, base: was)
    }
}

#if DEBUG
extension AppModel {
    /// DEBUG stage `passkey-register`: the provider UI cannot be listed in the simulator's Settings, so this does what the
    /// extension's `createPasskey` does (core `passkey_create`, then saves the record into a login) in the offline vault
    /// (password "debug-pw-1234", made if missing). Once; nothing is logged but the count.
    func debugRegisterPasskey() async {
        if !localExists(storage: GroupStorage.shared) { GroupStorage.seedDebugVault() }
        _ = await localUnlockPassword("debug-pw-1234")
        guard localUnlocked, let v = selected else { return }
        if items.contains(where: { !$0.item.passkeys.isEmpty }) { return }
        let s = session, vault = v.id
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        func b64u(_ d: Data) -> String {
            d.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
        }
        let req: [String: Any] = [
            "challenge": b64u(Data(repeating: 7, count: 32)),
            "rp": ["id": "wiki.northwind.studio", "name": "wiki.northwind.studio"],
            "user": ["id": b64u(Data("anna".utf8)), "name": "anna@northwind.studio"],
            "pubKeyCredParams": [["type": "public-key", "alg": -7]],
        ]
        let ok: Bool = await Task.detached {
            do {
                let reqJson = String(data: try JSONSerialization.data(withJSONObject: req), encoding: .utf8) ?? "{}"
                let out = try passkeyCreate(requestJson: reqJson, origin: "https://wiki.northwind.studio", nowMs: now, userVerified: true, backedUp: true)
                guard let o = try JSONSerialization.jsonObject(with: Data(out.utf8)) as? [String: Any], let record = o["record"] as? [String: Any] else { return false }
                let item: [String: Any] = [
                    "v": 2, "type": "login", "title": "Studio Wiki",
                    "fields": [["id": newId(), "name": "username", "kind": "text", "value": "anna@northwind.studio"]],
                    "sections": [], "urls": ["wiki.northwind.studio"], "notes": "", "tags": [], "favorite": false, "pinned": false,
                    "passkeys": [record], "attachments": [], "created": now, "updated": now,
                ]
                let j = String(data: try JSONSerialization.data(withJSONObject: item), encoding: .utf8) ?? "{}"
                _ = try s.saveItem(vaultId: vault, itemId: newId(), itemJson: j, baseRevision: 0)
                return true
            } catch { return false }
        }.value
        if ok { await loadItems() }
    }
}

extension AppModel {
    /// DEBUG (pass-ios-launch 44, item 18): in the signed-in account vault, `use: false` saves a login with one passkey
    /// (same record as `debugRegisterPasskey`), `use: true` records a use of the first item that has a passkey, which
    /// core sends to the server (PUT /vaults/{id}/usage). Logs only the outcome.
    func debugAccountPasskey(use: Bool) async {
        guard let v = selected else { NSLog("debug passkey: no vault"); return }
        let s = session, vault = v.id
        if use {
            guard let row = items.first(where: { !$0.item.passkeys.isEmpty }) else { NSLog("debug passkey use FAIL: no passkey item"); return }
            let id = row.id
            await Task.detached {
                var u = LoginUsage(vaultId: vault)
                u.record(itemId: id, page: SitePage(host: "wiki.northwind.studio", path: ""))
                u.save(session: s, vaultId: vault)
            }.value
            NSLog("debug passkey use: recorded")
            return
        }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        func b64u(_ d: Data) -> String {
            d.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
        }
        let req: [String: Any] = [
            "challenge": b64u(Data(repeating: 7, count: 32)),
            "rp": ["id": "wiki.northwind.studio", "name": "wiki.northwind.studio"],
            "user": ["id": b64u(Data("anna".utf8)), "name": "anna@northwind.studio"],
            "pubKeyCredParams": [["type": "public-key", "alg": -7]],
        ]
        let ok: Bool = await Task.detached {
            do {
                let reqJson = String(data: try JSONSerialization.data(withJSONObject: req), encoding: .utf8) ?? "{}"
                let out = try passkeyCreate(requestJson: reqJson, origin: "https://wiki.northwind.studio", nowMs: now, userVerified: true, backedUp: true)
                guard let o = try JSONSerialization.jsonObject(with: Data(out.utf8)) as? [String: Any], let record = o["record"] as? [String: Any] else { return false }
                let item: [String: Any] = [
                    "v": 2, "type": "login", "title": "Wiki Passkey",
                    "fields": [["id": newId(), "name": "username", "kind": "text", "value": "anna@northwind.studio"]],
                    "sections": [], "urls": ["wiki.northwind.studio"], "notes": "", "tags": [], "favorite": false, "pinned": false,
                    "passkeys": [record], "attachments": [], "created": now, "updated": now,
                ]
                let j = String(data: try JSONSerialization.data(withJSONObject: item), encoding: .utf8) ?? "{}"
                _ = try s.saveItem(vaultId: vault, itemId: newId(), itemJson: j, baseRevision: 0)
                return true
            } catch { return false }
        }.value
        NSLog(ok ? "debug passkey new: saved" : "debug passkey new FAIL")
        if ok { await loadItems() }
    }
}

/// DEBUG: `-BBDebugPasskeyCheck 1` decodes a stored login with 2 passkeys (private key bytes included in the JSON),
/// builds the system identities and writes the verdict to Documents/passkey-check.txt.
enum PasskeyDebug {
    static func runSelfCheckIfRequested() {
        guard UserDefaults.standard.bool(forKey: "BBDebugPasskeyCheck") else { return }
        let secret = "SECRET-PRIVATE-KEY-MATERIAL"
        func pk(_ n: Int) -> String {
            "{\"id\":\"p\(n)\",\"rp_id\":\"site\(n).example\",\"user_name\":\"user\(n)\",\"user_handle\":\"dXNlcg\",\"credential_id\":\"Y3JlZA\(n)\",\"key\":\"\(secret)\",\"alg\":-7,\"created\":1000}"
        }
        let json = "{\"items\":[{\"id\":\"i1\",\"deleted\":false,\"item\":{\"v\":2,\"type\":\"login\",\"title\":\"T\",\"fields\":[],\"urls\":[],\"notes\":\"\",\"tags\":[],\"favorite\":false,\"pinned\":false,\"passkeys\":[\(pk(1)),\(pk(2))],\"attachments\":[],\"created\":1,\"updated\":2}}]}"
        var lines: [String] = []
        do {
            let rows = try Decode.items(json, vault: "v1")
            let decoded = rows.first?.item.passkeys.count ?? -1
            let ids = PasskeyIdentities.build(rows)
            let dump = ids.map { "\($0.relyingPartyIdentifier)|\($0.userName)|\($0.recordIdentifier ?? "")|\($0.credentialID.base64EncodedString())" }.joined()
            let leaked = dump.contains(secret) || String(describing: Mirror(reflecting: rows[0].item.passkeys[0]).children.map { $0.label ?? "" }).contains("key\"")
            lines.append("decoded=\(decoded) identities=\(ids.count) privateKeyInIdentities=\(leaked)")
            lines.append(decoded == 2 && ids.count == 2 && !leaked ? "PASS" : "FAIL")
        } catch { lines.append("FAIL \(error)") }
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        try? lines.joined(separator: "\n").write(to: docs.appendingPathComponent("passkey-check.txt"), atomically: true, encoding: .utf8)
    }
}
#endif
