import SwiftUI
import UIKit
import os

// PI-07 .. PI-07i, PI-20: add and edit a login, note, card or identity, with custom fields and a TOTP secret.
// Logic stays in the crates: saving goes through the uniffi session (seal + PUT), the code check through totpState.

extension AppModel {
    typealias StoredCopy = EditorStoredCopy

    nonisolated static func storedCopy(session s: PassSession, vaultId: String, itemId: String) throws -> StoredCopy? {
        try EditorStore.storedCopy(session: s, vaultId: vaultId, itemId: itemId)
    }

    /// The stored item with its revision (favorite, passkey delete, item delete).
    func draft(for row: VaultItem) async -> Draft? {
        let s = session, vault = row.vaultId, id = row.id
        guard let got = await runDetached({ try Self.storedCopy(session: s, vaultId: vault, itemId: id) }), let c = got else { return nil }
        return EditorDraft.make(raw: c.raw, itemId: id, revision: c.revision, vaultId: vault)
    }

    static func newDraft(_ k: NewKind) -> Draft { EditorDraft.new(k) }

    /// Seals and saves through the session into the draft's vault, then reloads the list. True on success.
    func save(_ d: Draft) async -> Bool {
        // A failed save always says why (91): these two used to return false with no message.
        guard let vault = d.vaultId ?? ownVaultId else {
            error = String(localized: "Couldn't save: no vault is open. Your edit is kept here; open a vault and try again.")
            return false
        }
        // Hidden by travel mode or gone since the form opened: it never goes into another vault instead.
        if d.isNew, !vaults.contains(where: { $0.id == vault }) {
            error = String(localized: "Couldn't save: the vault for this item is not on this iPhone now. Your edit is kept here.")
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
        if base != nil, !localUnlocked { pushSharesLater(s, vault: vault, item: id) }
        return true
    }

    /// After a save of an item: whoever it was shared with one by one gets the new version. Best effort, nobody waits for it:
    /// the item itself is saved, and its next save sends the copies again.
    private func pushSharesLater(_ s: PassSession, vault: String, item: String) {
        let bg = BackgroundWork.begin("pass-share-copies")
        Task {
            await Task.detached(priority: .utility) { _ = try? s.pushItemShares(vaultId: vault, itemId: item) }.value
            BackgroundWork.end(bg)
        }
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

    /// Says why an action without a page of its own failed. It waits until the question it came from has closed: nothing can be
    /// presented over a sheet that is on its way out. A lock in between has its own words.
    func tell(_ done: Bool) async {
        guard !done, let why = error else { return }
        try? await Task.sleep(for: .milliseconds(600))
        if stage == .unlocked { actionFailed = why }
    }

    func undoTrash(_ p: UndoToast.Pending) async {
        UndoToast.shared.clear()
        let s = session
        guard await runDetached({ try s.restoreItem(vaultId: p.vaultId, itemId: p.itemId, baseRevision: p.revision) }) != nil else { return }
        await loadItems()
    }

    func runDetached<T>(_ work: @escaping @Sendable () throws -> T) async -> T? {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { failed(error); return nil }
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

/// PI-07g: the new-item sheet. A type list first; each type opens the editor for that type (PI-07 / PI-07l).
struct NewItemFlow: View {
    @EnvironmentObject private var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    /// The vault the person opened or picked; nil: one of their own.
    let vault: String?
    /// The vault as it was at the choice of a type. The form stays with it when the selected vault changes.
    @State private var into: String?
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
                if vault == nil, app.ownVaultId == nil, !app.busy {
                    Section {
                        Text("None of your own vaults is on this iPhone now. To add an item to a shared vault, open that vault in Vaults first.")
                            .font(.subheadline).foregroundStyle(t.textSecondary).accessibilityIdentifier("new-no-vault")
                    }
                } else {
                Section {
                    ForEach(NewKind.allCases) { k in
                        Button { into = vault ?? app.ownVaultId; path = [k] } label: {
                            HStack(spacing: 12) {
                                Image(systemName: k.icon).rotationEffect(.degrees(k.icon == "key" ? -45 : 0))
                                    .foregroundStyle(t.textSecondary).frame(width: tile, height: tile)
                                    .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(Self.name(k)).font(.body).foregroundStyle(t.text)
                                    Text(Self.blurb(k)).font(.subheadline).foregroundStyle(t.textSecondary).fitLines(2)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                            }
                        }.accessibilityIdentifier("new-\(k.rawValue)")
                    }
                } footer: {
                    Text(app.localUnlocked ? "Anything you add is encrypted on this iPhone. Passkeys are saved by the sites that ask for them."
                                           : "Anything you add is encrypted on this iPhone before it syncs. Passkeys are saved by the sites that ask for them.")
                }
                }
            }
            .navigationTitle("New item").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.foregroundStyle(t.text).accessibilityIdentifier("new-cancel") } }
            .navigationDestination(for: NewKind.self) { [into] in NewEditor(initial: $0, vault: into) }
        }
        .environment(\.closeEditor) { dismiss() }
        .paywallAboveSheet()
    }
}

/// The editor of a new item: the same Form; its type picker switches the draft and keeps what was typed.
private struct NewEditor: View {
    let initial: NewKind
    let vault: String?
    private var draft: Draft { var d = AppModel.newDraft(initial); d.vaultId = vault; return d }
    var body: some View { ItemEditor(draft: draft).navigationBarBackButtonHidden(true) }
}


extension AppModel: EditorBackend {
    var editorVaults: [VaultInfo] { vaults }
    var editorSelectedVaultId: String? { ownVaultId }
    var editorChoosesVault: Bool { false }
    var editorSession: PassSession { session }
    func editorTotp(_ secret: String) -> TotpState? { totp(secret) }
    func editorSave(_ d: Draft) async -> Bool { await save(d) }
    var editorCanScan: Bool { true }
    var editorSyncs: Bool { !localUnlocked }
    func editorScanner(_ onCode: @escaping (String) -> Void) -> AnyView? { AnyView(ScanView(onCode: onCode)) }
    nonisolated static var editorConflictCopy: String { conflictCopy }
    var editorSignedOutCopy: String? { readOnly || !localUnlocked && store.sessionEnded ? Self.sessionEndedCopy : nil }
    func editorRefusedNotice() -> AnyView? { error == Self.planExpiredCopy ? AnyView(PlanRefusedNotice()) : nil }
    func editorRefused(_ e: Error) -> Bool {
        guard Self.message(e) == Self.planExpiredCopy else { return false }
        error = Self.planExpiredCopy
        return true
    }
}

/// PI-07 / 07f / 07k / 07l / 07m: the editor for a new or an existing item. The form itself is `EditorForm` (ItemEditorForm.swift,
/// shared with the AutoFill extension); this is the app's, over AppModel.
struct ItemEditor: View {
    let draft: Draft
    var warmUp = false
    init(draft: Draft, warmUp: Bool = false) { self.draft = draft; self.warmUp = warmUp }
    var body: some View { EditorForm<AppModel>(draft: draft, warmUp: warmUp) }
    static func websiteError(_ raw: String) -> String? { EditorForm<AppModel>.websiteError(raw) }
}
