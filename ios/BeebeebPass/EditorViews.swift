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
        guard let v = selected else { error = "No vault is selected. Pull to refresh, then try again."; return false }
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

/// PI-07 / PI-07g: the new-item sheet. A type tab row on top; each tab is the editor for that type.
struct NewItemFlow: View {
    @Environment(\.theme) private var t
    @State private var kind: NewKind = .login
    @State private var title = ""
    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    ForEach(NewKind.allCases) { k in
                        Button { title = ""; kind = k } label: {
                            Text(k == .note ? "Note" : k.label).font(.system(size: 14, weight: kind == k ? .semibold : .regular))
                                .frame(maxWidth: .infinity).padding(.vertical, 8)
                                .foregroundStyle(kind == k ? t.text : t.textSecondary)
                                .background(kind == k ? t.surface : .clear, in: RoundedRectangle(cornerRadius: 8))
                        }.buttonStyle(.plain).accessibilityIdentifier("new-\(k.rawValue)")
                    }
                }
                .padding(2).background(t.field, in: RoundedRectangle(cornerRadius: 10))
                .padding(.horizontal, 16).padding(.top, 8)
                ItemEditor(draft: AppModel.newDraft(kind)).id(kind)
            }
            .background(t.surface)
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
    private var titleBlank: Bool { draft.title.trimmingCharacters(in: .whitespaces).isEmpty }
    private var isLogin: Bool { draft.type == "login" }
    private var isNote: Bool { draft.type == "note" }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                labelled("Name", error: titleError) {
                    TextField("Name", text: $draft.title).accessibilityIdentifier("edit-title")
                }
                ForEach($draft.fields) { $f in fieldEditor($f) }
                if isLogin {
                    labelled("Website", hint: "Pass offers this login only on this site.", icon: "globe") {
                        TextField("example.com", text: $draft.url).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .keyboardType(.URL).accessibilityIdentifier("edit-url")
                    }
                    labelled("One-time code", error: totpError, icon: "qrcode.viewfinder") {
                        TextField("Paste a setup key or otpauth:// link", text: $draft.totp)
                            .textInputAutocapitalization(.never).autocorrectionDisabled().font(.bbMono)
                            .accessibilityIdentifier("edit-totp")
                        Button { scanning = true } label: {
                            Label("Scan", systemImage: "qrcode.viewfinder").font(.system(size: 13, weight: .medium)).foregroundStyle(t.text)
                                .padding(.horizontal, 10).padding(.vertical, 6).background(t.tile, in: Capsule())
                        }.accessibilityIdentifier("scan")
                    }
                }
                labelled(isNote ? "Note" : "Notes") {
                    TextField(isNote ? "Write something private" : "Notes", text: $draft.notes, axis: .vertical)
                        .lineLimit(isNote ? 8...30 : 2...8).accessibilityIdentifier("edit-notes")
                }
                if addingField { fieldKindPicker }
                Button { addingField.toggle() } label: { Label("Add a field", systemImage: "plus.circle") }
                    .padding(.top, 4).accessibilityIdentifier("add-field")
                if draft.fields.filter({ !$0.standard }).count > 1 {
                    NavigationLink { CustomFieldsView(fields: $draft.fields) } label: {
                        Label("Reorder custom fields", systemImage: "arrow.up.arrow.down")
                    }.accessibilityIdentifier("reorder-fields")
                }
                ErrorLine(text: app.error)
            }
            .padding(.horizontal, 16).padding(.bottom, 40).padding(.top, 8)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(t.surface)
        .navigationTitle(draft.isNew ? "New \(PassItem.label(for: draft.type).lowercased())" : "Edit item")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.accessibilityIdentifier("cancel") }
            ToolbarItem(placement: .confirmationAction) {
                Button { Task { await save() } } label: {
                    if saving { ProgressView().tint(t.accentTextOn) } else { Text("Save").font(.system(size: 15, weight: .semibold)) }
                }
                .foregroundStyle(t.accentTextOn).padding(.horizontal, 14).padding(.vertical, 6)
                .background(t.accent.opacity(titleBlank ? 0.5 : 1), in: Capsule())
                .disabled(saving).accessibilityIdentifier("save")
            }
        }
        .sheet(isPresented: $showGenerator) {
            GeneratorSheet { pw in
                if let i = draft.fields.firstIndex(where: { $0.name.lowercased() == "password" }) {
                    draft.fields[i].value = pw; reveal.insert(draft.fields[i].id)
                }
            }.presentationDetents([.large])
        }
        .sheet(isPresented: $scanning) { ScanView { draft.totp = $0 }.presentationDetents([.large]) }
        .onAppear { app.error = nil; if original == nil { original = draft } }
        .presentationBackground(t.surface)
        .toolbarBackground(t.surface, for: .navigationBar)
        .toolbarBackground(.visible, for: .navigationBar)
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

    private func labelled<C: View>(_ label: String, error: String? = nil, hint: String? = nil, icon: String? = nil, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: 10) {
                if let icon { Image(systemName: icon).font(.system(size: 15)).foregroundStyle(t.textTertiary) }
                content()
            }.font(.system(size: 17)).padding(.horizontal, 14).padding(.vertical, 12)
                .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(error == nil ? t.cardBorder : t.red, lineWidth: error == nil ? 0.5 : 1))
            if error == nil, let hint { Text(hint).font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(.leading, 4) }
            if let error { Text(error).font(.system(size: 13)).foregroundStyle(t.redText).padding(.leading, 4).accessibilityIdentifier("validation") }
        }
    }

    @ViewBuilder private func fieldEditor(_ f: Binding<DraftField>) -> some View {
        let field = f.wrappedValue
        let key = field.name.lowercased()
        VStack(alignment: .leading, spacing: 6) {
            if field.standard {
                Text(field.name.prefix(1).uppercased() + field.name.dropFirst()).font(.system(size: 13, weight: .medium))
                    .foregroundStyle(t.textSecondary).padding(.leading, 4)
            } else {
                HStack {
                    TextField("Field name", text: f.name).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary)
                        .padding(.leading, 4).accessibilityIdentifier("field-name-\(field.id)")
                    Spacer()
                    Button(role: .destructive) { draft.fields.removeAll { $0.id == field.id } } label: { Image(systemName: "minus.circle") }
                        .accessibilityIdentifier("remove-field-\(field.name)")
                }
            }
            HStack(spacing: 10) {
                if let ic = Self.icon(key) { Image(systemName: ic).font(.system(size: 15)).foregroundStyle(t.textTertiary) }
                Group {
                    if field.hidden && !reveal.contains(field.id) { SecureField(field.name, text: f.value).id("secure-\(field.id)") }
                    else if field.kind == "multiline" { TextField(field.name, text: f.value, axis: .vertical).lineLimit(2...6) }
                    else { TextField(field.name, text: f.value) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .font(field.hidden ? .bbMono : .system(size: 17))
                .keyboardType(field.kind == "email" ? .emailAddress : field.kind == "phone" ? .phonePad : (field.kind == "pin" ? .numberPad : .default))
                .accessibilityIdentifier(field.standard ? "edit-\(key)" : "edit-custom-\(field.name)")
                if field.hidden {
                    Button { if reveal.contains(field.id) { reveal.remove(field.id) } else { reveal.insert(field.id) } }
                    label: { Image(systemName: reveal.contains(field.id) ? "eye.slash" : "eye").foregroundStyle(t.textSecondary) }.accessibilityIdentifier("edit-reveal-\(key)")
                }
                if isLogin && key == "password" {
                    Button { showGenerator = true } label: {
                        Label("Generate", systemImage: "arrow.clockwise").font(.system(size: 13, weight: .medium)).foregroundStyle(t.text)
                            .padding(.horizontal, 10).padding(.vertical, 6).background(t.tile, in: Capsule())
                    }.accessibilityIdentifier("generate")
                }
            }
            .foregroundStyle(t.text)
            .padding(.horizontal, 14).padding(.vertical, 12)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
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
    private var fieldKindPicker: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Field type").font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4).padding(.bottom, 6)
            VStack(spacing: 0) {
                ForEach([("Text", "text"), ("Hidden", "hidden"), ("Link", "url"), ("Email", "email"), ("Phone", "phone"),
                         ("Date", "date"), ("Multiline", "multiline")], id: \.1) { label, kind in
                    Button {
                        draft.fields.append(DraftField(name: label, kind: kind, value: "", standard: false)); addingField = false
                    } label: {
                        HStack { Text(label); Spacer() }.padding(.horizontal, 14).padding(.vertical, 11).contentShape(Rectangle())
                    }.buttonStyle(.plain).accessibilityIdentifier("field-type-\(kind)")
                    Divider().overlay(t.separator)
                }
            }
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }
    }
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
                        TextField("Field name", text: name(f.id)).font(.system(size: 17, weight: .semibold))
                            .accessibilityIdentifier("reorder-name-\(f.id)")
                        Text(f.hidden ? "••••" : f.value).font(.bbMono).foregroundStyle(t.textSecondary).lineLimit(1)
                    }
                    Spacer()
                    Text(Self.kindLabel(f.kind)).font(.system(size: 12, weight: .medium)).foregroundStyle(t.textSecondary)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.tile, in: Capsule())
                    Button { confirmRemove = f } label: { Image(systemName: "minus.circle").foregroundStyle(t.red) }
                        .buttonStyle(.borderless).accessibilityIdentifier("reorder-remove-\(f.name)")
                }
                .listRowBackground(t.card)
            }
            .onMove { from, to in
                var c = custom
                c.move(fromOffsets: from, toOffset: to)
                fields = fields.filter { $0.standard } + c
            }
        }
        .scrollContentBackground(.hidden).background(t.surface)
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
