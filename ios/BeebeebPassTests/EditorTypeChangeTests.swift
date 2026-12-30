import XCTest
@testable import Beebeeb_Pass

/// pass-ios-items-autofill 02: a type change in the editor never loses a stored value (epic Interfaces "Type change").
/// Every case runs the pure rule on a raw JSON draft and checks the JSON a save would seal.
@MainActor
final class EditorTypeChangeTests: XCTestCase {
    private func field(_ id: String, _ name: String, _ kind: String, _ value: String) -> [String: Any] {
        ["id": id, "name": name, "kind": kind, "value": value]
    }

    private func item(_ type: String, fields: [[String: Any]], extra: [String: Any] = [:]) -> [String: Any] {
        var o: [String: Any] = ["v": 2, "type": type, "title": "Northwind CRM", "fields": fields, "sections": [],
                                "urls": ["https://crm.northwind.example", "https://second.example"], "totp": "JBSWY3DPEHPK3PXP",
                                "notes": "Ask Mara for the staging seat.", "tags": ["work"], "favorite": true, "pinned": false,
                                "passkeys": [], "attachments": [], "created": 1, "updated": 2]
        for (k, v) in extra { o[k] = v }
        return o
    }

    private func draft(_ raw: [String: Any]) -> Draft { EditorDraft.make(raw: raw, itemId: "item-1", revision: 7, vaultId: "vault-1") }

    private func saved(_ d: Draft) -> [String: Any] { EditorDraft.stored(d, now: 99) }

    /// (name, kind, value) of every saved field, in order.
    private func fields(_ o: [String: Any]) -> [String] {
        ((o["fields"] as? [[String: Any]]) ?? []).map { "\($0["id"] as? String ?? "")|\($0["name"] as? String ?? "")|\($0["kind"] as? String ?? "")|\($0["value"] as? String ?? "")" }
    }

    private func slot(_ d: Draft, _ key: String) -> DraftField? { d.fields.first { $0.slot == key } }

    func testLoginToNoteToLoginKeepsEverything() {
        let raw = item("login", fields: [field("u", "username", "text", "anna@northwind.example"), field("p", "password", "hidden", "pw-1!aZ"),
                                         field("c", "Support PIN", "hidden", "4242")])
        let d = draft(raw)
        let note = EditorDraft.switchType(d, to: .note)
        XCTAssertEqual(note.type, "note")
        XCTAssertEqual(note.fields.filter { $0.slot == nil }.map(\.value), ["anna@northwind.example", "pw-1!aZ", "4242"], "on a note the login fields are custom fields")
        let back = EditorDraft.switchType(note, to: .login)
        XCTAssertEqual(back.fields, d.fields, "switching back restores the screen exactly")
        XCTAssertEqual(slot(back, "username")?.value, "anna@northwind.example")
        XCTAssertEqual(slot(back, "password")?.value, "pw-1!aZ")

        for (step, label) in [(note, "note"), (back, "login")] {
            let o = saved(step)
            XCTAssertEqual(o["type"] as? String, label)
            XCTAssertEqual(fields(o), fields(raw), "\(label): every field kept with id, name, kind and value")
            XCTAssertEqual(o["urls"] as? [String], ["https://crm.northwind.example", "https://second.example"])
            XCTAssertEqual(o["totp"] as? String, "JBSWY3DPEHPK3PXP")
            XCTAssertEqual(o["notes"] as? String, "Ask Mara for the staging seat.")
            XCTAssertEqual(o["tags"] as? [String], ["work"])
            XCTAssertEqual(o["favorite"] as? Bool, true)
        }
        // Reopened after the save as a note, then switched back: the same values.
        let reopened = EditorDraft.switchType(draft(saved(note)), to: .login)
        XCTAssertEqual(fields(saved(reopened)), fields(raw))
    }

    func testCardToIdentityKeepsCardFieldsAsCustomFields() {
        let raw = item("card", fields: [field("h", "Cardholder", "text", "Anna Visser"), field("n", "Number", "hidden", "4111111111111111"),
                                        field("e", "Expiry", "month", "09/28"), field("c", "CVC", "hidden", "123"), field("p", "PIN", "pin", "9876")])
        let d = draft(raw)
        let id = EditorDraft.switchType(d, to: .identity)
        let custom = Dictionary(uniqueKeysWithValues: id.fields.filter { $0.slot == nil }.map { ($0.name, $0.value) })
        XCTAssertEqual(custom["Number"], "4111111111111111")
        XCTAssertEqual(custom["CVC"], "123")
        XCTAssertEqual(custom["PIN"], "9876")
        XCTAssertEqual(custom["Cardholder"], "Anna Visser")
        XCTAssertEqual(custom["Expiry"], "09/28")
        XCTAssertNotNil(slot(id, "full name"), "the identity's own rows are offered")
        // The identity's empty rows are not written; the card's fields are, unchanged.
        XCTAssertEqual(fields(saved(id)), fields(raw))
        XCTAssertEqual(saved(id)["type"] as? String, "identity")
        let back = EditorDraft.switchType(id, to: .card)
        XCTAssertEqual(back.fields, d.fields, "switching back restores the screen exactly")
        // A value typed into an identity row stays when switching on.
        var typed = id
        if let i = typed.fields.firstIndex(where: { $0.slot == "phone" }) { typed.fields[i].value = "+31 6 5550 0000" }
        let again = EditorDraft.switchType(typed, to: .card)
        XCTAssertTrue(again.fields.contains { $0.name == "Phone" && $0.value == "+31 6 5550 0000" && $0.slot == nil })
    }

    func testUnknownKeysAndPasskeysSurvive() {
        let pk: [String: Any] = ["id": "pk-1", "rp_id": "northwind.example", "user_name": "anna", "user_handle": "aGFuZGxl",
                                 "credential_id": "Y3JlZA", "key": "c2VjcmV0", "created": 5]
        let raw = item("login", fields: [field("u", "Username", "text", "anna")],
                       extra: ["future_key": ["nested": 1], "passkeys": [pk], "sections": [["name": "Extra"]]])
        let d = draft(raw)
        XCTAssertEqual(EditorDraft.lock(d), .passkeys)
        let o = saved(EditorDraft.switchType(EditorDraft.switchType(d, to: .note), to: .login))
        XCTAssertEqual((o["future_key"] as? [String: Int])?["nested"], 1, "an unknown key survives")
        let pks = o["passkeys"] as? [[String: Any]]
        XCTAssertEqual(pks?.count, 1)
        XCTAssertEqual(pks?.first?["key"] as? String, "c2VjcmV0", "the passkey's private key is written back untouched")
        XCTAssertEqual((o["sections"] as? [[String: Any]])?.first?["name"] as? String, "Extra")

        let unknown = draft(item("login", fields: [], extra: ["x_custom": "keep"]))
        XCTAssertEqual(saved(EditorDraft.switchType(unknown, to: .card))["x_custom"] as? String, "keep")
    }

    func testImportedCredentialFieldsAreReusedNeverDuplicated() {
        // Username + Password, as every importer writes them.
        let raw = item("login", fields: [field("u", "Username", "text", "imported.user"), field("p", "Password", "hidden", "Imported-pw-1")])
        let d = draft(raw)
        XCTAssertEqual(slot(d, "username")?.id, "u")
        XCTAssertEqual(slot(d, "password")?.id, "p")
        XCTAssertEqual(d.fields.count, 2, "no lowercase username/password added")
        let round = EditorDraft.switchType(EditorDraft.switchType(d, to: .note), to: .login)
        XCTAssertEqual(fields(saved(round)), fields(raw))
        // An edit writes into the stored field under its stored name.
        var edited = d
        if let i = edited.fields.firstIndex(where: { $0.slot == "password" }) { edited.fields[i].value = "New-pw-2" }
        XCTAssertEqual(fields(saved(edited)), ["u|Username|text|imported.user", "p|Password|hidden|New-pw-2"])

        // Email only (Proton): the Email field is the user.
        let email = draft(item("login", fields: [field("e", "Email", "email", "imported@example.com"), field("p", "Password", "hidden", "pw")]))
        XCTAssertEqual(slot(email, "username")?.id, "e")
        XCTAssertEqual(fields(saved(email)).count, 2)

        // A stored lowercase password beside an imported Password: both kept, the first is the row, nothing added.
        let both = draft(item("login", fields: [field("a", "Password", "hidden", "one"), field("b", "password", "hidden", "two")]))
        XCTAssertEqual(slot(both, "password")?.id, "a")
        XCTAssertEqual(both.fields.filter { $0.slot == nil }.map(\.id), ["b"])
        XCTAssertEqual(fields(saved(both)), ["a|Password|hidden|one", "b|password|hidden|two"], "no empty username written into an edit")

        // A card's hidden Number never becomes a login password.
        let card = draft(item("card", fields: [field("n", "Number", "hidden", "4111")]))
        let asLogin = EditorDraft.switchType(card, to: .login)
        XCTAssertEqual(slot(asLogin, "password")?.value, "")
        XCTAssertTrue(asLogin.fields.contains { $0.id == "n" && $0.slot == nil })
    }

    func testLockedCases() {
        XCTAssertEqual(EditorDraft.lock(draft(item("account", fields: []))), .account)
        XCTAssertEqual(EditorDraft.lock(draft(item("login", fields: [], extra: ["bb_account": true]))), .account, "the key entry's wire form")
        XCTAssertEqual(EditorDraft.lock(draft(item("api_credential", fields: []))), .otherType)
        XCTAssertEqual(EditorDraft.lock(draft(item("passkey", fields: []))), .otherType)
        let pk: [String: Any] = ["id": "pk", "rp_id": "a.example", "user_name": "a", "user_handle": "aA", "credential_id": "Yw", "created": 1]
        XCTAssertEqual(EditorDraft.lock(draft(item("login", fields: [], extra: ["passkeys": [pk]]))), .passkeys)
        for k in NewKind.allCases { XCTAssertNil(EditorDraft.lock(draft(item(k.rawValue, fields: [])))) }
        XCTAssertNil(EditorDraft.lock(AppModel.newDraft(.card)), "a new item switches freely")
    }

    /// pass-ios-launch 81: the crate hands the Beebeeb Pass entry over as "login" plus "bb_account": true. The app reads it as
    /// "account" (pinned, no delete, its own screen, out of AutoFill and Health) and a save writes the wire form back.
    func testKeyEntryWireForm() throws {
        let wire = item("login", fields: [field("w", "Master key", "hidden", "one two three")], extra: ["bb_account": true, "title": "Beebeeb Pass", "urls": []])
        let decoded = try JSONDecoder().decode(PassItem.self, from: JSONSerialization.data(withJSONObject: wire))
        XCTAssertEqual(decoded.type, "account")
        XCTAssertFalse(decoded.isLoginBearing)
        let plain = try JSONDecoder().decode(PassItem.self, from: JSONSerialization.data(withJSONObject: item("login", fields: [], extra: ["bb_account": false])))
        XCTAssertEqual(plain.type, "login")
        XCTAssertEqual(PassItem.appType(raw: wire), "account")
        let d = draft(wire)
        XCTAssertEqual(d.type, "account")
        let out = saved(d)
        XCTAssertEqual(out["type"] as? String, "login")
        XCTAssertEqual(out["bb_account"] as? Bool, true)
    }

    /// The row on screen and the stored copy give the same editor content, so an open from the row keeps the edit
    /// when the copy arrives.
    func testRowDraftMatchesStoredCopy() throws {
        let raw = item("login", fields: [field("u", "Username", "text", "imported.user"), field("p", "Password", "hidden", "pw")],
                       extra: ["sections": [["id": "s1", "name": "Support", "fields": [field("f1", "Ticket portal", "text", "https://tickets.northwind.example")]]]])
        let data = try JSONSerialization.data(withJSONObject: raw)
        let it = try JSONDecoder().decode(PassItem.self, from: data)
        XCTAssertEqual(it.sections.count, 1)
        let fromRow = EditorDraft.make(item: it, itemId: "item-1", vaultId: "vault-1")
        XCTAssertFalse(fromRow.loaded)
        XCTAssertEqual(EditorDraft.content(fromRow), EditorDraft.content(draft(raw)))
    }

    /// A section's field is read, changed and written back in its section; its name, its place and the other section stay.
    func testSectionsAreReadChangedAndKept() {
        let sections: [[String: Any]] = [
            ["id": "s1", "name": "Support", "fields": [field("f1", "Ticket portal", "text", "https://tickets.northwind.example")]],
            ["id": "s2", "name": "Billing", "fields": [field("f2", "Customer id", "text", "NW-42")]]
        ]
        let raw = item("login", fields: [field("u", "Username", "text", "anna")], extra: ["sections": sections])
        var d = draft(raw)
        XCTAssertEqual(d.sections, [DraftSection(id: "s1", name: "Support"), DraftSection(id: "s2", name: "Billing")])
        XCTAssertEqual(d.fields.filter { $0.section == "s1" }.map(\.value), ["https://tickets.northwind.example"])
        XCTAssertEqual(d.fields.filter { $0.section == "s2" }.map(\.value), ["NW-42"])
        if let i = d.fields.firstIndex(where: { $0.id == "f2" }) { d.fields[i].value = "NW-43" }
        let out = saved(d)
        let outSections = out["sections"] as? [[String: Any]] ?? []
        XCTAssertEqual(outSections.compactMap { $0["id"] as? String }, ["s1", "s2"])
        XCTAssertEqual(outSections.compactMap { $0["name"] as? String }, ["Support", "Billing"])
        let outFields = outSections.map { ($0["fields"] as? [[String: Any]] ?? []).map { "\($0["id"] as? String ?? "")|\($0["value"] as? String ?? "")" } }
        XCTAssertEqual(outFields, [["f1|https://tickets.northwind.example"], ["f2|NW-43"]])
        XCTAssertEqual(fields(out), ["u|Username|text|anna"], "a section's field is not written among the item's own fields")
    }

    /// A key this version does not show (requestable) is still there after a save.
    func testARequestableFieldKeepsItsMark() {
        var req = field("f1", "Ticket portal", "text", "https://tickets.northwind.example")
        req["requestable"] = true
        var own = field("u", "Username", "text", "anna")
        own["requestable"] = false
        let raw = item("login", fields: [own], extra: ["sections": [["id": "s1", "name": "Support", "fields": [req]]]])
        var d = draft(raw)
        if let i = d.fields.firstIndex(where: { $0.id == "f1" }) { d.fields[i].value = "https://support.northwind.example" }
        let out = saved(d)
        let outSections = out["sections"] as? [[String: Any]] ?? []
        let outReq = ((outSections.first?["fields"] as? [[String: Any]]) ?? []).first
        XCTAssertEqual(outReq?["requestable"] as? Bool, true)
        XCTAssertEqual(outReq?["value"] as? String, "https://support.northwind.example")
        let outOwn = (out["fields"] as? [[String: Any]] ?? []).first
        XCTAssertEqual(outOwn?["requestable"] as? Bool, false)
    }
}
