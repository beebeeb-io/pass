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
        case "login": return String(localized: "Login", comment: "Item type")
        case "note": return String(localized: "Secure note", comment: "Item type")
        case "server": return String(localized: "Server", comment: "Item type")
        case "card": return String(localized: "Card", comment: "Item type")
        case "identity": return String(localized: "Identity", comment: "Item type")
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
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 36

    private static func blurb(_ k: NewKind) -> LocalizedStringKey {
        switch k {
        case .login: return "Username, password, one-time code"
        case .note: return "Plain text, encrypted"
        case .server: return "Host, user and an ed25519 key"
        case .card: return "Number, expiry, security code"
        case .identity: return "Name, address, phone, date of birth"
        }
    }
    private static func name(_ k: NewKind) -> LocalizedStringKey {
        switch k {
        case .login: return "Login"
        case .note: return "Secure note"
        case .server: return "Server or SSH key"
        case .card: return "Card"
        case .identity: return "Identity"
        }
    }

    var body: some View {
        NavigationStack(path: $path) {
            List {
                Section {
                    ForEach(NewKind.allCases) { k in
                        Button { path = [k] } label: {
                            HStack(spacing: 12) {
                                Image(systemName: k.icon).rotationEffect(.degrees(k.icon == "key" ? -45 : 0))
                                    .foregroundStyle(t.textSecondary).frame(width: tile, height: tile)
                                    .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(Self.name(k)).font(.body).foregroundStyle(t.text)
                                    Text(Self.blurb(k)).font(.subheadline).foregroundStyle(t.textSecondary).fitLines()
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                            }
                        }.accessibilityIdentifier("new-\(k.rawValue)")
                    }
                } footer: {
                    Text("Anything you add is encrypted on this iPhone before it syncs. Passkeys are saved by the sites that ask for them.")
                }
            }
            .navigationTitle("New item").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.foregroundStyle(t.text).accessibilityIdentifier("new-cancel") } }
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

    @Environment(\.dynamicTypeSize) private var typeSize

    private var segments: some View {
        ForEach(NewKind.allCases) { k in
            let on = draft.type == k.rawValue
            let big = typeSize.isAccessibilitySize
            Button { onPickKind?(k) } label: {
                Text(k == .note ? String(localized: "Note", comment: "Short name of the secure note type, in the editor's type switch") : k.label)
                    .font(.subheadline.weight(on ? .semibold : .regular))
                    .lineLimit(1).minimumScaleFactor(big ? 1 : 0.7)
                    .padding(.horizontal, big ? 14 : 0)
                    .frame(maxWidth: big ? nil : .infinity).padding(.vertical, 8)
                    .foregroundStyle(t.text)   // the frames' ink for every segment; weight and the card mark the chosen one
                    .background(on ? t.card : .clear, in: RoundedRectangle(cornerRadius: 8))
                    .contentShape(Rectangle())   // the whole segment takes the tap, not only its word
            }.buttonStyle(.plain).allowsHitTesting(onPickKind != nil)
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityHidden(onPickKind == nil && !on)   // an edit keeps its type: the other types do nothing there
                .accessibilityIdentifier("seg-\(k.rawValue)")
        }
    }

    /// Five equal segments as the frames show; at the accessibility text sizes they keep their full names and scroll.
    private var typeSegment: some View {
        Group {
            if typeSize.isAccessibilitySize {
                ScrollView(.horizontal, showsIndicators: false) { HStack(spacing: 0) { segments } }
            } else {
                HStack(spacing: 0) { segments }
            }
        }
        .padding(2).background(t.field, in: RoundedRectangle(cornerRadius: 10))
        .padding(.horizontal, 16).padding(.vertical, 8)
    }

    private var titleError: String? { submitted && draft.title.trimmingCharacters(in: .whitespaces).isEmpty ? String(localized: "Give this item a name.") : nil }
    private var totpError: String? {
        let s = draft.totp.trimmingCharacters(in: .whitespaces)
        return submitted && !s.isEmpty && app.totp(s) == nil ? String(localized: "That isn't a valid authenticator secret.") : nil
    }
    private var editorTitle: String {
        switch (draft.isNew, draft.type) {
        case (true, "login"): return String(localized: "New login")
        case (true, "note"): return String(localized: "New secure note")
        case (true, "server"): return String(localized: "New server")
        case (true, "card"): return String(localized: "New card")
        case (true, "identity"): return String(localized: "New identity")
        case (true, _): return String(localized: "New item")
        case (false, "login"): return String(localized: "Edit login")
        case (false, "note"): return String(localized: "Edit secure note")
        case (false, "server"): return String(localized: "Edit server")
        case (false, "card"): return String(localized: "Edit card")
        case (false, "identity"): return String(localized: "Edit identity")
        case (false, _): return String(localized: "Edit item")
        }
    }
    private var urlError: String? { submitted ? Self.websiteError(draft.url) : nil }

    /// The Website rule. Valid: empty, http(s):// with a host, or a host / host+path without a scheme ("github.com",
    /// "login.github.com/orgs/x": logins saved from a prompt or a passkey store no scheme, SiteMatch adds https://).
    /// The host needs a dot, or is localhost. Not valid: spaces ("crm northwind"), a single word, any other scheme.
    /// The value is saved as typed.
    static func websiteError(_ raw: String) -> String? {
        let s = raw.trimmingCharacters(in: .whitespaces)
        if s.isEmpty { return nil }
        let copy = String(localized: "Enter the full address, for example https://crm.northwind.studio.")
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
                let title = String(localized: "Title", comment: "Label of an item's title field")
                group(title, footer: titleError, error: true) {
                    input("edit-title", label: title, placeholder: String(localized: "For example, Northwind CRM"), text: $draft.title, error: titleError != nil)
                }
                standardFields
                if isLogin {
                    let website = String(localized: "Website"), code = String(localized: "One-time code")
                    group(website, footer: urlError ?? (draft.url.isEmpty ? String(localized: "Pass offers this login only on this site.") : nil), error: urlError != nil, footerId: "footer-Website") {
                        input("edit-url", label: website, icon: "globe", placeholder: "https://", text: $draft.url, error: urlError != nil, url: true)
                    }
                    group(code, footer: totpError, error: true) {
                        input("edit-totp", label: code, icon: "qrcode.viewfinder", placeholder: String(localized: "Paste a setup key, or scan a QR code"), text: $draft.totp,
                              mono: !draft.totp.isEmpty, error: totpError != nil) {
                            pill("Scan", icon: "qrcode.viewfinder", id: "scan") { scanning = true }
                        }
                    }
                }
                let notes = isNote ? String(localized: "Note", comment: "Label of a secure note's text") : String(localized: "Notes")
                group(notes) {
                    multiline("edit-notes", label: notes, placeholder: isNote ? String(localized: "Write something private") : String(localized: "Optional", comment: "Placeholder of a field that may stay empty"),
                              text: $draft.notes, lines: isNote ? 8...30 : 2...8)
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
        .navigationTitle(editorTitle)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { close() }.foregroundStyle(t.text).accessibilityIdentifier("cancel") }
            ToolbarItem(placement: .confirmationAction) {
                Button { Task { await save() } } label: {
                    if saving { ProgressView() } else { Text("Save").foregroundStyle(t.accentTextOn) }
                }
                .buttonStyle(.glassProminent).tint(t.accent)   // the frames' amber Save with dark ink
                .disabled(saving).accessibilityLabel("Save").accessibilityIdentifier("save")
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

    /// `title` and `footer` are already localised (or the user's own field name). The title is for the eye: the field
    /// under it carries the same words as its accessibility label.
    private func group<C: View>(_ title: String, footer: String? = nil, error: Bool = false, footerId: String = "footer", @ViewBuilder content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4).accessibilityHidden(true)
            content()
            if let footer {
                Text(footer).font(.footnote).foregroundStyle(error ? t.redText : t.textSecondary).padding(.leading, 4)
                    .accessibilityIdentifier(error ? "validation" : footerId)
            }
        }.padding(.bottom, 14)
    }

    private func frameFill(_ id: String, error: Bool) -> some View {
        RoundedRectangle(cornerRadius: Radius.xl).fill(error ? t.red.opacity(0.08) : t.field)
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(error ? t.red.opacity(0.6) : focused(id) ? t.accent : t.cardBorder,
                                                                      lineWidth: error || focused(id) ? 1.5 : 0.5))
    }

    private func focused(_ id: String) -> Bool { focus == id || maskedFocus == id }

    private func input(_ id: String, label: String, icon: String? = nil, placeholder: String, text: Binding<String>, secure: Bool = false,
                       mono: Bool = false, error: Bool = false, url: Bool = false, keyboard: UIKeyboardType = .default) -> some View {
        input(id, label: label, icon: icon, placeholder: placeholder, text: text, secure: secure, mono: mono, error: error, url: url, keyboard: keyboard) { EmptyView() }
    }

    /// `label` is what VoiceOver calls the field (the words of the line above it); `placeholder` is the hint inside.
    private func input<T: View>(_ id: String, label: String, icon: String? = nil, placeholder: String, text: Binding<String>, secure: Bool = false,
                                mono: Bool = false, error: Bool = false, url: Bool = false, keyboard: UIKeyboardType = .default,
                                @ViewBuilder trailing: () -> T) -> some View {
        let big = typeSize.isAccessibilitySize
        // At the accessibility text sizes the field keeps the row and its buttons (eye, Generate, Scan) go under it.
        let field = HStack(spacing: 10) {
            if let icon { Image(systemName: icon).foregroundStyle(t.textTertiary).frame(minWidth: 18).accessibilityHidden(true) }
            if secure {
                // Dots are drawn over a clear plain text field: a secure field next to a user name field is what makes
                // iOS offer "Save Password?" (task 59). MaskedField closes what the clear text would leave open.
                MaskedField(id: id, label: label, placeholder: placeholder, text: text, mono: mono,
                            keyboard: keyboard == .default ? .asciiCapable : keyboard, tint: t.accent, dots: t.text) {
                    maskedFocus = $0 ? id : (maskedFocus == id ? nil : maskedFocus)
                }
            } else {
                // One line as the frames show; at the accessibility text sizes the text wraps instead of being cut, and
                // Return still ends the field (a typed line break is dropped).
                TextField(placeholder, text: big ? oneLine(text) : text, axis: big ? .vertical : .horizontal)
                    .lineLimit(big ? 4 : 1)
                    .focused($focus, equals: id)
                    .font(mono ? .bbMono : .body)
                    .textInputAutocapitalization(url || mono || icon != nil ? .never : .sentences)
                    .autocorrectionDisabled(url || mono || icon != nil)
                    .textContentType(nil)
                    .keyboardType(url ? .URL : keyboard)
                    .accessibilityLabel(label)
                    .accessibilityIdentifier(id)
            }
            if !big { trailing() }
        }
        return VStack(alignment: .leading, spacing: 6) {
            field
            if big { HStack(spacing: 10) { trailing() } }
        }
        .padding(.horizontal, 14).padding(.vertical, big ? 10 : 0).frame(minHeight: 46)
        .background(frameFill(id, error: error))
    }

    /// For a wrapping field: a typed line break ends editing and is not stored.
    private func oneLine(_ text: Binding<String>) -> Binding<String> {
        Binding(get: { text.wrappedValue },
                set: { v in
                    if v.contains(where: \.isNewline) { text.wrappedValue = v.filter { !$0.isNewline }; focus = nil } else { text.wrappedValue = v }
                })
    }

    private func multiline(_ id: String, label: String, placeholder: String, text: Binding<String>, lines: ClosedRange<Int>) -> some View {
        TextField(placeholder, text: text, axis: .vertical).lineLimit(lines).focused($focus, equals: id)
            .padding(.horizontal, 14).padding(.vertical, 12).frame(minHeight: 46, alignment: .topLeading)
            .background(frameFill(id, error: false)).accessibilityLabel(label).accessibilityIdentifier(id)
    }

    private func pill(_ title: LocalizedStringKey, icon: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: icon).font(.footnote.weight(.medium)).foregroundStyle(t.text)
                .padding(.horizontal, 10).padding(.vertical, 6).background(t.badge, in: Capsule())
                .frame(minHeight: 44).contentShape(Rectangle())   // the frame's small pill, 44 pt to tap
        }.buttonStyle(.plain).accessibilityIdentifier(id)
    }

    // MARK: standard fields

    /// A template field's stored name (lowercased), as the editor labels it. Any other name is shown as stored.
    private static func title(_ key: String, _ name: String) -> String {
        switch key {
        case "username": return String(localized: "Username")
        case "password": return String(localized: "Password")
        case "number": return String(localized: "Card number")
        case "cvc": return String(localized: "Security code")
        case "host": return String(localized: "Host", comment: "Server address field")
        case "cardholder": return String(localized: "Cardholder")
        case "expiry": return String(localized: "Expiry", comment: "Card expiry date")
        case "pin": return String(localized: "PIN")
        case "full name": return String(localized: "Full name")
        case "email": return String(localized: "Email")
        case "phone": return String(localized: "Phone")
        case "birth date": return String(localized: "Birth date")
        case "address": return String(localized: "Address")
        case "company": return String(localized: "Company")
        default: return name
        }
    }
    private static func hint(_ key: String) -> String? {
        switch key {
        case "username": return String(localized: "Name or email")
        case "password": return String(localized: "Password")
        case "pin": return String(localized: "Optional", comment: "Placeholder of a field that may stay empty")
        case "expiry": return String(localized: "MM/YY", comment: "Placeholder of a card's expiry: month and year")
        default: return nil
        }
    }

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
                AdaptiveStack(alignment: .top, spacing: typeSize.isAccessibilitySize ? 0 : 12) {
                    group(Self.title(key, f.name)) { stdInput(f) }
                    group(Self.title("cvc", cvc.name)) { stdInput(cvc) }
                }
            } else {
                group(Self.title(key, f.name)) {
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
        return input("edit-\(key)", label: Self.title(key, f.name), icon: Self.icon(key, f.kind),
                     placeholder: Self.hint(key) ?? (f.hidden || f.kind == "month" ? "" : Self.title(key, f.name)),
                     text: fieldBinding(f.id), secure: masked, mono: (f.hidden && !masked) || f.kind == "month",
                     keyboard: f.kind == "email" ? .emailAddress : f.kind == "phone" ? .phonePad : (f.kind == "pin" || f.kind == "month" ? .numberPad : .default)) {
            if f.hidden && (key == "password" || key == "number") && !f.value.isEmpty {
                let shown = reveal.contains(f.id)
                IconButton(systemName: shown ? "eye.slash" : "eye",
                           label: key == "password" ? (shown ? Text("Hide password") : Text("Show password")) : (shown ? Text("Hide card number") : Text("Show card number")),
                           id: "edit-reveal-\(key)") { if shown { reveal.remove(f.id) } else { reveal.insert(f.id) } }
                    .foregroundStyle(t.textSecondary)
            }
            if isLogin && key == "password" { pill("Generate", icon: "arrow.triangle.2.circlepath", id: "generate") { showGenerator = true } }
        }
    }

    private func strengthLine(_ m: (score: Int, bits: Int)) -> some View {
        let names = [String(localized: "Very weak", comment: "Password strength"), String(localized: "Weak", comment: "Password strength"),
                     String(localized: "Fair", comment: "Password strength"), String(localized: "Strong", comment: "Password strength"),
                     String(localized: "Very strong", comment: "Password strength")]
        let tint = m.score >= 3 ? t.green : m.score == 2 ? t.accent : t.red
        return AdaptiveStack(spacing: 6) {
            HStack(spacing: 6) {
                ForEach(0..<4, id: \.self) { i in
                    Capsule().fill(i < max(m.score, 1) ? tint : t.tile).frame(height: 4)
                }
            }
            Text("\(names[m.score]) · \(m.bits) bits", comment: "Password strength, then its entropy in bits").font(.footnote).foregroundStyle(t.textSecondary)
                .fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: true)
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
        AdaptiveStack {
            Text("Custom fields").font(.title3.weight(.bold)).foregroundStyle(t.text).accessibilityAddTraits(.isHeader)
            Spacer()
            if !custom.isEmpty {
                Button { showFields = true } label: { Text("Edit fields").frame(minWidth: 44, minHeight: 44, alignment: .trailing).contentShape(Rectangle()) }
                    .font(.footnote).foregroundStyle(t.textSecondary).padding(.vertical, typeSize.isAccessibilitySize ? 0 : -12)   // 44 pt to tap, the frame's row height
                    .accessibilityIdentifier("edit-fields")
            }
        }.padding(.top, 6).padding(.bottom, 10)
        if !custom.isEmpty {
            Button { showFields = true } label: {
                HStack(spacing: 12) {
                    Image(systemName: "circle.grid.2x2").foregroundStyle(t.textTertiary).frame(minWidth: 32, minHeight: 32)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
                    AdaptiveStack(spacing: 8) {
                        Text(custom.map(\.name).formatted(.list(type: .and, width: .narrow))).font(.body).fitLines().foregroundStyle(t.text)
                        Spacer(minLength: 0)
                        Text("^[\(custom.count) field](inflect: true)", comment: "Number of custom fields of an item").font(.body).foregroundStyle(t.textSecondary)
                            .fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: true)
                    }
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                }
                .padding(.horizontal, 12).padding(.vertical, typeSize.isAccessibilitySize ? 10 : 0)
                .frame(minHeight: 52).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            }.buttonStyle(.plain).accessibilityIdentifier("reorder-fields").padding(.bottom, 10)
        }
        AdaptiveStack(spacing: 10) {
            pill("Add field", icon: "plus", id: "add-field") { addingField = true }
                .padding(.vertical, typeSize.isAccessibilitySize ? 0 : -8)   // keeps the frame's row height
            Text("Text, hidden, URL, email, phone, date, code", comment: "The kinds of custom field that can be added").font(.footnote).foregroundStyle(t.textSecondary).fitLines(2)
        }.padding(.bottom, 14)
    }

    private var vaultRow: some View {
        HStack(spacing: 12) {
            Image(systemName: "lock").foregroundStyle(t.textSecondary).accessibilityHidden(true)
            AdaptiveStack(spacing: typeSize.isAccessibilitySize ? 2 : 12) {
                Text("Vault").font(.body).foregroundStyle(t.text)
                if !typeSize.isAccessibilitySize { Spacer() }
                Text(app.selected?.name ?? String(localized: "Personal", comment: "Name of the default vault")).font(.body).foregroundStyle(t.textSecondary).accessibilityIdentifier("edit-vault")
            }
            if typeSize.isAccessibilitySize { Spacer(minLength: 0) }
            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary).accessibilityHidden(true)
        }
        .padding(.horizontal, 14).padding(.vertical, typeSize.isAccessibilitySize ? 10 : 0).frame(minHeight: 48).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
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
    /// What VoiceOver calls the field; without one the placeholder is used.
    var label: String? = nil
    let placeholder: String
    @Binding var text: String
    var mono = false
    var keyboard: UIKeyboardType = .asciiCapable
    let tint: Color
    let dots: Color
    var onFocus: (Bool) -> Void = { _ in }

    var body: some View {
        ZStack(alignment: .leading) {
            MaskedInput(id: id, label: label, placeholder: placeholder, text: $text, mono: mono, keyboard: keyboard, tint: tint, onFocus: onFocus)
            if !text.isEmpty {
                Text(String(repeating: "\u{2022}", count: text.count)).font(mono ? .bbMono : .body).foregroundStyle(dots)
                    .lineLimit(1).allowsHitTesting(false).accessibilityHidden(true)
            }
        }
    }

    /// What accessibility reads for a masked value of this text: the length only.
    static func spoken(_ text: String) -> String {
        // AttributedString applies the plural agreement; String(localized:) would hand VoiceOver the raw markup.
        String(AttributedString(localized: "^[\(text.count) character](inflect: true)", comment: "VoiceOver: the value of a masked field, its length only").characters)
    }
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
    let label: String?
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
        if let label { f.accessibilityLabel = label } else if !placeholder.isEmpty { f.accessibilityLabel = placeholder }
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

private let fieldKinds: [(label: LocalizedStringKey, kind: String, icon: String, hint: LocalizedStringKey)] = [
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
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 32

    var body: some View {
        NavigationStack(path: $path) {
            List {
                Section {
                    ForEach(fieldKinds, id: \.kind) { k in
                        Button { path = [k.kind] } label: {
                            HStack(spacing: 12) {
                                Image(systemName: k.icon).foregroundStyle(t.textSecondary).frame(width: tile, height: tile)
                                    .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(k.label).foregroundStyle(t.text)
                                    Text(k.hint).font(.subheadline).foregroundStyle(t.textSecondary)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                            }
                        }.accessibilityIdentifier("field-type-\(k.kind)")
                    }
                } footer: { Text("Pick a type. You can rename, reorder or remove fields later.") }
            }
            .navigationTitle("Add a field").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.foregroundStyle(t.text).accessibilityIdentifier("field-type-cancel") } }
            .navigationDestination(for: String.self) { kind in
                NameFieldView(kind: kind) { onAdd($0); dismiss() }
            }
        }
        // PI-07h: the type list is a partial sheet; PI-07p: naming the field (keyboard up) takes the full height.
        .presentationDetents([.fraction(0.8), .large], selection: $detent).presentationBackground(t.bg)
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
    private var meta: (label: LocalizedStringKey, kind: String, icon: String, hint: LocalizedStringKey) { fieldKinds.first { $0.kind == kind } ?? fieldKinds[0] }
    private var masked: Bool { kind == "hidden" || kind == "otp" }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 6) {
                Button { back() } label: {
                    AdaptiveStack(spacing: 8) {
                        Label(kind == "otp" ? "Code" : meta.label, systemImage: meta.icon).font(.footnote.weight(.semibold))
                            .padding(.horizontal, 8).padding(.vertical, 4).background(t.badge, in: Capsule())
                        Text("Change type").font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                }.buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("field-change-type").padding(.bottom, 8)
                Text("Field name").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4).accessibilityHidden(true)
                TextField("Field name", text: $name).focused($focus).padding(.horizontal, 14).frame(minHeight: 46)
                    .background(RoundedRectangle(cornerRadius: Radius.xl).fill(t.field)
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focus ? t.accent : t.cardBorder, lineWidth: focus ? 1.5 : 0.5)))
                    .accessibilityIdentifier("new-field-name")
                Text("This is also the name an agent uses to ask for it.").font(.footnote).foregroundStyle(t.textSecondary).padding(.leading, 4)
                    .padding(.bottom, 14)
                Text("Value", comment: "Label of a custom field's value").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4).accessibilityHidden(true)
                Group {
                    if masked {
                        MaskedField(id: "new-field-value", placeholder: String(localized: "Value", comment: "Label of a custom field's value"), text: $value, mono: true, keyboard: .default,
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
                }.tint(t.text).disabled(name.trimmingCharacters(in: .whitespaces).isEmpty).accessibilityIdentifier("new-field-add")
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
    @Environment(\.dynamicTypeSize) private var typeSize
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
                    AdaptiveStack(spacing: 10) {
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
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.foregroundStyle(t.text).accessibilityIdentifier("reorder-done") } }
        .sheet(isPresented: $adding) { AddFieldSheet { fields.append($0); adding = false } }
        .sheet(item: $confirmRemove) { f in
            // The frame's sheet is 250 pt. At the accessibility text sizes it takes the full height and scrolls.
            ScrollView { removeSheet(f) }.scrollBounceBehavior(.basedOnSize)
                .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.height(250)])
        }
    }

    private func row(_ f: DraftField) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            AdaptiveStack(spacing: 6) {
                VStack(alignment: .leading, spacing: 0) {
                    if renaming == f.id { Text("Field name").font(.caption).foregroundStyle(t.textSecondary).accessibilityHidden(true) }
                    TextField("Field name", text: name(f.id), axis: typeSize.isAccessibilitySize ? .vertical : .horizontal).font(.headline).focused($renaming, equals: f.id)
                        .accessibilityIdentifier("reorder-name-\(f.id)")
                }
                .padding(.horizontal, renaming == f.id ? 8 : 0).padding(.vertical, renaming == f.id ? 4 : 0)
                .background(renaming == f.id ? t.field : .clear, in: RoundedRectangle(cornerRadius: Radius.lg))
                .overlay(RoundedRectangle(cornerRadius: Radius.lg).stroke(renaming == f.id ? t.accent : .clear, lineWidth: 1.5))
                if renaming != f.id && !typeSize.isAccessibilitySize { Image(systemName: "pencil").font(.caption).foregroundStyle(t.textTertiary).accessibilityHidden(true) }
                if !typeSize.isAccessibilitySize { Spacer(minLength: 4) }
                HStack(spacing: 4) {
                    Image(systemName: Self.kindIcon(f.kind)).accessibilityHidden(true)
                    Text(Self.kindLabel(f.kind)).fixedSize()
                }
                .font(.caption.weight(.medium)).foregroundStyle(t.textSecondary)
                .padding(.horizontal, 8).padding(.vertical, 4).background(t.badge, in: Capsule())
                IconButton(systemName: "minus.circle", label: Text("Remove \(f.name)", comment: "VoiceOver: remove a custom field; the field's name"),
                           id: "reorder-remove-\(f.name)") { confirmRemove = f }
                    .foregroundStyle(t.red)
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
            Text("Remove “\(f.name)”?", comment: "Title of the remove-field sheet; the field's name").font(.title3.weight(.semibold)).foregroundStyle(t.text)
                .accessibilityAddTraits(.isHeader)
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
        .padding(.horizontal, 16).padding(.top, 24).frame(maxWidth: .infinity, alignment: .topLeading)
    }

    private func name(_ id: String) -> Binding<String> {
        Binding(get: { fields.first { $0.id == id }?.name ?? "" },
                set: { v in if let i = fields.firstIndex(where: { $0.id == id }) { fields[i].name = v.filter { !$0.isNewline } } })
    }
    private func value(_ id: String) -> Binding<String> {
        Binding(get: { fields.first { $0.id == id }?.value ?? "" },
                set: { v in if let i = fields.firstIndex(where: { $0.id == id }) { fields[i].value = v } })
    }

    private static func kindLabel(_ k: String) -> String {
        switch k {
        case "hidden", "pin": return String(localized: "Hidden", comment: "Kind of custom field")
        case "url": return String(localized: "URL", comment: "Kind of custom field")
        case "otp": return String(localized: "Code", comment: "Kind of custom field: a one-time code")
        case "text": return String(localized: "Text", comment: "Kind of custom field")
        case "email": return String(localized: "Email", comment: "Kind of custom field")
        case "phone": return String(localized: "Phone", comment: "Kind of custom field")
        case "date": return String(localized: "Date", comment: "Kind of custom field")
        case "month": return String(localized: "Month", comment: "Kind of custom field")
        case "multiline": return String(localized: "Multiline", comment: "Kind of custom field: text of several lines")
        default: return k.capitalized
        }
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
