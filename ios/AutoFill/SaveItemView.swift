import SwiftUI
import UIKit
import CryptoKit

// pass-ios-launch 106: the save request's sheet shows the app's whole new-item form (EditorForm, ItemEditorForm.swift),
// prefilled from the request. Save writes the item into the chosen vault and returns to the page; Cancel writes nothing.
//
// iOS 26.2 allows this: ASSavePasswordRequest.Event says a .userInitiated or .formDidDisappear save "may request any additional
// information from the user" (https://developer.apple.com/documentation/authenticationservices/assavepasswordrequest/event),
// and prepareInterface(for: ASSavePasswordRequest) is the call that shows the extension's view controller. Only
// .generatedPasswordFilled must not ask (nothing typed there reaches the form), so that one still saves at once.

/// The vault a save goes into by default: the last one a login was saved to from here, when the account still owns it.
/// Only a vault id is kept (app group UserDefaults), no secret.
enum LastSaveVault {
    static let key = "lastsavevault.v1"
    private static func defaults() -> UserDefaults? { UserDefaults(suiteName: GroupStorage.groupId) }

    static func remember(_ id: String, in d: UserDefaults? = defaults()) { d?.set(id, forKey: key) }
    static func recall(in d: UserDefaults? = defaults()) -> String? { d?.string(forKey: key) }

    /// `remembered` when it is one of `vaults`, else the first (the list is the vaults the account may save into).
    static func pick(_ vaults: [VaultInfo], remembered: String?) -> String? {
        if let r = remembered, vaults.contains(where: { $0.id == r }) { return r }
        return vaults.first?.id
    }

    /// The vaults a save may go into: owned ones, never another person's shared vault (review A1), the account's own first.
    static func writable(_ vaults: [VaultInfo]) -> [VaultInfo] { vaults.filter { $0.role == "owner" } }

    /// The account may change logins in this vault (a viewer may not).
    static func canChange(_ v: VaultInfo) -> Bool { ["owner", "manager", "editor"].contains(v.role ?? "") }
}

/// One write of AutoFill into a vault: a new login, or a login with what the save changed.
struct AFWrite: Sendable {
    let vault: String, id: String, title: String
    /// The whole item as it must be stored.
    let json: String
    /// For a change: the stored item it was made from. nil: a new login.
    var base: String? = nil
    /// For a change: the revision `base` was read at. 0 merges as before (always stale, so always merged).
    var revision: UInt64 = 0

    /// Writes it into the vault, and at once into the sealed copy the next fill reads. A change is merged against `base`, so what
    /// other devices did to other fields stays, however old the copy was; the same field changed there too is `Conflict` and
    /// nothing is written. Returns the item as the vault has it now.
    @discardableResult
    func save(_ s: PassSession) throws -> String {
        let saved = if let base {
            try s.saveItemEdit(vaultId: vault, itemId: id, itemJson: json, baseJson: base, baseRevision: revision)
        } else {
            try s.saveItemMerged(vaultId: vault, itemId: id, itemJson: json)
        }
        ItemCache.put(session: s, vaultId: vault, itemId: id, json: saved.itemJson, revision: saved.revision)
        return saved.itemJson
    }

    /// For a password a site's form already holds: it is sealed on this iPhone first and goes from there into the vault with
    /// whatever still waited for that login, so a write that fails loses nothing. Returns the id of the login that has it. Throws
    /// `AFNotSaved`; when Turn on sync erased the offline vault meanwhile, nothing is kept. `asked`: false for a request that must
    /// not ask the person (`UnsavedLogins.keep`).
    func saveOrKeep(_ s: PassSession, asked: Bool = true) throws -> String {
        let had = UnsavedLogins.ids()
        let login = UnsavedLogins.keep(session: s, vaultId: vault, itemId: id, json: json, before: base, asked: asked)
        do {
            if let login { return try UnsavedLogins.write(session: s, vaultId: vault, login: login) }
            try save(s)
            return id
        } catch {
            guard s.isLocal(), !localExists(storage: GroupStorage.shared) else { throw AFNotSaved(cause: error, vault: vault, login: login) }
            // Its key went with the vault, so Pass could never save what was kept just now.
            for e in UnsavedLogins.list(session: s) where !had.contains(e.id) { UnsavedLogins.forget(e.id) }
            throw AFNotSaved(cause: error, vault: vault, login: nil, erased: true)
        }
    }
}

struct AFNotSaved: Error {
    let cause: Error
    /// The login it is kept for, sealed on this iPhone and written later (`UnsavedLogins`); nil: it is not kept.
    let vault: String, login: String?
    /// The offline vault it was for is gone.
    var erased = false
    var kept: Bool { login != nil }
}

/// Which login a sign-up was just saved as. iOS sends more than one save request for one sign-up (the password sits in two
/// fields, or a generated password is filled and then submitted), each to a fresh, locked extension. The marker only says which
/// login to look at: the vault is opened and its stored password compared before anything is called saved (147).
/// The key is the site (not the page: a submit can move on to another path) and the password. Kept for 10 minutes in the
/// keychain, on this device only, as salted SHA-256 hashes and the login's ids, never the password or a user name. Expired
/// entries go on every call.
enum SaveMarker {
    static let ttl: TimeInterval = 600
    typealias Store = AutoFillModel.GeneratedLedger.Store
    static let keychain = AutoFillModel.GeneratedLedger.KeychainStore(service: "io.beebeeb.pass.save-marker")

    private struct Entry: Codable {
        let at: TimeInterval
        /// The user name the login holds, and the one the request carried: the form can change it. Hashes, "" for none.
        var user: String
        var asked: String
        let unasked: Bool
        let vault: String, id: String
    }
    private struct Book: Codable {
        var salt = UUID().uuidString
        var entries: [String: Entry] = [:]
    }

    struct Hit {
        /// The login has a user name.
        let named: Bool
        /// The request has the user name of the saved login or of the request that saved it, or none.
        let same: Bool
        /// Saved without asking: a generated password, before the site told whose it is.
        let unasked: Bool
        let vault: String, id: String
    }

    static func digest(salt: String, origin: String, password: String) -> String {
        let text = [salt, origin.lowercased(), password].joined(separator: "\n")
        return SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// The site a request's service identifier stands for: scheme, host and port of a web address, else the identifier itself.
    private static func site(_ identifier: String) -> String { Site.page(of: identifier)?.origin ?? identifier }

    /// The user name's hash is bound to the site and the password, so it cannot be tried on its own. "" for no user name.
    private static func userDigest(salt: String, site: String, password: String, user: String) -> String {
        let u = user.trimmingCharacters(in: .whitespaces).lowercased()
        return u.isEmpty ? "" : digest(salt: salt, origin: site, password: password + "\n" + u)
    }

    /// The live entries; expired ones are removed from the store here.
    private static func open(_ store: Store, now: Date) -> Book {
        guard let d = store.load() else { return Book() }
        guard var book = try? JSONDecoder().decode(Book.self, from: d) else { store.save(nil); return Book() }
        let count = book.entries.count, t = now.timeIntervalSince1970
        book.entries = book.entries.filter { t - $0.value.at < ttl && $0.value.at <= t + 5 }
        if book.entries.count != count { write(book, store) }
        return book
    }

    private static func write(_ book: Book, _ store: Store) { store.save(book.entries.isEmpty ? nil : try? JSONEncoder().encode(book)) }

    /// `user`: the user name the saved login holds; `asked`: the request's. The same login marked again without one keeps its own.
    static func mark(origin: String, password: String, user: String = "", asked: String = "", unasked: Bool = false,
                     vault: String = "", id: String = "", now: Date = Date(), in store: Store = keychain) {
        guard !password.isEmpty else { return }
        var book = open(store, now: now)
        let site = site(origin), k = digest(salt: book.salt, origin: site, password: password)
        func hash(_ u: String) -> String { userDigest(salt: book.salt, site: site, password: password, user: u) }
        var e = Entry(at: now.timeIntervalSince1970, user: hash(user), asked: hash(asked), unasked: unasked, vault: vault, id: id)
        if let had = book.entries[k], had.vault == vault, had.id == id {
            if e.user.isEmpty { e.user = had.user }
            if e.asked.isEmpty { e.asked = had.asked }
        }
        // The login has this password now: what was marked for its earlier ones is over.
        if !id.isEmpty { book.entries = book.entries.filter { $0.value.vault != vault || $0.value.id != id } }
        book.entries[k] = e
        write(book, store)
    }

    static func saved(origin: String, password: String, user: String = "", now: Date = Date(), in store: Store = keychain) -> Hit? {
        guard !password.isEmpty else { return nil }
        let book = open(store, now: now), site = site(origin)
        guard let e = book.entries[digest(salt: book.salt, origin: site, password: password)] else { return nil }
        let name = userDigest(salt: book.salt, site: site, password: password, user: user)
        return Hit(named: !e.user.isEmpty, same: name.isEmpty || name == e.user || name == e.asked, unasked: e.unasked, vault: e.vault, id: e.id)
    }

    /// Every start of the extension: expired entries go, and so does what earlier builds left in the app group's UserDefaults.
    static func tidy() {
        _ = open(keychain, now: Date())
        guard let d = UserDefaults(suiteName: GroupStorage.groupId) else { return }
        for k in ["savemarker.v1", "savemarker.v2", "savemarker.salt.v1"] where d.object(forKey: k) != nil { d.removeObject(forKey: k) }
    }
}

enum AFSaveDraft {
    /// The new-login form as the request prefills it: title (the request's, else the site), user name, password, website
    /// (the page; none for an untrusted identifier) and, for an app with no website, its App ID in `apps`.
    static func draft(req: AFSaveRequest, page: SitePage, app: AppPage?, vaultId: String?, now: Int64) -> Draft {
        let raw = AutoFillModel.newLoginItem(req: req, page: page, app: app, now: now)
        var d = EditorDraft.make(raw: raw, itemId: newId(), revision: 0, vaultId: vaultId)
        d.isNew = true
        d.storedType = "login"
        if d.urls.isEmpty { d.urls = [""] }
        return d
    }
}

/// What the save from the item form does once the typed login is sealed and the server's word is in: write it as it is (`go`), leave
/// the sheet to show what follows (`stop`: a question, a kept password, or it was closed), or the sheet already shows Saved (`saved`).
enum AFEditorGate { case go, stop, saved }

/// The host of the form inside the extension: the open session, the vaults, and the write.
@MainActor
final class AFEditorHost: ObservableObject, EditorBackend {
    @Published var error: String?
    let editorVaults: [VaultInfo]
    let editorSelectedVaultId: String?
    let editorSession: PassSession
    /// Asked before the write (`startNew`): seals the typed login and answers what the vault has now says about it.
    private let gate: @MainActor (AFWrite, Draft) async -> AFEditorGate
    /// `onWritten` is called the moment the login is in the vault and starts what follows it (the last use, the QuickType list);
    /// `onSaved` comes right after it and does not wait for that work.
    private let onWritten: @MainActor (AFWritten) async -> Void, onSaved: (AFWritten) -> Void
    /// The write failed and the login is kept sealed on this iPhone, or its vault is gone; the form's password goes along.
    private let onKept: (AFNotSaved, String) -> Void
    /// True once the item is written: the form's own close afterwards must not cancel the request.
    private(set) var saved = false

    init(session: PassSession, vaults: [VaultInfo], selected: String?,
         gate: @escaping @MainActor (AFWrite, Draft) async -> AFEditorGate,
         onWritten: @escaping @MainActor (AFWritten) async -> Void, onSaved: @escaping (AFWritten) -> Void,
         onKept: @escaping (AFNotSaved, String) -> Void) {
        editorSession = session; editorVaults = vaults; editorSelectedVaultId = selected
        self.gate = gate; self.onWritten = onWritten; self.onSaved = onSaved; self.onKept = onKept
    }

    var editorChoosesVault: Bool { true }
    var editorSyncs: Bool { !localExists(storage: GroupStorage.shared) }
    var editorCanScan: Bool { false }   // the camera is not for an extension: the secret is pasted
    func editorScanner(_ onCode: @escaping (String) -> Void) -> AnyView? { nil }
    func editorTotp(_ secret: String) -> TotpState? { try? totpState(secretOrUri: secret, unixSecs: UInt64(Date().timeIntervalSince1970)) }
    nonisolated static var editorConflictCopy: String { String(localized: "This item was changed on another device too. Your edit is kept; check it and save again.") }

    func editorSave(_ d: Draft) async -> Bool {
        guard let vault = d.vaultId ?? editorSelectedVaultId else {
            error = String(localized: "No vault of your own to save the login in.")
            return false
        }
        let raw = EditorDraft.stored(d, now: Int64(Date().timeIntervalSince1970 * 1000))
        guard let data = try? JSONSerialization.data(withJSONObject: raw), let json = String(data: data, encoding: .utf8) else {
            error = String(localized: "Couldn't save this item. Your edit is kept here; try again.")
            return false
        }
        let s = editorSession, write = AFWrite(vault: vault, id: d.itemId, title: d.title, json: json)
        error = nil
        switch await gate(write, d) {
        case .go: break
        case .stop: return false
        case .saved: saved = true; return true
        }
        let result: Result<String, Error> = await Task.detached(priority: .userInitiated) {
            Result { try write.saveOrKeep(s) }
        }.value
        switch result {
        case .failure(let e):
            if let e = e as? AFNotSaved, e.kept || e.erased {
                let i = CredentialFields.passwordIndex(names: d.fields.map(\.name), kinds: d.fields.map(\.kind), type: d.type)
                onKept(e, i.map { d.fields[$0].value } ?? "")
            } else { error = AppModelMessage.text(e) }
            return false
        case .success(let id):
            LastSaveVault.remember(vault)
            // What the "Saved" moment shows: the title and user name as saved (never the password).
            let w = AFWritten(vault: vault, id: id, title: d.title, user: d.fields.first { $0.name.lowercased() == "username" }?.value ?? "")
            saved = true
            await onWritten(w)
            onSaved(w)
            return true
        }
    }
}

/// The sheet body of the save step `.form`: the app's form, Cancel top left and Save top right (its own toolbar).
struct AFSaveFormView: View {
    @EnvironmentObject var m: AutoFillModel
    let host: AFEditorHost
    let draft: Draft

    var body: some View {
        EditorForm<AFEditorHost>(draft: draft)
            .environmentObject(host)
            .environment(\.closeEditor) { if !host.saved { m.close() } }
    }
}
