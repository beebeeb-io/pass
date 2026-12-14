import SwiftUI
import UIKit
import os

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
    /// True while the field fills one of the current type's own rows (`slot`); false: a custom field.
    var standard: Bool
    /// The template key (the template name, lowercased) this field fills in the current type; nil for a custom field.
    var slot: String? = nil
    /// Added empty by a type's template, not stored: dropped again while it was never filled.
    var fromTemplate = false
    var hidden: Bool { kind == "hidden" || kind == "pin" || kind == "otp" }
}

/// What the editor holds. `raw` is the stored item as JSON, so tags, sections, passkeys and attachments the
/// editor does not show survive a save.
struct Draft {
    var type: String
    var title = ""
    var fields: [DraftField] = []
    /// Every website, in order; a row being typed may be empty (stored: trimmed, empties dropped).
    var urls: [String] = [""]
    var totp = ""
    var notes = ""
    var raw: [String: Any] = [:]
    var revision: UInt64 = 0
    var itemId = newId()
    var isNew = true
    /// The vault the item is saved into (the row's own vault); nil: the selected vault.
    var vaultId: String? = nil
    /// The type the item has in storage (a new item: the type it was started as).
    var storedType = ""
    /// The stored item holds passkeys: its type stays.
    var hasPasskeys = false
    /// False while `raw` and `revision` are still being read (the editor opened from the row on screen).
    var loaded = true
}

/// Why the type picker of an edit is shown but cannot be changed.
enum TypeLock: Equatable {
    case account     // the Beebeeb account entry
    case passkeys    // an item that holds passkeys stays a login
    case otherType   // a type outside NewKind
}

/// The editor's rules on the raw draft, pure so the unit tests run them (epic Interfaces "Editor order", "Type change").
enum EditorDraft {
    /// A stored item (the crate's JSON) as the editor shows it.
    static func make(raw: [String: Any], itemId: String, revision: UInt64, vaultId: String?) -> Draft {
        var d = Draft(type: PassItem.appType(raw: raw))
        d.raw = raw; d.isNew = false; d.itemId = itemId; d.revision = revision; d.vaultId = vaultId
        d.storedType = d.type
        d.title = raw["title"] as? String ?? ""
        d.urls = (raw["urls"] as? [String]) ?? []
        d.totp = raw["totp"] as? String ?? ""
        d.notes = raw["notes"] as? String ?? ""
        d.hasPasskeys = !((raw["passkeys"] as? [Any]) ?? []).isEmpty
        d.fields = (raw["fields"] as? [[String: Any]] ?? []).map {
            DraftField(id: $0["id"] as? String ?? newId(), name: $0["name"] as? String ?? "", kind: $0["kind"] as? String ?? "text",
                       value: $0["value"] as? String ?? "", standard: false)
        }
        layout(&d)
        return d
    }

    /// The item already on screen, so the editor shows at once. `raw` and `revision` are read after it shows
    /// (`loaded` false); a save waits for them.
    static func make(item it: PassItem, itemId: String, vaultId: String) -> Draft {
        var d = Draft(type: it.type)
        d.isNew = false; d.itemId = itemId; d.vaultId = vaultId; d.storedType = it.type; d.loaded = false
        d.title = it.title
        d.urls = it.urls
        d.totp = it.totp ?? ""
        d.notes = it.notes
        d.hasPasskeys = !it.passkeys.isEmpty
        d.fields = it.fields.map { DraftField(id: $0.id, name: $0.name, kind: $0.kind, value: $0.value, standard: false) }
        layout(&d)
        return d
    }

    /// nil when the type may change.
    static func lock(_ d: Draft) -> TypeLock? {
        if d.isNew { return nil }
        if d.storedType == "account" { return .account }
        if d.hasPasskeys { return .passkeys }
        if NewKind(rawValue: d.storedType) == nil { return .otherType }
        return nil
    }

    /// Interfaces "Type change": sets the type and keeps every stored field (id, name, kind, value). The new template
    /// reuses a field of the same name (case-insensitive; a login's user and password through CredentialFields); the
    /// fields it does not use show under Custom fields. Template fields that were never filled go. urls, totp, notes and
    /// every other key of `raw` are not touched, so switching back before Save restores the screen.
    static func switchType(_ d: Draft, to k: NewKind) -> Draft {
        guard d.type != k.rawValue else { return d }
        var n = d
        n.type = k.rawValue
        layout(&n)
        return n
    }

    /// Assigns the current type's rows (`slot`) to the fields, adding an empty one where none fits.
    static func layout(_ d: inout Draft) {
        d.fields.removeAll { $0.fromTemplate && $0.value.isEmpty }
        for i in d.fields.indices { d.fields[i].slot = nil; d.fields[i].standard = false }
        guard let k = NewKind(rawValue: d.type) else { return }
        // A stored card's hidden Number never becomes a login password: the "first hidden field" fallback is for logins.
        let passwordRule = d.storedType.isEmpty ? d.type : d.storedType
        for (name, kind) in k.template {
            let key = name.lowercased()
            let free = d.fields.indices.filter { d.fields[$0].slot == nil }
            let names = free.map { d.fields[$0].name }, kinds = free.map { d.fields[$0].kind }
            let hit: Int?
            if k == .login && key == "username" {
                hit = CredentialFields.userIndex(names: names, kinds: kinds).map { free[$0] }
            } else if k == .login && key == "password" {
                hit = CredentialFields.passwordIndex(names: names, kinds: kinds, type: passwordRule).map { free[$0] }
            } else {
                hit = free.first { d.fields[$0].name.trimmingCharacters(in: .whitespaces).caseInsensitiveCompare(name) == .orderedSame }
            }
            if let i = hit {
                d.fields[i].slot = key; d.fields[i].standard = true
            } else {
                d.fields.append(DraftField(name: name, kind: kind, value: "", standard: true, slot: key, fromTemplate: true))
            }
        }
    }

    /// The fields a save writes: an edit leaves out the template rows that were added empty and never filled.
    /// The websites a save writes: trimmed, empty rows dropped, order kept.
    static func storedUrls(_ d: Draft) -> [String] {
        d.urls.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }

    static func kept(_ d: Draft) -> [DraftField] {
        d.isNew ? d.fields : d.fields.filter { !($0.fromTemplate && $0.value.isEmpty) }
    }

    /// What a save would change, to tell an edit from no edit.
    static func content(_ d: Draft) -> [String] {
        [d.type, d.title, storedUrls(d).joined(separator: "\u{1F}"), d.totp, d.notes] + kept(d).map { [$0.id, $0.name, $0.kind, $0.value].joined(separator: "\u{1F}") }
    }

    /// `mine` (typed on `base`'s copy) carried onto `fresh` (the stored copy now): what the user changed is kept, everything
    /// else is the stored copy's, and the raw JSON and revision are the stored copy's.
    /// The stored copy arrived after the editor opened (91). Same content as what opened: both take its raw JSON and
    /// revision. Nothing edited yet: both become the stored copy. Edited meanwhile and the stored copy differs (changed
    /// elsewhere): the edit is rebased onto it, so `loaded` turns true and the next Save is a real attempt (it used to stay
    /// false, and every Save answered "Couldn't read this item" for good).
    static func adopt(stored fresh: Draft, draft: Draft, original: Draft) -> (draft: Draft, original: Draft) {
        var d = draft, o = original
        if content(fresh) == content(original) {
            d.raw = fresh.raw; d.revision = fresh.revision; d.hasPasskeys = fresh.hasPasskeys; d.loaded = true
            o.raw = fresh.raw; o.revision = fresh.revision; o.hasPasskeys = fresh.hasPasskeys; o.loaded = true
        } else if content(draft) == content(original) {
            d = fresh; o = fresh
        } else {
            var r = rebased(draft, onto: fresh, from: original)
            r.loaded = true
            d = r; o = fresh
        }
        return (d, o)
    }

    static func rebased(_ mine: Draft, onto fresh: Draft, from base: Draft) -> Draft {
        var r = fresh
        if mine.type != base.type { r.type = mine.type }
        if mine.title != base.title { r.title = mine.title }
        if mine.notes != base.notes { r.notes = mine.notes }
        if mine.totp != base.totp { r.totp = mine.totp }
        if mine.urls != base.urls { r.urls = mine.urls }
        if mine.fields != base.fields { r.fields = mine.fields }
        return r
    }

    /// The JSON a save seals: `raw` with the editor's keys written over it; every other key stays as stored.
    static func stored(_ d: Draft, now: Int64) -> [String: Any] {
        var raw = d.raw
        raw["v"] = raw["v"] ?? 2
        // The key entry goes back in its wire form (crate model.rs: "login" plus the bb_account marker).
        if d.type == "account" { raw["type"] = "login"; raw["bb_account"] = true } else { raw["type"] = d.type }
        raw["title"] = d.title.trimmingCharacters(in: .whitespaces)
        raw["fields"] = kept(d).map { ["id": $0.id, "name": $0.name.trimmingCharacters(in: .whitespaces), "kind": $0.kind, "value": $0.value] }
        raw["urls"] = storedUrls(d)
        let secret = d.totp.trimmingCharacters(in: .whitespaces)
        if secret.isEmpty { raw.removeValue(forKey: "totp") } else { raw["totp"] = secret }
        raw["notes"] = d.notes
        for k in ["tags", "passkeys", "attachments", "sections"] { raw[k] = raw[k] ?? [Any]() }
        raw["favorite"] = raw["favorite"] ?? false
        raw["pinned"] = raw["pinned"] ?? false
        raw["created"] = raw["created"] ?? now
        raw["updated"] = now
        return raw
    }
}

extension AppModel {
    /// One stored item as the crate's JSON with its revision (what a save needs to keep every key and not overwrite blindly).
    struct StoredCopy: @unchecked Sendable {
        let raw: [String: Any]
        let revision: UInt64
    }

    /// Reads the stored item and its revision. Blocking: call it off the main actor. The item cache keeps no revision
    /// per item, so this is the vault's pull; the editor runs it after it is on screen, never on the tap.
    nonisolated static func storedCopy(session s: PassSession, vaultId: String, itemId: String) throws -> StoredCopy? {
        let json = try s.pullItems(vaultId: vaultId, since: 0)
        guard let top = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let entries = top["items"] as? [[String: Any]],
              let e = entries.first(where: { ($0["id"] as? String) == itemId }),
              (e["deleted"] as? Bool) != true,
              let raw = e["item"] as? [String: Any] else { return nil }
        return StoredCopy(raw: raw, revision: (e["revision"] as? NSNumber)?.uint64Value ?? 0)
    }

    /// The stored item with its revision (favorite, passkey delete, item delete).
    func draft(for row: VaultItem) async -> Draft? {
        let s = session, vault = row.vaultId, id = row.id
        guard let got = await runDetached({ try Self.storedCopy(session: s, vaultId: vault, itemId: id) }), let c = got else { return nil }
        return EditorDraft.make(raw: c.raw, itemId: id, revision: c.revision, vaultId: vault)
    }

    static func newDraft(_ k: NewKind) -> Draft {
        var d = Draft(type: k.rawValue)
        d.storedType = k.rawValue
        EditorDraft.layout(&d)
        return d
    }

    /// Seals and saves through the session into the draft's vault, then reloads the list. True on success.
    func save(_ d: Draft) async -> Bool {
        // A failed save always says why (91): these two used to return false with no message.
        guard let vault = d.vaultId ?? selected?.id else {
            error = String(localized: "Couldn't save: no vault is open. Your edit is kept here; open a vault and try again.")
            return false
        }
        Signpost.begin("edit-save")
        defer { Signpost.end("edit-save") }
        // The app may go to the background or lock while the write is on the wire: iOS gives it time to finish.
        let bg = BackgroundWork.begin("pass-save")
        defer { BackgroundWork.end(bg) }
        let raw = EditorDraft.stored(d, now: Int64(Date().timeIntervalSince1970 * 1000))
        guard let data = try? JSONSerialization.data(withJSONObject: raw), let json = String(data: data, encoding: .utf8) else {
            error = String(localized: "Couldn't save this item. Your edit is kept here; try again.")
            return false
        }
        let s = session, id = d.itemId, rev = d.revision
        // The base the user started from (the stored copy the editor opened) is the merge base: a stale revision pulls and
        // merges field by field (other fields on another device: both kept, no prompt); the same field on both sides is
        // `Conflict` and the draft stays in the editor. A plain `saveItem` refused every concurrent edit.
        let base = d.isNew ? nil : (try? JSONSerialization.data(withJSONObject: d.raw)).flatMap { String(data: $0, encoding: .utf8) }
        guard await runDetached({
            if let base { _ = try s.saveItemEdit(vaultId: vault, itemId: id, itemJson: json, baseJson: base, baseRevision: rev) }
            else { _ = try s.saveItemMerged(vaultId: vault, itemId: id, itemJson: json) }
        }) != nil else { return false }
        await loadItems()
        return true
    }

    /// Soft delete (core `trash_item`): the item goes to the trash on every device and an Undo toast shows for 8 s.
    /// The Beebeeb Pass entry is never trashed from here. True on success; a failure leaves the message in `error`.
    func trash(_ row: VaultItem) async -> Bool {
        guard row.item.type != "account" else { return false }
        let s = session, vault = row.vaultId, id = row.id
        guard let d = await draft(for: row) else { return false }
        let rev = d.revision
        guard let newRev = await runDetached({ try s.trashItem(vaultId: vault, itemId: id, baseRevision: rev) }) else { return false }
        await loadItems()
        UndoToast.shared.show(.init(vaultId: vault, itemId: id, revision: newRev, title: row.item.title))
        return true
    }

    func undoTrash(_ p: UndoToast.Pending) async {
        UndoToast.shared.clear()
        let s = session
        guard await runDetached({ try s.restoreItem(vaultId: p.vaultId, itemId: p.itemId, baseRevision: p.revision) }) != nil else { return }
        await loadItems()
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

    func runDetached<T>(_ work: @escaping @Sendable () throws -> T) async -> T? {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { self.error = Self.message(error); return nil }
    }
}


/// A UIKit background task around a write: a save that started in the foreground finishes if the app is suspended
/// meanwhile (home, lock). Without it the detached write was frozen mid-request and the edit was lost.
@MainActor enum BackgroundWork {
    static func begin(_ name: String) -> UIBackgroundTaskIdentifier {
        var id = UIBackgroundTaskIdentifier.invalid
        id = UIApplication.shared.beginBackgroundTask(withName: name) {
            if id != .invalid { UIApplication.shared.endBackgroundTask(id); id = .invalid }
        }
        return id
    }
    static func end(_ id: UIBackgroundTaskIdentifier) { if id != .invalid { UIApplication.shared.endBackgroundTask(id) } }
}

/// Edit tap -> first frame of the editor (R1), in the app's own clock: an os_signpost interval "edit-open" (Instruments)
/// and Logger lines (subsystem io.beebeeb.pass, category editor-open) with ms since the tap. Release keeps the signpost
/// and the lines (no item data in them); DEBUG also shows the number to the proof driver and watches the main thread.
@MainActor enum EditorOpenClock {
    static let log = Logger(subsystem: "io.beebeeb.pass", category: "editor-open")
    static let poster = OSSignposter(subsystem: "io.beebeeb.pass", category: "editor-open")
    static var tappedAt: CFAbsoluteTime?
    private static var interval: OSSignpostIntervalState?
    private static var link: FrameLink?
    /// The last open's tap -> first frame, ms.
    static var lastMs: Int?

    static func tap() {
        tappedAt = CFAbsoluteTimeGetCurrent()
        interval = poster.beginInterval("edit-open")
        log.notice("edit-open tap")
        #if DEBUG
        MainStallWatch.start(seconds: 3)
        #endif
    }
    static func ms() -> Int? { tappedAt.map { Int((CFAbsoluteTimeGetCurrent() - $0) * 1000) } }
    static func mark(_ what: String) {
        guard let m = ms() else { return }
        log.notice("edit-open \(what, privacy: .public) +\(m) ms")
    }
    /// Called from the editor's onAppear: the next display-link callback is the first frame with the editor in it.
    static func awaitFirstFrame(_ done: @escaping (Int) -> Void) {
        guard tappedAt != nil else { return }
        mark("onAppear")
        link = FrameLink {
            guard let m = ms() else { return }
            tappedAt = nil; link = nil; lastMs = m
            if let i = interval { poster.endInterval("edit-open", i) }; interval = nil
            log.notice("edit-open first-frame +\(m) ms")
            done(m)
        }
    }

    private final class FrameLink: NSObject {
        private var dl: CADisplayLink?
        private let fire: () -> Void
        init(_ fire: @escaping () -> Void) {
            self.fire = fire
            super.init()
            dl = CADisplayLink(target: self, selector: #selector(tick))
            dl?.add(to: .main, forMode: .common)
        }
        @objc private func tick() { dl?.invalidate(); dl = nil; fire() }
    }
}

/// The first editor of an app run costs about twice a later one (Swift resolves the protocol conformances and type
/// metadata of the Form's whole view tree once, and UIKit builds its first list cells, text fields and segmented
/// control): ~430 ms against ~230 ms at 1000 items on the simulator. ItemView lays an invisible editor out once per
/// run, after it has settled, so the first Edit tap costs what every later one does.
@MainActor enum EditorWarmUp {
    static var done = false
}

#if DEBUG
/// DEBUG: logs every main-thread stall over 32 ms for a few seconds after the Edit tap (what the tap blocks on).
enum MainStallWatch {
    private static let stallLog = Logger(subsystem: "io.beebeeb.pass", category: "editor-open")
    private static let lock = NSLock()
    nonisolated(unsafe) private static var until: CFAbsoluteTime = 0
    nonisolated(unsafe) private static var running = false
    nonisolated(unsafe) private static var t0: CFAbsoluteTime = 0
    static func start(seconds: Double) {
        lock.lock(); t0 = CFAbsoluteTimeGetCurrent(); until = t0 + seconds; let go = !running; running = true; lock.unlock()
        guard go else { return }
        Thread.detachNewThread {
            while true {
                lock.lock(); let end = until; lock.unlock()
                if CFAbsoluteTimeGetCurrent() > end { lock.lock(); running = false; lock.unlock(); return }
                let sent = CFAbsoluteTimeGetCurrent()
                let sem = DispatchSemaphore(value: 0)
                DispatchQueue.main.async { sem.signal() }
                sem.wait()
                let waited = Int((CFAbsoluteTimeGetCurrent() - sent) * 1000)
                if waited > 32 {
                    lock.lock(); let at = (CFAbsoluteTimeGetCurrent() - t0) * 1000; lock.unlock()
                    stallLog.notice("edit-open main-stall \(waited) ms, ended +\(Int(at)) ms")
                }
                Thread.sleep(forTimeInterval: 0.008)
            }
        }
    }
}
#endif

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

/// The editor of a new item: the same Form; its type picker switches the draft and keeps what was typed.
private struct NewEditor: View {
    let initial: NewKind
    var body: some View {
        ItemEditor(draft: AppModel.newDraft(initial)).navigationBarBackButtonHidden(true)
    }
}

/// PI-07 / 07f / 07k / 07l / 07m: the editor for a new or an existing item, one system Form (inset grouped) in the
/// epic's "Editor order": type, title, the type's own fields, website, one-time code, notes, custom fields, vault.
/// An edit opens from the item on screen; the stored copy for the save is read after the form shows.
struct ItemEditor: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.closeEditor) private var closeEditor
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var draft: Draft
    /// The draft as it opened: Cancel asks first when anything differs from it.
    @State private var original: Draft
    @State private var reveal: Set<String> = []
    @State private var showGenerator = false
    @State private var scanning = false
    @State private var addingField = false
    @State private var showFields = false
    @State private var submitted = false
    @State private var saving = false
    @State private var confirmDiscard = false
    @State private var meter: (score: Int, bits: Int)?
    /// Reads the stored copy (raw JSON + revision) after the form is on screen.
    @State private var loader: Task<Void, Never>?
    /// The stored item changed since the copy on screen while this edit was already dirty: a save would overwrite it.
    /// DEBUG: ms from the Edit tap to the form's first frame (EditorOpenClock), read by the proof driver.
    @State private var openMs: Int?

    /// An invisible copy that only builds the form once (see `EditorWarmUp`): no load, no clock, no error reset.
    private let warmUp: Bool

    init(draft: Draft, warmUp: Bool = false) {
        self.warmUp = warmUp
        if !warmUp { EditorOpenClock.mark("editor-init") }
        _draft = State(initialValue: draft)
        _original = State(initialValue: draft)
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
    private var urlError: String? { submitted ? draft.urls.lazy.compactMap { Self.websiteError($0) }.first : nil }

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
    private var custom: [DraftField] { draft.fields.filter { $0.slot == nil } }
    private var slotKeys: [String] { (NewKind(rawValue: draft.type)?.template ?? []).map { $0.0.lowercased() } }
    private var password: String { draft.fields.first { $0.slot == "password" }?.value ?? "" }
    private var vaultName: String {
        let id = draft.vaultId ?? app.selected?.id
        return app.vaults.first { $0.id == id }?.name ?? app.selected?.name ?? String(localized: "Personal", comment: "Name of the default vault")
    }
    /// Anything typed (new item) or changed (edit).
    private var dirty: Bool {
        if draft.isNew {
            return !draft.title.trimmingCharacters(in: .whitespaces).isEmpty || !EditorDraft.storedUrls(draft).isEmpty || !draft.totp.isEmpty
                || !draft.notes.isEmpty || draft.fields.contains { !$0.value.isEmpty }
        }
        return EditorDraft.content(original) != EditorDraft.content(draft)
    }

    var body: some View {
        Form {
            typeSection
            let title = String(localized: "Title", comment: "Label of an item's title field")
            Section {
                TextField(String(localized: "For example, Northwind CRM"), text: $draft.title)
                    .accessibilityLabel(title).accessibilityIdentifier("edit-title")
            } header: { Text(title) } footer: { errorFooter(titleError) }
            ForEach(slotKeys, id: \.self) { key in
                if let f = draft.fields.first(where: { $0.slot == key }) { slotSection(f, key: key) }
            }
            if isLogin {
                websiteSection
                codeSection
            }
            let notes = isNote ? String(localized: "Note", comment: "Label of a secure note's text") : String(localized: "Notes")
            Section {
                TextField(isNote ? String(localized: "Write something private") : String(localized: "Optional", comment: "Placeholder of a field that may stay empty"),
                          text: $draft.notes, axis: .vertical)
                    .lineLimit(isNote ? 8...30 : 2...8)
                    .accessibilityLabel(notes).accessibilityIdentifier("edit-notes")
            } header: { Text(notes) }
            customSection
            Section {
                LabeledContent {
                    Text(vaultName).accessibilityIdentifier("edit-vault")
                } label: {
                    Label("Vault", systemImage: "lock")
                }
            } footer: {
                Text("Encrypted on this iPhone before it syncs.").frame(maxWidth: .infinity).accessibilityIdentifier("edit-encrypted")
            }
        }
        .formStyle(.grouped)
        // A failed save's message is pinned above the form, so it is visible without scrolling.
        .safeAreaInset(edge: .top, spacing: 0) {
            if let e = app.error { ErrorLine(text: e).padding(.horizontal, Space.lg).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading).background(t.bg) }
        }
        #if DEBUG
        .overlay(alignment: .topLeading) {   // always in the hierarchy (a Form row off screen is not), for the proof driver
            if let ms = openMs { Text(verbatim: "\(ms)").font(.caption2).foregroundStyle(.clear).allowsHitTesting(false)
                .accessibilityIdentifier("edit-open-ms").accessibilityLabel(Text(verbatim: "\(ms)")) }
        }
        #endif
        .listSectionSpacing(.compact)
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(editorTitle)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { if dirty { confirmDiscard = true } else { close() } }.foregroundStyle(t.text).accessibilityIdentifier("cancel")
            }
            ToolbarItem(placement: .confirmationAction) {
                Button { Task { await save() } } label: {
                    if saving { ProgressView() } else { Text("Save").foregroundStyle(t.accentTextOn) }
                }
                .buttonStyle(.glassProminent).tint(t.accent)   // the frames' amber Save with dark ink
                .disabled(saving).accessibilityLabel("Save").accessibilityIdentifier("save")
            }
        }
        .interactiveDismissDisabled(dirty)   // a dirty sheet is never swiped away: Cancel asks first
        .confirmationDialog("Discard your changes?", isPresented: $confirmDiscard, titleVisibility: .visible) {
            Button("Discard changes", role: .destructive) { close() }.accessibilityIdentifier("discard-changes")
            Button("Keep editing", role: .cancel) {}.accessibilityIdentifier("keep-editing")
        }
        .navigationDestination(isPresented: $showFields) { CustomFieldsView(fields: $draft.fields) }
        .sheet(isPresented: $showGenerator) {
            GeneratorSheet { pw in
                if let i = draft.fields.firstIndex(where: { $0.slot == "password" }) {
                    draft.fields[i].value = pw; reveal.insert(draft.fields[i].id)
                }
            }.presentationDetents([.fraction(0.75), .large])
        }
        .sheet(isPresented: $scanning) { ScanView { draft.totp = $0 } }
        .sheet(isPresented: $addingField) { AddFieldSheet { draft.fields.append($0); addingField = false } }
        .onAppear {
            if warmUp { return }
            // Only when set: any write to an @Published re-renders every view that observes AppModel (the 1000-row
            // lists behind the sheet too), in the middle of the sheet's presentation.
            if app.error != nil { app.error = nil }
            EditorOpenClock.awaitFirstFrame { openMs = $0 }   // R1: the app's own tap -> first frame (log; DEBUG: the driver)
            startLoad()
        }
        .onDisappear { loader?.cancel() }
        .task(id: password) { await refreshMeter() }
        .remaskOnBackground { reveal = [] }
    }

    private func close() { if let c = closeEditor { c() } else { dismiss() } }

    @ViewBuilder private func errorFooter(_ text: String?) -> some View {
        if let text { Text(text).foregroundStyle(t.redText).accessibilityIdentifier("validation") }
    }

    // MARK: type

    private func shortLabel(_ type: String) -> String {
        type == "note" ? String(localized: "Note", comment: "Short name of the secure note type, in the editor's type switch") : PassItem.label(for: type)
    }
    private var typeOptions: [String] {
        NewKind.allCases.map(\.rawValue) + (NewKind(rawValue: draft.type) == nil ? [draft.type] : [])
    }
    private var typeBinding: Binding<String> {
        Binding(get: { draft.type }, set: { v in if let k = NewKind(rawValue: v) { draft = EditorDraft.switchType(draft, to: k) } })
    }
    private func lockText(_ l: TypeLock) -> String {
        switch l {
        case .account: return String(localized: "The Beebeeb account entry keeps its type.")
        case .passkeys: return String(localized: "An item with a passkey stays a login.")
        case .otherType: return String(localized: "This item's type can't be changed on iPhone.")
        }
    }

    /// 1. Type: a system Picker (segments; a menu row at the accessibility text sizes).
    @ViewBuilder private var typeSection: some View {
        let lock = EditorDraft.lock(draft)
        Section {
            Group {
                if typeSize.isAccessibilitySize {
                    Picker("Type", selection: typeBinding) {
                        ForEach(typeOptions, id: \.self) { Text(PassItem.label(for: $0)).tag($0) }
                    }.pickerStyle(.menu)
                } else {
                    Picker("Type", selection: typeBinding) {
                        ForEach(typeOptions, id: \.self) { Text(shortLabel($0)).tag($0) }
                    }.pickerStyle(.segmented).labelsHidden()
                }
            }
            .disabled(lock != nil)
            .accessibilityIdentifier("edit-type")
        } footer: {
            if let lock { Text(lockText(lock)).accessibilityIdentifier("type-locked") }
            else if !draft.isNew && draft.type != draft.storedType {
                Text("Fields this type doesn't use stay under Custom fields, so nothing is lost.").accessibilityIdentifier("type-moved")
            }
        }
    }

    // MARK: the type's own fields

    /// A template field's key (its template name, lowercased), as the editor labels it. Any other name is shown as stored.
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
    private static func keyboard(_ kind: String) -> UIKeyboardType {
        switch kind {
        case "email": return .emailAddress
        case "phone": return .phonePad
        case "pin", "month": return .numberPad
        case "url": return .URL
        default: return .default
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

    /// One row of the type's own fields under its label. The row binds to the stored field (any stored name, `Email`
    /// for a login's user too) and a save keeps that name. The login password's strength line is its footer.
    private func slotSection(_ f: DraftField, key: String) -> some View {
        Section {
            AdaptiveStack(spacing: 10) {
                HStack(spacing: 10) {
                    if let icon = Self.icon(key, f.kind) { Image(systemName: icon).foregroundStyle(t.textTertiary).accessibilityHidden(true) }
                    valueField(f, id: "edit-\(key)", label: Self.title(key, f.name),
                               placeholder: Self.hint(key) ?? (f.hidden || f.kind == "month" ? "" : Self.title(key, f.name)))
                }
                HStack(spacing: 12) {
                    if f.hidden && (key == "password" || key == "number") && !f.value.isEmpty {
                        let shown = reveal.contains(f.id)
                        IconButton(systemName: shown ? "eye.slash" : "eye",
                                   label: key == "password" ? (shown ? Text("Hide password") : Text("Show password")) : (shown ? Text("Hide card number") : Text("Show card number")),
                                   id: "edit-reveal-\(key)") { toggleReveal(f.id) }
                            .foregroundStyle(t.textSecondary)
                    }
                    if isLogin && key == "password" {
                        Button { showGenerator = true } label: {
                            Label("Generate", systemImage: "arrow.triangle.2.circlepath").font(.footnote.weight(.medium))
                        }
                        .buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.small).tint(t.textSecondary).foregroundStyle(t.text)
                        .accessibilityIdentifier("generate")
                    }
                }
            }
        } header: {
            Text(Self.title(key, f.name))
        } footer: {
            if key == "password" && isLogin, !password.isEmpty, let m = meter { strengthLine(m) }
        }
    }

    /// The value of a field: masked (dots over a plain field, never a secure field, so iOS offers no "Save Password?",
    /// native-ui wave 7 decision 4) until its eye is on, else a system text field.
    @ViewBuilder private func valueField(_ f: DraftField, id: String, label: String, placeholder: String) -> some View {
        let masked = f.hidden && !reveal.contains(f.id)
        let mono = f.hidden || f.kind == "month"
        let kb = Self.keyboard(f.kind)
        if masked {
            MaskedField(id: id, label: label, placeholder: placeholder, text: fieldBinding(f.id), mono: mono,
                        keyboard: kb == .default ? .asciiCapable : kb, tint: t.accent, dots: t.text)
        } else {
            let prose = (f.kind == "text" && f.slot == nil) || f.kind == "multiline"
            TextField(placeholder, text: fieldBinding(f.id), axis: f.kind == "multiline" ? .vertical : .horizontal)
                .font(mono ? .bbMono : .body)
                .textInputAutocapitalization(prose ? .sentences : .never)
                .autocorrectionDisabled(!prose)
                .textContentType(nil)
                .keyboardType(kb)
                .accessibilityLabel(label)
                .accessibilityIdentifier(id)
        }
    }

    private func toggleReveal(_ id: String) { if reveal.contains(id) { reveal.remove(id) } else { reveal.insert(id) } }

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
            }.accessibilityHidden(true)
            Text("\(names[m.score]) · \(m.bits) bits", comment: "Password strength, then its entropy in bits").font(.footnote).foregroundStyle(t.textSecondary)
                .fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: true)
                .accessibilityIdentifier("edit-strength")
        }
    }

    /// zxcvbn off the main thread; while typing it runs 250 ms after the last key.
    private func refreshMeter() async {
        let pw = password
        guard !pw.isEmpty else { meter = nil; return }
        if meter != nil {
            try? await Task.sleep(nanoseconds: 250_000_000)
            if Task.isCancelled { return }
        }
        let m = await Task.detached(priority: .utility) { Self.measure(pw) }.value
        if !Task.isCancelled { meter = m }
    }

    nonisolated private static func measure(_ pw: String) -> (score: Int, bits: Int)? {
        guard let json = try? strength(password: pw),
              let o = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return nil }
        return (min(4, max(0, (o["score"] as? NSNumber)?.intValue ?? 0)), Int(((o["bits"] as? NSNumber)?.doubleValue ?? 0).rounded()))
    }

    // MARK: website, one-time code

    private var websiteSection: some View {
        let website = String(localized: "Website")
        return Section {
            ForEach(Array(draft.urls.indices), id: \.self) { i in
                HStack(spacing: 10) {
                    Image(systemName: "globe").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                    TextField(text: Binding(get: { i < draft.urls.count ? draft.urls[i] : "" },
                                            set: { if i < draft.urls.count { draft.urls[i] = $0 } }),
                              prompt: Text(verbatim: "https://")) { Text(website) }
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled().textContentType(nil)
                        .accessibilityLabel(website).accessibilityIdentifier(i == 0 ? "edit-url" : "edit-url-\(i)")
                    if draft.urls.count > 1 || !draft.urls[i].isEmpty {
                        Button { if i < draft.urls.count { draft.urls.remove(at: i) } } label: {
                            Image(systemName: "minus.circle.fill").foregroundStyle(t.redText)
                        }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(String(localized: "Remove website")).accessibilityIdentifier("remove-url-\(i)")
                    }
                }
            }
            .onDelete { draft.urls.remove(atOffsets: $0) }
            Button { draft.urls.append("") } label: { Label(String(localized: "Add website"), systemImage: "plus.circle.fill") }
                .accessibilityIdentifier("add-url")
        } header: { Text(website) } footer: {
            if let e = urlError { Text(e).foregroundStyle(t.redText).accessibilityIdentifier("validation") }
            else if EditorDraft.storedUrls(draft).isEmpty { Text("Without a website, AutoFill will not suggest this login.").accessibilityIdentifier("footer-Website") }
        }
    }

    private var codeSection: some View {
        let code = String(localized: "One-time code")
        return Section {
            AdaptiveStack(spacing: 10) {
                HStack(spacing: 10) {
                    Image(systemName: "qrcode.viewfinder").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                    TextField(String(localized: "Paste a setup key, or scan a QR code"), text: $draft.totp)
                        .font(draft.totp.isEmpty ? .body : .bbMono)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().textContentType(nil)
                        .accessibilityLabel(code).accessibilityIdentifier("edit-totp")
                }
                Button { scanning = true } label: {
                    Label("Scan", systemImage: "qrcode.viewfinder").font(.footnote.weight(.medium))
                }
                .buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.small).tint(t.textSecondary).foregroundStyle(t.text)
                .accessibilityIdentifier("scan")
            }
        } header: { Text(code) } footer: { errorFooter(totpError) }
    }

    // MARK: custom fields

    /// 7. Custom fields: one system row each (swipe to delete), Add field, and Edit fields for rename and reorder.
    private var customSection: some View {
        Section {
            ForEach(custom) { f in customRow(f) }
                .onDelete { offsets in
                    let ids = Set(offsets.map { custom[$0].id })
                    draft.fields.removeAll { ids.contains($0.id) }
                }
            Button { addingField = true } label: { Label("Add field", systemImage: "plus") }
                .accessibilityIdentifier("add-field")
        } header: {
            HStack {
                Text("Custom fields")
                Spacer()
                if !custom.isEmpty {
                    Button("Edit fields") { showFields = true }.font(.footnote).textCase(nil).accessibilityIdentifier("edit-fields")
                }
            }
        } footer: {
            Text("Text, hidden, URL, email, phone, date, code", comment: "The kinds of custom field that can be added")
        }
    }

    private func customRow(_ f: DraftField) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(f.name).font(.footnote).foregroundStyle(t.textSecondary).accessibilityHidden(true)
            HStack(spacing: 10) {
                valueField(f, id: "edit-custom-\(f.name)", label: f.name, placeholder: String(localized: "Value", comment: "Label of a custom field's value"))
                if f.hidden && !f.value.isEmpty {
                    let shown = reveal.contains(f.id)
                    IconButton(systemName: shown ? "eye.slash" : "eye",
                               label: shown ? Text("Hide \(f.name)", comment: "VoiceOver: mask a field again; the field's name") : Text("Show \(f.name)", comment: "VoiceOver: reveal a hidden field; the field's name"),
                               id: "edit-reveal-custom-\(f.name)") { toggleReveal(f.id) }
                        .foregroundStyle(t.textSecondary)
                }
            }
        }
        // .contain: an id on a plain stack is given to every element inside it, which hid `edit-custom-<name>`.
        .accessibilityElement(children: .contain).accessibilityIdentifier("custom-row-\(f.name)")
    }

    // MARK: load and save

    /// Reads the stored copy off the main thread, once the form is on screen (no spinner, the tap does no I/O).
    private func startLoad() {
        guard !draft.loaded, loader == nil, let vault = draft.vaultId else { return }
        let s = app.session, id = draft.itemId
        loader = Task {
            // After the sheet has settled: the read holds the session while it runs, so it never competes with the
            // presentation itself.
            try? await Task.sleep(nanoseconds: 450_000_000)
            if Task.isCancelled { loader = nil; return }
            let got = await Task.detached(priority: .userInitiated) { try? AppModel.storedCopy(session: s, vaultId: vault, itemId: id) }.value
            loader = nil
            if Task.isCancelled { return }
            apply(got)
        }
    }

    /// The stored copy arrived. Same as what opened: keep the edit, take its raw JSON and revision. Changed elsewhere and
    /// nothing edited yet: show the stored copy. Changed elsewhere after an edit started: the draft stays as typed and the
    /// save is refused by the revision check; its message shows and the text is kept (64 merges).
    private func apply(_ got: AppModel.StoredCopy?) {
        guard let got else { return }
        let fresh = EditorDraft.make(raw: got.raw, itemId: draft.itemId, revision: got.revision, vaultId: draft.vaultId)
        (draft, original) = EditorDraft.adopt(stored: fresh, draft: draft, original: original)
    }

    private func save() async {
        submitted = true
        if !draft.isNew, EditorDraft.content(original) == EditorDraft.content(draft) { close(); return }
        guard titleError == nil, totpError == nil, urlError == nil else { return }
        saving = true
        defer { saving = false }
        if !draft.loaded {
            if loader == nil { startLoad() }
            await loader?.value
        }
        guard draft.loaded else {
            app.error = String(localized: "Couldn't read this item to save it. Check your connection and try again.")
            return
        }
        if await app.save(draft) { close(); return }
        if app.error == AppModel.conflictCopy { await rebaseAfterConflict() }
    }

    /// The same field changed on two devices: the draft stays as typed, but on the stored copy now (its raw JSON and
    /// revision), keeping only what the user changed, so the next Save is a fresh attempt and never a second conflict
    /// on the old revision. The message stays up.
    private func rebaseAfterConflict() async {
        guard !draft.isNew, let vault = draft.vaultId ?? app.selected?.id else { return }
        let s = app.session, id = draft.itemId
        guard let got = try? await Task.detached(operation: { try AppModel.storedCopy(session: s, vaultId: vault, itemId: id) }).value else { return }
        let fresh = EditorDraft.make(raw: got.raw, itemId: id, revision: got.revision, vaultId: draft.vaultId)
        draft = EditorDraft.rebased(draft, onto: fresh, from: original)
        original = fresh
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
