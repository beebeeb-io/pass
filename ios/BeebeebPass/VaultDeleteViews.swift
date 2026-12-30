import BeebeebWide
import SwiftUI

/// Delete a vault (Guus on TestFlight 2069): from the Vaults row (swipe and context menu) and the bottom of the vault
/// editor. Core's `deleteOwnedVault` applies the rules (owner only, never the last vault the account owns) and deletes
/// the vault with every item in it in one call: on Beebeeb (so every signed-in device) or, offline, on this iPhone.
/// A vault shared with this account is not deleted but left (`leaveSharedVault`).
enum VaultDeletion {
    /// Why a vault offers no Delete.
    enum Block: Equatable { case shared, lastVault }

    /// Owned: the role listVaults gives is owner (an offline vault lists as owner, nil before it is known).
    static func owned(_ v: VaultInfo) -> Bool { v.role == nil || v.role == "owner" }

    static func block(_ v: VaultInfo, in vaults: [VaultInfo]) -> Block? {
        if !owned(v) { return .shared }
        if vaults.filter(owned).count < 2 { return .lastVault }
        return nil
    }

    static func explain(_ b: Block) -> String {
        switch b {
        case .shared: return String(localized: "This vault is shared with you. Only its owner can delete it; you can leave it.")
        case .lastVault: return String(localized: "This is your only vault. New items need a vault to go in, so create another vault before you delete this one.")
        }
    }

    /// Where the delete reaches, for the confirmation.
    static func reach(local: Bool) -> String {
        local ? String(localized: "It is deleted on this \(BBDevice.word).")
              : String(localized: "It is deleted on this \(BBDevice.word) and on Beebeeb, so on every device signed in to your account.")
    }

    static var keyEntryCopy: String { String(localized: "This vault holds your Beebeeb Pass entry with your 12 words, so it can't be deleted.") }

    /// Core's refusal codes in words; anything else goes through AppModel.message.
    static func message(_ e: Error) -> String {
        if case PassFfiError.Failed(let m) = e {
            if m == "last_vault" { return explain(.lastVault) }
            if m == "not_owner" { return explain(.shared) }
            if m.contains("key_entry_protected") { return keyEntryCopy }
            if m == "vault_not_found" { return String(localized: "This vault is no longer there. It may have been deleted on another device.") }
        }
        if case PassFfiError.Conflict = e {
            return String(localized: "This vault changed on another device while deleting. Nothing was deleted; try again.")
        }
        return AppModel.message(e)
    }
}

extension AppModel {
    /// Deletes `v` with all its items. Returns nil when it is gone, else why nothing was deleted.
    func deleteVault(_ v: VaultInfo) async -> String? {
        let job = LongJob.begin("pass-delete-vault"); defer { LongJob.end(job) }
        let s = session, id = v.id
        let err: String? = await Task.detached(priority: .userInitiated) {
            do { try s.deleteOwnedVault(vaultId: id); return nil } catch { return VaultDeletion.message(error) }
        }.value
        // Refused or failed: nothing changed, but the list may be stale (deleted elsewhere): reload either way.
        await afterVaultGone(id)
        return err
    }

    /// Leaves a vault shared with this account. Returns nil on success.
    func leaveVault(_ v: VaultInfo) async -> String? {
        let s = session, id = v.id
        let err: String? = await Task.detached(priority: .userInitiated) {
            do { try s.leaveSharedVault(vaultId: id); return nil } catch { return AppModel.message(error) }
        }.value
        if err == nil { await afterVaultGone(id) }
        return err
    }

    /// The vault was deleted or left here: Home and Search fall back to All vaults, the Vault tab to the first vault of their own.
    private func afterVaultGone(_ id: String) async {
        let index = VaultIndex.shared
        if index.scope == .vault(id) { index.scope = .all }
        if selected?.id == id { selected = nil; items = []; leftMarker = nil }
        await loadVaults()
        await index.refresh(app: self)
        await HealthStore.shared.refresh(app: self)
    }
}

/// The two-step confirmation and the call, attached to a screen that sets `target`. A vault with items needs its name
/// (or DELETE) typed in a second step, as Erase all items does. `onDone` runs after the vault is gone.
struct VaultDeleteFlow: ViewModifier {
    @EnvironmentObject private var app: AppModel
    @Binding var target: VaultInfo?
    var onDone: () -> Void = {}
    @State private var asking: VaultInfo?
    @State private var typing: VaultInfo?
    @State private var typed = ""
    @State private var working = false
    @State private var failure: String?
    @State private var failedLeave = false
    @State private var gate: IdentityRequest?
    @State private var typedGate: IdentityRequest?

    private func count(_ v: VaultInfo) -> Int { VaultIndex.shared.count(vault: v.id) }

    func body(content: Content) -> some View {
        content
            .onChange(of: target) { _, v in
                guard let v else { return }
                target = nil
                // Said before the questions; the core refuses it as well.
                if VaultDeletion.owned(v), VaultIndex.shared.all.contains(where: { $0.vaultId == v.id && $0.item.type == "account" }) {
                    failedLeave = false; failure = VaultDeletion.keyEntryCopy
                } else { asking = v }
            }
            .confirmationDialog(asking.map { dialogTitle($0) } ?? "", isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
                                titleVisibility: .visible, presenting: asking) { v in
                if VaultDeletion.owned(v) {
                    if count(v) == 0 {
                        Button("Delete Vault", role: .destructive) { gate = deleteGate(v) { await run(v) } }.accessibilityIdentifier("vault-delete-confirm")
                    } else {
                        Button("Continue…", role: .destructive) { typed = ""; typing = v }.accessibilityIdentifier("vault-delete-continue")
                    }
                } else {
                    Button("Leave Vault", role: .destructive) { Task { await run(v) } }.accessibilityIdentifier("vault-leave-confirm")
                }
                Button("Cancel", role: .cancel) {}
            } message: { v in Text(dialogMessage(v)) }
            .sheet(item: $typing) { v in typedConfirm(v).bbSheetSize() }
            .identityGate($gate)
            .alert(failedLeave ? "Could not leave the vault" : "Could not delete the vault", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK", role: .cancel) {}
            } message: { Text(failure ?? "") }
            .overlay {
                if working {
                    ProgressView().controlSize(.large).padding(24)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
                        .accessibilityIdentifier("vault-delete-working")
                }
            }
            .allowsHitTesting(!working)
    }

    private func dialogTitle(_ v: VaultInfo) -> String {
        VaultDeletion.owned(v) ? String(localized: "Delete \u{201C}\(v.name)\u{201D}?") : String(localized: "Leave \u{201C}\(v.name)\u{201D}?")
    }

    private func dialogMessage(_ v: VaultInfo) -> String {
        guard VaultDeletion.owned(v) else {
            return String(localized: "Its items leave this \(BBDevice.word) and your other devices. The owner keeps the vault and can invite you again.")
        }
        let n = count(v)
        let what = n == 0 ? String(localized: "The vault is empty.")
                          : bbPlural("The vault and all ^[\(n) item](inflect: true) in it, also those in Trash, are deleted.")
        return "\(what) \(VaultDeletion.reach(local: app.localUnlocked)) " + String(localized: "This cannot be undone.")
    }

    /// The second step for a vault with items: its name or DELETE, typed.
    private func typedConfirm(_ v: VaultInfo) -> some View {
        let s = typed.trimmingCharacters(in: .whitespaces)
        let matches = s == "DELETE" || s.caseInsensitiveCompare(v.name.trimmingCharacters(in: .whitespaces)) == .orderedSame
        return NavigationStack {
            Form {
                Section {
                    Text(bbPlural("This deletes the vault \u{201C}\(v.name)\u{201D} and all ^[\(count(v)) item](inflect: true) in it. \(VaultDeletion.reach(local: app.localUnlocked)) This cannot be undone."))
                }
                Section {
                    TextField(v.name, text: $typed).autocorrectionDisabled().textInputAutocapitalization(.never)
                        .accessibilityIdentifier("vault-delete-typed")
                } header: { Text("Type \u{201C}\(v.name)\u{201D} or DELETE to confirm") }
                Section {
                    Button(role: .destructive) { typedGate = deleteGate(v) { typing = nil; await run(v) } } label: {
                        Text(bbPlural("Delete Vault and ^[\(count(v)) Item](inflect: true)")).frame(maxWidth: .infinity).redWords()
                    }
                    .disabled(!matches).accessibilityIdentifier("vault-delete-typed-confirm")
                }
            }
            .navigationTitle("Delete vault?").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { typing = nil } } }
            .identityGate($typedGate)
        }
        .presentationDetents([.medium, .large])
    }

    /// Deleting an owned vault needs biometrics (no passcode) or the password first; leaving one does not.
    private func deleteGate(_ v: VaultInfo, _ then: @escaping @MainActor () async -> Void) -> IdentityRequest {
        .destructive("reauth-vault-delete", title: String(localized: "Delete vault?"),
                     reason: String(localized: "Delete \u{201C}\(v.name)\u{201D}")) { _ in await then() }
    }

    private func run(_ v: VaultInfo) async {
        guard !working else { return }
        working = true
        let err = VaultDeletion.owned(v) ? await app.deleteVault(v) : await app.leaveVault(v)
        working = false
        if let err { failedLeave = !VaultDeletion.owned(v); failure = err } else { onDone() }
    }
}

extension View {
    /// Asks, then deletes (or leaves) the vault put in `target`.
    func vaultDeleteFlow(_ target: Binding<VaultInfo?>, onDone: @escaping () -> Void = {}) -> some View {
        modifier(VaultDeleteFlow(target: target, onDone: onDone))
    }
}
