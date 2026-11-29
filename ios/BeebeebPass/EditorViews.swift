import SwiftUI
import UIKit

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
    var hidden: Bool { kind == "hidden" || kind == "pin" || kind == "otp" }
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


private struct CloseEditorKey: EnvironmentKey { static let defaultValue: (() -> Void)? = nil }
private extension EnvironmentValues { var closeEditor: (() -> Void)? { get { self[CloseEditorKey.self] } set { self[CloseEditorKey.self] = newValue } } }

/// PI-07g: the new-item sheet. A type list first; each type opens the editor for that type (PI-07 / PI-07l).
struct NewItemFlow: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var path: [NewKind] = []

    private static let blurb: [NewKind: String] = [
        .login: "Username, password, one-time code", .note: "Plain text, encrypted",
        .server: "Host, user and an ed25519 key", .card: "Number, expiry, security code",
        .identity: "Name, address, phone, date of birth",
    ]
    private static let name: [NewKind: String] = [
        .login: "Login", .note: "Secure note", .server: "Server or SSH key", .card: "Card", .identity: "Identity",
    ]

    var body: some View {
        NavigationStack(path: $path) {
            List {
                Section {
                    ForEach(NewKind.allCases) { k in
                        Button { path = [k] } label: {
                            HStack(spacing: 12) {
                                Image(systemName: k.icon).rotationEffect(.degrees(k.icon == "key" ? -45 : 0))
                                    .foregroundStyle(t.textSecondary).frame(width: 36, height: 36)
                                    .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(Self.name[k] ?? k.label).font(.body).foregroundStyle(t.text)
                                    Text(Self.blurb[k] ?? "").font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(1)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary)
                            }
                        }.accessibilityIdentifier("new-\(k.rawValue)")
                    }
                } footer: {
                    Text("Anything you add is encrypted on this iPhone before it syncs. Passkeys are saved by the sites that ask for them.")
                }
            }
            .navigationTitle("New item").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.accessibilityIdentifier("new-cancel") } }
            .navigationDestination(for: NewKind.self) { NewEditor(initial: $0) }
        }
        .environment(\.closeEditor) { dismiss() }
    }
}

private struct NewEditor: View {
    @State var initial: NewKind
    var body: some View {
        ItemEditor(draft: AppModel.newDraft(initial), onPickKind: { initial = $0 }).id(initial)
            .navigationBarBackButtonHidden(true)
    }
}

/// PI-07 / 07b / 07c / 07f / 07l: the editor for a new or an existing item.
struct ItemEditor: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.closeEditor) private var closeEditor
    @Environment(\.theme) private var t
    @State var draft: Draft
    @State private var reveal: Set<String> = []
    @State private var showGenerator = false
    @State private var scanning = false
    @State private var addingField = false
    @State private var showFields = false
    @State private var submitted = false
    @State private var saving = false
    @State private var original: Draft?
    @State private var meter: (score: Int, bits: Int)?
    @FocusState private var focus: String?
    /// The masked field is UIKit-backed, so it reports its own focus (the amber ring).
    @State private var maskedFocus: String?
    /// New items switch type live; an edit shows the item's type and keeps it (a type change would drop the stored
    /// fields, so the other segments are NEEDS DATA there).
    var onPickKind: ((NewKind) -> Void)? = nil

    private var typeSegment: some View {
        HStack(spacing: 0) {
            ForEach(NewKind.allCases) { k in
                let on = draft.type == k.rawValue
                Button { onPickKind?(k) } label: {
                    Text(k == .note ? "Note" : k.label).font(.subheadline.weight(on ? .semibold : .regular))
                        .lineLimit(1).minimumScaleFactor(0.7)
                        .frame(maxWidth: .infinity).padding(.vertical, 8)
                        .foregroundStyle(on ? t.text : t.textSecondary)
                        .background(on ? t.card : .clear, in: RoundedRectangle(cornerRadius: 8))
                }.buttonStyle(.plain).allowsHitTesting(onPickKind != nil).accessibilityIdentifier("seg-\(k.rawValue)")
            }
        }
        .padding(2).background(t.field, in: RoundedRectangle(cornerRadius: 10))
        .padding(.horizontal, 16).padding(.vertical, 8)
    }

    private var titleError: String? { submitted && draft.title.trimmingCharacters(in: .whitespaces).isEmpty ? "Give this item a name." : nil }
    private var totpError: String? {
        let s = draft.totp.trimmingCharacters(in: .whitespaces)
        return submitted && !s.isEmpty && app.totp(s) == nil ? "That isn't a valid authenticator secret." : nil
    }
    private var urlError: String? { submitted ? Self.websiteError(draft.url) : nil }

    /// The Website rule. Valid: empty, http(s):// with a host, or a host / host+path without a scheme ("github.com",
    /// "login.github.com/orgs/x": logins saved from a prompt or a passkey store no scheme, SiteMatch adds https://).
    /// The host needs a dot, or is localhost. Not valid: spaces ("crm northwind"), a single word, any other scheme.
    /// The value is saved as typed.
    static func websiteError(_ raw: String) -> String? {
        let s = raw.trimmingCharacters(in: .whitespaces)
        if s.isEmpty { return nil }
        let copy = "Enter the full address, for example https://crm.northwind.studio."
        guard !s.contains(where: \.isWhitespace) else { return copy }
        let lower = s.lowercased()
        let full: String
        if lower.hasPrefix("http://") || lower.hasPrefix("https://") { full = s }
        else if s.contains("://") { return copy }
        else { full = "https://" + s }
        // "mailto:a@b.co" behind the added https:// parses as user info, "javascript:x" as a dotless host: refused.
        guard let c = URLComponents(string: full), c.user == nil, c.password == nil, let h = c.host?.lowercased() else { return copy }
        if h == "localhost" { return nil }
        let labels = h.split(separator: ".", omittingEmptySubsequences: false)
        return labels.count >= 2 && !labels.contains(where: \.isEmpty) ? nil : copy
    }
    private var isLogin: Bool { draft.type == "login" }
    private var isNote: Bool { draft.type == "note" }
    private var custom: [DraftField] { draft.fields.filter { !$0.standard } }
    private var password: String { draft.fields.first { $0.standard && $0.name.lowercased() == "password" }?.value ?? "" }

    var body: some View {
        VStack(spacing: 0) {
        typeSegment
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                group("Title", footer: titleError, error: true) {
                    input("edit-title", placeholder: "For example, Northwind CRM", text: $draft.title, error: titleError != nil)
                }
                standardFields
                if isLogin {
                    group("Website", footer: urlError ?? (draft.url.isEmpty ? "Pass offers this login only on this site." : nil), error: urlError != nil) {
                        input("edit-url", icon: "globe", placeholder: "https://", text: $draft.url, error: urlError != nil, url: true)
                    }
                    group("One-time code", footer: totpError, error: true) {
                        input("edit-totp", icon: "qrcode.viewfinder", placeholder: "Paste a setup key, or scan a QR code", text: $draft.totp,
                              mono: !draft.totp.isEmpty, error: totpError != nil) {
                            pill("Scan", icon: "qrcode.viewfinder", id: "scan") { scanning = true }
                        }
                    }
                }
                group(isNote ? "Note" : "Notes") {
                    multiline("edit-notes", placeholder: isNote ? "Write something private" : "Optional", text: $draft.notes, lines: isNote ? 8...30 : 2...8)
                }
                customSection
                if let e = app.error { ErrorLine(text: e).padding(.bottom, 12) }
                vaultRow
                Text("Encrypted on this iPhone before it syncs.").font(.footnote).foregroundStyle(t.textSecondary)
                    .frame(maxWidth: .infinity).padding(.top, 14).padding(.bottom, 24)
            }
            .padding(.horizontal, 16)
        }
        .scrollDismissesKeyboard(.interactively)
        }
        .background(t.bg.ignoresSafeArea(.all, edges: .all))
        .navigationTitle(draft.isNew ? "New \(PassItem.label(for: draft.type).lowercased())" : "Edit \(PassItem.label(for: draft.type).lowercased())")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { close() }.accessibilityIdentifier("cancel") }
            ToolbarItem(placement: .confirmationAction) {
                Button { Task { await save() } } label: {
                    if saving { ProgressView() } else { Text("Save") }
                }
                .disabled(saving).accessibilityIdentifier("save")
            }
        }
        .navigationDestination(isPresented: $showFields) { CustomFieldsView(fields: $draft.fields) }
        .sheet(isPresented: $showGenerator) {
            GeneratorSheet { pw in
                if let i = draft.fields.firstIndex(where: { $0.name.lowercased() == "password" }) {
                    draft.fields[i].value = pw; reveal.insert(draft.fields[i].id)
                }
            }.presentationDetents([.fraction(0.75), .large])
        }
        .sheet(isPresented: $scanning) { ScanView { draft.totp = $0 } }
        .sheet(isPresented: $addingField) { AddFieldSheet { draft.fields.append($0); addingField = false } }
        .onAppear { app.error = nil; if original == nil { original = draft }; refreshMeter() }
        .onChange(of: password) { refreshMeter() }
    }

    private func close() { if let c = closeEditor { c() } else { dismiss() } }

    private func refreshMeter() {
        guard !password.isEmpty, let json = try? strength(password: password),
              let o = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { meter = nil; return }
        meter = (min(4, max(0, (o["score"] as? NSNumber)?.intValue ?? 0)), Int(((o["bits"] as? NSNumber)?.doubleValue ?? 0).rounded()))
    }

    // MARK: layout pieces

    private func group<C: View>(_ title: String, footer: String? = nil, error: Bool = false, @ViewBuilder content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            content()
            if let footer {
                Text(footer).font(.footnote).foregroundStyle(error ? t.redText : t.textSecondary).padding(.leading, 4)
                    .accessibilityIdentifier(error ? "validation" : "footer-\(title)")
            }
        }.padding(.bottom, 14)
    }

    private func frameFill(_ id: String, error: Bool) -> some View {
        RoundedRectangle(cornerRadius: Radius.xl).fill(error ? t.red.opacity(0.08) : t.field)
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(error ? t.red.opacity(0.6) : focused(id) ? t.accent : t.cardBorder,
                                                                      lineWidth: error || focused(id) ? 1.5 : 0.5))
    }

    private func focused(_ id: String) -> Bool { focus == id || maskedFocus == id }

    private func input(_ id: String, icon: String? = nil, placeholder: String, text: Binding<String>, secure: Bool = false,
                       mono: Bool = false, error: Bool = false, url: Bool = false, keyboard: UIKeyboardType = .default) -> some View {
        input(id, icon: icon, placeholder: placeholder, text: text, secure: secure, mono: mono, error: error, url: url, keyboard: keyboard) { EmptyView() }
    }

    private func input<T: View>(_ id: String, icon: String? = nil, placeholder: String, text: Binding<String>, secure: Bool = false,
                                mono: Bool = false, error: Bool = false, url: Bool = false, keyboard: UIKeyboardType = .default,
                                @ViewBuilder trailing: () -> T) -> some View {
        HStack(spacing: 10) {
            if let icon { Image(systemName: icon).foregroundStyle(t.textTertiary).frame(width: 18) }
            if secure {
                // Dots are drawn over a clear plain text field: a secure field next to a user name field is what makes
                // iOS offer "Save Password?" (task 59). MaskedField closes what the clear text would leave open.
                MaskedField(id: id, placeholder: placeholder, text: text, mono: mono,
                            keyboard: keyboard == .default ? .asciiCapable : keyboard, tint: t.accent, dots: t.text) {
                    maskedFocus = $0 ? id : (maskedFocus == id ? nil : maskedFocus)
                }
            } else {
                TextField(placeholder, text: text)
                    .focused($focus, equals: id)
                    .font(mono ? .bbMono : .body)
                    .textInputAutocapitalization(url || mono || icon != nil ? .never : .sentences)
                    .autocorrectionDisabled(url || mono || icon != nil)
                    .textContentType(nil)
                    .keyboardType(url ? .URL : keyboard)
                    .accessibilityIdentifier(id)
            }
            trailing()
        }
        .padding(.horizontal, 14).frame(minHeight: 46)
        .background(frameFill(id, error: error))
    }

    private func multiline(_ id: String, placeholder: String, text: Binding<String>, lines: ClosedRange<Int>) -> some View {
        TextField(placeholder, text: text, axis: .vertical).lineLimit(lines).focused($focus, equals: id)
            .padding(.horizontal, 14).padding(.vertical, 12).frame(minHeight: 46, alignment: .topLeading)
            .background(frameFill(id, error: false)).accessibilityIdentifier(id)
    }

    private func pill(_ title: String, icon: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: icon).font(.footnote.weight(.medium)).foregroundStyle(t.text)
                .padding(.horizontal, 10).padding(.vertical, 6).background(t.badge, in: Capsule())
        }.buttonStyle(.plain).accessibilityIdentifier(id)
    }

    // MARK: standard fields

    private static let titles = ["username": "Username", "password": "Password", "number": "Card number", "cvc": "Security code"]
    private static let hints = ["username": "Name or email", "password": "Password", "pin": "Optional", "expiry": "MM/YY"]

    private func fieldBinding(_ id: String) -> Binding<String> {
        Binding(get: { draft.fields.first { $0.id == id }?.value ?? "" },
                set: { v in
                    guard let i = draft.fields.firstIndex(where: { $0.id == id }) else { return }
                    draft.fields[i].value = draft.fields[i].kind == "month" ? Self.monthText(v) : v
                })
    }

    /// PI-07l: the expiry reads 09/28 while it is typed on the number pad.
    private static func monthText(_ v: String) -> String {
        let d = String(v.filter(\.isNumber).prefix(4))
        return d.count > 2 ? d.prefix(2) + "/" + d.dropFirst(2) : d
    }

    @ViewBuilder private var standardFields: some View {
        let std = draft.fields.filter { $0.standard }
        let cvc = std.first { $0.name.lowercased() == "cvc" }
        ForEach(std) { f in
            let key = f.name.lowercased()
            if draft.type == "card" && key == "cvc" {
                EmptyView()
            } else if draft.type == "card" && key == "expiry", let cvc {
                HStack(alignment: .top, spacing: 12) {
                    group("Expiry") { stdInput(f) }
                    group(Self.titles["cvc"] ?? cvc.name) { stdInput(cvc) }
                }
            } else {
                group(Self.titles[key] ?? f.name) {
                    VStack(alignment: .leading, spacing: 8) {
                        stdInput(f)
                        if key == "password", let m = meter { strengthLine(m) }
                    }
                }
            }
        }
    }

    private func stdInput(_ f: DraftField) -> some View {
        let key = f.name.lowercased()
        let masked = f.hidden && !reveal.contains(f.id)
        return input("edit-\(key)", icon: Self.icon(key, f.kind), placeholder: Self.hints[key] ?? (f.hidden || f.kind == "month" ? "" : f.name),
                     text: fieldBinding(f.id), secure: masked, mono: (f.hidden && !masked) || f.kind == "month",
                     keyboard: f.kind == "email" ? .emailAddress : f.kind == "phone" ? .phonePad : (f.kind == "pin" || f.kind == "month" ? .numberPad : .default)) {
            if f.hidden && (key == "password" || key == "number") && !f.value.isEmpty {
                Button { if reveal.contains(f.id) { reveal.remove(f.id) } else { reveal.insert(f.id) } }
                label: { Image(systemName: reveal.contains(f.id) ? "eye.slash" : "eye").foregroundStyle(t.textSecondary) }
                    .buttonStyle(.borderless).accessibilityIdentifier("edit-reveal-\(key)")
            }
            if isLogin && key == "password" { pill("Generate", icon: "arrow.triangle.2.circlepath", id: "generate") { showGenerator = true } }
        }
    }

    private func strengthLine(_ m: (score: Int, bits: Int)) -> some View {
        let names = ["Very weak", "Weak", "Fair", "Strong", "Very strong"]
        let tint = m.score >= 3 ? t.green : m.score == 2 ? t.accent : t.red
        return HStack(spacing: 6) {
            ForEach(0..<4, id: \.self) { i in
                Capsule().fill(i < max(m.score, 1) ? tint : t.tile).frame(height: 4)
            }
            Text("\(names[m.score]) · \(m.bits) bits").font(.footnote).foregroundStyle(t.textSecondary).lineLimit(1).fixedSize()
                .padding(.leading, 4).accessibilityIdentifier("edit-strength")
        }.padding(.horizontal, 4)
    }

    private static func icon(_ key: String, _ kind: String) -> String? {
        switch key {
        case "username", "cardholder", "full name": return "person"
        case "password": return "lock"
        case "number": return "creditcard"
        case "expiry": return "calendar"
        case "email": return "envelope"
        case "phone": return "phone"
        default: return nil
        }
    }

    // MARK: custom fields, vault

    @ViewBuilder private var customSection: some View {
        HStack {
            Text("Custom fields").font(.title3.weight(.bold)).foregroundStyle(t.text).accessibilityAddTraits(.isHeader)
            Spacer()
            if !custom.isEmpty {
                Button("Edit fields") { showFields = true }.font(.footnote).foregroundStyle(t.textSecondary).accessibilityIdentifier("edit-fields")
            }
        }.padding(.top, 6).padding(.bottom, 10)
        if !custom.isEmpty {
            Button { showFields = true } label: {
                HStack(spacing: 12) {
                    Image(systemName: "circle.grid.2x2").foregroundStyle(t.textTertiary).frame(width: 32, height: 32)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                    Text(custom.map(\.name).joined(separator: ", ")).font(.body).lineLimit(1).foregroundStyle(t.text)
                    Spacer(minLength: 8)
                    Text(custom.count == 1 ? "1 field" : "\(custom.count) fields").font(.body).foregroundStyle(t.textSecondary).fixedSize()
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary)
                }
                .padding(.horizontal, 12).frame(minHeight: 52).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            }.buttonStyle(.plain).accessibilityIdentifier("reorder-fields").padding(.bottom, 10)
        }
        HStack(spacing: 10) {
            pill("Add field", icon: "plus", id: "add-field") { addingField = true }
            Text("Text, hidden, URL, email, phone, date, code").font(.footnote).foregroundStyle(t.textSecondary).lineLimit(2)
        }.padding(.bottom, 14)
    }

    private var vaultRow: some View {
        HStack(spacing: 12) {
            Image(systemName: "lock").foregroundStyle(t.textSecondary)
            Text("Vault").font(.body).foregroundStyle(t.text)
            Spacer()
            Text(app.selected?.name ?? "Personal").font(.body).foregroundStyle(t.textSecondary).accessibilityIdentifier("edit-vault")
            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary)
        }
        .padding(.horizontal, 14).frame(minHeight: 48).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
    }

    private func save() async {
        submitted = true
        if let o = original, !o.isNew, unchanged(o) { close(); return }
        guard titleError == nil, totpError == nil, urlError == nil else { return }
        saving = true
        let ok = await app.save(draft)
        saving = false
        if ok { close() }
    }

    /// A save with no edit must not bump 'Changed'.
    private func unchanged(_ o: Draft) -> Bool {
        o.title == draft.title && o.url == draft.url && o.totp == draft.totp && o.notes == draft.notes && o.fields == draft.fields
    }
}

/// A masked value (password, card number, hidden or one-time-code field) while the eye is off: a plain text field with
/// clear text and the dots drawn over it. Not a secure field and no password content type, so iOS never offers
/// "Save Password?". What clear text would leave open is closed here (review A2):
/// - VoiceOver and UI tests read "N characters", never the text;
/// - the edit menu offers Paste only: no copy, cut, select, share, look up or translate, and no drag out;
/// - nothing is learned from it (no autocorrect, spell check or predictions).
/// Third-party keyboards are refused for the whole app (PassAppDelegate).
struct MaskedField: View {
    let id: String
    let placeholder: String
    @Binding var text: String
    var mono = false
    var keyboard: UIKeyboardType = .asciiCapable
    let tint: Color
    let dots: Color
    var onFocus: (Bool) -> Void = { _ in }

    var body: some View {
        ZStack(alignment: .leading) {
            MaskedInput(id: id, placeholder: placeholder, text: $text, mono: mono, keyboard: keyboard, tint: tint, onFocus: onFocus)
            if !text.isEmpty {
                Text(String(repeating: "\u{2022}", count: text.count)).font(mono ? .bbMono : .body).foregroundStyle(dots)
                    .lineLimit(1).allowsHitTesting(false).accessibilityHidden(true)
            }
        }
    }

    /// What accessibility reads for a masked value of this text: the length only.
    static func spoken(_ text: String) -> String { text.count == 1 ? "1 character" : "\(text.count) characters" }
}

final class MaskedTextField: UITextField {
    /// Paste stays; every other edit-menu action (copy, cut, select, select all, share, look up, translate, ...) is off.
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        action == #selector(paste(_:)) && super.canPerformAction(action, withSender: sender)
    }
    override func buildMenu(with builder: UIMenuBuilder) {
        super.buildMenu(with: builder)
        for m in [UIMenu.Identifier.lookup, .share, .learn, .replace, .autoFill, .textStyle, .speech] { builder.remove(menu: m) }
    }
    override var accessibilityValue: String? {
        get { (text ?? "").isEmpty ? super.accessibilityValue : MaskedField.spoken(text ?? "") }
        set { super.accessibilityValue = newValue }
    }
}

private struct MaskedInput: UIViewRepresentable {
    let id: String
    let placeholder: String
    @Binding var text: String
    let mono: Bool
    let keyboard: UIKeyboardType
    let tint: Color
    let onFocus: (Bool) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> MaskedTextField {
        let f = MaskedTextField()
        f.delegate = context.coordinator
        f.addTarget(context.coordinator, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
        f.textColor = .clear
        f.isSecureTextEntry = false
        f.textContentType = nil
        f.autocapitalizationType = .none
        f.autocorrectionType = .no
        f.spellCheckingType = .no
        f.smartQuotesType = .no
        f.smartDashesType = .no
        f.smartInsertDeleteType = .no
        f.inlinePredictionType = .no
        f.textDragInteraction?.isEnabled = false
        f.adjustsFontForContentSizeCategory = true
        f.setContentHuggingPriority(.defaultLow, for: .horizontal)
        f.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        f.accessibilityIdentifier = id
        return f
    }

    func updateUIView(_ f: MaskedTextField, context: Context) {
        context.coordinator.parent = self
        if f.text != text { f.text = text }
        if f.placeholder != placeholder { f.placeholder = placeholder }
        if !placeholder.isEmpty { f.accessibilityLabel = placeholder }
        let body = UIFont.preferredFont(forTextStyle: .body)
        f.font = mono ? UIFontMetrics(forTextStyle: .body).scaledFont(for: .monospacedSystemFont(ofSize: UIFont.labelFontSize, weight: .regular)) : body
        if f.keyboardType != keyboard { f.keyboardType = keyboard }
        f.tintColor = UIColor(tint)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: MaskedTextField, context: Context) -> CGSize? {
        let i = uiView.intrinsicContentSize
        let w = proposal.width ?? i.width
        return CGSize(width: w.isFinite ? w : i.width, height: i.height)
    }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: MaskedInput
        init(_ p: MaskedInput) { parent = p }
        @objc func changed(_ f: UITextField) { if parent.text != f.text ?? "" { parent.text = f.text ?? "" } }
        func textFieldDidBeginEditing(_ f: UITextField) { parent.onFocus(true) }
        func textFieldDidEndEditing(_ f: UITextField) { parent.onFocus(false) }
        func textFieldShouldReturn(_ f: UITextField) -> Bool { f.resignFirstResponder(); return true }
    }
}

private let fieldKinds: [(label: String, kind: String, icon: String, hint: String)] = [
    ("Text", "text", "textformat", "A label and a value"),
    ("Hidden", "hidden", "eye.slash", "Masked until you reveal it"),
    ("URL", "url", "link", "Opens in the browser"),
    ("Email", "email", "envelope", "Checked as an address"),
    ("Phone", "phone", "phone", "Tap to call"),
    ("Date", "date", "calendar", "A calendar date"),
    ("One-time code", "otp", "clock", "Paste a setup key or scan a QR"),
]

/// PI-07h then PI-07p: choose the type of a new custom field, then name it and give it a value.
struct AddFieldSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    let onAdd: (DraftField) -> Void
    @State private var path: [String] = []
    @State private var detent: PresentationDetent = .fraction(0.8)

    var body: some View {
        NavigationStack(path: $path) {
            List {
                Section {
                    ForEach(fieldKinds, id: \.kind) { k in
                        Button { path = [k.kind] } label: {
                            HStack(spacing: 12) {
                                Image(systemName: k.icon).foregroundStyle(t.textSecondary).frame(width: 32, height: 32)
                                    .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(k.label).foregroundStyle(t.text)
                                    Text(k.hint).font(.subheadline).foregroundStyle(t.textSecondary)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary)
                            }
                        }.accessibilityIdentifier("field-type-\(k.kind)")
                    }
                } footer: { Text("Pick a type. You can rename, reorder or remove fields later.") }
            }
            .navigationTitle("Add a field").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.accessibilityIdentifier("field-type-cancel") } }
            .navigationDestination(for: String.self) { kind in
                NameFieldView(kind: kind) { onAdd($0); dismiss() }
            }
        }
        // PI-07h: the type list is a partial sheet; PI-07p: naming the field (keyboard up) takes the full height.
        .presentationDetents([.fraction(0.8), .large], selection: $detent)
        .onChange(of: path) { detent = path.isEmpty ? .fraction(0.8) : .large }
    }
}

private struct NameFieldView: View {
    @Environment(\.dismiss) private var back
    @Environment(\.theme) private var t
    let kind: String
    let onAdd: (DraftField) -> Void
    @State private var name = ""
    @State private var value = ""
    @FocusState private var focus: Bool
    private var meta: (label: String, kind: String, icon: String, hint: String) { fieldKinds.first { $0.kind == kind } ?? fieldKinds[0] }
    private var masked: Bool { kind == "hidden" || kind == "otp" }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 6) {
                Button { back() } label: {
                    HStack(spacing: 8) {
                        Label(meta.label == "One-time code" ? "Code" : meta.label, systemImage: meta.icon).font(.footnote.weight(.semibold))
                            .padding(.horizontal, 8).padding(.vertical, 4).background(t.badge, in: Capsule())
                        Text("Change type").font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                }.buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("field-change-type").padding(.bottom, 8)
                Text("Field name").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                TextField("Field name", text: $name).focused($focus).padding(.horizontal, 14).frame(minHeight: 46)
                    .background(RoundedRectangle(cornerRadius: Radius.xl).fill(t.field)
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focus ? t.accent : t.cardBorder, lineWidth: focus ? 1.5 : 0.5)))
                    .accessibilityIdentifier("new-field-name")
                Text("This is also the name an agent uses to ask for it.").font(.footnote).foregroundStyle(t.textSecondary).padding(.leading, 4)
                    .padding(.bottom, 14)
                Text("Value").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                Group {
                    if masked {
                        MaskedField(id: "new-field-value", placeholder: "Value", text: $value, mono: true, keyboard: .default,
                                    tint: t.accent, dots: t.text)
                    } else {
                        TextField("Value", text: $value).foregroundStyle(t.text).tint(t.accent)
                            .font(.body).textInputAutocapitalization(.never).autocorrectionDisabled().textContentType(nil)
                            .accessibilityIdentifier("new-field-value")
                    }
                }
                    .padding(.horizontal, 14).frame(minHeight: 46)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }.padding(16)
        }
        .background(t.bg)
        .navigationTitle("Name the field").navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button("Add") {
                    onAdd(DraftField(name: name.trimmingCharacters(in: .whitespaces), kind: kind, value: value, standard: false))
                }.disabled(name.trimmingCharacters(in: .whitespaces).isEmpty).accessibilityIdentifier("new-field-add")
            }
        }
        .onAppear { focus = true }
    }
}

/// PI-07i / PI-07j: drag the handles to reorder custom fields, tap a name to rename, minus removes (after a
/// confirm). Standard fields keep their place at the top.
struct CustomFieldsView: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Binding var fields: [DraftField]
    @State private var confirmRemove: DraftField?
    @State private var adding = false
    @FocusState private var renaming: String?

    private var custom: [DraftField] { fields.filter { !$0.standard } }

    var body: some View {
        List {
            ForEach(custom) { f in
                row(f).listRowBackground(t.card)
            }
            .onMove { from, to in
                var c = custom
                c.move(fromOffsets: from, toOffset: to)
                fields = fields.filter { $0.standard } + c
            }
            Section {
                EmptyView()
            } footer: {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 10) {
                        Button { adding = true } label: {
                            Label("Add field", systemImage: "plus").font(.footnote.weight(.medium)).foregroundStyle(t.text)
                                .padding(.horizontal, 10).padding(.vertical, 6).background(t.badge, in: Capsule())
                        }.buttonStyle(.plain).accessibilityIdentifier("reorder-add")
                        Text("Drag a handle to reorder. Tap a name to rename.").font(.footnote).foregroundStyle(t.textSecondary)
                    }
                    Text("Remove asks to confirm, and tells you if an agent can ask for the field.")
                        .font(.footnote).foregroundStyle(t.textSecondary)
                }.textCase(nil)
            }
        }
        .scrollContentBackground(.hidden).background(t.bg)
        .environment(\.editMode, .constant(.active))
        .navigationTitle("Custom fields").navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.accessibilityIdentifier("reorder-done") } }
        .sheet(isPresented: $adding) { AddFieldSheet { fields.append($0); adding = false } }
        .sheet(item: $confirmRemove) { f in removeSheet(f).presentationDetents([.height(250)]) }
    }

    private func row(_ f: DraftField) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                VStack(alignment: .leading, spacing: 0) {
                    if renaming == f.id { Text("Field name").font(.caption).foregroundStyle(t.textSecondary) }
                    TextField("Field name", text: name(f.id)).font(.headline).focused($renaming, equals: f.id)
                        .accessibilityIdentifier("reorder-name-\(f.id)")
                }
                .padding(.horizontal, renaming == f.id ? 8 : 0).padding(.vertical, renaming == f.id ? 4 : 0)
                .background(renaming == f.id ? t.field : .clear, in: RoundedRectangle(cornerRadius: Radius.lg))
                .overlay(RoundedRectangle(cornerRadius: Radius.lg).stroke(renaming == f.id ? t.accent : .clear, lineWidth: 1.5))
                if renaming != f.id { Image(systemName: "pencil").font(.caption).foregroundStyle(t.textTertiary) }
                Spacer(minLength: 4)
                Label(Self.kindLabel(f.kind), systemImage: Self.kindIcon(f.kind)).font(.caption.weight(.medium)).foregroundStyle(t.textSecondary)
                    .padding(.horizontal, 8).padding(.vertical, 4).background(t.badge, in: Capsule())
                Button { confirmRemove = f } label: { Image(systemName: "minus.circle").foregroundStyle(t.red) }
                    .buttonStyle(.borderless).accessibilityIdentifier("reorder-remove-\(f.name)")
            }
            Group {
                // a hidden value stays masked here: four dots like the frame, never the value or its length
                if f.hidden { Text("••••").accessibilityLabel("Hidden value") } else { TextField("Value", text: value(f.id)) }
            }
            .font(.footnote.monospaced()).foregroundStyle(t.textSecondary).textInputAutocapitalization(.never).autocorrectionDisabled()
            .accessibilityIdentifier("reorder-value-\(f.id)")
        }.padding(.vertical, 4)
    }

    private func removeSheet(_ f: DraftField) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Remove “\(f.name)”?").font(.title3.weight(.semibold)).foregroundStyle(t.text)
            Text("It's removed from this item on every device. An agent can no longer ask for it. It can't be undone.")
                .font(.subheadline).foregroundStyle(t.textSecondary)
            Button(role: .destructive) { fields.removeAll { $0.id == f.id }; confirmRemove = nil } label: {
                Text("Remove field").font(.headline).foregroundStyle(.white).frame(maxWidth: .infinity, minHeight: 50)
                    .background(t.red, in: RoundedRectangle(cornerRadius: Radius.xl))
            }.buttonStyle(.plain).accessibilityIdentifier("remove-confirm").padding(.top, 8)
            Button { confirmRemove = nil } label: {
                Text("Keep field").font(.body.weight(.semibold)).foregroundStyle(t.text)
                    .frame(maxWidth: .infinity).padding(.vertical, 14).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(t.separatorStrong, lineWidth: 1))
            }.buttonStyle(.plain).accessibilityIdentifier("remove-keep")
        }
        .padding(.horizontal, 16).padding(.top, 24).frame(maxHeight: .infinity, alignment: .top)
    }

    private func name(_ id: String) -> Binding<String> {
        Binding(get: { fields.first { $0.id == id }?.name ?? "" },
                set: { v in if let i = fields.firstIndex(where: { $0.id == id }) { fields[i].name = v } })
    }
    private func value(_ id: String) -> Binding<String> {
        Binding(get: { fields.first { $0.id == id }?.value ?? "" },
                set: { v in if let i = fields.firstIndex(where: { $0.id == id }) { fields[i].value = v } })
    }

    private static func kindLabel(_ k: String) -> String {
        switch k { case "hidden", "pin": return "Hidden"; case "url": return "URL"; case "otp": return "Code"; default: return k.capitalized }
    }
    private static func kindIcon(_ k: String) -> String {
        switch k {
        case "hidden", "pin": return "eye.slash"
        case "url": return "link"
        case "email": return "envelope"
        case "phone": return "phone"
        case "date", "month": return "calendar"
        case "otp": return "clock"
        default: return "textformat"
        }
    }
}
