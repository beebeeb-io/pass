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
}

/// 130: iOS can send the same save request twice for one sign-up (the password sits in two fields), each to a fresh, locked
/// extension. After a save the model leaves a marker here, so the duplicate completes without a sheet or a second Face ID.
/// The user name is not part of the key (one request may carry none, the other a name). Only a salted SHA-256 of origin + password and a time are kept (app group UserDefaults, 2 minutes): never the password.
enum SaveMarker {
    nonisolated static let ttl: TimeInterval = 120
    nonisolated static let key = "savemarker.v1"
    nonisolated static let saltKey = "savemarker.salt.v1"
    nonisolated private static func defaults() -> UserDefaults? { UserDefaults(suiteName: GroupStorage.groupId) }

    nonisolated private static func salt(_ d: UserDefaults) -> String {
        if let s = d.string(forKey: saltKey) { return s }
        let s = UUID().uuidString
        d.set(s, forKey: saltKey)
        return s
    }

    nonisolated static func digest(salt: String, origin: String, password: String) -> String {
        let text = [salt, origin.lowercased(), password].joined(separator: "\n")
        return SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    nonisolated private static func live(_ d: UserDefaults, now: Date) -> [String: Double] {
        let all = (d.dictionary(forKey: key) as? [String: Double]) ?? [:]
        return all.filter { now.timeIntervalSince1970 - $0.value < ttl && $0.value <= now.timeIntervalSince1970 + 5 }
    }

    nonisolated static func mark(origin: String, password: String, now: Date = Date(), in d: UserDefaults? = defaults()) {
        guard let d, !password.isEmpty else { return }
        var e = live(d, now: now)
        e[digest(salt: salt(d), origin: origin, password: password)] = now.timeIntervalSince1970
        d.set(e, forKey: key)
    }

    nonisolated static func isRecent(origin: String, password: String, now: Date = Date(), in d: UserDefaults? = defaults()) -> Bool {
        guard let d, !password.isEmpty else { return false }
        return live(d, now: now)[digest(salt: salt(d), origin: origin, password: password)] != nil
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

/// The host of the form inside the extension: the open session, the vaults, and the write.
@MainActor
final class AFEditorHost: ObservableObject, EditorBackend {
    @Published var error: String?
    let editorVaults: [VaultInfo]
    let editorSelectedVaultId: String?
    let editorSession: PassSession
    private let onSaved: () -> Void
    /// True once the item is written: the form's own close afterwards must not cancel the request.
    private(set) var saved = false
    /// What the "Saved" moment shows: the title and user name as saved (never the password).
    private(set) var savedTitle = "", savedUser = ""

    init(session: PassSession, vaults: [VaultInfo], selected: String?, onSaved: @escaping () -> Void) {
        editorSession = session; editorVaults = vaults; editorSelectedVaultId = selected; self.onSaved = onSaved
    }

    var editorChoosesVault: Bool { true }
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
        let s = editorSession, id = d.itemId
        error = nil
        let result: Result<Void, Error> = await Task.detached(priority: .userInitiated) {
            Result { _ = try s.saveItemMerged(vaultId: vault, itemId: id, itemJson: json) }
        }.value
        switch result {
        case .failure(let e):
            error = AppModelMessage.text(e)
            return false
        case .success:
            LastSaveVault.remember(vault)
            await PasskeyIdentities.sync(session: s)   // QuickType offers the new login
            saved = true
            savedTitle = d.title
            savedUser = d.fields.first { $0.name.lowercased() == "username" }?.value ?? ""
            onSaved()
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
