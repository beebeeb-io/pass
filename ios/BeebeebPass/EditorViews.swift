import SwiftUI

// PI-07 .. PI-07i, PI-20: add and edit a login, note, card or identity, with custom fields and a TOTP secret.
// Logic stays in the crates: saving goes through the uniffi session (seal + PUT), the code check through totpState.

enum NewKind: String, CaseIterable, Identifiable {
    case login, note, server, card, identity
    var id: String { rawValue }
    var label: String { PassItem.label(for: rawValue) }
    var icon: String {
        switch self {
        case .login: return "key"
        case .note: return "doc.text"
        case .server: return "terminal"
        case .card: return "creditcard"
        case .identity: return "person.crop.rectangle"
        }
    }
    /// Standard fields (name, uniffi kind). Login keeps the lowercase names the list and detail screens read.
    var template: [(String, String)] {
        switch self {
        case .login: return [("username", "text"), ("password", "hidden")]
        case .note: return []
        case .server: return [("Host", "text"), ("Username", "text"), ("Password", "hidden")]
        case .card: return [("Cardholder", "text"), ("Number", "hidden"), ("Expiry", "month"), ("CVC", "hidden"), ("PIN", "pin")]
        case .identity: return [("Full name", "text"), ("Email", "email"), ("Phone", "phone"), ("Birth date", "date"),
                                ("Address", "multiline"), ("Company", "text")]
        }
    }
}

extension PassItem {
    static func label(for type: String) -> String {
        switch type {
        case "login": return "Login"
        case "note": return "Secure note"
        case "server": return "Server"
        case "card": return "Card"
        case "identity": return "Identity"
        default: return type.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}

struct DraftField: Identifiable, Equatable {
    var id = newId()
    var name: String
    var kind: String
    var value: String
    var standard: Bool
    var hidden: Bool { kind == "hidden" || kind == "pin" }
}

/// What the editor holds. `raw` is the stored item as JSON, so tags, sections, passkeys and attachments the
/// editor does not show survive a save.
struct Draft {
    var type: String
    var title = ""
    var fields: [DraftField] = []
    var url = ""
    var totp = ""
    var notes = ""
    var raw: [String: Any] = [:]
    var revision: UInt64 = 0
    var itemId = newId()
    var isNew = true
}

extension AppModel {
    /// The stored item with its revision, for editing.
    func draft(for row: VaultItem) async -> Draft? {
        let s = session, vault = row.vaultId, id = row.id
        guard let json = await runDetached({ try s.pullItems(vaultId: vault, since: 0) }),
              let top = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let entries = top["items"] as? [[String: Any]],
              let e = entries.first(where: { ($0["id"] as? String) == id }),
              let raw = e["item"] as? [String: Any] else { return nil }
        var d = Draft(type: raw["type"] as? String ?? "login")
        d.raw = raw; d.isNew = false; d.itemId = id
        d.revision = (e["revision"] as? NSNumber)?.uint64Value ?? 0
        d.title = raw["title"] as? String ?? ""
        d.url = (raw["urls"] as? [String])?.first ?? ""
        d.totp = raw["totp"] as? String ?? ""
        d.notes = raw["notes"] as? String ?? ""
        let std = Set((NewKind(rawValue: d.type)?.template ?? []).map { $0.0.lowercased() })
        d.fields = (raw["fields"] as? [[String: Any]] ?? []).map {
            let n = $0["name"] as? String ?? ""
            return DraftField(id: $0["id"] as? String ?? newId(), name: n, kind: $0["kind"] as? String ?? "text",
                              value: $0["value"] as? String ?? "", standard: std.contains(n.lowercased()))
        }
        return d
    }

    static func newDraft(_ k: NewKind) -> Draft {
        var d = Draft(type: k.rawValue)
        d.fields = k.template.map { DraftField(name: $0.0, kind: $0.1, value: "", standard: true) }
        return d
    }

    /// Seals and saves through the session, then reloads the list. True on success.
    func save(_ d: Draft) async -> Bool {
        guard let v = selected else { return false }
        var raw = d.raw
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        raw["v"] = raw["v"] ?? 2
        raw["type"] = d.type
        raw["title"] = d.title.trimmingCharacters(in: .whitespaces)
        raw["fields"] = d.fields.map { ["id": $0.id, "name": $0.name.trimmingCharacters(in: .whitespaces), "kind": $0.kind, "value": $0.value] }
        let url = d.url.trimmingCharacters(in: .whitespaces)
        var urls = (raw["urls"] as? [String]) ?? []
        if url.isEmpty { if !urls.isEmpty { urls.removeFirst() } } else if urls.isEmpty { urls = [url] } else { urls[0] = url }
        raw["urls"] = urls
        let secret = d.totp.trimmingCharacters(in: .whitespaces)
        if secret.isEmpty { raw.removeValue(forKey: "totp") } else { raw["totp"] = secret }
        raw["notes"] = d.notes
        for k in ["tags", "passkeys", "attachments", "sections"] { raw[k] = raw[k] ?? [Any]() }
        raw["favorite"] = raw["favorite"] ?? false
        raw["pinned"] = raw["pinned"] ?? false
        raw["created"] = raw["created"] ?? now
        raw["updated"] = now
        guard let data = try? JSONSerialization.data(withJSONObject: raw), let json = String(data: data, encoding: .utf8) else { return false }
        let s = session, vault = v.id, id = d.itemId, rev = d.revision
        guard await runDetached({ try s.saveItem(vaultId: vault, itemId: id, itemJson: json, baseRevision: rev) }) != nil else { return false }
        await loadItems()
        return true
    }

    func delete(_ row: VaultItem) async -> Bool {
        let s = session, vault = row.vaultId, id = row.id
        // Read the revision fresh so a change made elsewhere is not overwritten blindly.
        guard let d = await draft(for: row) else { return false }
        let rev = d.revision
        guard await runDetached({ try s.deleteItem(vaultId: vault, itemId: id, baseRevision: rev) }) != nil else { return false }
        await loadItems()
        return true
    }

    private func runDetached<T>(_ work: @escaping @Sendable () throws -> T) async -> T? {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { self.error = Self.message(error); return nil }
    }
}

/// PI-07 / PI-07g: the new-item sheet. A type row on top; each type is the editor for that type.
struct NewItemFlow: View {
    @Environment(\.theme) private var t
    @State private var kind: NewKind = .login
    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    ForEach(NewKind.allCases) { k in
                        Button { kind = k } label: {
                            Text(k == .note ? "Note" : k.label).font(.subheadline.weight(kind == k ? .semibold : .regular))
                                .lineLimit(1).minimumScaleFactor(0.7)
                                .frame(maxWidth: .infinity).padding(.vertical, 8)
                                .foregroundStyle(kind == k ? t.text : t.textSecondary)
                                .background(kind == k ? t.card : .clear, in: RoundedRectangle(cornerRadius: 8))
                        }.buttonStyle(.plain).accessibilityIdentifier("new-\(k.rawValue)")
                    }
                }
                .padding(2).background(t.field, in: RoundedRectangle(cornerRadius: 10))
                .padding(.horizontal, 16).padding(.vertical, 8)
                ItemEditor(draft: AppModel.newDraft(kind)).id(kind)
            }
            .background(Color(.systemGroupedBackground))
        }
    }
}

/// PI-07 / 07b / 07c / 07f / 06b: the editor for a new or an existing item.
struct ItemEditor: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    @State var draft: Draft
    @State private var reveal: Set<String> = []
    @State private var showGenerator = false
    @State private var scanning = false
    @State private var addingField = false
    @State private var submitted = false
    @State private var saving = false
    @State private var original: Draft?

    private var titleError: String? { submitted && draft.title.trimmingCharacters(in: .whitespaces).isEmpty ? "Give this item a name." : nil }
    private var totpError: String? {
        let s = draft.totp.trimmingCharacters(in: .whitespaces)
        return submitted && !s.isEmpty && app.totp(s) == nil ? "That isn't a valid authenticator secret." : nil
    }
    private var isLogin: Bool { draft.type == "login" }
    private var isNote: Bool { draft.type == "note" }

    var body: some View {
        Form {
            Section {
                TextField("For example, Northwind CRM", text: $draft.title).accessibilityIdentifier("edit-title")
            } header: { Text("Name") } footer: { validation(titleError) }
            let standard = $draft.fields.filter { $0.wrappedValue.standard }
            if !standard.isEmpty {
                Section { ForEach(standard) { $f in fieldEditor($f) } }
            }
            if isLogin {
                Section {
                    Label { TextField("example.com", text: $draft.url).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .keyboardType(.URL).accessibilityIdentifier("edit-url") } icon: { Image(systemName: "globe") }
                } header: { Text("Website") } footer: { Text("Pass offers this login only on this site.") }
                Section {
                    HStack {
                        Label { TextField("Paste a setup key or otpauth:// link", text: $draft.totp)
                            .textInputAutocapitalization(.never).autocorrectionDisabled().font(.bbMono)
                            .accessibilityIdentifier("edit-totp") } icon: { Image(systemName: "qrcode.viewfinder") }
                        Button { scanning = true } label: { Text("Scan") }
                            .buttonStyle(.bordered).controlSize(.small).accessibilityIdentifier("scan")
                    }
                } header: { Text("One-time code") } footer: { validation(totpError) }
            }
            Section(isNote ? "Note" : "Notes") {
                TextField(isNote ? "Write something private" : "Notes", text: $draft.notes, axis: .vertical)
                    .lineLimit(isNote ? 8...30 : 2...8).accessibilityIdentifier("edit-notes")
            }
            let custom = $draft.fields.filter { !$0.wrappedValue.standard }
            if !custom.isEmpty {
                Section("Custom fields") { ForEach(custom) { $f in fieldEditor($f) } }
            }
            Section {
                Button { addingField = true } label: { Label("Add a field", systemImage: "plus.circle") }
                    .accessibilityIdentifier("add-field")
                if draft.fields.filter({ !$0.standard }).count > 1 {
                    NavigationLink { CustomFieldsView(fields: $draft.fields) } label: {
                        Label("Reorder custom fields", systemImage: "arrow.up.arrow.down")
                    }.accessibilityIdentifier("reorder-fields")
                }
                if let e = app.error { ErrorLine(text: e) }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(draft.isNew ? "New \(PassItem.label(for: draft.type).lowercased())" : "Edit item")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.accessibilityIdentifier("cancel") }
            ToolbarItem(placement: .confirmationAction) {
                Button { Task { await save() } } label: {
                    if saving { ProgressView() } else { Text("Save") }
                }
                .disabled(saving).accessibilityIdentifier("save")
            }
        }
        .sheet(isPresented: $showGenerator) {
            GeneratorSheet { pw in
                if let i = draft.fields.firstIndex(where: { $0.name.lowercased() == "password" }) {
                    draft.fields[i].value = pw; reveal.insert(draft.fields[i].id)
                }
            }.presentationDetents([.fraction(0.75), .large])
        }
        .sheet(isPresented: $scanning) { ScanView { draft.totp = $0 }.presentationDetents([.large]) }
        .sheet(isPresented: $addingField) { fieldKindSheet.presentationDetents([.large]) }
        .onAppear { app.error = nil; if original == nil { original = draft } }
    }

    @ViewBuilder private func validation(_ e: String?) -> some View {
        if let e { Text(e).foregroundStyle(t.redText).accessibilityIdentifier("validation") }
    }

    private func save() async {
        submitted = true
        if let o = original, !o.isNew, unchanged(o) { dismiss(); return }
        guard titleError == nil, totpError == nil else { return }
        saving = true
        let ok = await app.save(draft)
        saving = false
        if ok { dismiss() }
    }

    /// A save with no edit must not bump 'Changed'.
    private func unchanged(_ o: Draft) -> Bool {
        o.title == draft.title && o.url == draft.url && o.totp == draft.totp && o.notes == draft.notes && o.fields == draft.fields
    }

    @ViewBuilder private func fieldEditor(_ f: Binding<DraftField>) -> some View {
        let field = f.wrappedValue
        let key = field.name.lowercased()
        VStack(alignment: .leading, spacing: 4) {
            if !field.standard {
                HStack {
                    TextField("Field name", text: f.name).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary)
                        .accessibilityIdentifier("field-name-\(field.id)")
                    Spacer()
                    Button(role: .destructive) { draft.fields.removeAll { $0.id == field.id } } label: { Image(systemName: "minus.circle") }
                        .buttonStyle(.borderless).accessibilityIdentifier("remove-field-\(field.name)")
                }
            }
            HStack(spacing: 10) {
                if let ic = Self.icon(key) { Image(systemName: ic).foregroundStyle(t.textTertiary) }
                Group {
                    if field.hidden && !reveal.contains(field.id) { SecureField(field.name, text: f.value).id("secure-\(field.id)") }
                    else if field.kind == "multiline" { TextField(field.name, text: f.value, axis: .vertical).lineLimit(2...6) }
                    else { TextField(field.name, text: f.value) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .font(field.hidden ? .bbMono : .body)
                .keyboardType(field.kind == "email" ? .emailAddress : field.kind == "phone" ? .phonePad : (field.kind == "pin" ? .numberPad : .default))
                .accessibilityIdentifier(field.standard ? "edit-\(key)" : "edit-custom-\(field.name)")
                if field.hidden {
                    Button { if reveal.contains(field.id) { reveal.remove(field.id) } else { reveal.insert(field.id) } }
                    label: { Image(systemName: reveal.contains(field.id) ? "eye.slash" : "eye").foregroundStyle(t.textSecondary) }
                        .buttonStyle(.borderless).accessibilityIdentifier("edit-reveal-\(key)")
                }
                if isLogin && key == "password" {
                    Button { showGenerator = true } label: { Text("Generate") }
                        .buttonStyle(.bordered).controlSize(.small).accessibilityIdentifier("generate")
                }
            }
        }
    }

    private static func icon(_ key: String) -> String? {
        switch key {
        case "username": return "person"
        case "password": return "lock"
        case "email": return "envelope"
        case "phone": return "phone"
        default: return nil
        }
    }

    /// PI-07h: choose the type of a new custom field.
    private var fieldKindSheet: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(Self.fieldKinds, id: \.kind) { k in
                        Button {
                            draft.fields.append(DraftField(name: k.label, kind: k.kind, value: "", standard: false)); addingField = false
                        } label: {
                            Label {
                                VStack(alignment: .leading) { Text(k.label); Text(k.hint).font(.subheadline).foregroundStyle(t.textSecondary) }
                            } icon: { Image(systemName: k.icon) }
                        }.foregroundStyle(t.text).accessibilityIdentifier("field-type-\(k.kind)")
                    }
                } footer: { Text("Pick a type. You can rename, reorder or remove fields later.") }
            }
            .navigationTitle("Add a field").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { addingField = false }.accessibilityIdentifier("field-type-cancel") } }
        }
    }

    private static let fieldKinds: [(label: String, kind: String, icon: String, hint: String)] = [
        ("Text", "text", "textformat", "A label and a value"),
        ("Hidden", "hidden", "eye.slash", "Masked until you reveal it"),
        ("Link", "url", "link", "Opens in the browser"),
        ("Email", "email", "envelope", "Checked as an address"),
        ("Phone", "phone", "phone", "Tap to call"),
        ("Date", "date", "calendar", "A calendar date"),
        ("Multiline", "multiline", "text.alignleft", "Several lines of text"),
    ]
}

/// PI-07i: drag the handles to reorder custom fields, tap a name to rename, minus removes. Standard fields
/// keep their place at the top.
struct CustomFieldsView: View {
    @Environment(\.theme) private var t
    @Binding var fields: [DraftField]
    @State private var confirmRemove: DraftField?

    private var custom: [DraftField] { fields.filter { !$0.standard } }

    var body: some View {
        List {
            ForEach(custom) { f in
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 4) {
                        TextField("Field name", text: name(f.id)).font(.headline)
                            .accessibilityIdentifier("reorder-name-\(f.id)")
                        Text(f.hidden ? "••••" : f.value).font(.bbMono).foregroundStyle(t.textSecondary).lineLimit(1)
                    }
                    Spacer()
                    Text(Self.kindLabel(f.kind)).font(.caption.weight(.medium)).foregroundStyle(t.textSecondary)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.tile, in: Capsule())
                    Button { confirmRemove = f } label: { Image(systemName: "minus.circle").foregroundStyle(t.red) }
                        .buttonStyle(.borderless).accessibilityIdentifier("reorder-remove-\(f.name)")
                }
            }
            .onMove { from, to in
                var c = custom
                c.move(fromOffsets: from, toOffset: to)
                fields = fields.filter { $0.standard } + c
            }
        }
        .environment(\.editMode, .constant(.active))
        .navigationTitle("Custom fields").navigationBarTitleDisplayMode(.inline)
        .confirmationDialog("Remove this field?", isPresented: Binding(get: { confirmRemove != nil }, set: { if !$0 { confirmRemove = nil } }),
                            titleVisibility: .visible) {
            Button("Remove", role: .destructive) { if let f = confirmRemove { fields.removeAll { $0.id == f.id } }; confirmRemove = nil }
            Button("Cancel", role: .cancel) { confirmRemove = nil }
        }
    }

    private func name(_ id: String) -> Binding<String> {
        Binding(get: { fields.first { $0.id == id }?.name ?? "" },
                set: { v in if let i = fields.firstIndex(where: { $0.id == id }) { fields[i].name = v } })
    }

    private static func kindLabel(_ k: String) -> String {
        switch k { case "hidden", "pin": return "Hidden"; case "url": return "URL"; default: return k.capitalized }
    }
}
