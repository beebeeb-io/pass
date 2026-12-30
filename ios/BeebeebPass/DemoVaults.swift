#if DEBUG
import Foundation

/// DEBUG stage `demo-vaults` (pass-ios-design-1pw 02): the same data set for every proof of the epic. Opens the throwaway
/// offline vault (password "debug-pw-1234", made if missing), makes 5 vaults and N items once (60, or the `BBDemoItems`
/// default: `-BBDemoItems 1000`). A second launch finds the vaults and adds nothing. Logs only counts, never a password.
enum DemoVaults {
    static let vaultSpecs: [(name: String, icon: String, color: String)] = [
        ("Personal", "user", "vault-1"), ("Work", "briefcase", "vault-2"), ("Family", "home", "vault-3"),
        ("Travel", "plane", "vault-4")] + (isStore ? [] : [("Finance", "wallet", "vault-5")])

    /// The three logins as an import makes them (capitalised names, no lowercase `username`/`password`), in the "Imported"
    /// vault. Fake values; every url is the Safari fixture page.
    static let importedVault = (name: "Imported", icon: "folder", color: "vault-6")
    private static let importedFixtures: [(title: String, fields: [(String, String, String)])] = [
        ("Imported Username", [("Username", "text", "imported.user"), ("Password", "hidden", "Imported-pw-1!aZ")]),
        ("Imported Email", [("Email", "email", "imported@example.com"), ("Password", "hidden", "Imported-pw-2!bY")]),
        ("Imported Password only", [("Password", "hidden", "Imported-pw-3!cX")]),
    ]
    private static func importedJSON(_ i: Int, now: Int64) -> String {
        let f = importedFixtures[i]
        var s = Spec(title: f.title, host: "http://localhost:8765")
        s.extra = f.fields
        s.noDefaults = true   // only the imported-shape fields, not the lowercase username/password
        return json(s, now: now)
    }

    private static let day: Int64 = 86_400_000

    private struct Spec {
        var type = "login", title = "", host = "", user = "", password = "", notes = ""
        var favorite = false, tags: [String] = [], ageDays = 40, updatedDays = 3
        var extra: [(String, String, String)] = []   // name, kind, value
        var noDefaults = false
        var passkeys: [[String: Any]] = []
        var attachments: [[String: Any]] = []
        var totp = ""
    }

    /// pass-ios-items-autofill 11: a stored passkey as core `Passkey` (model.rs) saves it. Public fields as the proof shows
    /// them; the key is a throwaway placeholder (not a real PKCS#8 key, signs nothing).
    private static func demoPasskey(_ n: Int, rp: String, user: String, now: Int64) -> [String: Any] {
        ["id": "demo-pk-\(n)", "rp_id": rp, "user_name": user, "user_handle": "ZGVtby11c2Vy", "credential_id": "ZGVtby1jcmVkLTAwMDEyMzQ1\(n)A",
         "key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "alg": -7, "created": now - day * 12]
    }

    private static func json(_ s: Spec, now: Int64) -> String {
        func field(_ n: String, _ k: String, _ v: String) -> [String: Any] { ["id": newId(), "name": n, "kind": k, "value": v] }
        var fields: [[String: Any]] = []
        if s.type == "login" && !s.noDefaults {
            fields.append(field("username", "text", s.user))
            fields.append(field("password", "hidden", s.password))
        }
        for (n, k, v) in s.extra { fields.append(field(n, k, v)) }
        var o: [String: Any] = [
            "v": 2, "type": s.type, "title": s.title, "fields": fields, "sections": [],
            "urls": s.host.isEmpty ? [] : [s.host], "notes": s.notes, "tags": s.tags, "favorite": s.favorite, "pinned": false,
            "passkeys": s.passkeys, "attachments": s.attachments,
            "created": now - day * Int64(s.ageDays), "updated": now - day * Int64(s.updatedDays),
        ]
        if !s.totp.isEmpty { o["totp"] = s.totp }
        return String(data: (try? JSONSerialization.data(withJSONObject: o)) ?? Data("{}".utf8), encoding: .utf8) ?? "{}"
    }

    /// `-BBDemoSet store`: the vault in the pictures for the App Store. Made-up services only, never a real company.
    static var isStore: Bool { UserDefaults.standard.string(forKey: "BBDemoSet") == "store" }
    private static var store: [String: [Spec]] {
        let now = Int64(Date().timeIntervalSince1970 * 1000), studio = "anna@northwind.studio"
        func login(_ title: String, _ host: String, _ user: String, days: Int, favorite: Bool = false, totp: String = "") -> Spec {
            var s = Spec(title: title, host: host, user: user, password: "Demo-pw-\(title.count)\(days)-Xk9!qZ-\(title.prefix(3))", favorite: favorite, ageDays: 300 + days, updatedDays: days)
            s.totp = totp; return s
        }
        var wiki = login("Studio Wiki", "wiki.northwind.studio", studio, days: 12)
        wiki.passkeys = [demoPasskey(1, rp: "wiki.northwind.studio", user: studio, now: now)]
        var forum = login("Old forum", "forum.example.com", "anna", days: 60); forum.password = "password1"
        return [
            "Personal": [login("City Library", "library.example.com", "anna", days: 9, favorite: true), login("Garden centre", "garden.example.com", "anna", days: 41),
                         login("Home insurance", "insurance.example.com", "anna", days: 77), Spec(type: "note", title: "Home Wi-Fi", notes: "Router in the hall cupboard."), forum,
                         login("Photo prints", "prints.example.com", "anna", days: 18), login("Running club", "running.example.com", "anna", days: 30), login("Water company", "water.example.com", "anna", days: 95)],
            "Work": [login("Billing portal", "billing.northwind.studio", studio, days: 21), login("Domain registrar", "registrar.example.com", "studio-admin", days: 50),
                     login("Northwind CRM", "crm.northwind.studio", studio, days: 5, favorite: true, totp: "JBSWY3DPEHPK3PXP"), login("Northwind CRM (admin)", "crm.northwind.studio", "admin@northwind.studio", days: 6),
                     Spec(type: "note", title: "Office alarm", notes: "Panel beside the front door."), login("Office printer", "printer.northwind.studio", "studio-admin", days: 88), wiki, login("Time sheets", "hours.northwind.studio", studio, days: 14)],
            "Family": [login("Family calendar", "calendar.example.com", "anna", days: 11), login("Family photos", "photos.example.com", "anna", days: 25), login("Music lessons", "music.example.com", "anna", days: 33),
                       login("School portal", "school.example.com", "anna", days: 8), login("Swimming club", "swimming.example.com", "anna", days: 70)],
            "Travel": [login("Ferry tickets", "ferry.example.com", "anna", days: 44), login("Hotel booking", "hotel.example.com", "anna", days: 52), login("Train card", "train.example.com", "anna", days: 28)],
        ]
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
        case 20: // a login that holds a passkey (the title and the item count stay as the cycle made them)
            var s = Spec(title: "Example site 20", host: "northwind.studio", user: "anna@northwind.studio", password: fill)
            s.passkeys = [demoPasskey(1, rp: "northwind.studio", user: "anna@northwind.studio", now: Int64(Date().timeIntervalSince1970 * 1000))]
            return s
        case 23: // an item of type "passkey"
            var s = Spec(type: "passkey", title: "Studio passkey", host: "studio.example.com")
            s.passkeys = [demoPasskey(2, rp: "studio.example.com", user: "anna", now: Int64(Date().timeIntervalSince1970 * 1000))]
            return s
        default:
            if i % 11 == 0 { return Spec(type: "card", title: "Example card \(i)", extra: [("cardholder", "text", "A Example"), ("number", "hidden", "4000056655665556"), ("expiry", "text", "09/30"), ("cvc", "hidden", "456")]) }
            if i % 7 == 0 { return Spec(type: "note", title: "Note \(i)", notes: "Example note \(i).") }
            return Spec(title: "Example site \(i)", host: "site\(i).example.com", user: "user\(i)@example.com", password: fill)
        }
    }

    /// Adds the "Imported" vault with its 3 logins once; a vault of that name already there means nothing is added.
    static func seedImported(session s: PassSession) async -> Bool {
        await Task.detached { () -> Bool in
            do {
                let rows = (try JSONSerialization.jsonObject(with: Data(try s.listVaults().utf8)) as? [[String: Any]]) ?? []
                if rows.contains(where: { ($0["name"] as? String) == importedVault.name }) { return true }
                let c = try s.createVaultWithColor(name: importedVault.name, icon: importedVault.icon, color: importedVault.color)
                let now = Int64(Date().timeIntervalSince1970 * 1000)
                for i in importedFixtures.indices {
                    _ = try s.saveItem(vaultId: c.id, itemId: newId(), itemJson: importedJSON(i, now: now), baseRevision: 0)
                }
                return true
            } catch { return false }
        }.value
    }

    /// pii-16: an empty vault "Empty" (the filter must show nothing for it) and "Attached doc" in Personal (an item with a file
    /// entry, which Move to vault refuses). Once each; the attachment is a stub entry, no file behind it.
    static func seedExtras(session s: PassSession) async -> Bool {
        await Task.detached { () -> Bool in
            do {
                var rows = (try JSONSerialization.jsonObject(with: Data(try s.listVaults().utf8)) as? [[String: Any]]) ?? []
                let now = Int64(Date().timeIntervalSince1970 * 1000)
                var fresh = false
                if !rows.contains(where: { ($0["name"] as? String) == "Empty" }) {
                    fresh = true
                    _ = try s.createVaultWithColor(name: "Empty", icon: "folder", color: "vault-6")
                    rows = (try JSONSerialization.jsonObject(with: Data(try s.listVaults().utf8)) as? [[String: Any]]) ?? []
                }
                guard let pid = rows.first(where: { ($0["name"] as? String) == "Personal" })?["id"] as? String else { return false }
                var sp = Spec(title: "Attached doc", host: "attached.example.com", user: "anna", password: "Attached-pw-1!aB")
                sp.attachments = [["id": newId(), "name": "scan.pdf", "mime": "application/pdf", "size": 1234, "chunks": 1, "key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="]]
                if fresh {
                    _ = try s.saveItem(vaultId: pid, itemId: newId(), itemJson: json(sp, now: now), baseRevision: 0)
                }
                return true
            } catch { return false }
        }.value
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
                if isStore {
                    for (v, id) in zip(vaultSpecs, ids) { for i in store[v.name] ?? [] { _ = try s.saveItem(vaultId: id, itemId: newId(), itemJson: json(i, now: now), baseRevision: 0) } }
                    return true
                }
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
        if DemoVaults.isStore { return }
        guard await DemoVaults.seedImported(session: session) else { NSLog("demo-vaults FAIL seeding imported"); return }
        await loadVaults()
        guard await DemoVaults.seedExtras(session: session) else { NSLog("demo-vaults FAIL seeding extras"); return }
        await loadVaults()
        var total = 0
        let all = vaults
        for v in all { selected = v; await loadItems(); total += items.count }
        selected = all.first(where: { $0.name == "Personal" }) ?? all.first
        await loadItems()
        NSLog("demo-vaults vaults=%d items=%d", all.count, total)
    }
}
#endif
