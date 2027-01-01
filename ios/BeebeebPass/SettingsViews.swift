import BeebeebWide
import SwiftUI
import LocalAuthentication

/// Client-side settings the crates don't own (the web app keeps the same two in its local store):
/// the auto-lock preset (minutes) and the "never offer on" host list.
enum Prefs {
    static let autoLockChoices = [1, 5, 15, 30, 60, 240]   // = web AUTOLOCK_CHOICES
    static var autoLockMin: Int {
        get { let v = UserDefaults.standard.integer(forKey: "autoLockMin"); return autoLockChoices.contains(v) ? v : 15 }
        set { UserDefaults.standard.set(newValue, forKey: "autoLockMin") }
    }
    static var neverOffer: [String] {
        get { UserDefaults.standard.stringArray(forKey: "neverOffer") ?? [] }
        set { UserDefaults.standard.set(newValue, forKey: "neverOffer") }
    }
    static func label(_ m: Int) -> String {
        m < 60 ? bbPlural("After ^[\(m) minute](inflect: true)") : bbPlural("After ^[\(m / 60) hour](inflect: true)")
    }
    static func host(_ raw: String) -> String {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let r = s.range(of: "://") { s = String(s[r.upperBound...]) }
        s = String(s.prefix { $0 != "/" && $0 != "?" && $0 != "#" })
        return s.hasPrefix("www.") ? String(s.dropFirst(4)) : s
    }
}

/// A counted phrase as a plain String. `String(localized:)` does not apply `^[…](inflect: true)`; the attributed
/// loader does, and the string catalog can still give the key its plural forms per language.
func bbPlural(_ r: LocalizedStringResource) -> String { String(AttributedString(localized: r).characters) }

/// Locks the vault when the app comes back after longer than the auto-lock preset in the background.
struct AutoLockWatcher: ViewModifier {
    @EnvironmentObject var app: AppModel
    @Environment(\.scenePhase) private var phase
    @State private var left: Date?
    func body(content: Content) -> some View {
        content.onChange(of: phase) { _, p in
            if p == .background { if left == nil { left = Date() } }   // leaving again before the app was active: the time runs on
            else if p == .active, let l = left {
                left = nil
                if Date().timeIntervalSince(l) >= Double(Prefs.autoLockMin) * 60 { app.lock() }
            }
        }
    }
}

/// PI-15: Settings tab, an inset-grouped list under the large title.
struct SettingsView: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject private var router: PassRouter
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var avatar: CGFloat = 34
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var autoLock = Prefs.autoLockMin
    @State private var travel: Bool?
    @State private var weak: Int?
    @State private var vaultsSheet = false
    @State private var signOutAsk: SignOutAsk?
    @State private var autofillHowTo = false
    @EnvironmentObject var autofill: AutoFillStatus
    @State private var masterGate: IdentityRequest?
    /// The words travel with the sheet: set beside a flag, its first opening could still show the value of before.
    private struct MasterWords: Identifiable { let id = UUID(); let words: [String]?; let locked: Bool }
    @State private var masterWords: MasterWords?
    @State private var phraseGate = false
    @State private var faceSheet = false
    @State private var faceOn = false
    @State private var faceOffConfirm = false
    @State private var syncedOffConfirm = false
    @State private var faceGate: IdentityRequest?
    @Environment(\.openSync) private var openSync
    @State private var backupFile: SettingsSharedFile?
    /// Still known when the share sheet is swiped away.
    @State private var exportedFile: URL?
    @State private var backupErr: String?
    @State private var exporting = false
    @ObservedObject private var backup = BackupEngine.shared
    @StateObject private var backupCopies = BackupCopies()
    @State private var reads: ReadsRequest?
    @State private var keepAfter = false
    /// PI-O19 / PI-A57-words: the entry that holds the 12 words, when there is one; read off the main thread.
    @State private var wordsEntry: VaultItem?
    @State private var openEntry: VaultItem?
    @StateObject private var shares = ShareModel()
    #if DEBUG
    @State private var debugRemoveOpen = false
    #endif

    var body: some View {
        // The Go offline cover hangs on MainTabs: here it would close with the list that slides over a page, or at the hand-off to the
        // local vault, before the report, the new master key and Face ID steps (pass-apple-129f1).
        ZStack { if app.localUnlocked { localBody } else { accountBody } }
            .navigationTitle("Settings").navigationBarTitleDisplayMode(.large)
            .toolbarVisibility(.visible, for: .navigationBar)
            .readsGate($reads)
            // Turn on sync and Finish setup hang on MainTabs (`openSync`): the upload's end swaps localBody for accountBody, and
            // Open Pass closes Settings, each under the open sheet.
    }

    /// On whenever Face ID opens Pass. Without a password on this iPhone ("Continue as", another device) it is the only way in, so it can't be turned off there.
    @ViewBuilder private var faceIdRow: some View {
        let linked = app.isLinked
        let isOn = app.faceIdEnabled || linked && app.biometryAvailable
        Toggle(isOn: Binding(get: { isOn }, set: { on in
            // The account password first (as the offline vault's switch asks its own): a passcode holder could
            // otherwise enrol a face and bind a fresh Face ID secret to it.
            if on { faceGate = IdentityRequest(sheetId: "reauth-faceid", title: String(localized: "\(Biometry.word)"),
                                               message: String(localized: "Enter your account password to turn on \(Biometry.word). AutoFill and passkeys then open this vault with \(Biometry.move)."),
                                               button: String(localized: "Turn on \(Biometry.word)")) { _ in await app.enableFaceID(); await app.tell(app.faceIdEnabled) } }
            else { syncedOffConfirm = true }
        })) { iconLabel(Biometry.symbol, "Unlock with \(Biometry.word)") }
            .disabled(linked || !app.biometryAvailable && !isOn).accessibilityIdentifier("faceid-switch")
            .confirmationDialog("Turn off \(Biometry.word)?", isPresented: $syncedOffConfirm, titleVisibility: .visible) {
                Button("Turn off", role: .destructive) { app.disableFaceID() }.accessibilityIdentifier("faceoff-confirm")
                Button("Cancel", role: .cancel) {}
            } message: { Text("AutoFill and passkeys will no longer open this vault until you turn it on again.") }
        if !app.biometryAvailable && !isOn {
            Text("\(Biometry.word) is not set up on this \(BBDevice.word).").font(.footnote).foregroundStyle(t.textSecondary).accessibilityIdentifier("faceid-unavailable-reason")
        } else if linked {
            Text("This \(BBDevice.word) has no password for Pass, so \(Biometry.word) is how Pass opens here.").font(.footnote).foregroundStyle(t.textSecondary).accessibilityIdentifier("faceid-linked-reason")
        }
    }

    private var accountBody: some View {
        List {
            Section { SignInNewDeviceButton().listRowBackground(t.card) }
            Section {
                Button { vaultsSheet = true } label: { row("lock", "Vaults", app.vaults.count.formatted(), chevron: true) }
                    .buttonStyle(.plain).hoverEffect(.highlight)
                    .accessibilityIdentifier("settings-vaults")
                PassLink("settings:send") { SendLinksView() } label: { row("paperplane", "Send links", nil) }
                    .accessibilityIdentifier("settings-send")
                PassLink("settings:emergency") { EmergencyAccessView() } label: { row("person.badge.key", "Emergency access", nil) }
                    .accessibilityIdentifier("settings-emergency")
            } header: { head("Vaults and sharing") }
            Section {
                autoLockRow
                faceIdRow
                Button { app.lock() } label: { row("lock", "Lock now", nil) }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("lock")
                Button {
                    masterGate = .destructive("reauth-master-key", title: String(localized: "Master key"),
                                              reason: String(localized: "Show your master key", comment: "Face ID prompt reason"), here: true) { _ in
                        let found = app.entryWords
                        masterWords = MasterWords(words: found.words, locked: found.locked)
                    }
                } label: { row("key", "Master key", String(localized: "Show", comment: "Settings, Master key row: opens the 12 words"), chevron: true) }
                    .buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("settings-master-key")
                healthLink
                if app.mayWrite || travel != false {
                    PassLink("settings:travel") { TravelView { travel = $0 } } label: { row("airplane", "Travel mode", travel.map { $0 ? String(localized: "On") : String(localized: "Off") }) }
                        .accessibilityIdentifier("settings-travel")
                }
            } header: { head("Security") } footer: { Text("\(Biometry.word) also lets AutoFill and passkeys unlock this vault.").sectionText() }
            autofillSection
            // PI-15f Data: Import and Export, each its own screen (pass-ios-launch 02).
            Section {
                dataRows
            } header: { head("Data") }
            eraseSection
            #if DEBUG
            // pass-ios-launch 44 (18): DEBUG only, the two-simulator usage-sync proof. Make a login with a passkey in this
            // vault, and record a use of it (core PUTs it to /vaults/{id}/usage). Not in Release builds.
            Section {
                Button("Debug: add a passkey login") { Task { await app.debugAccountPasskey(use: false) } }.accessibilityIdentifier("debug-passkey-new")
                Button("Debug: use the passkey") { Task { await app.debugAccountPasskey(use: true) } }.accessibilityIdentifier("debug-passkey-use")
            }
            #endif
            // PI-O18: the Account row, Go offline and Sign out end the screen, in the Account section.
            Section {
                PassLink("settings:account") { AccountView() } label: {
                    HStack(spacing: 12) {
                        Text(verbatim: String(app.email.prefix(2)).uppercased()).font(.subheadline.weight(.semibold))
                            .frame(width: avatar, height: avatar).background(t.tile, in: Circle()).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Account")
                            Text(verbatim: app.email).font(.caption.monospaced()).foregroundStyle(t.textSecondary)
                                .accessibilityIdentifier("settings-email")
                        }
                    }
                }.accessibilityIdentifier("settings-account")
                Button { goLocal() } label: {
                    LabeledContent {
                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                            .accessibilityHidden(true)
                    } label: {
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Go offline")
                                Text("Keep a copy on this \(BBDevice.word) only").font(.subheadline).foregroundStyle(t.textSecondary)
                            }
                        } icon: { Image(systemName: "icloud.slash").foregroundStyle(Color.primary) }
                    }.foregroundStyle(.primary).contentShape(Rectangle())
                }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("settings-go-offline")
                Button { signOutAsk = SignOutAsk(keepCopy: app.syncStopped && !app.access.noCopy, entry: wordsEntry ?? SignOutWords.held(app)) } label: {
                    Label { Text("Sign out of Pass").foregroundStyle(t.redText) } icon: {
                        Image(systemName: "rectangle.portrait.and.arrow.right").foregroundStyle(Color.primary)
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("sign-out")
            } header: { head("Account") } footer: { Text("Go offline copies your own vaults to this \(BBDevice.word), then stops syncing here.").sectionText() }
        }
        .bbList(t).bbColumn(680)
        .onReceive(HealthStore.shared.$summary.dropFirst()) { if let s = $0 { weak = s.count("weak") } }   // changed on the page beside it
        .identityGate($faceGate)
        .identityGate($masterGate)
        .onChange(of: autoLock) { _, v in Prefs.autoLockMin = v }
        .bbSheet(isPresented: $vaultsSheet) { VaultsSheet().bbSheetSize() }
        .bbSheet(isPresented: $autofillHowTo, onDismiss: { Task { await autofill.refresh() } }) { AutoFillSetupView().bbList(t).presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.fraction(0.62), .large]).bbSheet(t).bbSheetSize() }
        .bbSheet(item: $masterWords) { AccountMasterKeySheet(words: $0.words, locked: $0.locked).bbSheetSize() }
        .bbSheet(item: $signOutAsk, onDismiss: { if keepAfter { keepAfter = false; goLocal() } }) { ask in
            SignOutSheet(ask: ask) { keep in
                keepAfter = keep; signOutAsk = nil
                if !keep { Task { await app.signOut() } }
            } seeWords: { seeWords($0) } cancel: { keepAfter = false; signOutAsk = nil }
            .bbSheetSize()
        }
        .navigationDestination(item: $openEntry) { e in
            FocusedItemView(row: e).environmentObject(shares)
        }
        .task {
            let s = app.session
            travel = try? await Task.detached { try s.travelState() }.value
            if let travel, app.session === s, app.stage == .unlocked { UnsavedLogins.noteTravel(travel) }
            await autofill.refresh()
            // The report Home and Health share; when there is none yet, `onReceive` above takes it as it comes.
            let index = VaultIndex.shared
            if let sum = HealthStore.shared.summary { weak = sum.count("weak") }
            else { Task { await HealthStore.shared.refreshIfNeeded(app: app, count: index.all.count, newest: index.all.lazy.map(\.item.updated).max() ?? 0) } }
            let entry = await SignOutWords.entry(app: app)
            wordsEntry = entry
        }
    }

    /// "1 site" / "n sites".
    private static func sites(_ n: Int) -> String { bbPlural("^[\(n) site](inflect: true)") }

    /// PI-S04 / PI-S05: Turn on AutoFill (Off/On from the system state).
    private var autofillSection: some View {
        Section {
            Button { autofillHowTo = true } label: { row("pencil", "Turn on AutoFill", autofill.isOn ? String(localized: "On") : String(localized: "Off"), chevron: true) }
                .buttonStyle(.plain).hoverEffect(.highlight)
                .accessibilityIdentifier("autofill-setup")
        } header: { head("Autofill") }
    }

    /// Data rows of both modes: Import and Export.
    @ViewBuilder private var dataRows: some View {
        if app.mayWrite {
            PassLink("settings:import") { ImportView(entry: .settings, model: router.importModel) } label: { row("square.and.arrow.down", "Import", nil) }
                .accessibilityIdentifier("settings-import")
            PassLink("settings:import-cleanup") { ImportCleanupView() } label: { row("trash", "Delete imported items…", nil) }
                .accessibilityIdentifier("settings-import-cleanup")
            PassLink("settings:duplicates") { DuplicatesView() } label: { row("square.on.square", "Find duplicates", nil) }
                .accessibilityIdentifier("settings-duplicates")
        }
        PassLink("settings:export") { ExportView() } label: { row("square.and.arrow.up", "Export", nil) }
            .accessibilityIdentifier("settings-export")
    }

    /// Danger zone: Erase all items (both modes), its own screen with a two-step confirm.
    @ViewBuilder private var eraseSection: some View {
        if app.mayWrite {
            Section {
                PassLink("settings:erase") { EraseItemsView() } label: {
                    Label { Text("Erase all items…").foregroundStyle(t.redText) } icon: {
                        Image(systemName: "trash.slash").foregroundStyle(Color.primary)
                    }
                }.accessibilityIdentifier("settings-erase")
            } header: { head("Danger zone") } footer: { Text("Deletes every item in all or one of your vaults, for good. The vaults stay.").sectionText() }
        }
    }

    private var healthLink: some View {
        PassLink("settings:health") { HealthView() } label: { row("heart", "Health", weak.map {
            $0 == 0 ? String(localized: "All good", comment: "Settings, Health row: no weak passwords")
                : String(localized: "\($0) weak", comment: "Settings, Health row: the number of weak passwords")
        }) }
            .accessibilityIdentifier("settings-health")
    }

    // MARK: local vault (po-i4): Settings without an account. Nearest frame PI-15; no PIN row, no sign-out.

    /// PI-O70 Sharing group: (identifier suffix, row title, icon, card title, card message).
    private static let syncAreas: [(id: String, rowId: String, title: LocalizedStringResource, icon: String, card: LocalizedStringResource, message: LocalizedStringResource)] = [
        ("Share", "locked-Share", "Shared with me", "person.2", "Sharing needs sync",
         "Items and vaults others share with you live in a Beebeeb account. Your vault stays encrypted; we still can't read it."),
        ("Send", "settings-send", "Send links", "paperplane", "Send links need sync",
         "Send links are made and kept in a Beebeeb account. Your vault stays encrypted; we still can't read it."),
        ("Emergency", "settings-emergency", "Emergency access", "person.badge.key", "Emergency access needs sync",
         "Emergency contacts are kept in a Beebeeb account. Your vault stays encrypted; we still can't read it."),
    ]

    private var localBody: some View {
        List {
            // PI-O08: the "Offline" line under the large title, then the Turn on sync card.
            Section {
                // pass-ios-launch 122: an account made here whose plan is not chosen yet shows with "Finish setup".
                if let pending = PendingAccount.email(in: app) {
                    PendingAccountRows(email: pending) { openSync(.finishSetup) }
                } else {
                Button { openSync(.turnOn) } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "icloud.slash").frame(width: 28).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Turn on sync")
                            Text("Use this vault on your other devices").font(.subheadline).foregroundStyle(t.textSecondary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                            .accessibilityHidden(true)
                    }.foregroundStyle(.primary).contentShape(Rectangle())
                }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("settings-turn-on-sync")
                }
            } header: {
                // Side by side as PI-O08 draws it; one under the other at the accessibility sizes, where the pair
                // does not fit the width.
                let line = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 8))
                line {
                    HStack(spacing: 4) { Image(systemName: "icloud.slash").accessibilityHidden(true); Text("Offline") }
                        .font(.caption.weight(.semibold)).foregroundStyle(t.textSecondary)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.tile, in: Capsule())
                    Text(verbatim: backupPlaceLine).font(.subheadline).foregroundStyle(t.textSecondary)
                }.textCase(nil).listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 8, trailing: 0))
                    .accessibilityElement(children: .combine).accessibilityIdentifier("settings-offline-line")
            }
            // PI-B03g: the offline vault's Backup section.
            Section {
                PassLink("settings:backup") { BackupSettingsView() } label: { row("cloud", "iCloud backup", backupValue) }
                    .accessibilityIdentifier("settings-icloud-backup")
                Button { exportBackup() } label: { row("square.and.arrow.up", "Export a backup", nil, chevron: !exporting) }
                    .buttonStyle(.plain).hoverEffect(.highlight).disabled(exporting)
                    .overlay(alignment: .trailing) { if exporting { ProgressView() } }
                    .accessibilityIdentifier("settings-export-backup")
                if backupErr != nil { ErrorLine(text: backupErr) }
                Button { OpenBackup.shared.pickFile() } label: { row("folder", "Open a backup", nil, chevron: true) }
                    .buttonStyle(.plain).hoverEffect(.highlight).disabled(exporting)   // it can replace the vault that is being written
                    .accessibilityIdentifier("settings-open-backup")
            } header: { head("Backup") }
            Section {
                autoLockRow
                // PI-S05: on asks for the password first (sheet), off asks to confirm, then removes the secret.
                Toggle(isOn: Binding(get: { faceOn }, set: { on in
                    if on { faceSheet = true } else { faceOffConfirm = true }
                })) { iconLabel(Biometry.symbol, "Unlock with \(Biometry.word)") }
                    .disabled(!app.biometryAvailable && !faceOn).accessibilityIdentifier("faceid-switch")
                    .onAppear { faceOn = app.localFaceIdOn() }
                    .confirmationDialog("Turn off \(Biometry.word)?", isPresented: $faceOffConfirm, titleVisibility: .visible) {
                        Button("Turn off", role: .destructive) { Task { _ = await app.localSetFaceID(on: false, password: ""); faceOn = app.localFaceIdOn() } }
                            .accessibilityIdentifier("faceoff-confirm")
                        Button("Cancel", role: .cancel) { faceOn = app.localFaceIdOn() }
                    } message: { Text("AutoFill and passkeys will no longer open this vault until you turn it on again.") }
                if !app.biometryAvailable && !faceOn {
                    Text("\(Biometry.word) is not set up on this \(BBDevice.word).").font(.footnote).foregroundStyle(t.textSecondary).accessibilityIdentifier("faceid-unavailable-reason")
                }
                Button { app.lock() } label: { row("lock", "Lock now", nil) }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("lock")
                Button { phraseGate = true } label: { row("key", "Master key", String(localized: "Show", comment: "Settings, Master key row: opens the 12 words"), chevron: true) }
                    .buttonStyle(.plain).hoverEffect(.highlight)
                    .accessibilityIdentifier("settings-recovery-phrase")
                healthLink
            } header: { head("Security").accessibilityIdentifier("settings-local-title") } footer: { Text("\(Biometry.word) also lets AutoFill and passkeys unlock this vault.").sectionText() }
            autofillSection
            Section {
                dataRows
            } header: { head("Data") }
            eraseSection
            Section {
                ForEach(Self.syncAreas, id: \.id) { a in
                    PassLink("settings:needs-\(a.id.lowercased())") {
                        NeedsSyncCard(area: a.title, title: a.card, icon: a.icon, message: a.message)
                    } label: { row(a.icon, a.title, String(localized: "Needs sync")) }
                        .accessibilityIdentifier(a.rowId)
                }
            } header: { head("Sharing") }
            Section {
                PassLink("settings:remove-vault", chevron: false) { RemoveVaultView() } label: {
                    Label { Text("Remove this vault from this \(BBDevice.word)").foregroundStyle(t.redText) } icon: {
                        Image(systemName: "trash").foregroundStyle(Color.primary)
                    }
                }.accessibilityIdentifier("settings-remove-vault")
            } footer: { Text("Asks for \(Biometry.word) or your password first. Exported backups are not touched.").sectionText() }
        }
        .bbList(t).bbColumn(680)
        .task(id: backup.status.reloadKey) { await backupCopies.reload() }
        .onChange(of: autoLock) { _, v in Prefs.autoLockMin = v }
        .bbSheet(isPresented: $vaultsSheet) { VaultsSheet().bbSheetSize() }
        #if DEBUG
        .defaultScrollAnchor(UserDefaults.standard.bool(forKey: "BBDebugScrollEnd") ? .bottom : .top)
        #endif
        .bbSheet(isPresented: $autofillHowTo, onDismiss: { Task { await autofill.refresh() } }) { AutoFillSetupView().bbList(t).presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.fraction(0.62), .large]).bbSheet(t).bbSheetSize() }
        .bbSheet(isPresented: $phraseGate) { LocalPhraseSheet().bbSheetSize() }
        .bbSheet(isPresented: $faceSheet, onDismiss: { faceOn = app.localFaceIdOn() }) { LocalFaceIdSheet().bbSheetSize() }
        #if DEBUG
        .task { await app.debugSeedItems(); if UserDefaults.standard.string(forKey: "BBDebugRemove") != nil || UserDefaults.standard.bool(forKey: "BBDebugRemoveOpen") { debugRemoveOpen = true } }
        .navigationDestination(isPresented: $debugRemoveOpen) { RemoveVaultView() }
        #endif
        .bbSheet(item: $backupFile, onDismiss: {   // also when the sheet is swiped away (F8)
            BackupExport.remove(exportedFile); exportedFile = nil
        }) { f in SettingsShareFile(url: f.url) { backupFile = nil } }
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
            await autofill.refresh()
            if let j = try? await Task.detached(operation: { try s.healthReport(vaultIds: ids) }).value { weak = HealthSummary(json: j).count("weak") }
        }
    }

    /// The line under the large title. Off says what Pass does, which stays true when the iPhone itself is backed up.
    private var backupPlaceLine: String {
        backup.status.isOn ? BackupCopy.placeNow(backup) : String(localized: "Not backed up by Pass")
    }

    /// PI-B03g: the last time iCloud confirmed, Off, or "Not backed up".
    private var backupValue: String {
        let last: Date?
        switch backup.status {
        case .off: return String(localized: "Off")
        case .failed: last = nil
        case .on(let l, _): last = l
        case .running: last = backupCopies.inCloud.first.map { BackupText.date(ms: $0.ms) }
        }
        return last.map(BackupText.when) ?? String(localized: "Not backed up")
    }

    private func exportBackup() {
        exporting = true; backupErr = nil
        let app = app, s = app.session
        Task {
            do {
                let url = try await BackupExport.write()
                // A lock closed this screen in the meantime, also when the vault is open again: nobody is left to share it.
                // Every lock of an offline vault ends its session object.
                if app.session !== s { BackupExport.remove(url) } else {
                    exportedFile = url
                    backupFile = SettingsSharedFile(url: url)
                }
            } catch { backupErr = BackupExport.message(error) }
            exporting = false
        }
    }

    /// Go offline needs a fresh sign-in while the plan has ended: the reads open for an hour then.
    private func goLocal() { reads = ReadsRequest(title: String(localized: "Go offline")) { app.goingOffline = true } }

    /// PI-A57-words: close the sheet first, then open the entry, which asks who you are before it shows the words.
    private func seeWords(_ entry: VaultItem) {
        SignOutWordsRequest.arm(entry.id)
        keepAfter = false; signOutAsk = nil
        Task {
            try? await Task.sleep(nanoseconds: 350_000_000)
            if width == .narrow { openEntry = entry } else { router.show(.item(entry, shares), in: router.tab) }
        }
    }

    /// PI-15 / PI-O08: the value in grey with a chevron, the choices in a menu.
    private var autoLockRow: some View {
        Menu {
            Picker("Auto-lock", selection: $autoLock) {
                ForEach(Prefs.autoLockChoices, id: \.self) { Text(verbatim: Prefs.label($0)).tag($0) }
            }
        } label: { row("clock", "Auto-lock", Prefs.label(autoLock), chevron: true) }
            .buttonStyle(.plain).tint(Color.primary).accessibilityIdentifier("autolock-picker")
    }
    /// Section header as the frames draw it: small capitals.
    private func head(_ title: LocalizedStringResource) -> some View { Text(title).font(.footnote).textCase(.uppercase).sectionText() }
    /// The row's icon is decoration: the title beside it says what the row is. Its identifier keeps the English key.
    private func iconLabel(_ icon: String, _ title: LocalizedStringResource) -> some View {
        Label { Text(title) } icon: { Image(systemName: icon).rotationEffect(.degrees(icon == "key" ? -135 : 0)).foregroundStyle(Color.primary)
            .accessibilityIdentifier("row-icon-\(title.key)") }
    }
    /// `value` is already localised by the caller (a count, a state word).
    private func row(_ icon: String, _ title: LocalizedStringResource, _ value: String?, chevron: Bool = false) -> some View {
        LabeledContent {
            HStack(spacing: 6) {
                if let value { Text(verbatim: value).foregroundStyle(t.textSecondary) }
                if chevron {
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                        .accessibilityHidden(true)
                }
            }
        } label: { iconLabel(icon, title) }.foregroundStyle(.primary).contentShape(Rectangle())
    }
}

/// Vaults sheet (PI-03h): the vaults of this account, switch and add.
struct VaultsSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var err: String?
    @State private var creating = false
    @State private var making = false
    @AppStorage("vault-type-filter") private var typeFilter = ""
    /// PI-03h row heights: 60 for a vault row (name over its count), 44 for Create a vault and each TYPES row.
    @ScaledMetric(relativeTo: .body) private var vaultRow: CGFloat = 60
    @ScaledMetric(relativeTo: .body) private var plainRow: CGFloat = 44
    /// Vaults I own that have other members (people icon); a vault shared with me is in `app.sharedVaultIds`.
    @State private var withMembers: Set<String> = []
    /// PI-03h vault row icon by kind: people for a vault shared with me or one of mine with other members, lock otherwise.
    private func icon(_ v: VaultInfo) -> String {
        app.sharedVaultIds.contains(v.id) || withMembers.contains(v.id) ? "person.2" : "lock"
    }
    private static let rowInsets = EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16)
    /// PI-03h TYPES: key = the `vault-type-filter` value ("" all, "passkey" an item with a passkey, else an item `type`).
    private static let types: [(key: String, title: LocalizedStringResource)] = [
        ("", "All types"), ("login", "Logins"), ("note", "Notes"), ("server", "Servers"),
        ("card", "Cards"), ("identity", "Identities"), ("passkey", "Passkeys")]
    private func count(_ key: String) -> Int {
        switch key {
        case "": return app.items.count
        case "passkey": return app.items.filter { !$0.item.passkeys.isEmpty }.count
        default: return app.items.filter { $0.item.type == key }.count
        }
    }
    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(app.vaults) { v in
                        Button {
                            app.pickedVaultId = v.id
                            app.selected = v
                            Task { await app.loadItems() }
                            dismiss()
                        } label: {
                            HStack(spacing: 12) {
                                Image(systemName: icon(v)).frame(width: 28).accessibilityHidden(true)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(verbatim: v.name)
                                    if v.id == app.selected?.id {
                                        Text("^[\(app.items.count) item](inflect: true)").font(.subheadline).foregroundStyle(t.textSecondary)
                                    }
                                }
                                Spacer()
                                if v.id == app.selected?.id { Image(systemName: "checkmark").foregroundStyle(.primary).accessibilityHidden(true) }
                            }.frame(minHeight: vaultRow).contentShape(Rectangle())
                        }.foregroundStyle(.primary).hoverEffect(.highlight).listRowInsets(Self.rowInsets).accessibilityIdentifier("vault-\(v.name)")
                            .accessibilityAddTraits(v.id == app.selected?.id ? .isSelected : [])
                    }
                    if app.mayWrite {
                        Button { creating.toggle() } label: {
                            HStack(spacing: 12) {
                                Image(systemName: "plus").frame(width: 28).accessibilityHidden(true)
                                Text("Create a vault"); Spacer()
                            }.frame(minHeight: plainRow).contentShape(Rectangle())
                        }.foregroundStyle(.primary).hoverEffect(.highlight).listRowInsets(Self.rowInsets).accessibilityIdentifier("create-a-vault")
                    }
                } header: { Text("Vaults").font(.footnote).textCase(.uppercase).sectionText() }
                Section {
                    ForEach(Self.types, id: \.key) { ty in
                        Button { typeFilter = ty.key } label: {
                            HStack(spacing: 12) {
                                Text(ty.title); Spacer()
                                Text(verbatim: count(ty.key).formatted()).font(.caption.monospaced()).foregroundStyle(t.textSecondary)
                                Image(systemName: "checkmark").foregroundStyle(.primary).opacity(typeFilter == ty.key ? 1 : 0)
                                    .accessibilityHidden(true)
                            }.frame(minHeight: plainRow).contentShape(Rectangle())
                        }.foregroundStyle(.primary).hoverEffect(.highlight).listRowInsets(Self.rowInsets).accessibilityIdentifier("type-filter-\(ty.key.isEmpty ? "all" : ty.key)")
                            .accessibilityAddTraits(typeFilter == ty.key ? .isSelected : [])
                    }
                } header: { Text("Types").font(.footnote).textCase(.uppercase).sectionText() }
                if creating {
                    Section {
                        TextField("Name", text: $name).accessibilityIdentifier("new-vault-name")
                        Button {
                            let s = app.session, n = name.trimmingCharacters(in: .whitespaces)
                            guard !making, !n.isEmpty else { return }
                            making = true
                            Task {
                                defer { making = false }
                                if let no = await Task.detached(operation: { s.newVaultRefusal() }).value { err = no; return }
                                err = nil
                                do { _ = try await Task.detached { try s.createVault(name: n, icon: "") }.value; name = ""; creating = false; await app.loadVaults(); app.saveWaitingAfterNewVault() }
                                catch { err = AppModel.message(error) }
                            }
                        } label: {
                            HStack(spacing: 8) {
                                if making { ProgressView() }
                                Text("Create vault")
                            }
                        }
                        .keyboardShortcut("s").disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || making).accessibilityIdentifier("create-vault")
                        ErrorLine(text: err)
                    }
                }
            }
            .bbList(t)
            .environment(\.defaultMinListRowHeight, plainRow)
            .listSectionSpacing(0)
            .task(id: app.vaults.map(\.id)) {
                let s = app.session, mine = app.vaults.map(\.id).filter { !app.sharedVaultIds.contains($0) }
                guard !app.localUnlocked else { return }
                withMembers = await Task.detached {
                    Set(mine.filter { id in ((try? s.members(vaultId: id)).flatMap { try? Decode.members($0) }?.count ?? 0) > 1 })
                }.value
            }
            .navigationTitle("Vaults and types").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.keyboardShortcut(.cancelAction).accessibilityIdentifier("vaults-done") } }
        }.presentationDetents([.fraction(0.62), .large]).bbSheet(t)
    }
}

/// What the sign-out sheet starts with: a sheet opened by `item` gets these values as they are at the press.
private struct SignOutAsk: Identifiable {
    let id = UUID()
    let keepCopy: Bool
    /// The entry that holds the 12 words, when there is one.
    let entry: VaultItem?
}

/// PI-O19: the sign-out confirm, a half sheet because it holds the keep-a-copy choice.
private struct SignOutSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var keepCopy: Bool
    /// Room for the whole list in a part of the screen; a small iPhone or larger text opens the sheet in full.
    private var roomy: Bool { UIScreen.main.bounds.height >= 750 && typeSize <= .xLarge }
    private let entry: VaultItem?
    /// The answer: true to keep a copy first, false to sign out.
    private let confirm: (Bool) -> Void
    private let seeWords: (VaultItem) -> Void
    private let cancel: () -> Void
    init(ask: SignOutAsk, confirm: @escaping (Bool) -> Void, seeWords: @escaping (VaultItem) -> Void, cancel: @escaping () -> Void) {
        _keepCopy = State(initialValue: ask.keepCopy)
        entry = ask.entry; self.confirm = confirm; self.seeWords = seeWords; self.cancel = cancel
    }
    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text(verbatim: keepCopy
                         ? String(localized: "This \(BBDevice.word) keeps an offline vault with its own password. Your vaults stay in your account.")
                         : app.signOutText(String(localized: "Your vault and keys are removed from this \(BBDevice.word). Your data stays encrypted on Beebeeb. To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device. Your other devices stay signed in.")))
                        .foregroundStyle(t.textSecondary)
                    if !keepCopy, let note = UnsavedLogins.signOutNote { Text(verbatim: note).accessibilityIdentifier("sign-out-unsaved") }
                    // PI-A57-words: the same line as the question, under the sentence. Nobody is signed out by it.
                    if let entry { SignOutWordsLink { seeWords(entry) } }
                }
                Section {
                    Toggle("Keep a copy on this \(BBDevice.word) as an offline vault", isOn: $keepCopy).accessibilityIdentifier("keep-copy")
                } footer: { Text("Vaults shared with you are not copied").sectionText() }
                Section {
                    Button(role: .destructive) { confirm(keepCopy) } label: {
                        (keepCopy ? Text("Continue") : Text("Sign out")).foregroundStyle(t.redText).frame(maxWidth: .infinity)
                    }.accessibilityIdentifier("confirm-sign-out")
                    Button { cancel() } label: { Text("Cancel").frame(maxWidth: .infinity) }
                        .keyboardShortcut(.cancelAction).accessibilityIdentifier("cancel-sign-out")
                }
            }
            .bbList(t)
            .navigationTitle("Sign out of Pass?").navigationBarTitleDisplayMode(.inline)
        }.presentationDetents(roomy ? [.fraction(0.72), .large] : [.large]).bbSheet(t)
    }
}

/// PI-26: travel mode.
struct TravelView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var on = false
    @State private var loaded = false
    @State private var fetching = false
    @State private var err: String?
    @State private var askPassword = false
    @State private var password = ""
    @State private var safe: Set<String> = []
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 30
    @Environment(\.dismiss) private var dismiss
    @Environment(\.closePage) private var closePage
    /// How many vaults went at the switch on this page. Nil: turned on earlier or elsewhere, so the number is not known.
    @State private var gone: Int?
    /// Turned off, but the list with the hidden vaults did not come from the server yet.
    @State private var backLater = false
    private var hidden: Int { gone ?? 0 }
    /// For the row beside this page.
    private let changed: (Bool) -> Void
    init(changed: @escaping (Bool) -> Void = { _ in }) { self.changed = changed }
    var body: some View {
        List {
            if on || app.mayWrite || backLater {
                Section {
                    Toggle(isOn: Binding(get: { on }, set: { v in
                        if v { Task { await set(true, token: nil) } } else { askPassword = true }
                    })) {
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Travel mode")
                                Text("Hide vaults you don't need while travelling").font(.subheadline).foregroundStyle(t.textSecondary)
                            }
                        } icon: {
                            Image(systemName: "airplane").font(.subheadline).foregroundStyle(Color.primary).frame(width: tile, height: tile)
                                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityIdentifier("row-icon-Travel mode")
                        }
                    }.disabled(!loaded || fetching || !on && !app.mayWrite).accessibilityIdentifier("travel-toggle")
                } footer: {
                    if backLater {
                        Text("Your vaults come back as soon as you're online.").sectionText().accessibilityIdentifier("travel-back-later")
                    }
                }
            }
            if on {
                Section {
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Image(systemName: "airplane").font(.subheadline).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Travel mode is on").font(.subheadline.weight(.semibold))
                            // Two keys: the verb and "They" change with the count; the second key takes the catalog's plural forms.
                            // Turned on earlier or on another device: the count is not known, the hidden ones are not in the list.
                            (hidden == 0 ? Text("It hides your vaults until you turn it off. They aren't deleted.")
                                : hidden == 1 ? Text("1 vault is removed from this device until you turn it off. It isn't deleted.")
                                : Text("\(hidden) vaults are removed from this device until you turn it off. They aren't deleted."))
                                .font(.footnote).foregroundStyle(t.text)
                        }
                    }.padding(.vertical, 2).listRowBackground(t.selection).accessibilityElement(children: .combine)
                        .accessibilityIdentifier("travel-banner")
                }
            }
            if app.mayWrite {
                Section {
                    ForEach(app.vaults) { v in SafeRow(vault: v, safe: $safe) }
                } header: { Text("Safe for travel").font(.footnote).textCase(.uppercase).sectionText() } footer: {
                    Text("Turning it off brings the hidden vaults back after you unlock with your password.").sectionText()
                }
            }
            if fetching { Section { ProgressView().frame(maxWidth: .infinity) } }
            if err != nil { Section { ErrorLine(text: err) } }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Travel mode").navigationBarTitleDisplayMode(.inline)
        .onChange(of: on) { changed(on) }
        .alert("Turn off travel mode", isPresented: $askPassword) {
            SecureField("Password", text: $password)
            Button("Turn off") {
                let pw = password; password = ""
                guard !fetching else { return }
                fetching = true
                Task {
                    defer { fetching = false }
                    let s = app.session
                    do {
                        let token = try await Task.detached { try s.stepUp(password: pw) }.value
                        await set(false, token: token)
                        guard !on, err == nil else { return }
                        if app.syncStopped {
                            PassAccessStore.openReads(); fetching = true
                            let e = await app.copyEverything()
                            fetching = false
                            if let e { err = e } else { close() }
                        } else if !app.mayWrite, !backLater {
                            close()
                        }
                    } catch { err = AppModel.message(error) }
                }
            }
            Button("Cancel", role: .cancel) { password = "" }
        } message: { Text("Enter your password to confirm.") }
        .onAppear { safe = Set(app.vaults.map(\.id).filter { UserDefaults.standard.bool(forKey: "travelSafe-\($0)") }) }
        .task {
            let s = app.session
            do {
                let v = try await Task.detached(operation: { try s.travelState() }).value
                on = v; loaded = true; err = nil
                if app.session === s, app.stage == .unlocked { UnsavedLogins.noteTravel(v) }
                // A task of its own: leaving the page does not stop the list half way.
                if v, app.mayWrite { Task { await readSafe(s) } }
            } catch { err = AppModel.message(error) }   // the switch waits for the answer: say why it can't be pressed
        }
        .onReceive(app.$vaults.dropFirst()) { _ in   // every read of the list, also one that brings the same vaults
            guard backLater else { return }
            let s = app.session
            Task { if await listIsLive(s) { backLater = false } }
        }
    }
    /// Beside the list the router lets go of it, everywhere else it goes back.
    private func close() { if !closePage("settings:travel") { dismiss() } }
    /// The vault list in this session came from the server.
    private func listIsLive(_ s: PassSession) async -> Bool {
        ((try? await Task.detached { try s.vaultRowsExport() }.value) ?? nil) != nil
    }
    /// Travel mode was on already: the server lists only safe vaults then, also the ones marked on the web.
    private func readSafe(_ s: PassSession) async {
        guard app.session === s, app.stage == .unlocked else { return }
        await app.loadVaults()
        guard await listIsLive(s), app.session === s, on else { return }
        markListedSafe()
    }
    private func markListedSafe() {
        for v in app.vaults where !safe.contains(v.id) {
            safe.insert(v.id)
            UserDefaults.standard.set(true, forKey: "travelSafe-\(v.id)")
        }
    }
    private func set(_ v: Bool, token: String?) async {
        let s = app.session, before = Set(app.vaults.map(\.id))
        fetching = true   // from the press on: the switch can't be pressed twice
        defer { fetching = false }
        do {
            try await Task.detached { try s.travelSet(on: v, confirmToken: token) }.value
            if app.session === s, app.stage == .unlocked {
                UnsavedLogins.noteTravel(v)
                // The server hides an item that was shared by itself with its vault: Search asks again, and an open page of one closes.
                SharedItems.shared.clear()
                if v { SharedItems.shared.keepOnly([]) }
                // Now, not at the next look at the server: what it hides is gone from every list before the switch says "on", and
                // what it hid is back before it says "off". With sync stopped the caller brings the copy back itself.
                if v || !app.syncStopped { await app.loadVaults() }
                let live = await listIsLive(s)
                if app.session === s {
                    // The list after it did not come from the server: nothing is hidden here yet, so the switch does not say so.
                    if v, !live { err = AppModel.offlineCopy; return }
                    if v { gone = before.subtracting(app.vaults.map(\.id)).count; markListedSafe() }
                    // Off is off, but what it hid is not in the list yet.
                    backLater = !v && !live && !app.syncStopped
                }
            }
            if !v { gone = nil }
            on = v; err = nil
        }
        catch { err = AppModel.message(error) }
    }
}

private struct SafeRow: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let vault: VaultInfo
    @Binding var safe: Set<String>
    /// Said in the row itself: the end of a long list is off the screen.
    @State private var failed: String?
    var body: some View {
        let isSafe = safe.contains(vault.id)
        Toggle(isOn: Binding(get: { isSafe }, set: { v in
            let s = app.session, id = vault.id
            Task {
                do {
                    _ = try await Task.detached { try s.vaultTravelSafe(vaultId: id, safe: v) }.value
                    if v { safe.insert(id) } else { safe.remove(id) }
                    UserDefaults.standard.set(v, forKey: "travelSafe-\(id)")
                    failed = nil
                } catch { failed = AppModel.message(error) }
            }
        })) {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: vault.name)
                    (isSafe ? Text("Stays on this device") : Text("Removed while travelling")).font(.subheadline).foregroundStyle(t.textSecondary)
                    if let failed { Text(verbatim: failed).font(.footnote).foregroundStyle(t.redText) }
                }
            } icon: { Image(systemName: "lock").foregroundStyle(Color.primary) }
        }.accessibilityIdentifier("safe-\(vault.name)")
    }
}

/// PI-15e: sites Pass never offers to save a login for.
struct NeverOfferView: View {
    @Environment(\.theme) private var t
    @State private var hosts = Prefs.neverOffer
    @State private var entry = ""
    @State private var adding = false
    var body: some View {
        List {
            Section {
                if hosts.isEmpty { Text("No sites yet.").foregroundStyle(t.textSecondary) }
                ForEach(hosts, id: \.self) { h in
                    AdaptiveStack(spacing: 12) {
                        HStack(spacing: 12) {
                            Image(systemName: "globe").frame(width: 28).accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: h)
                                Text("Never offer to save or fill").font(.caption.monospaced()).foregroundStyle(t.textSecondary)
                            }.layoutPriority(1)
                            Spacer(minLength: 0)
                        }
                        Button { hosts.removeAll { $0 == h }; Prefs.neverOffer = hosts } label: {
                            Text("Remove").font(.footnote.weight(.semibold)).lineLimit(1).fixedSize().padding(.horizontal, 12).padding(.vertical, 6)
                                .background(t.tile, in: Capsule())
                                // The pill is drawn small; the tap area is the 44 pt the row leaves around it.
                                .frame(minHeight: 44).contentShape(Rectangle())
                        }.buttonStyle(.plain).hoverEffect(.highlight).accessibilityLabel("Remove \(h)").accessibilityIdentifier("never-offer-remove-\(h)")
                    }
                }
            } header: { Text("Sites").font(.footnote).textCase(.uppercase).sectionText() }
            Section {
                if adding {
                    HStack {
                        TextField("bank.nl", text: $entry).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .keyboardType(.URL).accessibilityLabel("Site").accessibilityIdentifier("never-offer-field")
                        Button("Add") {
                            let h = Prefs.host(entry); entry = ""
                            if !h.isEmpty && !hosts.contains(h) { hosts.append(h); hosts.sort(); Prefs.neverOffer = hosts }
                            adding = false
                        }.accessibilityIdentifier("never-offer-add")
                    }
                } else {
                    Button { adding = true } label: {
                        Label("Add a site", systemImage: "plus").font(.body.weight(.semibold)).frame(maxWidth: .infinity)
                    }.foregroundStyle(.primary).hoverEffect(.highlight).accessibilityIdentifier("never-offer-add-site")
                }
            } footer: { Text("Pass stays quiet on these sites. Items for them are still in your vault.").sectionText() }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Never offer on").navigationBarTitleDisplayMode(.inline)
    }
}

/// Pushed screens use the system back button; kept so callers in other files compile.
extension View { func pushedBack(_ label: String) -> some View { self } }

// MARK: po-i4 local-vault pieces

struct SettingsSharedFile: Identifiable { let id = UUID(); let url: URL }

struct SettingsShareFile: UIViewControllerRepresentable {
    let url: URL
    let done: () -> Void
    func makeUIViewController(context: Context) -> UIActivityViewController {
        let c = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        c.completionWithItemsHandler = { _, _, _, _ in done() }
        return c
    }
    func updateUIViewController(_ c: UIActivityViewController, context: Context) {}
}


/// "<Area> needs sync." card for an account-only area in a local vault. Turn on sync; while an account made here waits
/// for its plan (pass-ios-launch 122), "Choose a plan" instead, which opens the paywall (`FinishSetupSheet`).
struct NeedsSyncCard: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .title) private var tile: CGFloat = 52
    let area: LocalizedStringResource
    var title: LocalizedStringResource? = nil
    var icon: String = "lock.icloud"
    var message: LocalizedStringResource = "Your vault stays encrypted; we still can't read it."
    var largeTitle = false
    @Environment(\.openSync) private var openSync
    var body: some View {
        // Centred as drawn while it fits; at a text size where it does not, it scrolls instead of cutting its lines.
        ViewThatFits(in: .vertical) {
            card
            ScrollView { card }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .bbReading()
        .accessibilityIdentifier("needs-sync-card")
        .navigationTitle(Text(area)).navigationBarTitleDisplayMode(largeTitle ? .large : .inline)
    }
    private var pending: Bool { PendingAccount.email(in: app) != nil }
    private var card: some View {
        VStack(spacing: 14) {
            Spacer(minLength: 0)
            if icon == "lock.icloud" {
                Image(systemName: icon).font(.title).foregroundStyle(.tertiary).accessibilityHidden(true)
            } else {
                Image(systemName: icon).font(.title2).foregroundStyle(t.textSecondary)
                    .frame(width: tile, height: tile).background(t.tile, in: RoundedRectangle(cornerRadius: 14))
                    .accessibilityHidden(true)
            }
            (title.map { Text($0) } ?? Text("\(area) needs sync.", comment: "The area is a feature name, such as Share"))
                .font(.title3.bold()).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("needs-sync-title")
            Text(message).font(.subheadline).foregroundStyle(t.textSecondary)
                .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("needs-sync-body")
            PrimaryButton(title: pending ? String(localized: "Choose a plan") : String(localized: "Turn on sync"), id: pending ? "needs-sync-choose-plan" : "turn-on-sync") { openSync(pending ? .finishSetup : .turnOn) }.padding(.top, 6)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 24).frame(maxWidth: .infinity)
    }
}

/// "Master key" in a local vault: Face ID or the password first, then the 12 words (PI-A39 layout).
struct LocalPhraseSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var words: [String]?
    /// A password AutoFill kept during Go offline that this vault cannot open.
    @State private var locked: String?
    @State private var password = ""
    @State private var err: String?
    @State private var working = false
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let shown = words {
                        Text("Your master key: 12 words. Anyone with these words can open your vault.").font(.subheadline).foregroundStyle(t.textSecondary)
                        WordsGrid(words: shown).accessibilityIdentifier("phrase-words")
                        Text("Write them on paper. Don't screenshot them or send them.").font(.subheadline).foregroundStyle(t.textTertiary)
                        if let locked {
                            Text(verbatim: locked).font(.subheadline).foregroundStyle(t.textSecondary).accessibilityIdentifier("phrase-locked")
                        }
                        PrimaryButton(title: String(localized: "Done"), id: "phrase-done") { words = nil; dismiss() }.keyboardShortcut("s").padding(.top, 8)
                    } else {
                        Text("Confirm it is you before the words are shown.").font(.subheadline).foregroundStyle(t.textSecondary)
                        if app.localFaceIdOn() {
                            PrimaryButton(title: String(localized: "Use \(Biometry.word)"), busy: working, id: "phrase-faceid") { Task { await faceId() } }
                        }
                        SecureField("Password", text: $password).textContentType(.password).padding(.horizontal, 12).padding(.vertical, 12)
                            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("phrase-password")
                        ErrorLine(text: err)
                        PrimaryButton(title: String(localized: "Show the words"), busy: working, id: "phrase-show") { Task { await withPassword() } }.keyboardShortcut("s").padding(.top, 8)
                    }
                }.padding(24)
            }
            .navigationTitle("Master key").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { words = nil; dismiss() }.keyboardShortcut(.cancelAction).accessibilityIdentifier("phrase-cancel") } }
        }.presentationDetents([.large]).bbSheet(t)
        .remaskOnBackground { words = nil }
        .task { locked = await app.lockedInCopyNote() }
    }
    private func reveal() {
        do { words = try app.session.localPhraseWords(); err = nil }
        catch { err = String(localized: "The master key could not be read. Try again.") }
    }
    private func faceId() async {
        working = true; defer { working = false }
        // Biometrics only (IdentityGate.biometrics): the passcode must not show the 12 words. reveal() needs only the open session.
        if await IdentityGate.biometrics(reason: String(localized: "Show your master key", comment: "Face ID prompt reason")) { reveal() }
        else { err = String(localized: "\(Biometry.word) did not match. Use your password.") }
    }
    private func withPassword() async {
        let pw = password; guard !pw.isEmpty else { err = String(localized: "Enter your password."); return }
        working = true; defer { working = false }
        let f = URLSessionFetch(base: "http://localhost:0")
        let ok = await Task.detached { (try? PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: pw)) != nil }.value
        password = ""
        if ok { reveal() } else { err = String(localized: "Wrong password.") }
    }
}

/// Settings > Security, account mode: the 12 words from the "Beebeeb Pass" entry, shown after Face ID or the password.
/// `words` is nil when no entry has them; then the words can be added (P19). `locked`: an entry holds only words that
/// this account does not open.
struct AccountMasterKeySheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let words: [String]?
    var locked = false
    @ObservedObject private var index = VaultIndex.shared
    @State private var shown: [String]?
    @State private var addWords = false
    /// Words were just added to an entry outside the selected vault: they show as soon as the index has read them.
    @State private var added = false
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let w = shown {
                        Text("Your master key: 12 words. Anyone with these words can open your vault.").font(.subheadline).foregroundStyle(t.textSecondary)
                        WordsGrid(words: w).accessibilityIdentifier("phrase-words")
                        Text("Write them on paper. Don't screenshot them or send them.").font(.subheadline).foregroundStyle(t.textTertiary)
                    } else if added && index.loading {
                        ProgressView().frame(maxWidth: .infinity).padding(.vertical, 20).accessibilityIdentifier("master-key-reading")
                    } else {
                        if locked {
                            Text("The 12 words in this entry are locked. They open only in the account they belong to.")
                                .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                                .accessibilityIdentifier("master-key-locked")
                        } else {
                            Text("Your 12 words are not on this \(BBDevice.word)").font(.headline).accessibilityIdentifier("master-key-absent")
                            Text("The Beebeeb Pass entry in your vault has no master key.").font(.subheadline).foregroundStyle(t.textSecondary)
                        }
                        if app.mayWrite, !app.readOnly {
                            Button { addWords = true } label: { Text("Add your 12 words").font(.headline).frame(maxWidth: .infinity) }
                                .buttonStyle(OutlineButtonStyle()).tint(t.text).padding(.top, 4)
                                .accessibilityIdentifier("add-words-open")
                        }
                    }
                    PrimaryButton(title: String(localized: "Done"), id: "phrase-done") { shown = nil; dismiss() }.keyboardShortcut(addWords ? nil : KeyboardShortcut("s")).padding(.top, 8)
                }.padding(24)
            }
            .navigationTitle("Master key").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { shown = nil; dismiss() }.keyboardShortcut(.cancelAction).accessibilityIdentifier("phrase-cancel") } }
        }.presentationDetents([.large]).bbSheet(t)
        .onAppear { shown = words }
        // Words that showed, or were about to: the sheet closes, and Settings asks who it is before it opens again.
        .remaskOnBackground { if shown != nil || added { shown = nil; added = false; dismiss() } }
        .onChange(of: index.all) { _, _ in if added { readAdded() } }
        .sheet(isPresented: $addWords) {
            AddWordsSheet(onAdded: { readAdded() }).environmentObject(app).bbSheetSize()
        }
    }
    /// The words that were just added. An entry in another vault than the selected one is there after the index's next pass.
    private func readAdded() {
        shown = app.entryWords.words
        added = shown == nil
    }
}

/// Settings > Security, offline vault: the master password proves it is you before Face ID is turned on.
struct LocalFaceIdSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var password = ""
    @State private var err: String?
    @State private var working = false
    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 14) {
                Text("Enter your master password to turn on \(Biometry.word). AutoFill and passkeys then open this vault with \(Biometry.move).")
                    .font(.subheadline).foregroundStyle(t.textSecondary)
                SecureField("Password", text: $password).textContentType(.password).padding(.horizontal, 12).padding(.vertical, 12)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("faceon-password")
                ErrorLine(text: err)
                PrimaryButton(title: String(localized: "Turn on \(Biometry.word)"), systemImage: Biometry.symbol, busy: working, id: "faceon-confirm") { Task { await go() } }
                    .keyboardShortcut("s")
                    .padding(.top, 8)
                Spacer(minLength: 0)
            }.padding(24)
            .navigationTitle("\(Biometry.word)").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction).accessibilityIdentifier("faceon-cancel") } }
        }.presentationDetents([.medium, .large]).bbSheet(t)
    }
    private func go() async {
        guard !password.isEmpty else { err = String(localized: "Enter your password."); return }
        working = true; defer { working = false }
        let ok = await app.localSetFaceID(on: true, password: password)
        password = ""
        if ok { dismiss() } else { err = app.error ?? String(localized: "\(Biometry.word) could not be turned on."); app.error = nil }
    }
}
