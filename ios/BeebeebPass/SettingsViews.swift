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
        m == 1 ? "After 1 minute" : m < 60 ? "After \(m) minutes" : m == 60 ? "After 1 hour" : "After \(m / 60) hours"
    }
    static func host(_ raw: String) -> String {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let r = s.range(of: "://") { s = String(s[r.upperBound...]) }
        s = String(s.prefix { $0 != "/" && $0 != "?" && $0 != "#" })
        return s.hasPrefix("www.") ? String(s.dropFirst(4)) : s
    }
}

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

/// PI-15: Settings tab.
struct SettingsView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var autoLock = Prefs.autoLockMin
    @State private var travel: Bool?
    @State private var weak: Int?
    @State private var vaultsSheet = false
    @State private var confirmSignOut = false
    @State private var autofillHowTo = false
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
            .fullScreenCover(isPresented: $goOffline) { DowngradeFlow(session: app.session) }
    }

    private var accountBody: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Settings").font(.system(size: 34, weight: .bold)).tracking(-0.8).padding(.top, 6)
                group {
                    NavigationLink { AccountView() } label: {
                        HStack(spacing: 12) {
                            Text(String(app.email.prefix(2)).uppercased()).font(.system(size: 14, weight: .semibold))
                                .frame(width: 34, height: 34).background(t.tile, in: Circle())
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Account").font(.system(size: 17, weight: .medium))
                                Text(app.email).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textSecondary)
                                    .accessibilityIdentifier("settings-email")
                            }
                            Spacer()
                            Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary)
                        }.padding(14).contentShape(Rectangle())
                    }.buttonStyle(.plain).accessibilityIdentifier("settings-account")
                }
                header("Vaults and sharing")
                group {
                    Button { vaultsSheet = true } label: { row("lock", "Vaults", "\(app.vaults.count)", chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-vaults")
                }
                header("Security")
                group {
                    row("clock", "Auto-lock", nil) {
                        Picker("", selection: $autoLock) {
                            ForEach(Prefs.autoLockChoices, id: \.self) { Text(Prefs.label($0)).tag($0) }
                        }.labelsHidden().pickerStyle(.menu).tint(t.textSecondary).accessibilityIdentifier("autolock-picker")
                    }
                    divider
                    row("faceid", "Face ID", nil) {
                        Toggle("", isOn: Binding(get: { app.faceIdEnabled }, set: { on in
                            if on { Task { await app.enableFaceID() } } else { app.disableFaceID() }
                        })).labelsHidden().tint(t.accent).disabled(!app.biometryAvailable && !app.faceIdEnabled)
                            .accessibilityIdentifier("faceid-toggle")
                    }
                    divider
                    Button { app.lock() } label: { row("lock", "Lock now", nil) }.buttonStyle(.plain).accessibilityIdentifier("lock")
                    divider
                    NavigationLink { HealthView() } label: { row("heart", "Health", weak.map { $0 == 0 ? "All good" : "\($0) weak" }, chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-health")
                    divider
                    NavigationLink { TravelView() } label: { row("airplane", "Travel mode", travel.map { $0 ? "On" : "Off" }, chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-travel")
                    divider
                    Button { goOffline = true } label: { row("iphone", "Go offline", nil, chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-go-offline")
                }
                header("Autofill")
                group {
                    Button { autofillHowTo = true } label: { row("key.viewfinder", "Turn on AutoFill", nil, chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("autofill-setup")
                    divider
                    NavigationLink { NeverOfferView() } label: { row("xmark", "Never offer on", "\(Prefs.neverOffer.count) sites", chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-never-offer")
                }
                Button(role: .destructive) { confirmSignOut = true } label: {
                    Text("Sign out").font(.system(size: 17, weight: .semibold)).foregroundStyle(t.redText)
                        .frame(maxWidth: .infinity).frame(height: 46)
                        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                }.accessibilityIdentifier("sign-out").padding(.top, 8)
                Text("Signing out removes your vault and keys from this iPhone.").font(.system(size: 13)).foregroundStyle(t.textTertiary)
            }.padding(.horizontal, 16).padding(.bottom, 30)
        }
        .background(t.surface)
        .onChange(of: autoLock) { _, v in Prefs.autoLockMin = v }
        .sheet(isPresented: $vaultsSheet) { VaultsSheet() }
        .sheet(isPresented: $autofillHowTo) { AutoFillSetupView().presentationDetents([.medium, .large]) }
        .overlay(alignment: .bottom) { if confirmSignOut { signOutCard } }
        .animation(.easeOut(duration: 0.2), value: confirmSignOut)
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
            travel = try? await Task.detached { try s.travelState() }.value
            if let j = try? await Task.detached(operation: { try s.healthReport(vaultIds: ids) }).value { weak = HealthSummary(json: j).count("weak") }
        }
    }


    // MARK: local vault (po-i4): Settings without an account. Nearest frame PI-15; no PIN row, no sign-out.

    /// PI-O70 Sharing group: (identifier suffix, row title, icon, card title, card message).
    private static let syncAreas: [(id: String, title: String, icon: String, card: String, message: String)] = [
        ("Share", "Shared with me", "person.2", "Sharing needs sync",
         "Items and vaults others share with you live in a Beebeeb account. Your vault stays encrypted; we still can't read it."),
        ("Send", "Send links", "paperplane", "Send links need sync",
         "Send links are made and kept in a Beebeeb account. Your vault stays encrypted; we still can't read it."),
        ("Emergency", "Emergency access", "person.badge.key", "Emergency access needs sync",
         "Emergency contacts are kept in a Beebeeb account. Your vault stays encrypted; we still can't read it."),
    ]

    private var localBody: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Settings").font(.system(size: 34, weight: .bold)).tracking(-0.8).padding(.top, 6)
                    .accessibilityIdentifier("settings-local-title")
                header("Security")
                group {
                    row("clock", "Auto-lock", nil) {
                        Picker("", selection: $autoLock) {
                            ForEach(Prefs.autoLockChoices, id: \.self) { Text(Prefs.label($0)).tag($0) }
                        }.labelsHidden().pickerStyle(.menu).tint(t.textSecondary).accessibilityIdentifier("autolock-picker")
                    }
                    divider
                    row("faceid", "Face ID", app.localFaceIdOn() ? "On" : "Off")
                    divider
                    Button { app.lock() } label: { row("lock", "Lock now", nil) }.buttonStyle(.plain).accessibilityIdentifier("lock")
                    divider
                    Button { phraseGate = true } label: { row("key", "Master key", "Show", chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-recovery-phrase")
                    divider
                    NavigationLink { HealthView() } label: { row("heart", "Health", weak.map { $0 == 0 ? "All good" : "\($0) weak" }, chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-health")
                }
                header("Data")
                group {
                    Button { exportBackup() } label: { row("square.and.arrow.up", "Export a backup", nil, chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-export-backup")
                    divider
                    Button { syncSheet = true } label: { row("arrow.triangle.2.circlepath", "Turn on sync", nil, chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-turn-on-sync")
                    divider
                    Button { vaultsSheet = true } label: { row("lock", "Vaults", "\(app.vaults.count)", chevron: true) }
                        .buttonStyle(.plain).accessibilityIdentifier("settings-vaults")
                }
                ErrorLine(text: backupErr).padding(.horizontal, 16)
                header("Sharing")
                group {
                    ForEach(Array(Self.syncAreas.enumerated()), id: \.element.id) { i, a in
                        if i > 0 { divider }
                        NavigationLink {
                            NeedsSyncCard(area: a.title, title: a.card, icon: a.icon, message: a.message).pushedBack("Settings")
                        } label: { row(a.icon, a.title, "Needs sync", chevron: true) }
                            .buttonStyle(.plain).accessibilityIdentifier("locked-\(a.id)")
                    }
                }
                NavigationLink { RemoveVaultView() } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "trash").frame(width: 22).accessibilityHidden(true)
                        Text("Remove this vault from this iPhone").font(.system(size: 17))
                        Spacer(minLength: 0)
                    }.foregroundStyle(t.redText).padding(.horizontal, 14).frame(height: 50)
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                }.buttonStyle(.plain).accessibilityIdentifier("settings-remove-vault").padding(.top, 8)
                Text("Asks for your master key first. Exported backups are not touched.")
                    .font(.system(size: 13)).foregroundStyle(t.textTertiary).padding(.horizontal, 16)
            }.padding(.horizontal, 16).padding(.bottom, 30)
        }
        .background(t.surface)
        .onChange(of: autoLock) { _, v in Prefs.autoLockMin = v }
        .sheet(isPresented: $vaultsSheet) { VaultsSheet() }
        #if DEBUG
        .defaultScrollAnchor(UserDefaults.standard.bool(forKey: "BBDebugScrollEnd") ? .bottom : .top)
        #endif
        .sheet(isPresented: $syncSheet) { TurnOnSyncSheet() }
        .sheet(isPresented: $phraseGate) { LocalPhraseSheet() }
        #if DEBUG
        .task { await app.debugSeedItems(); if UserDefaults.standard.string(forKey: "BBDebugRemove") != nil || UserDefaults.standard.bool(forKey: "BBDebugRemoveOpen") { debugRemoveOpen = true } }
        .navigationDestination(isPresented: $debugRemoveOpen) { RemoveVaultView() }
        #endif
        .sheet(item: $backupFile) { f in SettingsShareFile(url: f.url) { try? FileManager.default.removeItem(at: f.url); backupFile = nil } }
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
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
        } catch { backupErr = "The backup could not be written. Try again." }
    }

    private var signOutCard: some View {
        ZStack(alignment: .bottom) {
            Color.black.opacity(0.35).ignoresSafeArea().onTapGesture { confirmSignOut = false }
            VStack(alignment: .leading, spacing: 10) {
                Text("Sign out of Beebeeb Pass?").font(.system(size: 20, weight: .bold))
                Text("Your vault and keys are removed from this iPhone. Your data stays encrypted on Beebeeb; signing in again opens it. Your other devices stay signed in.")
                    .font(.system(size: 15)).foregroundStyle(t.textSecondary)
                Button { keepCopy.toggle() } label: {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: keepCopy ? "checkmark.square.fill" : "square").foregroundStyle(keepCopy ? t.accentDeep : t.textTertiary)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Keep a copy on this iPhone as an offline vault").font(.system(size: 15, weight: .semibold)).multilineTextAlignment(.leading)
                            Text("Vaults shared with you are not copied").font(.system(size: 13)).foregroundStyle(t.textSecondary)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.buttonStyle(.plain).accessibilityIdentifier("keep-copy")
                HStack(spacing: 12) {
                    Button { confirmSignOut = false; keepCopy = false } label: {
                        Text("Cancel").font(.system(size: 17, weight: .semibold)).foregroundStyle(t.text)
                            .frame(maxWidth: .infinity).frame(height: 50)
                            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    }.accessibilityIdentifier("cancel-sign-out")
                    Button {
                        confirmSignOut = false
                        if keepCopy { keepCopy = false; goOffline = true } else { Task { await app.signOut() } }
                    } label: {
                        Text(keepCopy ? "Continue" : "Sign out").font(.system(size: 17, weight: .semibold)).foregroundStyle(.white)
                            .frame(maxWidth: .infinity).frame(height: 50)
                            .background(Color(red: 0.93, green: 0.25, blue: 0.27), in: RoundedRectangle(cornerRadius: Radius.xl))
                    }.accessibilityIdentifier("confirm-sign-out")
                }.padding(.top, 6)
            }.padding(18).background(t.surface, in: RoundedRectangle(cornerRadius: 28)).padding(.horizontal, 12).padding(.bottom, 8)
        }
    }
    private var divider: some View { Divider().overlay(t.separator).padding(.leading, 54) }
    private func header(_ s: String) -> some View {
        Text(s.uppercased()).font(.system(size: 13)).tracking(0.4).foregroundStyle(t.textTertiary).padding(.top, 8).padding(.leading, 16)
    }
    private func group(@ViewBuilder _ c: () -> some View) -> some View {
        VStack(spacing: 0, content: c)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }
    private func row(_ icon: String, _ title: String, _ value: String?, chevron: Bool = false,
                     @ViewBuilder trailing: () -> some View = { EmptyView() }) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).frame(width: 22).foregroundStyle(t.textSecondary).accessibilityHidden(true).accessibilityIdentifier("row-icon-\(title)")
            Text(title).font(.system(size: 17))
            Spacer()
            trailing()
            if let value { Text(value).font(.system(size: 17)).foregroundStyle(t.textSecondary) }
            if chevron { Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary) }
        }.padding(.horizontal, 14).frame(height: 44).contentShape(Rectangle())
    }
}

/// Vaults sheet: the vaults of this account, switch and add (PI-15 "Vaults").
struct VaultsSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var err: String?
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
                            HStack { Text(v.name); Spacer(); if v.id == app.selected?.id { Image(systemName: "checkmark").foregroundStyle(t.accentDeep) } }
                        }.accessibilityIdentifier("vault-\(v.name)")
                    }
                }
                Section("New vault") {
                    TextField("Name", text: $name).accessibilityIdentifier("new-vault-name")
                    Button("Create vault") {
                        let s = app.session, n = name.trimmingCharacters(in: .whitespaces)
                        guard !n.isEmpty else { return }
                        Task {
                            do { _ = try await Task.detached { try s.createVault(name: n, icon: "") }.value; name = ""; await app.loadVaults() }
                            catch { err = AppModel.message(error) }
                        }
                    }.accessibilityIdentifier("create-vault")
                    ErrorLine(text: err)
                }
            }
            .scrollContentBackground(.hidden).background(t.surface)
            .listRowBackground(t.card)
            .navigationTitle("Vaults").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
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
    @State private var sum: HealthSummary?
    @State private var err: String?
    private let rows: [(String, String, String, String)] = [
        ("weak", "exclamationmark.circle", "Weak passwords", "These passwords are easy to guess. Change them to something stronger."),
        ("reused", "arrow.triangle.2.circlepath", "Reused passwords", "These items use the same password as another item. If one site leaks it, both are open."),
        ("http", "lock.open", "Sites without https", "These sites do not use a secure connection."),
        ("missing_2fa", "clock", "Missing two-factor", "These sites offer two-factor sign-in, but it is not set up here."),
        ("old", "clock", "Not changed in a year", "These passwords have not changed for over a year.")]
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                if let sum {
                    let n = max(app.items.filter { $0.item.password != nil }.count, 1)
                    let score = max(0, 100 - sum.total * 100 / (n * 2))
                    ZStack {
                        Circle().stroke(t.separator, lineWidth: 6)
                        Circle().trim(from: 0, to: Double(score) / 100).stroke(t.green, style: StrokeStyle(lineWidth: 6, lineCap: .round)).rotationEffect(.degrees(-90))
                        Text("\(score)%").font(.system(size: 13, weight: .semibold))
                    }.frame(width: 96, height: 96).frame(maxWidth: .infinity).accessibilityIdentifier("health-score")
                    Text("TO FIX").font(.system(size: 13)).foregroundStyle(t.textTertiary)
                    VStack(spacing: 0) {
                        ForEach(rows, id: \.0) { k, icon, title, explain in
                            NavigationLink { HealthItemsView(title: title, explain: explain, ids: sum.ids(k)).pushedBack("Health") } label: {
                                HStack(spacing: 12) {
                                    Image(systemName: icon).frame(width: 30, height: 30).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                                    Text(title).font(.system(size: 17)); Spacer()
                                    Text("\(sum.count(k))").foregroundStyle(t.textSecondary).accessibilityIdentifier("health-\(k)")
                                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary)
                                }.padding(14).contentShape(Rectangle())
                            }.buttonStyle(.plain).accessibilityIdentifier("health-row-\(k)")
                        }
                    }.background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    Text("BREACHES").font(.system(size: 13)).foregroundStyle(t.textTertiary)
                    HStack(spacing: 12) {
                        Image(systemName: "shield").frame(width: 30, height: 30).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                        Text("Found in known breaches").font(.system(size: 17)); Spacer()
                        Text("\(sum.count("breached"))").foregroundStyle(t.textSecondary).accessibilityIdentifier("health-breached")
                    }.padding(14).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    Text("Checks run on this device. Breach look-ups send only a partial hash, never a password.")
                        .font(.system(size: 13)).foregroundStyle(t.textTertiary)
                } else if let err { ErrorLine(text: err) } else { ProgressView().frame(maxWidth: .infinity).padding(.top, 60) }
            }.padding(.horizontal, 16)
        }
        .background(t.surface).navigationTitle("Health").navigationBarTitleDisplayMode(.inline).pushedBack("Settings")
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
            do { sum = HealthSummary(json: try await Task.detached { try s.healthReport(vaultIds: ids) }.value) }
            catch { err = AppModel.message(error) }
        }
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
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                HStack(spacing: 12) {
                    Image(systemName: "airplane").frame(width: 34, height: 34).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                    Text("Travel mode").font(.system(size: 17, weight: .medium)); Spacer()
                    Toggle("", isOn: Binding(get: { on }, set: { v in
                        if v { Task { await set(true, token: nil) } } else { askPassword = true }
                    })).labelsHidden().tint(t.accent).disabled(!loaded).accessibilityIdentifier("travel-toggle")
                }.padding(14).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                if on {
                    Label("Travel mode is on. Vaults not marked safe are hidden on every device until you turn it off.", systemImage: "airplane")
                        .font(.system(size: 15)).padding(14).frame(maxWidth: .infinity, alignment: .leading)
                        .background(t.selection, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("travel-banner")
                }
                Text("SAFE TO TRAVEL").font(.system(size: 13)).foregroundStyle(t.textTertiary)
                VStack(spacing: 0) {
                    ForEach(app.vaults) { v in SafeRow(vault: v) }
                }.background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                Text("Turning it off asks for your password. Vaults marked safe stay available while it is on.")
                    .font(.system(size: 13)).foregroundStyle(t.textTertiary)
                ErrorLine(text: err)
            }.padding(.horizontal, 16)
        }
        .background(t.surface).navigationTitle("Travel mode").navigationBarTitleDisplayMode(.inline)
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
    @State private var safe = false
    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "lock").frame(width: 22).foregroundStyle(t.textSecondary)
            Text(vault.name).font(.system(size: 17)); Spacer()
            Toggle("", isOn: Binding(get: { safe }, set: { v in
                let s = app.session, id = vault.id
                Task {
                    if (try? await Task.detached { try s.vaultTravelSafe(vaultId: id, safe: v) }.value) != nil {
                        safe = v; UserDefaults.standard.set(v, forKey: "travelSafe-\(id)")
                    }
                }
            })).labelsHidden().tint(t.accent).accessibilityIdentifier("safe-\(vault.name)")
        }.padding(.horizontal, 14).frame(height: 48)
        .onAppear { safe = UserDefaults.standard.bool(forKey: "travelSafe-\(vault.id)") }
    }
}

/// PI-15e: sites Pass never offers to save a login for.
struct NeverOfferView: View {
    @Environment(\.theme) private var t
    @State private var hosts = Prefs.neverOffer
    @State private var entry = ""
    var body: some View {
        List {
            Section {
                HStack {
                    TextField("bank.nl", text: $entry).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .keyboardType(.URL).accessibilityIdentifier("never-offer-field")
                    Button("Add") {
                        let h = Prefs.host(entry); entry = ""
                        if !h.isEmpty && !hosts.contains(h) { hosts.append(h); hosts.sort(); Prefs.neverOffer = hosts }
                    }.accessibilityIdentifier("never-offer-add")
                }
            }
            Section {
                if hosts.isEmpty { Text("No sites yet.").foregroundStyle(t.textTertiary) }
                ForEach(hosts, id: \.self) { h in Text(h).font(.bbMono) }
                    .onDelete { hosts.remove(atOffsets: $0); Prefs.neverOffer = hosts }
            } footer: { Text("Swipe a site to remove it.") }
        }
        .navigationTitle("Never offer on").navigationBarTitleDisplayMode(.inline)
    }
}

/// Pushed screens: the app's own back control (text colour, chevron) instead of the system blue one.
struct PushedBack: ViewModifier {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    let label: String
    func body(content: Content) -> some View {
        content.navigationBarBackButtonHidden(true).toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button { dismiss() } label: {
                    HStack(spacing: 4) { Image(systemName: "chevron.left").font(.system(size: 15, weight: .semibold)); Text(label) }
                }.foregroundStyle(t.text).accessibilityIdentifier("back")
            }
        }
    }
}
extension View { func pushedBack(_ label: String) -> some View { modifier(PushedBack(label: label)) } }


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
    let area: String
    var title: String? = nil
    var icon: String = "lock.icloud"
    var message: String = "Your vault stays encrypted; we still can't read it."
    var largeTitle = false
    @State private var sheet = false
    var body: some View {
        VStack(spacing: 14) {
            Spacer(minLength: 0)
            if icon == "lock.icloud" {
                Image(systemName: icon).font(.system(size: 30)).foregroundStyle(t.textTertiary)
            } else {
                Image(systemName: icon).font(.system(size: 24)).foregroundStyle(t.textSecondary)
                    .frame(width: 52, height: 52).background(t.tile, in: RoundedRectangle(cornerRadius: 14))
            }
            Text(title ?? "\(area) needs sync.").font(.system(size: 20, weight: .bold)).multilineTextAlignment(.center)
                .accessibilityIdentifier("needs-sync-title")
            Text(message).font(.system(size: 15)).foregroundStyle(t.textSecondary)
                .multilineTextAlignment(.center).accessibilityIdentifier("needs-sync-body")
            PrimaryButton(title: "Turn on sync", id: "turn-on-sync") { sheet = true }.padding(.top, 6)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 24).frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(t.surface).accessibilityIdentifier("needs-sync-card")
        .navigationTitle(area).navigationBarTitleDisplayMode(largeTitle ? .large : .inline)
        .sheet(isPresented: $sheet) { TurnOnSyncSheet() }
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
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Recovery phrase").font(.system(size: 24, weight: .bold))
            if let shown = words {
                Text("Your master key: 12 words. Anyone with these words can open your vault.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3), spacing: 8) {
                    ForEach(Array(shown.enumerated()), id: \.offset) { i, w in
                        HStack(spacing: 8) {
                            Text("\(i + 1)").font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 18, alignment: .trailing)
                            Text(w).font(.system(size: 16, design: .monospaced)).lineLimit(1).minimumScaleFactor(0.7)
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 10).frame(height: 38)
                        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    }
                }.accessibilityIdentifier("phrase-words")
                Text("Write them on paper. Don't screenshot them or send them.").font(.system(size: 15)).foregroundStyle(t.textTertiary)
                Spacer()
                PrimaryButton(title: "Done", id: "phrase-done") { words = nil; dismiss() }
            } else {
                Text("Confirm it is you before the words are shown.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                if app.localFaceIdOn() {
                    PrimaryButton(title: "Use Face ID", busy: working, id: "phrase-faceid") { Task { await faceId() } }
                }
                SecureField("Password", text: $password).textContentType(.password).padding(.horizontal, 12).frame(height: 46)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("phrase-password")
                ErrorLine(text: err)
                Spacer()
                PrimaryButton(title: "Show the words", busy: working, id: "phrase-show") { Task { await withPassword() } }
            }
        }.padding(24).background(t.surface).presentationDetents([.large])
    }
    private func reveal() {
        do { words = try app.session.localPhraseWords(); err = nil }
        catch { err = "The phrase could not be read. Try again." }
    }
    private func faceId() async {
        working = true; defer { working = false }
        switch await KeyStore().localFaceIdSecretResult(reason: "Show your recovery phrase") {
        case .secret: reveal()
        case .cancelled: err = nil
        default: err = "Face ID did not match. Use your password."
        }
    }
    private func withPassword() async {
        let pw = password; guard !pw.isEmpty else { err = "Enter your password."; return }
        working = true; defer { working = false }
        let f = URLSessionFetch(base: "http://localhost:0")
        let ok = await Task.detached { (try? PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: pw)) != nil }.value
        password = ""
        if ok { reveal() } else { err = "Wrong password." }
    }
}
