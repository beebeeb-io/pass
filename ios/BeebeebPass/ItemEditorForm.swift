import BeebeebWide
import SwiftUI
import UIKit
import PhotosUI
import UniformTypeIdentifiers
import os

// PI-07 .. PI-07i, PI-20: the item form (types, drafts, the editor, masked and custom fields). Shared by the app and the AutoFill
// extension (save request, pass-ios-launch 106): nothing here touches AppModel; the form talks to an `EditorBackend`.

/// What the item form needs from its host: the app's AppModel, or the AutoFill sheet's host.
@MainActor protocol EditorBackend: ObservableObject {
    var error: String? { get set }
    /// The vaults a new item can go into, and the one used when the draft names none.
    var editorVaults: [VaultInfo] { get }
    var editorSelectedVaultId: String? { get }
    /// True: a new item's Vault row is a picker (when there is more than one vault).
    var editorChoosesVault: Bool { get }
    var editorSession: PassSession { get }
    func editorTotp(_ secret: String) -> TotpState?
    /// Seals and writes the draft; false leaves the reason in `error`.
    func editorSave(_ d: Draft) async -> Bool
    var editorCanScan: Bool { get }
    func editorScanner(_ onCode: @escaping (String) -> Void) -> AnyView?
    nonisolated static var editorConflictCopy: String { get }
    /// False in an offline vault: what is saved stays on this iPhone.
    var editorSyncs: Bool { get }
    /// What a failed read or write says when the session is known to have ended; nil when it has not.
    var editorSignedOutCopy: String? { get }
    /// pass-ios-launch 124: the form lists the item's files and adds or removes them on Save (the app; not the AutoFill sheet).
    var editorCanAttach: Bool { get }
    /// True when `editorCamera` can take a photo here (a device with a camera, in the app).
    var editorCanTakePhoto: Bool { get }
    /// The camera for a photo to attach (JPEG data); nil where the host has none.
    func editorCamera(_ onPhoto: @escaping (Data) -> Void) -> AnyView?
    /// Files were added or removed: reload what the lists and the item view show.
    func editorFilesChanged() async
    /// The notice above the form when a save was refused for the plan ("Not saved"); nil otherwise.
    func editorRefusedNotice() -> AnyView?
    /// True: the save was refused for the plan and `error` says so. The form keeps what was typed.
    func editorRefused(_ e: Error) -> Bool
}

extension EditorBackend {
    var editorSyncs: Bool { true }
    var editorSignedOutCopy: String? { nil }
    var editorCanAttach: Bool { false }
    var editorCanTakePhoto: Bool { false }
    func editorCamera(_ onPhoto: @escaping (Data) -> Void) -> AnyView? { nil }
    func editorFilesChanged() async {}
    func editorRefusedNotice() -> AnyView? { nil }
    func editorRefused(_ e: Error) -> Bool { false }
}

/// A file picked in the editor. It is encrypted and stored through core (`attach_upload`) once the item is saved.
struct PendingFile: Identifiable, Equatable {
    var id = newId()
    let name: String
    let mime: String
    let data: Data
    var size: Int64 { Int64(data.count) }
}

/// The editor's attachment rules and calls, pure or off the main actor so the unit tests run them (pass-ios-launch 124).
/// Encryption, the item entry and the blob all go through core's `PassSession.attach*`, offline and synced alike.
enum EditorAttachments {
    /// core `attach::MAX_FILE_SIZE`: the largest file in this version.
    static let maxBytes: Int64 = 100 * 1024 * 1024

    static func sizeText(_ n: Int64) -> String { ByteCountFormatter.string(fromByteCount: n, countStyle: .file) }

    static var tooBigCopy: String { tooBigCopy(size: nil) }
    static func tooBigCopy(size: Int64?) -> String {
        guard let size, size > 0 else {
            return String(localized: "Files can be at most 100 MB. Choose a smaller file.", comment: "Attachments: the picked file is over the size limit")
        }
        return String(localized: "This file is \(sizeText(size)). Files can be at most 100 MB. Choose a smaller file.", comment: "Attachments: the picked file is over the size limit; the value is the file's size")
    }
    static func noRoomCopy(size: Int64, left: Int64?) -> String {
        if let left {
            return String(localized: "This file is \(sizeText(size)), and your plan has \(sizeText(max(left, 0))) left. Remove files you no longer need, or choose a bigger plan.",
                          comment: "Attachments: the file does not fit in the plan's storage; the file size and the space left")
        }
        return String(localized: "Your plan has no room left for this file. Remove files you no longer need, or choose a bigger plan.",
                      comment: "Attachments: the server refused the file for the plan's storage limit")
    }

    /// The stored item's files (its raw JSON), public fields only.
    static func stored(_ raw: [String: Any]) -> [PassAttachment] {
        let list = raw["attachments"] as? [Any] ?? []
        return list.compactMap { e -> PassAttachment? in
            guard let o = e as? [String: Any], let data = try? JSONSerialization.data(withJSONObject: o) else { return nil }
            return try? JSONDecoder().decode(PassAttachment.self, from: data)
        }.filter { !$0.id.isEmpty }
    }

    /// The MIME type stored with a file, from its name's extension.
    static func mime(forName name: String) -> String {
        UTType(filenameExtension: (name as NSString).pathExtension)?.preferredMIMEType ?? "application/octet-stream"
    }

    /// A picked photo's file name: "Photo 2026-12-19 14.20.05.heic" (a second one of the same moment gets " 2").
    static func photoName(ext: String, at date: Date, index: Int = 0) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "yyyy-MM-dd HH.mm.ss"
        let base = String(localized: "Photo \(f.string(from: date))", comment: "File name of an attached photo; the date and time it was added")
        return (index > 0 ? "\(base) \(index + 1)" : base) + "." + (ext.isEmpty ? "jpg" : ext)
    }

    /// `{used, quota}` from core `usage()`, nil when there is none (the offline vault) or it can't be read.
    static func room(_ json: String) -> (used: Int64, quota: Int64)? {
        guard let o = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let u = (o["used"] as? NSNumber)?.int64Value, let q = (o["quota"] as? NSNumber)?.int64Value, q > 0 else { return nil }
        return (u, q)
    }

    /// The person's words for a failed add or remove. Raw core or server text never shows.
    nonisolated static func message(_ e: Error, size: Int64 = 0) -> String {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        case PassFfiError.Conflict: raw = "conflict"
        case FetchError.Network(let m): raw = "network " + m
        default: raw = "\(e)"
        }
        let r = raw.lowercased()
        if r.contains("quota_exceeded") || r.contains("not enough storage") { return noRoomCopy(size: size, left: nil) }
        if r.contains("at most") && (r.contains("mib") || r.contains(" mb")) { return tooBigCopy(size: size > 0 ? size : nil) }
        if r.contains("pass_not_enabled") || r.contains("plan") && r.contains("402") || planRefusalIn(message: raw, known: nil) != nil {
            return String(localized: "Adding files needs an active Beebeeb plan.", comment: "Attachments: the account has no plan that syncs")
        }
        if r.contains("network") || r.contains("offline") || r.contains("internet") || r.contains("connect") || r.contains("timed out") {
            return String(localized: "You're offline. Check your connection and try again.")
        }
        if r.contains("unavailable") || r.contains(" 503") {
            return String(localized: "File storage isn't available right now. Try again in a moment.", comment: "Attachments: the server's file store is down")
        }
        if r.contains("conflict") {
            return String(localized: "This item was changed on another device. Try again.", comment: "Attachments: the item changed while the file was added")
        }
        return String(localized: "Couldn't update this item's files. Try again.", comment: "Attachments: any other failure")
    }

    /// Encrypts and stores one file and adds its entry to the item (core saves the item). Blocking work, off the main actor.
    nonisolated static func upload(session s: PassSession, vaultId: String, itemId: String, file f: PendingFile) async throws {
        _ = try await Task.detached(priority: .userInitiated) {
            try s.attachUpload(vaultId: vaultId, itemId: itemId, name: f.name, mime: f.mime, bytes: f.data, progress: NoAttachProgress())
        }.value
    }

    /// Removes the entry from the item, then the stored file (core: the item is saved first, so it never points at a missing file).
    nonisolated static func remove(session s: PassSession, vaultId: String, itemId: String, attachmentId: String) async throws {
        try await Task.detached(priority: .userInitiated) {
            try s.attachDelete(vaultId: vaultId, itemId: itemId, attachmentId: attachmentId)
        }.value
    }

    /// The plan's storage left, nil without one (the offline vault keeps files on this iPhone).
    nonisolated static func room(session s: PassSession) async -> (used: Int64, quota: Int64)? {
        await Task.detached(priority: .userInitiated) { (try? s.usage()).flatMap { room($0) } }.value
    }
}

/// A file read from the Files app, or why it was not.
enum PickedFile {
    case file(PendingFile)
    case tooBig(Int64)
    case unreadable
}

/// Upload progress is not shown per chunk: the editor counts whole files.
final class NoAttachProgress: AttachProgress, @unchecked Sendable {
    func onProgress(doneChunks: UInt32, totalChunks: UInt32) {}
}

struct EditorStoredCopy: @unchecked Sendable {
    let raw: [String: Any]
    let revision: UInt64
}

/// What the editor's read of its item found. `trashed`: it is in Trash (deleted on another device, the usual way); `gone`: the
/// vault was read and the item is not in it (deleted for good); `unreadable`: the vault could not be read now, which says nothing about the item.
enum EditorStored: Sendable { case copy(EditorStoredCopy), trashed(EditorStoredCopy), gone, unreadable }

enum EditorStore {
    /// Reads the stored item and its revision. Blocking: call it off the main actor; the editor runs it after it is on
    /// screen, never on the tap. The item cache keeps every item's revision now: the copy becomes the session's
    /// (`ItemCache.hold`) and one item is read with one listing from the copy's revision, never the whole vault. An
    /// offline vault reads its pull. nil: deleted for good. A read that does not find the item means core's own copy has
    /// no network (that copy can be older than the list), which throws; so does a network that gives no answer, and
    /// `read` then says `.unreadable`.
    nonisolated static func storedCopy(session s: PassSession, vaultId: String, itemId: String) throws -> EditorStoredCopy? {
        if s.isLocal() {
            let json = try s.pullItems(vaultId: vaultId, since: 0)
            guard let top = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
                  let entries = top["items"] as? [[String: Any]],
                  let e = entries.first(where: { ($0["id"] as? String) == itemId }) else {
                throw FetchError.Network(message: "network: the item is not in the copy on this device")
            }
            guard (e["deleted"] as? Bool) != true, let raw = e["item"] as? [String: Any] else { return nil }
            return EditorStoredCopy(raw: raw, revision: (e["revision"] as? NSNumber)?.uint64Value ?? 0)
        }
        ItemCache.hold(session: s, vaultId: vaultId)
        guard let now = try s.itemNow(vaultId: vaultId, itemId: itemId) else { return nil }
        guard let raw = try JSONSerialization.jsonObject(with: Data(now.itemJson.utf8)) as? [String: Any] else {
            throw PassFfiError.Failed(message: "bad format: item")
        }
        return EditorStoredCopy(raw: raw, revision: now.revision)
    }

    nonisolated static func read(session s: PassSession, vaultId: String, itemId: String) -> EditorStored {
        do {
            guard let c = try storedCopy(session: s, vaultId: vaultId, itemId: itemId) else { return .gone }
            return c.raw["trashed"] is NSNumber ? .trashed(c) : .copy(c)
        } catch { return .unreadable }
    }
}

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
    /// The id of the section (`DraftSection.id`) the field belongs to; nil for the item's own field.
    var section: String? = nil
    var hidden: Bool { kind == "hidden" || kind == "pin" || kind == "otp" || kind == "ssh_private" }
}

/// A named group of fields the editor keeps, as the item stores it.
struct DraftSection: Equatable, Identifiable {
    let id: String
    let name: String
}

/// What the editor holds. `raw` is the stored item as JSON, so tags, sections, passkeys and attachments the
/// editor does not show survive a save.
struct Draft {
    var type: String
    var title = ""
    var fields: [DraftField] = []
    /// The item's named groups of fields (the editor shows their fields; the name and order stay).
    var sections: [DraftSection] = []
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
    /// A blank draft of this type (what the New item sheet opens).
    static func new(_ k: NewKind) -> Draft {
        var d = Draft(type: k.rawValue)
        d.storedType = k.rawValue
        layout(&d)
        return d
    }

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
        let rawSections = (raw["sections"] as? [[String: Any]] ?? []).filter { ($0["id"] as? String)?.isEmpty == false }
        d.sections = rawSections.map { DraftSection(id: $0["id"] as? String ?? "", name: $0["name"] as? String ?? "") }
        for s in rawSections {
            let sid = s["id"] as? String ?? ""
            d.fields += (s["fields"] as? [[String: Any]] ?? []).map {
                DraftField(id: $0["id"] as? String ?? newId(), name: $0["name"] as? String ?? "", kind: $0["kind"] as? String ?? "text",
                           value: $0["value"] as? String ?? "", standard: false, section: sid)
            }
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
        d.sections = it.sections.map { DraftSection(id: $0.id, name: $0.name) }
        for s in it.sections {
            d.fields += s.fields.map { DraftField(id: $0.id, name: $0.name, kind: $0.kind, value: $0.value, standard: false, section: s.id) }
        }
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
            let free = d.fields.indices.filter { d.fields[$0].slot == nil && d.fields[$0].section == nil }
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

    /// Field by field on id: starts from the stored copy's fields, then applies only what the user changed (edited, added or
    /// removed by id). Every other field stays as the stored copy has it, so another device's change is never undone.
    static func rebasedFields(_ mine: [DraftField], onto fresh: [DraftField], from base: [DraftField]) -> [DraftField] {
        var out = fresh
        let baseById = Dictionary(base.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let mineIds = Set(mine.map(\.id))
        for f in base where !mineIds.contains(f.id) { out.removeAll { $0.id == f.id } }
        for f in mine {
            if let b = baseById[f.id] {
                guard f != b else { continue }
                if let i = out.firstIndex(where: { $0.id == f.id }) { out[i] = f } else { out.append(f) }
            } else if !out.contains(where: { $0.id == f.id }) {
                out.append(f)
            }
        }
        return out
    }

    static func rebased(_ mine: Draft, onto fresh: Draft, from base: Draft) -> Draft {
        var r = fresh
        if mine.type != base.type { r.type = mine.type }
        if mine.title != base.title { r.title = mine.title }
        if mine.notes != base.notes { r.notes = mine.notes }
        if mine.totp != base.totp { r.totp = mine.totp }
        if mine.urls != base.urls { r.urls = mine.urls }
        if mine.fields != base.fields {
            r.fields = rebasedFields(mine.fields, onto: fresh.fields, from: base.fields)
            // Each copy has its own empty template rows: without this a filled one stands behind an empty one of the same name.
            layout(&r)
        }
        // A field whose section is not in the stored copy any more goes on as an own field.
        let ids = Set(r.sections.map(\.id))
        for i in r.fields.indices where r.fields[i].section.map({ !ids.contains($0) }) ?? false { r.fields[i].section = nil }
        return r
    }

    /// The edit of an item that is in Trash now, on its stored copy with the Trash mark off: saving it takes the item out of
    /// Trash with the edit in it, in one write.
    static func untrashed(_ mine: Draft, stored c: EditorStoredCopy, from base: Draft) -> (draft: Draft, original: Draft) {
        var raw = c.raw
        raw.removeValue(forKey: "trashed")
        let fresh = make(raw: raw, itemId: mine.itemId, revision: c.revision, vaultId: mine.vaultId)
        return (rebased(mine, onto: fresh, from: base), fresh)
    }

    /// The edit of an item that was deleted on another device, as a new item: everything the editor holds under a new id. The
    /// files belong to the old item (deleted or in Trash with it), so their entries go.
    static func asNewItem(_ d: Draft) -> Draft {
        var n = d
        n.isNew = true; n.itemId = newId(); n.revision = 0; n.loaded = true
        n.raw.removeValue(forKey: "attachments"); n.raw.removeValue(forKey: "created")
        return n
    }

    /// The JSON a save seals: `raw` with the editor's keys written over it; every other key stays as stored.
    static func stored(_ d: Draft, now: Int64) -> [String: Any] {
        var raw = d.raw
        raw["v"] = raw["v"] ?? 2
        // The key entry goes back in its wire form (crate model.rs: "login" plus the bb_account marker).
        if d.type == "account" { raw["type"] = "login"; raw["bb_account"] = true } else { raw["type"] = d.type }
        raw["title"] = d.title.trimmingCharacters(in: .whitespaces)
        let oldSections = raw["sections"] as? [[String: Any]] ?? []
        let oldFields = (raw["fields"] as? [[String: Any]] ?? []) + oldSections.flatMap { $0["fields"] as? [[String: Any]] ?? [] }
        let old = Dictionary(oldFields.compactMap { f in (f["id"] as? String).map { ($0, f) } }, uniquingKeysWith: { a, _ in a })
        func wire(_ f: DraftField) -> [String: Any] {
            var r = old[f.id] ?? [:]   // what this version does not show (requestable) stays
            r["id"] = f.id; r["name"] = f.name.trimmingCharacters(in: .whitespaces); r["kind"] = f.kind; r["value"] = f.value
            return r
        }
        let known = Set(oldSections.compactMap { $0["id"] as? String })
        raw["fields"] = kept(d).filter { f in f.section.map { !known.contains($0) } ?? true }.map(wire)
        raw["sections"] = oldSections.map { s in
            var s = s
            let id = s["id"] as? String
            s["fields"] = kept(d).filter { $0.section != nil && $0.section == id }.map(wire)
            return s
        }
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


struct CloseEditorKey: EnvironmentKey { static let defaultValue: (() -> Void)? = nil }
extension EnvironmentValues { var closeEditor: (() -> Void)? { get { self[CloseEditorKey.self] } set { self[CloseEditorKey.self] = newValue } } }

struct SavedAsNewKey: EnvironmentKey { static let defaultValue: ((String) -> Void)? = nil }
/// Told the new item's id when the edit of an item that was deleted on another device was saved as a new item.
extension EnvironmentValues { var savedAsNew: ((String) -> Void)? { get { self[SavedAsNewKey.self] } set { self[SavedAsNewKey.self] = newValue } } }

/// PI-07 / 07f / 07k / 07l / 07m: the editor for a new or an existing item, one system Form (inset grouped) in the
/// epic's "Editor order": type, title, the type's own fields, website, one-time code, notes, custom fields, vault.
/// An edit opens from the item on screen; the stored copy for the save is read after the form shows.
struct EditorForm<B: EditorBackend>: View {
    @EnvironmentObject var app: B
    @Environment(\.dismiss) private var dismiss
    @Environment(\.closeEditor) private var closeEditor
    @Environment(\.savedAsNew) private var savedAsNew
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
    /// The item was deleted on another device: Save asks what to do with the edit instead of writing it.
    private enum Deleted { case trashed(EditorStoredCopy), gone }
    @State private var deleted: Deleted?
    @State private var askDeleted = false
    /// The form was shown before: coming back to it (from the paywall) keeps the reason of a failed save.
    @State private var opened = false
    /// "Restore and save" was chosen: the next Save writes even when the text has no change of its own.
    @State private var restoring = false
    @State private var meter: (score: Int, bits: Int)?
    /// pass-ios-launch 124: files picked here (stored on Save) and stored files marked for removal (removed on Save).
    @State private var addedFiles: [PendingFile] = []
    @State private var removedFiles: Set<String> = []
    @State private var choosingSource = false
    @State private var pickingFile = false
    @State private var pickingPhoto = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var takingPhoto = false
    @State private var fileError: String?
    /// "Adding file 1 of 2" while Save stores the files.
    @State private var fileProgress: (done: Int, total: Int)?
    /// Reads the stored copy (raw JSON + revision) after the form is on screen.
    @State private var loader: Task<Void, Never>?
    @State private var inUse: ItemInUse?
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
        return submitted && isLogin && !s.isEmpty && s != original.totp.trimmingCharacters(in: .whitespaces) && app.editorTotp(s) == nil ? String(localized: "That isn't a valid authenticator secret.") : nil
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
    private var urlError: String? { submitted && isLogin ? Self.badWebsite(draft.urls, stored: original.urls) : nil }

    /// The first bad address among the ones that are new or were typed (not those already stored with the item).
    static func badWebsite(_ urls: [String], stored: [String]) -> String? {
        let old = Set(stored.map { $0.trimmingCharacters(in: .whitespaces) })
        return urls.first { !old.contains($0.trimmingCharacters(in: .whitespaces)) && websiteError($0) != nil }.flatMap(websiteError)
    }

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
    private var custom: [DraftField] { draft.fields.filter { $0.slot == nil && $0.section == nil } }
    private var slotKeys: [String] { (NewKind(rawValue: draft.type)?.template ?? []).map { $0.0.lowercased() } }
    private var password: String { draft.fields.first { $0.slot == "password" }?.value ?? "" }
    private var vaultName: String {
        guard let id = draft.vaultId ?? app.editorSelectedVaultId else { return String(localized: "Personal", comment: "Name of the default vault") }
        // Never another vault's name: the item stays with its own.
        return app.editorVaults.first { $0.id == id }?.name
            ?? String(localized: "Not on this \(BBDevice.word) now", comment: "Editor, in place of a vault's name: travel mode hides the item's vault, or it is gone")
    }
    /// The vault a new item goes into: the draft's own, else the host's default (the last one used).
    private var vaultBinding: Binding<String> {
        Binding(get: { draft.vaultId ?? app.editorSelectedVaultId ?? app.editorVaults.first?.id ?? "" },
                set: { draft.vaultId = $0 })
    }
    /// Anything typed (new item) or changed (edit).
    private var dirty: Bool {
        if draft.isNew {
            return !draft.title.trimmingCharacters(in: .whitespaces).isEmpty || !EditorDraft.storedUrls(draft).isEmpty || !draft.totp.isEmpty
                || !draft.notes.isEmpty || draft.fields.contains { !$0.value.isEmpty } || fileEdits
        }
        return EditorDraft.content(original) != EditorDraft.content(draft) || fileEdits
    }
    /// Files added or marked for removal and not stored yet.
    private var fileEdits: Bool { !addedFiles.isEmpty || !removedFiles.isEmpty }

    /// Another sheet lies over the form: ⌘S there is not for this one.
    private var covered: Bool { showGenerator || scanning || addingField || takingPhoto || pickingFile || pickingPhoto || confirmDiscard }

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
            ForEach(draft.sections) { s in
                let fs = draft.fields.filter { $0.section == s.id }
                if !fs.isEmpty {
                    Section {
                        ForEach(fs) { f in customRow(f) }
                            .onDelete { offsets in
                                let ids = Set(offsets.map { fs[$0].id })
                                draft.fields.removeAll { ids.contains($0.id) }
                            }
                    } header: {
                        Text(s.name.isEmpty ? String(localized: "More fields", comment: "Heading of a section of an item that has no name") : s.name)
                    }
                }
            }
            Section {
                if draft.isNew, app.editorChoosesVault, app.editorVaults.count > 1 {
                    Picker(selection: vaultBinding) {
                        ForEach(app.editorVaults) { v in Text(v.name).tag(v.id) }
                    } label: {
                        Label("Vault", systemImage: "lock")
                    }
                    .pickerStyle(.menu).accessibilityIdentifier("edit-vault-picker")
                } else {
                    LabeledContent {
                        Text(vaultName).accessibilityIdentifier("edit-vault")
                    } label: {
                        Label("Vault", systemImage: "lock")
                    }
                }
            } footer: {
                Text(app.editorSyncs ? "Encrypted on this \(BBDevice.word) before it syncs." : "Encrypted on this \(BBDevice.word).").frame(maxWidth: .infinity).accessibilityIdentifier("edit-encrypted")
            }
            filesSection
        }
        .formStyle(.grouped)
        // A failed save's message is pinned above the form, so it is visible without scrolling.
        .safeAreaInset(edge: .top, spacing: 0) {
            if let v = app.editorRefusedNotice() { v.padding(.horizontal, Space.lg).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading).background(t.bg) }
            else if let e = app.error { ErrorLine(text: e).padding(.horizontal, Space.lg).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading).background(t.bg) }
        }
        #if DEBUG
        .overlay(alignment: .topLeading) {   // always in the hierarchy (a Form row off screen is not), for the proof driver
            if let ms = openMs { Text(verbatim: "\(ms)").font(.caption2).foregroundStyle(.clear).allowsHitTesting(false)
                .accessibilityIdentifier("edit-open-ms").accessibilityLabel(Text(verbatim: "\(ms)")) }
        }
        #endif
        .listSectionSpacing(.compact)
        .onChange(of: titleError ?? totpError ?? urlError) { old, now in if let old, app.error == old { app.error = now } }
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(editorTitle)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { if dirty { confirmDiscard = true } else { close() } }.foregroundStyle(t.text).keyboardShortcut(.cancelAction).disabled(saving).accessibilityIdentifier("cancel")
            }
            ToolbarItem(placement: .confirmationAction) {
                Button { Task { await save() } } label: {
                    if saving { ProgressView() } else { Text("Save") }
                }
                .buttonStyle(.main(danger: false, wide: false))
                .keyboardShortcut(covered ? nil : KeyboardShortcut("s"))
                .disabled(saving).accessibilityLabel("Save").accessibilityIdentifier("save")
            }
            .sharedBackgroundVisibility(.hidden)   // the button has its own amber; the bar's glass would tint it
        }
        .interactiveDismissDisabled(dirty || saving)   // a dirty sheet is never swiped away: Cancel asks first
        .confirmationDialog("Discard your changes?", isPresented: $confirmDiscard, titleVisibility: .visible) {
            Button("Discard changes", role: .destructive) { close() }.accessibilityIdentifier("discard-changes")
            Button("Keep editing", role: .cancel) {}.accessibilityIdentifier("keep-editing")
        }
        .alert(deletedCopy, isPresented: $askDeleted) {
            if inTrash {
                Button(String(localized: "Restore and save", comment: "Editor: the item being edited is in Trash; takes it out with the edit in it")) { restoreAndSave() }
                    .accessibilityIdentifier("restore-and-save")
            }
            // Never a second Beebeeb Pass entry: the app writes that one itself.
            if draft.storedType != "account" {
                Button(String(localized: "Save as new item", comment: "Editor: the item being edited was deleted on another device")) { saveAsNew() }
                    .accessibilityIdentifier("save-as-new")
            }
            Button("Discard changes", role: .destructive) { close() }.accessibilityIdentifier("deleted-discard")
            Button("Keep editing", role: .cancel) {}.accessibilityIdentifier("deleted-keep-editing")
        } message: {
            if inTrash {
                Text("Your edit is not saved yet. Restore the item with your edit, save it as a new item, or discard it.", comment: "Editor: the item being edited was moved to Trash on another device")
            } else {
                Text("Your edit is still here. Save it as a new item, or discard it.", comment: "Editor: the item being edited was deleted on another device")
            }
        }
        .navigationDestination(isPresented: $showFields) { CustomFieldsView(fields: $draft.fields) }
        .sheet(isPresented: $showGenerator) {
            GeneratorSheet { pw in
                if let i = draft.fields.firstIndex(where: { $0.slot == "password" }) {
                    draft.fields[i].value = pw; reveal.insert(draft.fields[i].id)
                }
            }.presentationDetents([.fraction(0.75), .large])
            .bbSheetSize()
        }
        .sheet(isPresented: $scanning) {
            Group {
                if let v = app.editorScanner({ draft.totp = $0 }) { v }
            }
            .bbSheetSize()
        }
        .sheet(isPresented: $addingField) { AddFieldSheet { draft.fields.append($0); addingField = false }.bbSheetSize() }
        .confirmationDialog(String(localized: "Add attachment"), isPresented: $choosingSource, titleVisibility: .hidden) {
            Button(String(localized: "Choose file", comment: "Attachments: pick a file from Files")) { pickingFile = true }.accessibilityIdentifier("attach-file")
            Button(String(localized: "Choose photo", comment: "Attachments: pick a photo from the library")) { pickingPhoto = true }.accessibilityIdentifier("attach-photo")
            if app.editorCanTakePhoto {
                Button(String(localized: "Take photo", comment: "Attachments: take a photo with the camera")) { takingPhoto = true }.accessibilityIdentifier("attach-camera")
            }
            Button("Cancel", role: .cancel) {}
        }
        .fileImporter(isPresented: $pickingFile, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { Task { await addFiles(urls) } }
        }
        .photosPicker(isPresented: $pickingPhoto, selection: $photoItems, maxSelectionCount: 10, matching: .images, preferredItemEncoding: .current)
        .onChange(of: photoItems) { _, items in
            guard !items.isEmpty else { return }
            photoItems = []
            Task { await addPhotos(items) }
        }
        .sheet(isPresented: $takingPhoto) {
            Group {
                if let v = app.editorCamera({ data in
                    takingPhoto = false
                    addPicked(PendingFile(name: EditorAttachments.photoName(ext: "jpg", at: Date()), mime: "image/jpeg", data: data))
                }) { v }
            }
            .bbSheetSize()
        }
        .onAppear {
            if warmUp { return }
            if inUse == nil { inUse = ItemInUse(draft.itemId) }
            // Only when set: any write to an @Published re-renders every view that observes AppModel (the 1000-row
            // lists behind the sheet too), in the middle of the sheet's presentation.
            if !opened, app.error != nil { app.error = nil }
            opened = true
            EditorOpenClock.awaitFirstFrame { openMs = $0 }   // R1: the app's own tap -> first frame (log; DEBUG: the driver)
            startLoad()
        }
        .onDisappear { loader?.cancel() }
        .task(id: password) { await refreshMeter() }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)) { _ in reveal = [] }
    }

    private func close() {
        if app.error != nil { app.error = nil }   // why Save stopped is said here and nowhere else
        if let c = closeEditor { c() } else { dismiss() }
    }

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
        case .otherType: return String(localized: "This item's type can't be changed on \(BBDevice.word).")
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
                            .hoverEffect(.highlight).foregroundStyle(t.textSecondary)
                    }
                    if isLogin && key == "password" {
                        Button { showGenerator = true } label: {
                            Label("Generate", systemImage: "arrow.triangle.2.circlepath").font(.footnote.weight(.medium))
                        }
                        .buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.small).tint(t.textSecondary).foregroundStyle(t.text).hoverEffect(.highlight)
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
        let key = f.kind == "ssh_private" || f.kind == "ssh_public"
        let vertical = f.kind == "multiline" || key
        let masked = f.hidden && !reveal.contains(f.id) && !(f.kind == "ssh_private" && f.value.isEmpty)
        let mono = f.hidden || f.kind == "month" || key
        let kb = Self.keyboard(f.kind)
        if masked {
            if f.kind == "ssh_private" {
                Text(verbatim: "••••••••").font(.bbMono).foregroundStyle(t.text)
                    .accessibilityLabel(label).accessibilityValue(String(localized: "Hidden value", comment: "VoiceOver: a masked value"))
                    .accessibilityIdentifier(id)
            } else {
                MaskedField(id: id, label: label, placeholder: placeholder, text: fieldBinding(f.id), mono: mono,
                            keyboard: kb == .default ? .asciiCapable : kb, tint: t.accent, dots: t.text)
            }
        } else {
            let prose = (f.kind == "text" && f.slot == nil) || f.kind == "multiline"
            TextField(placeholder, text: fieldBinding(f.id), axis: vertical ? .vertical : .horizontal)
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
                        .buttonStyle(.borderless).hoverEffect(.highlight)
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
                if app.editorCanScan {
                    Button { scanning = true } label: {
                        Label("Scan", systemImage: "qrcode.viewfinder").font(.footnote.weight(.medium))
                    }
                    .buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.small).tint(t.textSecondary).foregroundStyle(t.text).hoverEffect(.highlight)
                    .accessibilityIdentifier("scan")
                }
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
                        .hoverEffect(.highlight).foregroundStyle(t.textSecondary)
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
        let s = app.editorSession, id = draft.itemId
        loader = Task {
            // After the sheet has settled: the read holds the session while it runs, so it never competes with the
            // presentation itself.
            try? await Task.sleep(nanoseconds: 450_000_000)
            if Task.isCancelled { loader = nil; return }
            let got = await Task.detached(priority: .userInitiated) { EditorStore.read(session: s, vaultId: vault, itemId: id) }.value
            loader = nil
            if Task.isCancelled { return }
            switch got {
            case .copy(let c): apply(c)
            case .trashed(let c): deleted = .trashed(c)   // said on Save, not while the person only looks
            case .gone: deleted = .gone
            case .unreadable: break
            }
        }
    }

    /// The stored copy arrived. Same as what opened: keep the edit, take its raw JSON and revision. Changed elsewhere and
    /// nothing edited yet: show the stored copy. Changed elsewhere after an edit started: the draft stays as typed and the
    /// save is refused by the revision check; its message shows and the text is kept (64 merges).
    private func apply(_ got: EditorStoredCopy) {
        let fresh = EditorDraft.make(raw: got.raw, itemId: draft.itemId, revision: got.revision, vaultId: draft.vaultId)
        (draft, original) = EditorDraft.adopt(stored: fresh, draft: draft, original: original)
    }

    private func save() async {
        submitted = true
        let contentEdit = draft.isNew || restoring || EditorDraft.content(original) != EditorDraft.content(draft)
        if !contentEdit && !fileEdits { close(); return }
        if let e = titleError ?? totpError ?? urlError { app.error = e; return }
        if deleted != nil { sayDeleted(); return }
        saving = true
        defer { saving = false }
        if contentEdit {
            if !draft.loaded {
                if loader == nil { startLoad() }
                await loader?.value
                if deleted != nil { sayDeleted(); return }
            }
            guard draft.loaded else {
                app.error = app.editorSignedOutCopy ?? String(localized: "Couldn't read this item to save it. Check your connection and try again.")
                return
            }
            if fileEdits, draft.vaultId == nil { draft.vaultId = app.editorSelectedVaultId }
            guard await app.editorSave(draft) else {
                if app.error == B.editorConflictCopy { await rebaseAfterConflict() }
                return
            }
            restoring = false
            if draft.itemId != original.itemId { savedAsNew?(draft.itemId) }   // "Save as new item"
            if !fileEdits { close(); return }
            // The item is stored now: a retry of the files never saves it as new again, and the text is not "changed".
            draft.isNew = false
            original = draft
        } else {
            await reloadStored()   // files only: a new file must not go into an item that is in Trash by now
            if deleted != nil { return }
        }
        if await storeFiles() { close(); return }
        await reloadStored()
    }

    /// pass-ios-launch 124: removes the files marked for removal, then stores the new ones, one at a time through core
    /// (the item exists now). What succeeded leaves the lists; on a failure the rest stays, with the reason, for another Save.
    private func storeFiles() async -> Bool {
        guard let vault = draft.vaultId ?? app.editorSelectedVaultId else {
            fileError = String(localized: "Couldn't save: no vault is open. Your edit is kept here; open a vault and try again.")
            return false
        }
        fileError = nil
        let s = app.editorSession, item = draft.itemId
        var changed = false
        defer { fileProgress = nil }
        for id in removedFiles.sorted() {
            do {
                try await EditorAttachments.remove(session: s, vaultId: vault, itemId: item, attachmentId: id)
                removedFiles.remove(id); changed = true
            } catch {
                if app.editorRefused(error) { if changed { await app.editorFilesChanged() }; return false }
                fileError = app.editorSignedOutCopy ?? EditorAttachments.message(error)
                if changed { await app.editorFilesChanged() }
                return false
            }
        }
        if !addedFiles.isEmpty, let r = await EditorAttachments.room(session: s) {
            let need = addedFiles.reduce(Int64(0)) { $0 + $1.size }
            if r.used + need > r.quota {
                fileError = EditorAttachments.noRoomCopy(size: need, left: r.quota - r.used)
                if changed { await app.editorFilesChanged() }
                return false
            }
        }
        let total = addedFiles.count
        for (n, f) in addedFiles.enumerated() {
            fileProgress = (n + 1, total)
            do {
                try await EditorAttachments.upload(session: s, vaultId: vault, itemId: item, file: f)
                addedFiles.removeAll { $0.id == f.id }; changed = true
            } catch {
                if app.editorRefused(error) { if changed { await app.editorFilesChanged() }; return false }
                fileError = app.editorSignedOutCopy ?? EditorAttachments.message(error, size: f.size)
                if changed { await app.editorFilesChanged() }
                return false
            }
        }
        if changed { await app.editorFilesChanged() }
        return true
    }

    /// Before files are stored, and after one failed: the editor takes the stored copy now (the files already stored are in it,
    /// and its revision), keeping what the user typed.
    private func reloadStored() async {
        guard let vault = draft.vaultId ?? app.editorSelectedVaultId else { return }
        await rebaseOntoStored(vault: vault)
    }

    /// Puts the draft on the stored copy now, keeping what the user changed; an item that is no longer there is said so.
    private func rebaseOntoStored(vault: String) async {
        let s = app.editorSession, id = draft.itemId
        switch await Task.detached(operation: { EditorStore.read(session: s, vaultId: vault, itemId: id) }).value {
        case .copy(let got):
            let fresh = EditorDraft.make(raw: got.raw, itemId: id, revision: got.revision, vaultId: vault)
            draft = EditorDraft.rebased(draft, onto: fresh, from: original)
            original = fresh
        case .trashed(let got): deleted = .trashed(got); sayDeleted()
        case .gone: deleted = .gone; sayDeleted()
        case .unreadable: break
        }
    }

    private var inTrash: Bool { if case .trashed = deleted { return true } else { return false } }

    private var deletedCopy: String {
        inTrash ? String(localized: "This item was moved to Trash on another device", comment: "Editor: title of the question when Save finds the item in Trash")
                : String(localized: "This item was deleted on another device", comment: "Editor: title of the question when Save finds the item gone")
    }

    /// The banner above the form says what the alert asks, so it still reads right after "Keep editing".
    private func sayDeleted() { app.error = deletedCopy; fileError = nil; askDeleted = true }

    /// The draft goes onto the copy in Trash, with the mark off (what the stored item has beside the edit is kept too).
    private func takeFromTrash() {
        if case .trashed(let c) = deleted { (draft, original) = EditorDraft.untrashed(draft, stored: c, from: original) }
        deleted = nil
    }

    private func restoreAndSave() {
        app.error = nil
        takeFromTrash()
        restoring = true
        Task { await save() }
    }

    private func saveAsNew() {
        app.error = nil
        takeFromTrash()
        restoring = false; removedFiles = []
        draft = EditorDraft.asNewItem(draft)
        Task { await save() }
    }

    // MARK: attachments (pass-ios-launch 124)

    /// The stored files still shown (not marked for removal). Empty while the stored copy is still being read.
    private var storedFiles: [PassAttachment] { EditorAttachments.stored(draft.raw).filter { !removedFiles.contains($0.id) } }

    /// The item's files as rows (paperclip, name, size), the new ones marked, and "Add attachment" last.
    @ViewBuilder private var filesSection: some View {
        if app.editorCanAttach {
            Section {
                ForEach(storedFiles) { f in
                    fileRow(f.name, size: f.size, note: nil, id: "edit-file-\(f.name)") { removedFiles.insert(f.id) }
                }
                ForEach(addedFiles) { f in
                    fileRow(f.name, size: f.size, note: String(localized: "Added when you save", comment: "Attachments: a picked file that is stored on Save"),
                            id: "edit-file-\(f.name)") { addedFiles.removeAll { $0.id == f.id } }
                }
                Button { fileError = nil; choosingSource = true } label: { Label(String(localized: "Add attachment"), systemImage: "plus") }
                    .disabled(saving).accessibilityIdentifier("add-attachment")
            } header: {
                Text("Attachments", comment: "Heading of an item's files")
            } footer: {
                if let e = fileError { Text(e).foregroundStyle(t.redText).accessibilityIdentifier("attachment-error") }
                else if let p = fileProgress {
                    Text("Adding file \(p.done) of \(p.total)…", comment: "Attachments: progress while Save stores the files").accessibilityIdentifier("attachment-progress")
                } else if !removedFiles.isEmpty {
                    Text("Removed files are deleted when you save.", comment: "Attachments: files marked for removal in the editor")
                } else {
                    Text("Files are encrypted on this \(BBDevice.word) before they're stored. Up to 100 MB each.", comment: "Attachments: footer of the editor's files")
                }
            }
        }
    }

    private func fileRow(_ name: String, size: Int64, note: String?, id: String, remove: @escaping () -> Void) -> some View {
        let sizeText = EditorAttachments.sizeText(size)
        return HStack(spacing: 10) {
            Image(systemName: "paperclip").foregroundStyle(t.textTertiary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: name).lineLimit(3)
                Text(verbatim: note.map { "\(sizeText) · \($0)" } ?? sizeText).font(.footnote).foregroundStyle(t.textSecondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            Button(action: remove) { Image(systemName: "minus.circle.fill").foregroundStyle(t.redText).frame(minWidth: 44, minHeight: 44) }
                .buttonStyle(.borderless).hoverEffect(.highlight)
                .accessibilityLabel(Text("Remove \(name)", comment: "VoiceOver: remove an attached file in the editor; the file name"))
                .accessibilityIdentifier("remove-\(id)")
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier(id)
    }

    /// Adds one picked file, or says why not (over the size limit). A line about an earlier file of the same pick stays.
    private func addPicked(_ f: PendingFile) {
        guard f.size <= EditorAttachments.maxBytes else { fileError = EditorAttachments.tooBigCopy(size: f.size); return }
        addedFiles.append(f)
    }

    /// Files from the Files app: read off the main actor, each checked against the size limit before it is read.
    private func addFiles(_ urls: [URL]) async {
        let max = EditorAttachments.maxBytes
        let read: [PickedFile] = await Task.detached(priority: .userInitiated) {
            urls.map { url -> PickedFile in
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let name = url.lastPathComponent
                if let n = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, Int64(n) > max { return .tooBig(Int64(n)) }
                guard let data = try? Data(contentsOf: url) else { return .unreadable }
                return .file(PendingFile(name: name, mime: EditorAttachments.mime(forName: name), data: data))
            }
        }.value
        fileError = nil
        for r in read {
            switch r {
            case .file(let f): addPicked(f)
            case .tooBig(let size): fileError = EditorAttachments.tooBigCopy(size: size)
            case .unreadable: fileError = String(localized: "Couldn't read that file. Try another one.", comment: "Attachments: a picked file could not be read")
            }
        }
    }

    /// Photos from the library, in their own format (HEIC, JPEG, PNG), named by the moment they were added.
    private func addPhotos(_ items: [PhotosPickerItem]) async {
        let now = Date()
        fileError = nil
        for (n, it) in items.enumerated() {
            guard let data = try? await it.loadTransferable(type: Data.self) else {
                fileError = String(localized: "Couldn't read that photo. Try another one.", comment: "Attachments: a picked photo could not be read"); continue
            }
            let type = it.supportedContentTypes.first { $0.conforms(to: .image) }
            addPicked(PendingFile(name: EditorAttachments.photoName(ext: type?.preferredFilenameExtension ?? "jpg", at: now, index: n),
                                  mime: type?.preferredMIMEType ?? "image/jpeg", data: data))
        }
    }

    /// The same field changed on two devices: the draft stays as typed, but on the stored copy now (its raw JSON and
    /// revision), keeping only what the user changed, so the next Save is a fresh attempt and never a second conflict
    /// on the old revision. The message stays up.
    private func rebaseAfterConflict() async {
        guard !draft.isNew, let vault = draft.vaultId ?? app.editorSelectedVaultId else { return }
        await rebaseOntoStored(vault: vault)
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
                        }.hoverEffect(.highlight).accessibilityIdentifier("field-type-\(k.kind)")
                    }
                } footer: { Text("Pick a type. You can rename, reorder or remove fields later.") }
            }
            .navigationTitle("Add a field").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.foregroundStyle(t.text).keyboardShortcut(path.isEmpty ? .cancelAction : nil).accessibilityIdentifier("field-type-cancel") } }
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
                }.buttonStyle(.plain).foregroundStyle(t.text).hoverEffect(.highlight).accessibilityIdentifier("field-change-type").padding(.bottom, 8)
                Text("Field name").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4).accessibilityHidden(true)
                TextField("Field name", text: $name).focused($focus).padding(.horizontal, 14).frame(minHeight: 46)
                    .background(RoundedRectangle(cornerRadius: Radius.xl).fill(t.field)
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focus ? t.accent : t.cardBorder, lineWidth: focus ? 1.5 : 0.5)))
                    .accessibilityIdentifier("new-field-name")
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
                }.tint(t.text).keyboardShortcut("s").disabled(name.trimmingCharacters(in: .whitespaces).isEmpty).accessibilityIdentifier("new-field-add")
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

    private var custom: [DraftField] { fields.filter { !$0.standard && $0.section == nil } }

    var body: some View {
        List {
            ForEach(custom) { f in
                row(f).listRowBackground(t.card)
            }
            .onMove { from, to in
                var c = custom
                c.move(fromOffsets: from, toOffset: to)
                fields = fields.filter { $0.standard || $0.section != nil } + c
            }
            Section {
                EmptyView()
            } footer: {
                VStack(alignment: .leading, spacing: 12) {
                    AdaptiveStack(spacing: 10) {
                        Button { adding = true } label: {
                            Label("Add field", systemImage: "plus").font(.footnote.weight(.medium)).foregroundStyle(t.text)
                                .padding(.horizontal, 10).padding(.vertical, 6).background(t.badge, in: Capsule())
                        }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("reorder-add")
                        Text("Drag a handle to reorder. Tap a name to rename.").font(.footnote).foregroundStyle(t.textSecondary)
                    }
                    Text("Remove asks to confirm.")
                        .font(.footnote).foregroundStyle(t.textSecondary)
                }.textCase(nil)
            }
        }
        .scrollContentBackground(.hidden).background(t.bg)
        .environment(\.editMode, .constant(.active))
        .navigationTitle("Custom fields").navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.foregroundStyle(t.text).keyboardShortcut(.cancelAction).accessibilityIdentifier("reorder-done") } }
        .sheet(isPresented: $adding) { AddFieldSheet { fields.append($0); adding = false }.bbSheetSize() }
        .sheet(item: $confirmRemove) { f in
            // The frame's sheet is 250 pt. At the accessibility text sizes it takes the full height and scrolls.
            ScrollView { removeSheet(f) }.scrollBounceBehavior(.basedOnSize)
                .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.height(250)])
            .bbSheetSize()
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
                    .hoverEffect(.highlight).foregroundStyle(t.red)
            }
            Group {
                // a hidden value stays masked here: four dots like the frame, never the value or its length
                if f.hidden { Text("••••").accessibilityLabel("Hidden value") } else {
                    let vertical = f.kind == "multiline" || f.kind == "ssh_private" || f.kind == "ssh_public"
                    TextField("Value", text: value(f.id), axis: vertical ? .vertical : .horizontal)
                }
            }
            .font(.footnote.monospaced()).foregroundStyle(t.textSecondary).textInputAutocapitalization(.never).autocorrectionDisabled()
            .accessibilityIdentifier("reorder-value-\(f.id)")
        }.padding(.vertical, 4)
    }

    private func removeSheet(_ f: DraftField) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Remove “\(f.name)”?", comment: "Title of the remove-field sheet; the field's name").font(.title3.weight(.semibold)).foregroundStyle(t.text)
                .accessibilityAddTraits(.isHeader)
            Text("It's removed from this item on every device. It can't be undone.")
                .font(.subheadline).foregroundStyle(t.textSecondary)
            Button(role: .destructive) { fields.removeAll { $0.id == f.id }; confirmRemove = nil } label: {
                Text("Remove field")
            }.buttonStyle(.mainDanger).accessibilityIdentifier("remove-confirm").padding(.top, 8)
            Button { confirmRemove = nil } label: {
                Text("Keep field").font(.body.weight(.semibold)).foregroundStyle(t.text)
                    .frame(maxWidth: .infinity, minHeight: 50).background(t.card, in: RoundedRectangle(cornerRadius: Radius.main))
                    .overlay(RoundedRectangle(cornerRadius: Radius.main).strokeBorder(t.separatorStrong, lineWidth: 1))
            }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("remove-keep")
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
        case "ssh_private": return String(localized: "Private key", comment: "Kind of custom field: an SSH private key")
        case "ssh_public": return String(localized: "Public key", comment: "Kind of custom field: an SSH public key")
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
        case "ssh_private", "ssh_public": return "key"
        default: return "textformat"
        }
    }
}

