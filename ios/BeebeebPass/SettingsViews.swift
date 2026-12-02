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
            if p == .background { left = Date() }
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
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var avatar: CGFloat = 34
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var autoLock = Prefs.autoLockMin
    @State private var travel: Bool?
    @State private var weak: Int?
    @State private var vaultsSheet = false
    @State private var confirmSignOut = false
    @State private var autofillHowTo = false
    @EnvironmentObject var autofill: AutoFillStatus
    @State private var neverCount = Prefs.neverOffer.count
    @State private var phraseGate = false
    @State private var syncSheet = false
    @State private var backupFile: SettingsSharedFile?
    @State private var backupErr: String?
    @State private var goOffline = false
    @State private var keepCopy = false
    #if DEBUG
    @State private var debugRemoveOpen = false
    #endif

    var body: some View {
        // The Go offline cover hangs on the container, not on accountBody: the hand-off to the local vault (right after
        // the copy) swaps accountBody for localBody, and a cover on accountBody closed there, before the report, the
        // new master key and Face ID steps (pass-apple-129f1).
        ZStack { if app.localUnlocked { localBody } else { accountBody } }
            .navigationTitle("Settings").navigationBarTitleDisplayMode(.large)
            .toolbarVisibility(.visible, for: .navigationBar)
            .fullScreenCover(isPresented: $goOffline) { DowngradeFlow(session: app.session) }
            // Same reason: Turn on sync's finalize flips localUnlocked, which swaps localBody for accountBody; a sheet on
            // localBody was torn down there, before the done step (proof run 16, "upgrade-open" never appeared).
            .sheet(isPresented: $syncSheet) { TurnOnSyncSheet() }
    }

    private var accountBody: some View {
        List {
            Section {
                Button { vaultsSheet = true } label: { row("lock", "Vaults", app.vaults.count.formatted(), chevron: true) }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("settings-vaults")
                NavigationLink { SendLinksView() } label: { row("paperplane", "Send links", nil) }
                    .accessibilityIdentifier("settings-send")
                NavigationLink { EmergencyAccessView() } label: { row("person.badge.key", "Emergency access", nil) }
                    .accessibilityIdentifier("settings-emergency")
            } header: { head("Vaults and sharing") }
            Section {
                autoLockRow
                Toggle(isOn: Binding(get: { app.faceIdEnabled }, set: { on in
                    if on { Task { await app.enableFaceID() } } else { app.disableFaceID() }
                })) { iconLabel("faceid", "Face ID") }
                    .tint(t.accent).disabled(!app.biometryAvailable && !app.faceIdEnabled).accessibilityIdentifier("faceid-toggle")
                Button { app.lock() } label: { row("lock", "Lock now", nil) }.buttonStyle(.plain).accessibilityIdentifier("lock")
                healthLink
                NavigationLink { TravelView() } label: { row("airplane", "Travel mode", travel.map { $0 ? String(localized: "On") : String(localized: "Off") }) }
                    .accessibilityIdentifier("settings-travel")
            } header: { head("Security") }
            autofillSection
            // PI-15f Data: Import and Export, each its own screen (pass-ios-launch 02).
            Section {
                dataRows
            } header: { head("Data") }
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
                NavigationLink { AccountView() } label: {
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
                Button { goOffline = true } label: {
                    LabeledContent {
                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                            .accessibilityHidden(true)
                    } label: {
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Go offline")
                                Text("Keep a copy on this iPhone only").font(.subheadline).foregroundStyle(t.textSecondary)
                            }
                        } icon: { Image(systemName: "icloud.slash").foregroundStyle(Color.primary) }
                    }.foregroundStyle(.primary).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityIdentifier("settings-go-offline")
                Button { confirmSignOut = true } label: {
                    Label { Text("Sign out of Pass").foregroundStyle(t.redText) } icon: {
                        Image(systemName: "rectangle.portrait.and.arrow.right").foregroundStyle(Color.primary)
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityIdentifier("sign-out")
            } header: { head("Account") } footer: { Text("Go offline copies your own vaults to this iPhone, then stops syncing here.").sectionText() }
        }
        .bbList(t)
        .onChange(of: autoLock) { _, v in Prefs.autoLockMin = v }
        .sheet(isPresented: $vaultsSheet) { VaultsSheet() }
        .sheet(isPresented: $autofillHowTo, onDismiss: { Task { await autofill.refresh() } }) { AutoFillSetupView().bbList(t).presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.fraction(0.62), .large]).bbSheet(t) }
        .onAppear { neverCount = Prefs.neverOffer.count }
        .sheet(isPresented: $confirmSignOut) { signOutSheet }
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
            travel = try? await Task.detached { try s.travelState() }.value
            await autofill.refresh()
            if let j = try? await Task.detached(operation: { try s.healthReport(vaultIds: ids) }).value { weak = HealthSummary(json: j).count("weak") }
        }
    }

    /// "1 site" / "n sites".
    private static func sites(_ n: Int) -> String { bbPlural("^[\(n) site](inflect: true)") }

    /// PI-S04 / PI-S05: Turn on AutoFill (Off/On from the system state) and Never offer on.
    private var autofillSection: some View {
        Section {
            Button { autofillHowTo = true } label: { row("pencil", "Turn on AutoFill", autofill.isOn ? String(localized: "On") : String(localized: "Off"), chevron: true) }
                .buttonStyle(.plain)
                .accessibilityIdentifier("autofill-setup")
            NavigationLink { NeverOfferView() } label: { row("xmark", "Never offer on", Self.sites(neverCount)) }
                .accessibilityIdentifier("settings-never-offer")
        } header: { head("Autofill") }
    }

    /// Data rows of both modes: Import and Export.
    @ViewBuilder private var dataRows: some View {
        NavigationLink { ImportView(entry: .settings) } label: { row("square.and.arrow.down", "Import", nil) }
            .accessibilityIdentifier("settings-import")
        NavigationLink { ImportCleanupView() } label: { row("trash", "Delete imported items…", nil) }
            .accessibilityIdentifier("settings-import-cleanup")
        NavigationLink { ExportView() } label: { row("square.and.arrow.up", "Export", nil) }
            .accessibilityIdentifier("settings-export")
    }

    private var healthLink: some View {
        NavigationLink { HealthView() } label: { row("heart", "Health", weak.map {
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
                Button { syncSheet = true } label: {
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
                }.buttonStyle(.plain).accessibilityIdentifier("settings-turn-on-sync")
            } header: {
                // Side by side as PI-O08 draws it; one under the other at the accessibility sizes, where the pair
                // does not fit the width.
                let line = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 8))
                line {
                    HStack(spacing: 4) { Image(systemName: "icloud.slash").accessibilityHidden(true); Text("Offline") }
                        .font(.caption.weight(.semibold)).foregroundStyle(t.textSecondary)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.tile, in: Capsule())
                    Text("On this iPhone only").font(.subheadline).foregroundStyle(t.textSecondary)
                }.textCase(nil).listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 8, trailing: 0))
                    .accessibilityElement(children: .combine).accessibilityIdentifier("settings-offline-line")
            }
            Section {
                autoLockRow
                // PI-S05: the frame draws a switch; it shows the stored state (turn it on in the setup, off by removing the vault).
                Toggle(isOn: .constant(app.localFaceIdOn())) { iconLabel("faceid", "Face ID") }
                    .tint(t.accent).allowsHitTesting(false).accessibilityIdentifier("faceid-state")
                Button { app.lock() } label: { row("lock", "Lock now", nil) }.buttonStyle(.plain).accessibilityIdentifier("lock")
                Button { phraseGate = true } label: { row("key", "Master key", String(localized: "Show", comment: "Settings, Master key row: opens the 12 words"), chevron: true) }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("settings-recovery-phrase")
                healthLink
            } header: { head("Security").accessibilityIdentifier("settings-local-title") }
            autofillSection
            Section {
                Button { exportBackup() } label: { row("square.and.arrow.up", "Export a backup", nil, chevron: true) }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("settings-export-backup")
                if backupErr != nil { ErrorLine(text: backupErr) }
                dataRows
            } header: { head("Data") }
            Section {
                ForEach(Self.syncAreas, id: \.id) { a in
                    NavigationLink {
                        NeedsSyncCard(area: a.title, title: a.card, icon: a.icon, message: a.message)
                    } label: { row(a.icon, a.title, String(localized: "Needs sync")) }
                        .accessibilityIdentifier(a.rowId)
                }
            } header: { head("Sharing") }
            Section {
                NavigationLink { RemoveVaultView() } label: {
                    Label { Text("Remove this vault from this iPhone").foregroundStyle(t.redText) } icon: {
                        Image(systemName: "trash").foregroundStyle(Color.primary)
                    }
                }.navigationLinkIndicatorVisibility(.hidden).accessibilityIdentifier("settings-remove-vault")
            } footer: { Text("Asks for your master key first. Exported backups are not touched.").sectionText() }
        }
        .bbList(t)
        .onChange(of: autoLock) { _, v in Prefs.autoLockMin = v }
        .sheet(isPresented: $vaultsSheet) { VaultsSheet() }
        #if DEBUG
        .defaultScrollAnchor(UserDefaults.standard.bool(forKey: "BBDebugScrollEnd") ? .bottom : .top)
        #endif
        .sheet(isPresented: $autofillHowTo, onDismiss: { Task { await autofill.refresh() } }) { AutoFillSetupView().bbList(t).presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.fraction(0.62), .large]).bbSheet(t) }
        .onAppear { neverCount = Prefs.neverOffer.count }
        .sheet(isPresented: $phraseGate) { LocalPhraseSheet() }
        #if DEBUG
        .task { await app.debugSeedItems(); if UserDefaults.standard.string(forKey: "BBDebugRemove") != nil || UserDefaults.standard.bool(forKey: "BBDebugRemoveOpen") { debugRemoveOpen = true } }
        .navigationDestination(isPresented: $debugRemoveOpen) { RemoveVaultView() }
        #endif
        .sheet(item: $backupFile) { f in SettingsShareFile(url: f.url) { try? FileManager.default.removeItem(at: f.url); backupFile = nil } }
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
            await autofill.refresh()
            if let j = try? await Task.detached(operation: { try s.healthReport(vaultIds: ids) }).value { weak = HealthSummary(json: j).count("weak") }
        }
    }

    private func exportBackup() {
        let s = app.session
        do {
            let data = try s.backupWrite()
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("beebeeb-pass.bbpass-backup")
            try data.write(to: url, options: .completeFileProtection)
            backupErr = nil; backupFile = SettingsSharedFile(url: url)
        } catch { backupErr = String(localized: "The backup could not be written. Try again.") }
    }

    /// PI-O19: the sign-out confirm, a half sheet because it holds the keep-a-copy choice.
    private var signOutSheet: some View {
        NavigationStack {
            List {
                Section {
                    Text("Your vault and keys are removed from this iPhone. Your data stays encrypted on Beebeeb; signing in again opens it. Your other devices stay signed in.")
                        .foregroundStyle(t.textSecondary)
                }
                Section {
                    Toggle("Keep a copy on this iPhone as an offline vault", isOn: $keepCopy).accessibilityIdentifier("keep-copy")
                } footer: { Text("Vaults shared with you are not copied").sectionText() }
                Section {
                    Button(role: .destructive) {
                        confirmSignOut = false
                        if keepCopy { keepCopy = false; goOffline = true } else { Task { await app.signOut() } }
                    } label: { (keepCopy ? Text("Continue") : Text("Sign out")).foregroundStyle(t.redText).frame(maxWidth: .infinity) }
                        .accessibilityIdentifier("confirm-sign-out")
                    Button { confirmSignOut = false; keepCopy = false } label: { Text("Cancel").frame(maxWidth: .infinity) }
                        .accessibilityIdentifier("cancel-sign-out")
                }
            }
            .bbList(t)
            .navigationTitle("Sign out of Beebeeb Pass?").navigationBarTitleDisplayMode(.inline)
        }.presentationDetents([.fraction(0.62), .large]).bbSheet(t)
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
                        }.foregroundStyle(.primary).listRowInsets(Self.rowInsets).accessibilityIdentifier("vault-\(v.name)")
                            .accessibilityAddTraits(v.id == app.selected?.id ? .isSelected : [])
                    }
                    Button { creating.toggle() } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "plus").frame(width: 28).accessibilityHidden(true)
                            Text("Create a vault"); Spacer()
                        }.frame(minHeight: plainRow).contentShape(Rectangle())
                    }.foregroundStyle(.primary).listRowInsets(Self.rowInsets).accessibilityIdentifier("create-a-vault")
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
                        }.foregroundStyle(.primary).listRowInsets(Self.rowInsets).accessibilityIdentifier("type-filter-\(ty.key.isEmpty ? "all" : ty.key)")
                            .accessibilityAddTraits(typeFilter == ty.key ? .isSelected : [])
                    }
                } header: { Text("Types").font(.footnote).textCase(.uppercase).sectionText() }
                if creating {
                    Section {
                        TextField("Name", text: $name).accessibilityIdentifier("new-vault-name")
                        Button("Create vault") {
                            let s = app.session, n = name.trimmingCharacters(in: .whitespaces)
                            guard !n.isEmpty else { return }
                            Task {
                                do { _ = try await Task.detached { try s.createVault(name: n, icon: "") }.value; name = ""; creating = false; await app.loadVaults() }
                                catch { err = AppModel.message(error) }
                            }
                        }.accessibilityIdentifier("create-vault")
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
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.accessibilityIdentifier("vaults-done") } }
        }.presentationDetents([.fraction(0.62), .large]).bbSheet(t)
    }
}

/// Counts out of the health report JSON `{weak, reused, http, missing_2fa, old, breached}` (arrays or numbers).
struct HealthSummary {
    let obj: [String: Any]
    init(json: String) { obj = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any] ?? [:] }
    func count(_ k: String) -> Int { (obj[k] as? [Any])?.count ?? (obj[k] as? Int) ?? 0 }
    /// Item ids flagged under `k` (reused is a list of groups; flatten, first sight wins).
    func ids(_ k: String) -> [String] {
        var out: [String] = []
        func add(_ v: Any) {
            if let a = v as? [Any] { a.forEach(add) }
            else if let d = v as? [String: Any], let id = d["item_id"] as? String, !out.contains(id) { out.append(id) }
        }
        if let v = obj[k] { add(v) }
        return out
    }
    var total: Int { ["weak", "reused", "http", "missing_2fa", "old"].reduce(0) { $0 + count($1) } }
}

/// PI-25: health report.
struct HealthView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 30
    @ScaledMetric(relativeTo: .body) private var ring: CGFloat = 64
    @State private var sum: HealthSummary?
    @State private var err: String?
    @State private var checkedAt = Date()
    @Environment(\.dynamicTypeSize) private var typeSize
    private let rows: [(String, String, LocalizedStringResource, LocalizedStringResource)] = [
        ("weak", "exclamationmark.circle", "Weak passwords", "These passwords are easy to guess. Change them to something stronger."),
        ("reused", "heart", "Reused passwords", "These items use the same password. If one site leaks it, both are open."),
        ("old", "clock", "Not changed in a year", "These passwords have not changed for over a year."),
        ("missing_2fa", "clock", "Two-step sites, no code saved", "These sites offer two-factor sign-in, but it is not set up here.")]

    private func iconTile(_ icon: String, tint: Color? = nil, fill: Color? = nil) -> some View {
        Image(systemName: icon).font(.subheadline).foregroundStyle(tint ?? Color.primary).frame(width: tile, height: tile)
            .background(fill ?? t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
    }
    private var checkedLabel: String {
        // English keeps the frames' "2 Nov, 08:50"; every other language gets its own order and month names.
        let english = Locale.current.language.languageCode == .english
        return checkedAt.formatted(.dateTime.day().month(.abbreviated).hour().minute(.twoDigits).locale(english ? Locale(identifier: "en_GB") : .current))
            .replacingOccurrences(of: " at ", with: ", ")
    }

    /// PI-25b: the reused banner names how many items share a password ("These two items ...").
    private static func explain(_ k: String, _ text: LocalizedStringResource, _ n: Int) -> String {
        guard k == "reused", n > 1 else { return String(localized: text) }
        if n == 2 { return String(localized: "These two items use the same password. If one site leaks it, both are open.") }
        return String(localized: "These \(n) items use the same password. If one site leaks it, all of them are open.",
                      comment: "Health, reused passwords: n is 3 or more")
    }

    var body: some View {
        List {
            if let sum {
                let n = max(app.items.filter { $0.item.password != nil }.count, 1)
                let score = max(0, 100 - sum.total * 100 / (n * 2))
                Section {
                    // The ring beside the summary as PI-25 draws it; above it at the accessibility sizes.
                    let header = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 16)) : AnyLayout(HStackLayout(spacing: 16))
                    header {
                        ZStack {
                            Circle().stroke(t.separator, lineWidth: 6)
                            Circle().trim(from: 0, to: Double(score) / 100).stroke(t.green, style: StrokeStyle(lineWidth: 6, lineCap: .round)).rotationEffect(.degrees(-90))
                            Text(Double(score) / 100, format: .percent).font(.caption2.weight(.bold))
                        }.frame(width: ring, height: ring).padding(3).padding(.leading, 4)
                            .accessibilityElement(children: .ignore).accessibilityLabel("Health score")
                            .accessibilityValue(Text(Double(score) / 100, format: .percent)).accessibilityIdentifier("health-score")
                        VStack(alignment: .leading, spacing: 2) {
                            (sum.total == 0 ? Text("All healthy") : score >= 60 ? Text("Mostly healthy") : Text("Needs attention")).font(.headline)
                            Text("Checked on this device on \(checkedLabel).").font(.subheadline).foregroundStyle(t.textSecondary)
                        }.accessibilityElement(children: .combine).accessibilityIdentifier("health-summary")
                        if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 6)
                }.listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
                Section {
                    ForEach(rows, id: \.0) { k, icon, title, explain in
                        NavigationLink { HealthFixView(title: String(localized: title), explain: Self.explain(k, explain, sum.ids(k).count), ids: sum.ids(k), generate: k == "reused") } label: {
                            HStack(spacing: 12) {
                                if k == "weak" { iconTile(icon, tint: t.redText, fill: t.red.opacity(0.15)) } else { iconTile(icon) }
                                Text(title).lineLimit(typeSize.isAccessibilitySize ? nil : 1); Spacer()
                                Text(verbatim: sum.count(k).formatted()).font(.caption).foregroundStyle(t.textSecondary).accessibilityIdentifier("health-\(k)")
                            }
                        }.accessibilityIdentifier("health-row-\(k)")
                    }
                } header: { Text("To fix").font(.footnote).textCase(.uppercase).sectionText() }
                Section {
                    HStack(spacing: 12) {
                        iconTile("shield", tint: t.green, fill: t.green.opacity(0.15))
                        VStack(alignment: .leading, spacing: 2) {
                            let b = sum.count("breached")
                            (b == 0 ? Text("No passwords found in breaches") : Text("^[\(b) password](inflect: true) found in breaches"))
                                .accessibilityValue(Text(verbatim: "\(b)")).accessibilityIdentifier("health-breached")
                            Text("Last checked \(checkedLabel)").font(.subheadline).foregroundStyle(t.textSecondary)
                        }
                        Spacer(minLength: 0)
                    }
                } header: { Text("Breaches").font(.footnote).textCase(.uppercase).sectionText() } footer: {
                    Text("Checks run on this device. Only a short hash prefix is sent to look up a breach list, never a password.").sectionText()
                }
            } else if let err { Section { ErrorLine(text: err) } }
            else { Section { ProgressView().frame(maxWidth: .infinity).padding(.vertical, 40) }.listRowBackground(Color.clear) }
        }
        .bbList(t)
        .navigationTitle("Health").navigationBarTitleDisplayMode(.inline)
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
            do { sum = HealthSummary(json: try await Task.detached { try s.healthReport(vaultIds: ids) }.value); checkedAt = Date() }
            catch { err = AppModel.message(error) }
        }
    }
}

/// PI-25b: the items behind one "To fix" row: the banner, then each item with a Change pill that opens it.
struct HealthFixView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let title: String, explain: String
    let ids: [String]
    /// PI-25b: the amber "Generate new passwords" button under the rows.
    var generate = false
    @State private var changing: VaultItem?
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        let rows = ids.compactMap { id in app.items.first { $0.id == id } }
            .sorted { $0.item.title.localizedStandardCompare($1.item.title) == .orderedAscending }
        List {
            Section {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Image(systemName: "heart").font(.subheadline).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(verbatim: title).font(.subheadline.weight(.semibold))
                        Text(verbatim: explain).font(.footnote).foregroundStyle(t.text)
                    }
                }.padding(.vertical, 2).listRowBackground(t.selection).accessibilityElement(children: .combine)
                    .accessibilityIdentifier("health-fix-banner")
            }
            Section {
                if rows.isEmpty { Text("Nothing to fix here.").foregroundStyle(t.textSecondary).frame(maxWidth: .infinity) }
                ForEach(rows, id: \.id) { r in
                    NavigationLink { ItemView(row: r) } label: {
                        HStack(spacing: Space.sm) {
                            IconTile(text: String(r.item.title.prefix(1)).uppercased())
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: r.item.title).font(.body.weight(.medium)).lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                                Text(verbatim: r.subtitle).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                                    .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                            }
                            Spacer(minLength: 0)
                            Text("Change").font(.footnote.weight(.semibold)).padding(.horizontal, 12).padding(.vertical, 6)
                                .background(t.tile, in: Capsule())
                        }
                    }.navigationLinkIndicatorVisibility(.hidden).accessibilityIdentifier("health-item-\(r.item.title)")
                }
            }
            if generate, let first = rows.first {
                Section {
                    PrimaryButton(title: String(localized: "Generate new passwords"), systemImage: "arrow.clockwise", id: "health-generate") { changing = first }
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                }
            }
        }
        .navigationDestination(item: $changing) { ItemView(row: $0) }
        .bbList(t).navigationTitle(Text(verbatim: title)).navigationBarTitleDisplayMode(.inline)
    }
}

/// PI-26: travel mode.
struct TravelView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var on = false
    @State private var loaded = false
    @State private var err: String?
    @State private var askPassword = false
    @State private var password = ""
    @State private var safe: Set<String> = []
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 30
    @Environment(\.dynamicTypeSize) private var typeSize
    private var hidden: Int { app.vaults.filter { !safe.contains($0.id) }.count }
    var body: some View {
        List {
            Section {
                Toggle(isOn: Binding(get: { on }, set: { v in
                    if v { Task { await set(true, token: nil) } } else { askPassword = true }
                })) {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Travel mode")
                            Text("Hide vaults you don't need while travelling").font(.subheadline).foregroundStyle(t.textSecondary)
                                .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                        }
                    } icon: {
                        Image(systemName: "airplane").font(.subheadline).foregroundStyle(Color.primary).frame(width: tile, height: tile)
                            .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityIdentifier("row-icon-Travel mode")
                    }
                }.disabled(!loaded).accessibilityIdentifier("travel-toggle")
            }
            if on {
                Section {
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Image(systemName: "airplane").font(.subheadline).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Travel mode is on").font(.subheadline.weight(.semibold))
                            // Two keys: the verb and "They" change with the count; the second key takes the catalog's plural forms.
                            (hidden == 1 ? Text("1 vault is removed from this device until you turn it off. It isn't deleted.")
                                : Text("\(hidden) vaults are removed from this device until you turn it off. They aren't deleted."))
                                .font(.footnote).foregroundStyle(t.text)
                        }
                    }.padding(.vertical, 2).listRowBackground(t.selection).accessibilityElement(children: .combine)
                        .accessibilityIdentifier("travel-banner")
                }
            }
            Section {
                ForEach(app.vaults) { v in SafeRow(vault: v, safe: $safe) }
            } header: { Text("Safe for travel").font(.footnote).textCase(.uppercase).sectionText() } footer: {
                Text("Turning it off brings the hidden vaults back after you unlock with your password.").sectionText()
            }
            if err != nil { Section { ErrorLine(text: err) } }
        }
        .bbList(t)
        .navigationTitle("Travel mode").navigationBarTitleDisplayMode(.inline)
        .alert("Turn off travel mode", isPresented: $askPassword) {
            SecureField("Password", text: $password)
            Button("Turn off") {
                let pw = password; password = ""
                Task {
                    let s = app.session
                    do {
                        let token = try await Task.detached { try s.stepUp(password: pw) }.value
                        await set(false, token: token)
                    } catch { err = AppModel.message(error) }
                }
            }
            Button("Cancel", role: .cancel) { password = "" }
        } message: { Text("Enter your password to confirm.") }
        .onAppear { safe = Set(app.vaults.map(\.id).filter { UserDefaults.standard.bool(forKey: "travelSafe-\($0)") }) }
        .task {
            let s = app.session
            if let v = try? await Task.detached(operation: { try s.travelState() }).value { on = v; loaded = true }
        }
    }
    private func set(_ v: Bool, token: String?) async {
        let s = app.session
        do { try await Task.detached { try s.travelSet(on: v, confirmToken: token) }.value; on = v; err = nil }
        catch { err = AppModel.message(error) }
    }
}

private struct SafeRow: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let vault: VaultInfo
    @Binding var safe: Set<String>
    var body: some View {
        let isSafe = safe.contains(vault.id)
        Toggle(isOn: Binding(get: { isSafe }, set: { v in
            let s = app.session, id = vault.id
            Task {
                if (try? await Task.detached { try s.vaultTravelSafe(vaultId: id, safe: v) }.value) != nil {
                    if v { safe.insert(id) } else { safe.remove(id) }
                    UserDefaults.standard.set(v, forKey: "travelSafe-\(id)")
                }
            }
        })) {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: vault.name)
                    (isSafe ? Text("Stays on this device") : Text("Removed while travelling")).font(.subheadline).foregroundStyle(t.textSecondary)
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
                        }.buttonStyle(.plain).accessibilityLabel("Remove \(h)").accessibilityIdentifier("never-offer-remove-\(h)")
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
                    }.foregroundStyle(.primary).accessibilityIdentifier("never-offer-add-site")
                }
            } footer: { Text("Pass stays quiet on these sites. Items for them are still in your vault.").sectionText() }
        }
        .bbList(t)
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


/// "<Area> needs sync." card for an account-only area in a local vault. No purchase link.
struct NeedsSyncCard: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .title) private var tile: CGFloat = 52
    let area: LocalizedStringResource
    var title: LocalizedStringResource? = nil
    var icon: String = "lock.icloud"
    var message: LocalizedStringResource = "Your vault stays encrypted; we still can't read it."
    var largeTitle = false
    @State private var sheet = false
    var body: some View {
        // Centred as drawn while it fits; at a text size where it does not, it scrolls instead of cutting its lines.
        ViewThatFits(in: .vertical) {
            card
            ScrollView { card }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityIdentifier("needs-sync-card")
        .navigationTitle(Text(area)).navigationBarTitleDisplayMode(largeTitle ? .large : .inline)
        .sheet(isPresented: $sheet) { TurnOnSyncSheet() }
    }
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
            PrimaryButton(title: String(localized: "Turn on sync"), id: "turn-on-sync") { sheet = true }.padding(.top, 6)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 24).frame(maxWidth: .infinity)
    }
}

/// "Recovery phrase" in a local vault: Face ID or the password first, then the 12 words (PI-A39 layout).
struct LocalPhraseSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var words: [String]?
    @State private var password = ""
    @State private var err: String?
    @State private var working = false
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let shown = words {
                        Text("Your master key: 12 words. Anyone with these words can open your vault.").font(.subheadline).foregroundStyle(t.textSecondary)
                        // One column at the accessibility sizes: three would cut the words.
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: typeSize.isAccessibilitySize ? 1 : 3), spacing: 8) {
                            ForEach(Array(shown.enumerated()), id: \.offset) { i, w in
                                HStack(spacing: 8) {
                                    Text(verbatim: "\(i + 1)").font(.caption2.monospaced()).foregroundStyle(t.textTertiary)
                                        .frame(minWidth: 18, alignment: .trailing)
                                    Text(verbatim: w).font(.callout.monospaced()).lineLimit(1).minimumScaleFactor(0.7)
                                    Spacer(minLength: 0)
                                }.padding(.horizontal, 10).padding(.vertical, 8)
                                .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                                .accessibilityElement(children: .ignore)
                                .accessibilityLabel(Text("Word \(i + 1): \(w)", comment: "One of the 12 master key words, read by VoiceOver"))
                            }
                        }.accessibilityIdentifier("phrase-words")
                        Text("Write them on paper. Don't screenshot them or send them.").font(.subheadline).foregroundStyle(t.textTertiary)
                        PrimaryButton(title: String(localized: "Done"), id: "phrase-done") { words = nil; dismiss() }.padding(.top, 8)
                    } else {
                        Text("Confirm it is you before the words are shown.").font(.subheadline).foregroundStyle(t.textSecondary)
                        if app.localFaceIdOn() {
                            PrimaryButton(title: String(localized: "Use Face ID"), busy: working, id: "phrase-faceid") { Task { await faceId() } }
                        }
                        SecureField("Password", text: $password).textContentType(.password).padding(.horizontal, 12).padding(.vertical, 12)
                            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("phrase-password")
                        ErrorLine(text: err)
                        PrimaryButton(title: String(localized: "Show the words"), busy: working, id: "phrase-show") { Task { await withPassword() } }.padding(.top, 8)
                    }
                }.padding(24)
            }
            .navigationTitle("Recovery phrase").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { words = nil; dismiss() }.accessibilityIdentifier("phrase-cancel") } }
        }.presentationDetents([.large]).bbSheet(t)
    }
    private func reveal() {
        do { words = try app.session.localPhraseWords(); err = nil }
        catch { err = String(localized: "The phrase could not be read. Try again.") }
    }
    private func faceId() async {
        working = true; defer { working = false }
        switch await KeyStore().localFaceIdSecretResult(reason: String(localized: "Show your recovery phrase", comment: "Face ID prompt reason")) {
        case .secret: reveal()
        case .cancelled: err = nil
        default: err = String(localized: "Face ID did not match. Use your password.")
        }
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
