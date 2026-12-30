import BeebeebWide
import SwiftUI
import UniformTypeIdentifiers

// Send links (PI-23 new, PI-23b ready, PI-23c list). Account mode only: Settings shows the NeedsSyncCard in a local
// vault. Every key step is core's (send_create, send_list, send_revoke); the link key lives only in the URL fragment.

// MARK: model

/// One row of `send_list` (core `SendInfo`).
struct SendRow: Decodable, Identifiable, Hashable {
    let id: String
    let expiresAt: String
    let maxViews: Int?
    let views: Int
    let hasPassword: Bool
    let status: String?
    enum CodingKeys: String, CodingKey { case id, expiresAt = "expires_at", maxViews = "max_views", views, hasPassword = "has_password", status }

    /// The server's timestamps are `YYYY-MM-DDTHH:MM:SS.ffffffZ`; the fraction is dropped before parsing.
    var expires: Date? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: String(expiresAt.prefix(19)) + "Z")
    }
    func isActive(_ now: Date) -> Bool {
        if let s = status, !s.isEmpty { return s == "active" }
        return (expires ?? .distantPast) > now && !(maxViews.map { views >= $0 } ?? false)
    }
    var viewsLeft: Int? { maxViews.map { max(0, $0 - views) } }
}

private struct SendCreatedReply: Decodable { let id: String; let url: String }

/// What a finished New Send link hands to the ready screen. The URL holds the key; it is never logged or stored.
struct SendReady: Equatable {
    let id: String
    let url: String
    let expiry: SendExpiry
    let opens: Int
}

enum SendExpiry: Int, CaseIterable, Identifiable {
    case hour = 3600, day = 86400, week = 604800
    var id: Int { rawValue }
}

/// Link id -> the title shown in the list. The server stores ciphertext only, so the title is kept on this iPhone,
/// in the keychain (this device only). Ids the server no longer lists are dropped at every refresh.
private enum SendTitles {
    private static func base() -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "io.beebeeb.pass.send",
         kSecAttrAccount as String: "titles",
         kSecUseDataProtectionKeychain as String: true]
    }
    static func load() -> [String: String] {
        var q = base()
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return [:] }
        return (try? JSONDecoder().decode([String: String].self, from: d)) ?? [:]
    }
    static func save(_ m: [String: String]) {
        SecItemDelete(base() as CFDictionary)
        guard !m.isEmpty, let d = try? JSONEncoder().encode(m) else { return }
        var q = base()
        q[kSecValueData as String] = d
        q[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        SecItemAdd(q as CFDictionary, nil)
    }
}

@MainActor
final class SendModel: ObservableObject {
    @Published var rows: [SendRow] = []
    @Published var titles: [String: String] = SendTitles.load()
    @Published var loaded = false
    @Published var error: String?

    func refresh(app: AppModel) async {
        let s = app.session
        let r: Result<[SendRow], Error> = await Task.detached {
            Result { try JSONDecoder().decode([SendRow].self, from: Data(try s.sendList().utf8)) }
        }.value
        switch r {
        case .success(let list):
            rows = list; error = nil; loaded = true
            let known = Set(list.map(\.id))
            let kept = titles.filter { known.contains($0.key) }
            if kept.count != titles.count { titles = kept; SendTitles.save(kept) }
        case .failure(let e):
            error = Self.shown(AppModel.message(e), app: app); loaded = true
        }
    }

    /// Revokes one link. True when the server took it; the list is read again either way.
    func revoke(_ row: SendRow, app: AppModel) async -> Bool {
        let s = app.session, id = row.id
        let err: String? = await Task.detached { do { try s.sendRevoke(id: id); return nil } catch { return AppModel.message(error) } }.value
        await refresh(app: app)
        if let err { error = Self.shown(err, app: app); return false }
        return true
    }

    /// What a refused call shows. These errors stay on the Send screens and never pass `app.error`, so a signed-in account
    /// whose plan ended gets its text and the plans sheet here (its vault is synced: not "stays offline on this iPhone").
    private static func shown(_ text: String, app: AppModel) -> String {
        guard AppModel.refusesPlan(text, stage: app.stage, local: app.localUnlocked) else { return text }
        app.planRefused = true
        return AppModel.planExpiredCopy
    }

    /// What is sent: free text, or one field of an item. Core's `send_create` seals an item, so the text travels as a
    /// secure note that exists in the vault only for the length of the call: saved, sealed into the link, deleted.
    func create(app: AppModel, title: String, text: String, expiry: SendExpiry, opens: Int, password: String?) async -> Result<SendReady, SendFailure> {
        // Only a personal vault nobody else is in: the note must never show up for a vault member, even for a moment.
        let mine = app.vaults.filter { v in (v.role == nil || v.role == "owner") && !app.sharedVaultIds.contains(v.id) }
        guard let vault = (mine.first { $0.name == "Personal" } ?? mine.first)?.id else {
            return .failure(SendFailure(String(localized: "Open a vault first, then try again.")))
        }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let note: [String: Any] = ["v": 2, "type": "note", "title": title, "fields": [Any](), "urls": [Any](), "notes": text,
                                   "tags": [Any](), "passkeys": [Any](), "attachments": [Any](), "sections": [Any](),
                                   "favorite": false, "pinned": false, "created": now, "updated": now]
        guard let data = try? JSONSerialization.data(withJSONObject: note), let json = String(data: data, encoding: .utf8) else {
            return .failure(SendFailure(String(localized: "Something went wrong. Nothing was changed. Try again in a moment.")))
        }
        let s = app.session, secs = UInt64(expiry.rawValue), max = UInt32(opens)
        // Leaving the app halfway: the link is still made and the note still goes.
        let bg = BackgroundWork.begin("pass-send")
        defer { BackgroundWork.end(bg) }
        let r: Result<SendCreatedReply, SendFailure> = await Task.detached {
            let item = newId()
            let rev: UInt64
            do { rev = try s.saveItem(vaultId: vault, itemId: item, itemJson: json, baseRevision: 0) }
            catch { return .failure(SendFailure(AppModel.message(error))) }
            // The note is removed whether or not the link was made; a delete that fails is tried again and then reported.
            let made: Result<SendCreatedReply, SendFailure>
            do {
                let j = try s.sendCreate(vaultId: vault, itemId: item, expiresSecs: secs, maxViews: max, password: password)
                made = .success(try JSONDecoder().decode(SendCreatedReply.self, from: Data(j.utf8)))
            } catch { made = .failure(SendFailure(AppModel.message(error))) }
            var deleted = false
            for _ in 0..<3 where !deleted {
                do { _ = try s.deleteItem(vaultId: vault, itemId: item, baseRevision: rev); deleted = true } catch { Thread.sleep(forTimeInterval: 0.4) }
            }
            if !deleted {
                if case .success(let c) = made { try? s.sendRevoke(id: c.id) }   // no link for a note that stayed behind
                return .failure(SendFailure(String(localized: "The link was not kept, because the temporary copy of your text could not be removed from your vault. Open Pass and delete the note \"\(title)\" from Personal.")))
            }
            return made
        }.value
        switch r {
        case .failure(let f): return .failure(SendFailure(Self.shown(f.message, app: app)))
        case .success(let c):
            titles[c.id] = title; SendTitles.save(titles)
            await refresh(app: app)
            return .success(SendReady(id: c.id, url: c.url, expiry: expiry, opens: opens))
        }
    }
}

struct SendFailure: Error { let message: String; init(_ m: String) { message = m } }

// MARK: PI-23c list

struct SendLinksView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var model = SendModel()
    @State private var new = false
    @State private var asking: SendRow?
    @State private var revoking: String?

    var body: some View {
        if app.localUnlocked {
            NeedsSyncCard(area: "Send links", title: "Send links need sync", icon: "paperplane")
        } else {
            list
        }
    }

    private var list: some View {
        let now = Date()
        let active = model.rows.filter { $0.isActive(now) }.sorted { ($0.expires ?? .distantFuture) < ($1.expires ?? .distantFuture) }
        let finished = model.rows.filter { !$0.isActive(now) }.sorted { ($0.expires ?? .distantPast) > ($1.expires ?? .distantPast) }
        return List {
            if let e = model.error { Section { ErrorLine(text: e) } }
            if !model.loaded {
                Section { HStack { Spacer(); ProgressView().accessibilityLabel("Loading"); Spacer() } }.listRowBackground(Color.clear)
            } else if model.rows.isEmpty && model.error == nil {
                Section {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("No Send links yet").font(.body)
                        if app.mayWrite {
                            Text("Tap New to send a password or a note with a link that stops working by itself.")
                                .font(.subheadline).foregroundStyle(t.textSecondary)
                        }
                    }.accessibilityElement(children: .combine).accessibilityIdentifier("send-empty")
                } footer: { hint }
            }
            if !active.isEmpty {
                Section {
                    ForEach(active) { r in
                        Button { asking = r } label: { SendRowView(row: r, title: model.titles[r.id], active: true, now: now) }
                            .buttonStyle(.plain).hoverEffect(.highlight).disabled(revoking != nil)
                            .accessibilityIdentifier("send-active-\(model.titles[r.id] ?? r.id)")
                            .accessibilityHint("Opens the choice to revoke this link")
                            .swipeActions { Button("Revoke", systemImage: "xmark.circle", role: .destructive) { Task { await revoke(r) } } }
                    }
                } header: { Text("Active").font(.footnote).textCase(.uppercase).sectionText().accessibilityIdentifier("send-active-head") }
                footer: { if finished.isEmpty { hint } }
            }
            if !finished.isEmpty {
                Section {
                    ForEach(finished) { r in
                        SendRowView(row: r, title: model.titles[r.id], active: false, now: now)
                            .accessibilityElement(children: .contain)
                            .accessibilityIdentifier("send-finished-\(model.titles[r.id] ?? r.id)")
                    }
                } header: { Text("Finished").font(.footnote).textCase(.uppercase).sectionText().accessibilityIdentifier("send-finished-head") }
                footer: { hint }
            }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Send links").navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if app.mayWrite {
                ToolbarItem(placement: .topBarTrailing) { Button("New") { new = true }.accessibilityIdentifier("send-new") }
            }
        }
        .accessibilityIdentifier("send-links-screen")
        .bbDestination(isPresented: $new) { NewSendLinkView(model: model) }
        .confirmationDialog("Revoke this link?", isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }), titleVisibility: .visible, presenting: asking) { r in
            Button("Revoke", role: .destructive) { Task { await revoke(r) } }.accessibilityIdentifier("send-revoke")
            Button("Keep", role: .cancel) {}
        } message: { _ in Text("It stops working at once. This can't be undone.") }
        .task { await model.refresh(app: app) }
        .refreshable { await model.refresh(app: app) }
    }

    private var hint: some View {
        Text("Revoke a link before it is opened and it stops working at once.").font(.footnote).sectionText().accessibilityIdentifier("send-hint")
    }

    private func revoke(_ r: SendRow) async {
        revoking = r.id
        _ = await model.revoke(r, app: app)
        revoking = nil
    }
}

/// "23 h", "6 d", "12 min": the largest whole unit, as the other clients write it.
private func sendWhen(_ seconds: TimeInterval) -> String {
    let m = max(1, Int((seconds / 60).rounded()))
    if m < 60 { return String(localized: "\(m) min") }
    let h = Int((Double(m) / 60).rounded())
    if h < 48 { return String(localized: "\(h) h") }
    return String(localized: "\(Int((Double(h) / 24).rounded())) d")
}

private struct SendRowView: View {
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 32
    let row: SendRow
    let title: String?
    let active: Bool
    let now: Date

    private var subtitle: Text {
        if active {
            let when = sendWhen((row.expires ?? now).timeIntervalSince(now))
            if let max = row.maxViews, let left = row.viewsLeft { return Text("Expires in \(when) · \(left) of \(max) views left") }
            return Text("Expires in \(when) · opened ^[\(row.views) time](inflect: true)")
        }
        let day = (row.expires ?? now).formatted(.dateTime.day().month(.abbreviated))
        switch row.status ?? "" {
        case "revoked": return row.views == 0 ? Text("Revoked · never opened") : Text("Revoked · opened ^[\(row.views) time](inflect: true)")
        case "used_up": return Text("Opened · gone")
        default: return row.views == 0 ? Text("Expired \(day) · never opened") : Text("Expired \(day) · opened ^[\(row.views) time](inflect: true)")
        }
    }
    private var pill: Text {
        switch row.status ?? "" {
        case "revoked": return Text("Revoked")
        case "used_up": return Text("Opened")
        default: return row.views > 0 ? Text("Opened") : Text("Expired")
        }
    }
    private var fraction: Double {
        if let max = row.maxViews, max > 0, let left = row.viewsLeft { return Double(left) / Double(max) }
        return min(1, max(0, (row.expires ?? now).timeIntervalSince(now) / Double(SendExpiry.week.rawValue)))
    }

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "paperplane").font(.subheadline).foregroundStyle(t.text)
                .frame(width: tile, height: tile).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.control))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                (title.map { Text($0) } ?? Text("Send link")).font(.body).foregroundStyle(t.text)
                    .fixedSize(horizontal: false, vertical: true)
                subtitle.font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                if typeSize.isAccessibilitySize && !active { pillView }
            }
            Spacer(minLength: 4)
            if active { SendRing(fraction: fraction).accessibilityHidden(true) }
            else if !typeSize.isAccessibilitySize { pillView }
        }
        .contentShape(Rectangle())
    }
    private var pillView: some View {
        pill.font(.caption.weight(.semibold)).foregroundStyle(t.text)
            .padding(.horizontal, 9).padding(.vertical, 4).background(t.badge, in: Capsule())
    }
}

/// The green ring of an active link: how much of it is left.
private struct SendRing: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var size: CGFloat = 24
    let fraction: Double
    var body: some View {
        ZStack {
            Circle().stroke(t.tile, lineWidth: 3)
            Circle().trim(from: 0, to: min(1, max(0.02, fraction))).stroke(t.green, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }.frame(width: size, height: size).padding(2)
    }
}

// MARK: PI-23 new, PI-23b ready

/// One field of an item, chosen in the picker; its value is never shown on the form.
private struct SendField: Equatable {
    let item: String
    let field: String
    let value: String
}

struct NewSendLinkView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    @ObservedObject var model: SendModel
    @State private var text = ""
    @State private var picked: SendField?
    @State private var expiry: SendExpiry = .day
    @State private var opens = 1
    @State private var askPassword = false
    @State private var password = ""
    @State private var working = false
    @State private var error: String?
    @State private var picking = false
    @State private var ready: SendReady?
    @FocusState private var typing: Bool

    private var payload: String { picked?.value ?? text.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var canCreate: Bool { !payload.isEmpty && !(askPassword && password.isEmpty) && !working }
    /// The list title: the item's name, or what stands before the first colon of the text ("Guest Wi-Fi: ..."). Text
    /// without a label gets a neutral title, so a bare secret is never kept as a title.
    private var title: String {
        if let p = picked { return p.item }
        let first = payload.split(separator: "\n").first.map(String.init) ?? ""
        if let c = first.firstIndex(of: ":") {
            let head = first[..<c].trimmingCharacters(in: .whitespaces)
            if !head.isEmpty && head.count <= 40 { return head }
        }
        return String(localized: "Text")
    }

    var body: some View {
        ScrollView {
            if let ready { SendReadyBody(ready: ready) } else { form }
        }
        .scrollDismissesKeyboard(.immediately)
        .bbColumn()
        .background(t.bg.ignoresSafeArea())
        .navigationTitle(ready == nil ? Text("New Send link") : Text("Send link")).navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden()
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                if ready == nil { Button("Cancel") { dismiss() }.disabled(working).accessibilityIdentifier("send-cancel") }
                else { Button("Done") { dismiss() }.accessibilityIdentifier("send-done") }
            }
        }
        .bbSheet(isPresented: $picking) { SendFieldPicker { picked = $0; error = nil }.bbSheet(t).bbSheetSize() }
        .accessibilityIdentifier(ready == nil ? "send-new-screen" : "send-ready-screen")
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Text to send").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                    Spacer()
                    Button { picking = true } label: {
                        Text("From an item").font(.footnote.weight(.medium)).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                    }
                    .tint(t.accentDeep).padding(.vertical, -13)
                    .accessibilityIdentifier("send-from-item")
                }
                Group {
                    if let p = picked {
                        HStack(spacing: 10) {
                            Image(systemName: "lock").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                            Text("\(p.item) · \(p.field)").font(.body).foregroundStyle(t.text)
                                .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("send-picked")
                            Button { picked = nil } label: {
                                Image(systemName: "xmark.circle.fill").foregroundStyle(t.textTertiary).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                            }
                            .buttonStyle(.plain).hoverEffect(.highlight)
                                .accessibilityLabel("Remove the item").accessibilityIdentifier("send-picked-clear")
                        }
                    } else {
                        TextField("", text: $text, axis: .vertical).lineLimit(2...8).font(.body)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .focused($typing).foregroundStyle(t.text)
                            .accessibilityLabel("Text to send").accessibilityIdentifier("send-text")
                            .padding(.vertical, 10)
                    }
                }
                .padding(.horizontal, 14).frame(minHeight: 46)
                .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }
            choice("Expires after") {
                Picker("Expires after", selection: $expiry) {
                    Text("1 hour").tag(SendExpiry.hour); Text("1 day").tag(SendExpiry.day); Text("7 days").tag(SendExpiry.week)
                }.accessibilityIdentifier("send-expiry")
            }
            choice("Opens at most") {
                Picker("Opens at most", selection: $opens) {
                    Text("1 time").tag(1); Text("5 times").tag(5); Text("20 times").tag(20)
                }.accessibilityIdentifier("send-opens")
            }
            VStack(spacing: 0) {
                Toggle(isOn: $askPassword) {
                    HStack(spacing: 14) {
                        Image(systemName: "lock").foregroundStyle(t.text).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Ask for a password").font(.body).foregroundStyle(t.text)
                            Text("The recipient needs it as well as the link.").font(.subheadline).foregroundStyle(t.textSecondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                .accessibilityIdentifier("send-password-toggle")
                .padding(.horizontal, 16).padding(.vertical, 10)
                if askPassword {
                    Divider().overlay(t.separator).padding(.leading, 16)
                    SecureField("Password", text: $password).textContentType(.newPassword).font(.body)
                        .accessibilityIdentifier("send-password")
                        .padding(.horizontal, 16).frame(minHeight: 46)
                }
            }
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "shield").font(.subheadline).foregroundStyle(t.accentDeep).padding(.top, 1).accessibilityHidden(true)
                Text("The key is in the part of the link after #. It never reaches Beebeeb, so Beebeeb can't read what you send.")
                    .font(.footnote).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 16).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
            .background(t.accentTint, in: RoundedRectangle(cornerRadius: Radius.xl))
            .accessibilityElement(children: .combine).accessibilityIdentifier("send-key-note")
            ErrorLine(text: error)
            PrimaryButton(title: "Create link", busy: working, id: "send-create") { Task { await create() } }
                .modifier(SaveKey(name: "Create link") { Task { await create() } })
                .disabled(!canCreate)
        }
        .padding(.horizontal, 16).padding(.top, Space.md).padding(.bottom, Space.xl)
        .contentShape(Rectangle()).onTapGesture { typing = false }
    }

    /// A label with a segmented choice beside it; under it at the accessibility sizes.
    private func choice<P: View>(_ label: LocalizedStringKey, @ViewBuilder picker: () -> P) -> some View {
        let p = picker().pickerStyle(.segmented).labelsHidden()
        return Group {
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 6) { Text(label).font(.body).foregroundStyle(t.text); p }
            } else {
                HStack { Text(label).font(.body).foregroundStyle(t.text); Spacer(minLength: 12); p.fixedSize() }
            }
        }.padding(.horizontal, 4)
    }

    private func create() async {
        guard !working else { return }
        working = true; error = nil
        let r = await model.create(app: app, title: title, text: payload, expiry: expiry, opens: opens, password: askPassword ? password : nil)
        working = false
        switch r {
        case .success(let made): password = ""; text = ""; picked = nil; ready = made
        case .failure(let f): error = f.message
        }
    }
}

private struct SendReadyBody: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var ring: CGFloat = 36
    let ready: SendReady
    @State private var copied = false

    /// "pass.beebeeb.io/s/<id>#<key>" without the scheme, cut in the middle of the key by the text view.
    private var shown: String { ready.url.replacingOccurrences(of: "https://", with: "") }

    private var created: Text {
        switch (ready.opens, ready.expiry) {
        case (1, .hour): return Text("Link created. It works once, for an hour.")
        case (1, .day): return Text("Link created. It works once, for a day.")
        case (1, .week): return Text("Link created. It works once, for 7 days.")
        case (_, .hour): return Text("Link created. It works \(ready.opens) times, for an hour.")
        case (_, .day): return Text("Link created. It works \(ready.opens) times, for a day.")
        case (_, .week): return Text("Link created. It works \(ready.opens) times, for 7 days.")
        }
    }
    private var expires: Text {
        switch ready.expiry {
        case .hour: return Text("Expires in 1 hour")
        case .day: return Text("Expires in 24 hours")
        case .week: return Text("Expires in 7 days")
        }
    }
    private var badge: Text {
        switch ready.expiry {
        case .hour: return Text("1h")
        case .day: return Text("24h")
        case .week: return Text("7d")
        }
    }
    private var views: Text {
        ready.opens == 1 ? Text("1 view left. It disappears after it is opened.")
            : Text("\(ready.opens) views left. It disappears after the last one.")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            HStack(spacing: 10) {
                Image(systemName: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(t.green).accessibilityHidden(true)
                created.font(.subheadline.weight(.semibold)).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 16).padding(.vertical, 10).frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            .accessibilityElement(children: .combine).accessibilityIdentifier("send-created")

            VStack(alignment: .leading, spacing: 6) {
                Text("Send link").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                HStack(spacing: 6) {
                    Text(shown).font(.bbMono).foregroundStyle(t.text).lineLimit(1).truncationMode(.tail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityLabel("Send link").accessibilityIdentifier("send-url")
                    Button { copy() } label: {
                        Image(systemName: "doc.on.doc").foregroundStyle(t.textSecondary).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).hoverEffect(.highlight)
                        .accessibilityLabel("Copy link").accessibilityIdentifier("send-copy-icon")
                }
                .padding(.leading, 14).padding(.trailing, 4).frame(minHeight: 46)
                .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }

            HStack(spacing: 12) {
                badge.font(.caption2.weight(.semibold)).foregroundStyle(t.text).fixedSize().padding(6)
                    .frame(minWidth: ring, minHeight: ring).overlay(Circle().stroke(t.text, lineWidth: 3))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    expires.font(.headline).foregroundStyle(t.text)
                    views.font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, 4).accessibilityElement(children: .combine).accessibilityIdentifier("send-expires")

            PrimaryButton(title: copied ? String(localized: "Copied") : String(localized: "Copy link"),
                          systemImage: copied ? "checkmark" : "doc.on.doc", id: "send-copy") { copy() }
            if let u = URL(string: ready.url) {
                ShareLink(item: u) {
                    Label("Share link", systemImage: "square.and.arrow.up").font(.headline).frame(maxWidth: .infinity)
                }
                .buttonStyle(.glass).controlSize(.large).accessibilityIdentifier("send-share")
            }
        }
        .padding(.horizontal, 16).padding(.top, Space.md).padding(.bottom, Space.xl)
    }

    /// The link is meant to be pasted somewhere else, so it is not local-only; it leaves the clipboard after 10 minutes.
    private func copy() {
        UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: ready.url]],
                                      options: [.expirationDate: Date().addingTimeInterval(600)])
        copied = true
        Task { try? await Task.sleep(for: .seconds(2)); copied = false }
    }
}

/// Picks one field of one item, from every vault. Values stay hidden; only the field names are listed.
private struct SendFieldPicker: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var index = VaultIndex.shared
    @State private var query = ""
    let pick: (SendField) -> Void

    private var rows: [VaultItem] {
        // Never the Beebeeb Pass entry: the crate refuses to send it, but a picked field travels in a note it cannot recognise.
        let live = (index.all.isEmpty ? app.items : index.all)
            .filter { $0.item.type != "account" && $0.item.trashed == nil && !Self.fields(of: $0.item).isEmpty }
            .sorted { $0.item.title.localizedCaseInsensitiveCompare($1.item.title) == .orderedAscending }
        let q = query.trimmingCharacters(in: .whitespaces)
        return q.isEmpty ? live : live.filter { $0.item.title.localizedCaseInsensitiveContains(q) }
    }
    /// (name, value) of everything that can be sent: the non-empty fields, those of its sections too, then the notes.
    private static func fields(of item: PassItem) -> [(name: String, value: String)] {
        var out = item.allFields.filter { !$0.value.isEmpty }.map { (name: $0.name, value: $0.value) }
        if !item.notes.isEmpty { out.append((name: String(localized: "notes"), value: item.notes)) }
        return out
    }
    /// The item's title, with its vault when there is more than one.
    private func header(_ r: VaultItem) -> String {
        guard app.vaults.count > 1, let v = app.vaults.first(where: { $0.id == r.vaultId }) else { return r.item.title }
        return "\(r.item.title) · \(v.name)"
    }

    var body: some View {
        let rows = self.rows
        NavigationStack {
            List {
                if rows.isEmpty {
                    Text("No items with something to send.").foregroundStyle(t.textSecondary).accessibilityIdentifier("send-pick-empty")
                }
                ForEach(rows) { r in
                    Section {
                        ForEach(Array(Self.fields(of: r.item).enumerated()), id: \.offset) { _, f in
                            Button {
                                pick(SendField(item: r.item.title, field: f.name, value: f.value)); dismiss()
                            } label: {
                                HStack { Text(f.name).foregroundStyle(t.text); Spacer(); Text("Hidden").foregroundStyle(t.textSecondary) }
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("send-pick-\(r.item.title)-\(f.name)")
                        }
                    } header: { Text(verbatim: header(r)) }
                }
            }
            .bbList(t)
            .searchable(text: $query, prompt: Text("Search items"))
            .navigationTitle("Choose a field").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction).accessibilityIdentifier("send-pick-cancel") } }
        }
    }
}
