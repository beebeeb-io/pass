#if DEBUG
import Foundation

/// DEBUG stage `demo-vaults` (pass-ios-design-1pw 02): the same data set for every proof of the epic. Opens the throwaway
/// offline vault (password "debug-pw-1234", made if missing), makes 5 vaults and N items once (60, or the `BBDemoItems`
/// default: `-BBDemoItems 1000`). A second launch finds the vaults and adds nothing. Logs only counts, never a password.
enum DemoVaults {
    static let vaultSpecs: [(name: String, icon: String, color: String)] = [
        ("Personal", "user", "vault-1"), ("Work", "briefcase", "vault-2"), ("Family", "home", "vault-3"),
        ("Travel", "plane", "vault-4"), ("Finance", "wallet", "vault-5")]

    private static let day: Int64 = 86_400_000

    private struct Spec {
        var type = "login", title = "", host = "", user = "", password = "", notes = ""
        var favorite = false, tags: [String] = [], ageDays = 40, updatedDays = 3
        var extra: [(String, String, String)] = []   // name, kind, value
    }

    private static func json(_ s: Spec, now: Int64) -> String {
        func field(_ n: String, _ k: String, _ v: String) -> [String: Any] { ["id": newId(), "name": n, "kind": k, "value": v] }
        var fields: [[String: Any]] = []
        if s.type == "login" {
            fields.append(field("username", "text", s.user))
            fields.append(field("password", "hidden", s.password))
        }
        for (n, k, v) in s.extra { fields.append(field(n, k, v)) }
        let o: [String: Any] = [
            "v": 2, "type": s.type, "title": s.title, "fields": fields, "sections": [],
            "urls": s.host.isEmpty ? [] : [s.host], "notes": s.notes, "tags": s.tags, "favorite": s.favorite, "pinned": false,
            "passkeys": [], "attachments": [],
            "created": now - day * Int64(s.ageDays), "updated": now - day * Int64(s.updatedDays),
        ]
        return String(data: (try? JSONSerialization.data(withJSONObject: o)) ?? Data("{}".utf8), encoding: .utf8) ?? "{}"
    }

    /// The i-th item: the first ones carry the cases the screens show, the rest cycle logins, notes and cards.
    private static func spec(_ i: Int) -> Spec {
        let fill = "Demo-pw-\(i)-Xk9!qZ"
        switch i {
        case 0: return Spec(title: "Northwind CRM", host: "crm.northwind.example.com", user: "anna@example.com", password: fill, favorite: true)
        case 1: return Spec(title: "Family photos", host: "photos.example.com", user: "anna", password: fill, favorite: true)
        case 2, 3, 4: return Spec(title: "New account \(i - 1)", host: "new\(i - 1).example.com", user: "anna", password: fill, ageDays: i == 2 ? 0 : 1, updatedDays: i == 2 ? 0 : 1)
        case 5: return Spec(title: "Old forum", host: "forum.example.com", user: "anna", password: "password1")
        case 6: return Spec(title: "Gym", host: "gym.example.com", user: "anna", password: "123456ab")
        case 7: return Spec(title: "Newsletter", host: "news.example.com", user: "anna", password: "qwerty12")
        case 8: return Spec(title: "Shop A", host: "shop-a.example.com", user: "anna", password: "Shared-Reuse-7!pL")
        case 9: return Spec(title: "Shop B", host: "shop-b.example.com", user: "anna", password: "Shared-Reuse-7!pL")
        case 10: return Spec(title: "Amazon", host: "amazon.com", user: "anna@example.com", password: fill, tags: ["shopping"])
        case 11: return Spec(title: "GitHub", host: "github.com", user: "anna", password: fill, tags: ["work"])
        case 12: return Spec(title: "Dropbox", host: "dropbox.com", user: "anna@example.com", password: fill)
        case 13, 14, 15: return Spec(title: "Archive login \(i - 12)", host: "archive\(i - 12).example.com", user: "anna", password: fill, ageDays: 900, updatedDays: 400 + i * 10)
        case 16: return Spec(type: "identity", title: "Anna Example", tags: ["personal"], extra: [("full name", "text", "Anna Example"), ("email", "text", "anna@example.com"), ("phone", "text", "+31 6 12345678")])
        case 17: return Spec(type: "note", title: "Wi-Fi at home", notes: "Router in the hall cupboard.", tags: ["home"])
        case 18: return Spec(type: "card", title: "Example Visa", extra: [("cardholder", "text", "A Example"), ("number", "hidden", "4111111111111111"), ("expiry", "text", "12/29"), ("cvc", "hidden", "123")])
        default:
            if i % 11 == 0 { return Spec(type: "card", title: "Example card \(i)", extra: [("cardholder", "text", "A Example"), ("number", "hidden", "4000056655665556"), ("expiry", "text", "09/30"), ("cvc", "hidden", "456")]) }
            if i % 7 == 0 { return Spec(type: "note", title: "Note \(i)", notes: "Example note \(i).") }
            return Spec(title: "Example site \(i)", host: "site\(i).example.com", user: "user\(i)@example.com", password: fill)
        }
    }

    static func seed(session s: PassSession, count: Int) async -> Bool {
        await Task.detached { () -> Bool in
            do {
                var rows = (try JSONSerialization.jsonObject(with: Data(try s.listVaults().utf8)) as? [[String: Any]]) ?? []
                if let p = rows.first(where: { ($0["name"] as? String) == "Personal" }), let id = p["id"] as? String {
                    let rev = (p["revision"] as? NSNumber)?.uint64Value ?? 0
                    _ = try s.updateVaultMetaWithColor(vaultId: id, name: "Personal", icon: vaultSpecs[0].icon, color: vaultSpecs[0].color, baseRevision: rev)
                }
                for v in vaultSpecs where !rows.contains(where: { ($0["name"] as? String) == v.name }) {
                    let c = try s.createVaultWithColor(name: v.name, icon: v.icon, color: v.color)
                    rows.append(["id": c.id, "name": v.name])
                }
                let ids = vaultSpecs.compactMap { v in rows.first(where: { ($0["name"] as? String) == v.name })?["id"] as? String }
                guard ids.count == vaultSpecs.count else { return false }
                let now = Int64(Date().timeIntervalSince1970 * 1000)
                for i in 0..<count {
                    _ = try s.saveItem(vaultId: ids[i % ids.count], itemId: newId(), itemJson: json(spec(i), now: now), baseRevision: 0)
                }
                return true
            } catch { return false }
        }.value
    }
}

extension AppModel {
    func debugDemoVaults() async {
        if !localExists(storage: GroupStorage.shared) { GroupStorage.seedDebugVault() }
        _ = await localUnlockPassword("debug-pw-1234")
        guard localUnlocked else { NSLog("demo-vaults FAIL not unlocked"); return }
        await loadVaults()
        let have = Set(vaults.map(\.name))
        if !DemoVaults.vaultSpecs.allSatisfy({ have.contains($0.name) }) {
            let n = UserDefaults.standard.integer(forKey: "BBDemoItems")
            guard await DemoVaults.seed(session: session, count: n > 0 ? n : 60) else { NSLog("demo-vaults FAIL seeding"); return }
            await loadVaults()
        }
        var total = 0
        let all = vaults
        for v in all { selected = v; await loadItems(); total += items.count }
        selected = all.first(where: { $0.name == "Personal" }) ?? all.first
        await loadItems()
        NSLog("demo-vaults vaults=%d items=%d", all.count, total)
    }
}
#endif
