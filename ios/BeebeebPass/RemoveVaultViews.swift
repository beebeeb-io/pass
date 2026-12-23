import SwiftUI

/// PI-O70b / PI-O70c: "Remove this vault from this iPhone" for a local vault. The 12 words of the master key are checked
/// by the core (`remove_local_vault_from_device`): a wrong key touches nothing; the right one deletes the vault file,
/// attachments, device unlock secrets and snapshot. The Face ID Keychain item is cleared here on the Swift side
/// (the crate only knows the storage), then the app goes back to the first-run Welcome (PI-O01).
struct RemoveVaultView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @ObservedObject private var backup = BackupEngine.shared
    @State private var askCopies = false
    /// Confirmed with Face ID or the password, so the words come from the session.
    @State private var confirmedByGate = false
    @State private var words = Array(repeating: "", count: 12)
    @State private var wrong = false
    @State private var failure: String?
    @State private var working = false
    @State private var typed = ""
    /// Said when a paste of several words did not hold exactly 12 (nothing was filled), or the box text must be redrawn.
    @State private var pasteNote: String?
    @State private var boxGen = 0
    @State private var gate: IdentityRequest?
    @State private var phraseSheet = false
    @StateObject private var shares = ShareModel()
    @FocusState private var focus: Int?
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .callout) private var boxHeight: CGFloat = 38

    private var complete: Bool { !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }
    private var typedOK: Bool { typed.trimmingCharacters(in: .whitespaces) == "REMOVE" }
    /// The entry that holds the 12 words (Interfaces "Key entry": type "account", title "Beebeeb Pass").
    private var keyEntry: VaultItem? { app.items.first { $0.item.type == "account" } }
    private var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }.joined(separator: " ") }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                warning
                    .font(.body).foregroundStyle(t.textSecondary).accessibilityIdentifier("remove-vault-warning")
                if wrong { wrongBanner } else {
                    Text("Enter your master key to confirm. Paste all 12 into any box.").font(.subheadline).foregroundStyle(t.textSecondary)
                }
                // The system Paste control reads the clipboard without the "Allow Paste" prompt; the same all-12-or-none rule as the boxes.
                PasteButton(payloadType: String.self) { strings in
                    let text = strings.joined(separator: " ")
                    Task { @MainActor in spread(0, text) }
                }.labelStyle(.titleAndIcon).accessibilityIdentifier("remove-vault-paste")
                ErrorLine(text: pasteNote)
                whereAreTheWords
                // PI-O70b draws four rows of three; at the accessibility sizes a word does not fit a third of the
                // width, so the boxes stack in reading order and the screen scrolls.
                let columns = typeSize.isAccessibilitySize ? 1 : 3
                VStack(spacing: 8) {
                    ForEach(0..<(12 / columns), id: \.self) { r in
                        HStack(spacing: 8) { ForEach(0..<columns, id: \.self) { c in box(r * columns + c) } }
                    }
                }
                VStack(alignment: .leading, spacing: 8) {
                    Text("No words? Confirm it's you instead: type REMOVE, then use Face ID or this vault's password.")
                        .font(.subheadline).foregroundStyle(t.textSecondary)
                    TextField("REMOVE", text: $typed).font(.callout.monospaced())
                        .textInputAutocapitalization(.characters).autocorrectionDisabled()
                        .padding(.horizontal, 12).frame(height: boxHeight)
                        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                        .accessibilityLabel(Text("Type REMOVE")).accessibilityIdentifier("remove-vault-typed")
                }.padding(.top, Space.sm)
                ErrorLine(text: failure)
                Button { Task { await remove() } } label: {
                    ZStack {
                        if working { ProgressView().tint(.white) } else {
                            HStack(spacing: 8) { Image(systemName: "trash").accessibilityHidden(true); Text("Remove vault").font(.headline) }
                        }
                    }
                    .padding(.vertical, 6).frame(maxWidth: .infinity).frame(minHeight: 50).foregroundStyle(.white)
                    .background(Color(red: 0.93, green: 0.25, blue: 0.27).opacity((complete || typedOK) && !working ? 1 : 0.45), in: RoundedRectangle(cornerRadius: Radius.xl))
                }.disabled(!(complete || typedOK) || working).accessibilityIdentifier("remove-vault-confirm").padding(.top, Space.md)
            }.padding(.horizontal, 16).padding(.bottom, 30)
        }
        .scrollDismissesKeyboard(.interactively)
        .identityGate($gate)
        .deleteCopiesAsk(isPresented: $askCopies) { delete in
            Task { if confirmedByGate { await removeWithSession(deleteCopies: delete) } else { await removeWithWords(deleteCopies: delete) } }
        }
        .sheet(isPresented: $phraseSheet) { LocalPhraseSheet() }
        .background(t.surface).navigationTitle("Remove this vault").navigationBarTitleDisplayMode(.large)
        .onAppear { if focus == nil { focus = 0 } }
        .task { await backup.check() }
        #if DEBUG
        .task { await debugFill() }
        #endif
    }

    /// "The only copy" is said only while no backup of this vault is kept anywhere by Pass.
    private var warning: Text {
        switch backup.inCloud {
        case .current:
            return Text("This deletes the vault on this iPhone. Its backup in iCloud opens with your 12 words. You can keep that backup or delete it too.")
        case .outdated(let date):
            return Text("This deletes the vault on this iPhone. \(BackupCopy.outdated(date)) You can keep that backup or delete it too.")
        case .waiting:
            return Text("This deletes the vault on this iPhone. \(BackupCopy.waiting)")
        case .nothing:
            return Text("This deletes the only copy of this vault on this device. There is no account behind it, so nothing can bring it back.")
        }
    }

    /// Where the 12 words are kept, with a link to the entry (Settings > Master key while there is none).
    private var whereAreTheWords: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Your 12 words are in the Beebeeb Pass entry at the top of your vault, and in Settings > Master key.")
                .font(.subheadline).foregroundStyle(t.textSecondary).accessibilityIdentifier("remove-vault-hint")
            if let e = keyEntry {
                NavigationLink { FocusedItemView(row: e).environmentObject(shares) } label: {
                    Text("Open the Beebeeb Pass entry").font(.subheadline.weight(.semibold)).underline()
                }.accessibilityIdentifier("remove-vault-entry-link")
            } else {
                Button { phraseSheet = true } label: {
                    Text("Open Settings > Master key").font(.subheadline.weight(.semibold)).underline()
                }.accessibilityIdentifier("remove-vault-key-link")
            }
            Text("Exported backups open only with this vault's password or the 12 words.")
                .font(.subheadline).foregroundStyle(t.textSecondary).accessibilityIdentifier("remove-vault-backup-hint")
        }
    }

    private var wrongBanner: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: "exclamationmark.circle").font(.title3).foregroundStyle(t.red).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text("That master key doesn't open this vault").font(.callout.weight(.semibold))
                Text("Check the words against what you wrote down. Nothing was removed.").font(.callout).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.red.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier("remove-vault-wrong")
    }

    private func box(_ i: Int) -> some View {
        return HStack(spacing: 8) {
            Text(verbatim: "\(i + 1)").font(.caption.monospaced()).foregroundStyle(t.textQuaternary)
                .frame(minWidth: 18, alignment: .trailing).accessibilityHidden(true)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) })).id("\(i)-\(boxGen)")
                .font(.callout.monospaced()).textInputAutocapitalization(.never).autocorrectionDisabled()
                .submitLabel(i == 11 ? .go : .next).focused($focus, equals: i)
                .onSubmit { if i < 11 { focus = i + 1 } else if complete { Task { await remove() } } }
                .accessibilityLabel(Text("Word \(i + 1)", comment: "Label of one of the 12 master key boxes"))
                .accessibilityIdentifier("remove-word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(height: boxHeight)
        .background(focus == i ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl)
            .stroke(focus == i ? t.accentDeep : t.cardBorder, lineWidth: focus == i ? 1.5 : 0.5))
    }

    private func spread(_ i: Int, _ v: String) {
        if wrong { wrong = false }
        if pasteNote != nil, v.split(whereSeparator: { $0.isWhitespace }).count < 2 { pasteNote = nil }
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { words[i] = parts[0]; focus = i + 1; return }
        guard parts.count > 1 else { words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        // Several words at once is a paste: all 12 fill the 12 boxes from the first, or nothing changes and the screen says
        // why (a paste at box 5 used to fill only seven boxes, and one the clipboard prompt refused filled none, silently).
        guard parts.count == 12 else {
            pasteNote = String(localized: "That paste has \(parts.count) words. Paste all 12 at once; nothing was filled.", comment: "Master key paste, wrong count")
            boxGen += 1   // redraw the box with its own word, not the pasted text
            return
        }
        pasteNote = nil
        for (k, p) in parts.enumerated() { words[k] = p }
        focus = 11
    }

    /// Confirms, then asks about the iCloud copies (when there are any), then removes.
    private func remove() async {
        guard !working, !askCopies else { return }
        if !complete {
            guard typedOK else { return }
            focus = nil
            gate = .destructive("reauth-remove-vault", title: String(localized: "Remove this vault"),
                                reason: String(localized: "Remove this vault from this iPhone", comment: "Face ID prompt reason")) { _ in
                confirmedByGate = true; askCopies = true
            }
            return
        }
        focus = nil; confirmedByGate = false; askCopies = true
    }

    private func removeWithWords(deleteCopies: Bool) async {
        guard !working else { return }
        working = true; failure = nil; focus = nil
        defer { working = false }
        let w = phrase
        let result = await Task.detached(priority: .userInitiated) { RemoveVault.run(words: w) }.value
        switch result {
        case .removed: words = Array(repeating: "", count: 12); didRemove(deleteCopies: deleteCopies)
        case .wrongWords: wrong = true
        case .failed: failure = String(localized: "The vault could not be removed. Nothing was changed. Try again.")
        }
    }
}

extension RemoveVaultView {
    /// After the gate: the words come from the unlocked session, into the unchanged core call; never shown or kept.
    fileprivate func removeWithSession(deleteCopies: Bool) async {
        working = true; failure = nil
        defer { working = false }
        guard var w = try? app.session.localPhraseWords() else {
            failure = String(localized: "The vault could not be removed. Nothing was changed. Try again."); return
        }
        let joined = w.joined(separator: " "); w = []
        let result = await Task.detached(priority: .userInitiated) { RemoveVault.run(words: joined) }.value
        switch result {
        case .removed: typed = ""; didRemove(deleteCopies: deleteCopies)
        case .wrongWords, .failed: failure = String(localized: "The vault could not be removed. Nothing was changed. Try again.")
        }
    }
}

extension RemoveVaultView {
    /// The vault is gone: the backup stops, and only now do its copies go when that was chosen.
    fileprivate func didRemove(deleteCopies: Bool) {
        app.didRemoveLocalVault()
        Task {
            let backup = BackupEngine.shared
            await backup.vaultGone(deleteCopies: deleteCopies)
            if deleteCopies, backup.hasCopies { backup.deleteFailed = true }
        }
    }
}

enum RemoveVaultResult: Equatable { case removed, wrongWords, failed }

enum RemoveVault {
    /// The core call; on success the Face ID secret of the vault is cleared from the Keychain too.
    static func run(words: String, storage: LocalStorage = GroupStorage.shared, keyStore: KeyStore = KeyStore()) -> RemoveVaultResult {
        do { try removeLocalVaultFromDevice(storage: storage, words: words) }
        catch PassFfiError.Failed(let m) where m.contains("wrong_words") || m.contains("wrong_phrase") { return .wrongWords }
        catch { return .failed }
        keyStore.localFaceIdDisable()
        return .removed
    }
}

#if DEBUG
extension RemoveVaultView {
    /// DEBUG: `-BBDebugRemove wrong` types a made-up master key and submits it; `right` types the vault's own words and
    /// submits (the words are read in memory and never logged).
    fileprivate func debugFill() async {
        guard let mode = UserDefaults.standard.string(forKey: "BBDebugRemove") else { return }
        let demo = ["harbor", "maple", "quiet", "lantern", "orbit", "copper", "meadow", "ribbon", "atlas", "velvet", "thunder", "pebble"]
        try? await Task.sleep(nanoseconds: 1_500_000_000)
        if mode == "wrong" { words = demo; try? await Task.sleep(nanoseconds: 300_000_000); await remove() }
        else if mode == "right", let w = try? app.session.localPhraseWords() { words = w; await remove() }
        else if mode == "fill-demo" { words = Array(demo.prefix(8)) + Array(repeating: "", count: 4); focus = 8 }
    }
}

extension AppModel {
    /// DEBUG: `-BBDebugSeedItems 1` adds 3 logins to an empty local vault so the real check can count them.
    func debugSeedItems() async {
        guard UserDefaults.standard.bool(forKey: "BBDebugSeedItems"), localUnlocked, items.isEmpty, selected != nil else { return }
        for n in ["Northwind CRM", "Fabrikam Mail", "Contoso Bank"] {
            var d = AppModel.newDraft(.login); d.title = n
            _ = await save(d)
        }
    }
}
#endif
