import SwiftUI
import UniformTypeIdentifiers

/// Where the import was opened from: the last step of the offline setup, or Settings > Import.
enum ImportEntry { case setup, settings }

/// Import. The setup entry is the existing step (PI-K14); the Settings entry lists every source.
struct ImportView: View {
    let entry: ImportEntry
    var body: some View { LocalImportView(entry: entry) }
}

// MARK: import (PI-K14, PI-O60..O62c)

/// One row per source family; the file picked decides which of its formats parses (`format(fileName:head:)`).
enum ImportSource: CaseIterable, Identifiable {
    case onePassword, bitwarden, proton, chrome, apple, firefox, lastpass, dashlane, nordpass, keeper, keepass, beebeeb, appleDirect
    var id: Self { self }
    static var all: [ImportSource] { allCases.filter { $0 != .appleDirect || CredentialExchange.importEnabled } }
    /// Rows of the setup step (PI-K14); Settings lists every source.
    static let setupList: [ImportSource] = [.onePassword, .bitwarden, .chrome, .proton]
    var name: String {
        switch self {
        case .onePassword: return "1Password"
        case .bitwarden: return "Bitwarden"
        case .proton: return "Proton Pass"
        case .chrome: return "Chrome, Edge, Brave"
        case .apple: return "Apple Passwords"
        case .firefox: return "Firefox"
        case .lastpass: return "LastPass"
        case .dashlane: return "Dashlane"
        case .nordpass: return "NordPass"
        case .keeper: return "Keeper"
        case .keepass: return "KeePass"
        case .beebeeb: return "Beebeeb backup"
        case .appleDirect: return "Another app (direct)"
        }
    }
    /// The row title in the setup list (PI-K14 says "Proton", "Chrome").
    var rowTitle: String { self == .proton ? "Proton" : self == .chrome ? "Chrome" : name }
    var sub: String {
        switch self {
        case .onePassword: return ".1pux export"
        case .bitwarden: return ".json export"
        case .proton: return "Proton Pass export"
        case .chrome: return "Passwords .csv"
        case .apple: return "Passwords .csv"
        case .firefox, .lastpass, .nordpass: return ".csv export"
        case .dashlane, .keeper: return ".csv or .json export"
        case .keepass: return ".kdbx, .xml or .csv"
        case .beebeeb: return "Encrypted export, needs its file password"
        case .appleDirect: return "Credential Exchange, no file, passkeys included"
        }
    }
    var letter: String {
        switch self {
        case .chrome: return "C"
        case .bitwarden: return "B"
        case .proton: return "P"
        case .apple: return "A"
        case .onePassword: return "1"
        default: return String(name.prefix(1))
        }
    }
    /// The crate's format ids this source can be.
    var formats: [String] {
        switch self {
        case .onePassword: return ["1pux", "1password-csv"]
        case .bitwarden: return ["bitwarden-json", "bitwarden-csv"]
        case .proton: return ["proton-json", "proton-csv"]
        case .chrome: return ["chrome-csv"]
        case .apple: return ["safari-csv"]
        case .firefox: return ["firefox-csv"]
        case .lastpass: return ["lastpass-csv"]
        case .dashlane: return ["dashlane-csv", "dashlane-json"]
        case .nordpass: return ["nordpass-csv"]
        case .keeper: return ["keeper-csv", "keeper-json"]
        case .keepass: return ["kdbx", "keepass-xml", "keepass-csv"]
        case .beebeeb: return ["beebeeb"]
        case .appleDirect: return ["cxf"]
        }
    }
    var slug: String {
        switch self {
        case .onePassword: return "1password"
        case .proton: return "proton-pass"
        case .chrome: return "chrome"
        case .apple: return "apple-passwords"
        case .appleDirect: return "apple-passwords-direct"
        default: return name.lowercased().replacingOccurrences(of: " ", with: "-")
        }
    }
    var title: String { self == .beebeeb ? "Import a Beebeeb backup" : "Import from \(name)" }
    var help: URL { URL(string: "https://beebeeb.io/support/pass/import#\(slug)")! }

    /// The family's format for this file: the crate's guess when it belongs to the family, else by extension, else the first.
    func format(fileName: String, head: Data) -> String {
        if let g = guessImportFormat(fileName: fileName, firstBytes: Data(head.prefix(4096))), formats.contains(g) { return g }
        let ext = (fileName as NSString).pathExtension.lowercased()
        let byExt: [String: String] = ["1pux": "1pux", "kdbx": "kdbx", "xml": "keepass-xml"]
        if let f = byExt[ext], formats.contains(f) { return f }
        if ext == "json", let f = formats.first(where: { $0.hasSuffix("json") }) { return f }
        if ext == "csv", let f = formats.first(where: { $0.hasSuffix("csv") }) { return f }
        return formats[0]
    }
}

/// A picked file that still needs its password (or a second try at it).
struct ImportLocked {
    let source: ImportSource
    let format: String
    let fileName: String
    let data: Data
    var wrong = false
}

struct ImportPending {
    let source: ImportSource
    let fileName: String
    let size: Int
    let data: Data
    let preview: ImportPreview
    var format = ""
    var password: String? = nil
    /// What "Update matching items" would do in the target vault; nil until it is worked out (or when it cannot be).
    var plan: ImportPlanCounts? = nil
    /// "Update matching items" (on by default when the vault already has items) or "Add everything as new".
    var updateMatching = false
    /// "Keep Proton's vaults" (on by default when the file has vaults); off imports into the chosen vault with the vault names as tags.
    var keepVaults = true
    var keepsVaults: Bool { keepVaults && !preview.vaults.isEmpty }
    var found: Int { Int(preview.total) + preview.skipped.count }
    /// The exchange path names the sending app; file imports keep their source's title.
    var title: String { source == .appleDirect ? "Import from \(fileName)" : source.title }
}

struct ImportDone {
    let source: ImportSource
    let fileName: String
    let imported: Int
    var updated = 0
    var unchanged = 0
    var duplicates = 0
    /// Per vault, when the import kept the source's vaults.
    var vaults: [ImportVaultResult] = []
    let found: Int
    let skipped: [SkippedItem]
    var partial: Bool
}

enum ImportScreen {
    case offer
    case password(ImportLocked)
    case preview(ImportPending)
    case running(ImportPending)
    case done(ImportDone)
    case failed(ImportSource, String)
}

@MainActor
final class ImportModel: ObservableObject {
    @Published var screen: ImportScreen = .offer
    /// The vault the import writes into (set by the view from the selected vault).
    @Published var targetVaultId: String? { didSet { if oldValue != targetVaultId { refreshPlan() } } }
    /// Set by the view; the plan is worked out against this session's vault.
    var session: PassSession?
    /// Set by the view; reloaded after an import that made vaults.
    weak var app: AppModel?
    private var planTask: Task<Void, Never>?
    /// Presents the picker. SwiftUI clears it when the picker dismisses, before the completion runs,
    /// so the source the completion needs is kept apart in `pickedSource`.
    @Published var picking: ImportSource? { didSet { if let p = picking { pickedSource = p } } }
    private(set) var pickedSource: ImportSource?
    private var lastSource: ImportSource = .onePassword

    static func sizeText(_ n: Int) -> String {
        n >= 1_000_000 ? String(format: "%.1f MB", Double(n) / 1_000_000) : n >= 1000 ? "\(n / 1000) KB" : "\(n) B"
    }

    /// A picked or debug-supplied file: the preview runs off the main thread, nothing is stored.
    func load(_ url: URL, source: ImportSource) async {
        lastSource = source
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let name = url.lastPathComponent
        let data: Data
        do { data = try Data(contentsOf: url) } catch { screen = .failed(source, String(localized: "That file couldn't be read. Choose another file, or pick another source.")); return }
        await preview(ImportLocked(source: source, format: source.format(fileName: name, head: data.prefix(4096)), fileName: name, data: data), password: nil)
    }

    /// Credential Exchange data from the system: no file, nothing stored; it previews like a file does.
    /// `exporter` is the sending app's display name from the system (ASExportedCredentialData.exporterDisplayName);
    /// without one the screen says "another app".
    func loadCXF(_ data: Data, exporter: String? = nil) async {
        lastSource = .appleDirect
        let name = exporter?.trimmingCharacters(in: .whitespacesAndNewlines).prefix(40)
        await preview(ImportLocked(source: .appleDirect, format: "cxf", fileName: name.map(String.init).flatMap { $0.isEmpty ? nil : $0 } ?? "another app", data: data), password: nil)
    }

    private static func raw(_ e: Error) -> String {
        if case PassFfiError.Failed(let m) = e { return m }
        return "\(e)"
    }

    /// Previews `f`; a password-protected file asks for its password (again, marked wrong, when it did not open).
    func preview(_ f: ImportLocked, password: String?) async {
        let fmt = f.format, data = f.data
        let r: Result<ImportPreview, Error> = await Task.detached {
            do { return .success(try importPreview(format: fmt, data: data, password: password)) } catch { return .failure(error) }
        }.value
        let source = f.source
        switch r {
        case .failure(let e):
            let raw = Self.raw(e)
            if raw.contains("wrong_password") { var l = f; l.wrong = true; screen = .password(l) }
            else if raw.contains("password_required") { screen = .password(f) }
            else if raw.contains("encrypted_unsupported") {
                screen = .failed(source, String(localized: "That file is encrypted in a way Pass can't open. Export it again from \(source.name) without encryption, or pick another source."))
            } else {
                screen = .failed(source, String(localized: "That file isn't a \(source.name) export. Choose the file \(source.name) saved when you exported, or pick another source."))
            }
        case .success(let p):
            if p.total == 0 {
                screen = .failed(source, String(localized: "That file has no items to import. Choose the file \(source.name) saved when you exported, or pick another source."))
            } else {
                screen = .preview(ImportPending(source: source, fileName: f.fileName, size: data.count, data: data, preview: p, format: fmt, password: password))
                refreshPlan()
            }
        }
    }

    /// Works out, off the main thread, what updating matching items would do in the target vault (all import paths,
    /// file and Credential Exchange, end up here). Switches "Update matching items" on when the vault has items.
    func refreshPlan() {
        planTask?.cancel()
        guard case .preview(let p) = screen, let s = session, let vid = targetVaultId else { return }
        let fmt = p.format, data = p.data, pw = p.password
        planTask = Task {
            let plan = try? await Task.detached(priority: .userInitiated) { try s.importPlan(vaultId: vid, format: fmt, data: data, password: pw) }.value
            guard !Task.isCancelled, case .preview(var cur) = screen, cur.data == p.data else { return }
            let first = cur.plan == nil
            cur.plan = plan
            if first || plan == nil { cur.updateMatching = (plan?.existing ?? 0) > 0 }
            screen = .preview(cur)
        }
    }

    func setKeepVaults(_ on: Bool) {
        guard case .preview(var p) = screen else { return }
        p.keepVaults = on
        screen = .preview(p)
    }

    func setUpdateMatching(_ on: Bool) {
        guard case .preview(var p) = screen else { return }
        p.updateMatching = on
        screen = .preview(p)
    }

    /// The picker's completion: loads with the source captured when the picker opened.
    func finishPick(_ result: Result<URL, Error>) {
        guard let s = pickedSource else { return }
        pickedSource = nil
        if case .success(let u) = result { Task { await load(u, source: s) } }
    }

    func chooseAnother() { picking = lastSource }

    /// Writes into the chosen vault off the main thread. A thrown commit shows the failed screen with the error as body.
    func commit(_ p: ImportPending, session: PassSession, vaultId: String) async {
        screen = .running(p)
        let fmt = p.format, data = p.data, pw = p.password, upd = p.updateMatching
        if p.keepsVaults {
            let v: Result<ImportVaultsOutcome, Error> = await Task.detached(priority: .userInitiated) {
                do { return .success(try session.importCommitIntoVaults(fallbackVaultId: vaultId, format: fmt, data: data, password: pw, updateMatching: upd)) } catch { return .failure(error) }
            }.value
            switch v {
            case .failure(let e): screen = .failed(p.source, AppModel.message(e))
            case .success(let o):
                await app?.loadVaults(); if let app { await VaultIndex.shared.refresh(app: app) }
                let failed = o.failed.map { f -> SkippedItem in
                    let parts = f.split(separator: ":", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
                    return SkippedItem(label: parts.first ?? f, reason: parts.count > 1 ? parts[1] : "save failed")
                }
                screen = .done(ImportDone(source: p.source, fileName: p.fileName, imported: o.vaults.reduce(0) { $0 + Int($1.imported) },
                                          updated: o.vaults.reduce(0) { $0 + Int($1.updated) }, unchanged: o.vaults.reduce(0) { $0 + Int($1.unchanged) },
                                          vaults: o.vaults, found: p.found, skipped: p.preview.skipped + failed, partial: !o.failed.isEmpty))
            }
            return
        }
        let r: Result<ImportOutcome, Error> = await Task.detached(priority: .userInitiated) {
            do { return .success(try session.importCommitMode(vaultId: vaultId, format: fmt, data: data, password: pw, updateMatching: upd)) } catch { return .failure(error) }
        }.value
        switch r {
        case .failure(let e): screen = .failed(p.source, AppModel.message(e))
        case .success(let o):
            let skipped = p.preview.skipped + o.failed
            screen = .done(ImportDone(source: p.source, fileName: p.fileName, imported: Int(o.imported), updated: Int(o.updated), unchanged: Int(o.unchanged),
                                      duplicates: Int(o.duplicatesFound), found: p.found, skipped: skipped, partial: !o.failed.isEmpty))
        }
    }

    #if DEBUG
    /// Frame demo data for the states the simulator cannot reach by hand (PI-O60..O62c).
    func debug(_ name: String) {
        let skips = [SkippedItem(label: "a", reason: "type not supported"), SkippedItem(label: "b", reason: "type not supported"),
                     SkippedItem(label: "c", reason: "type not supported"), SkippedItem(label: "d", reason: "no password"),
                     SkippedItem(label: "e", reason: "no password"), SkippedItem(label: "f", reason: "already in your vault")]
        let prev = ImportPreview(total: 206, logins: 171, notes: 14, cards: 12, identities: 0, other: 9, skipped: skips, collections: [], vaults: [])
        let p = ImportPending(source: .onePassword, fileName: "1password-export.1pux", size: 2_100_000, data: Data(), preview: prev)
        switch name {
        case "import-preview": screen = .preview(p)
        case "import-progress": screen = .running(p)
        case "import-done": screen = .done(ImportDone(source: .onePassword, fileName: p.fileName, imported: 206, found: 212, skipped: skips, partial: false))
        case "import-partial":
            let eight = skips + [SkippedItem(label: "g", reason: "save failed"), SkippedItem(label: "h", reason: "save failed")]
            screen = .done(ImportDone(source: .onePassword, fileName: p.fileName, imported: 204, found: 212, skipped: eight, partial: true))
        case "import-failed":
            screen = .failed(.onePassword, "That file isn't a 1Password export. Choose the file 1Password saved when you exported, or pick another source.")
        case "import-pickrace": Task { await pickRace() }
        default: break
        }
    }

    /// Simulates the picker dismissing (which clears `picking`) before its completion runs, then a real pick.
    /// Passes when the pick reaches `load` (the screen leaves the offer); logs PICKRACE PASS/FAIL.
    func pickRace() async {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("not-an-export.txt")
        try? Data("hello".utf8).write(to: url)
        picking = .bitwarden
        picking = nil   // what the fileImporter binding setter does on dismiss
        finishPick(.success(url))
        for _ in 0..<50 { if case .offer = screen { try? await Task.sleep(nanoseconds: 100_000_000) } else { break } }
        if case .offer = screen { NSLog("PICKRACE FAIL: pick dropped") } else { NSLog("PICKRACE PASS") }
    }
    #endif
}

struct LocalImportView: View {
    var entry: ImportEntry = .setup
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @StateObject private var model = ImportModel()
    @State private var shared: SharedFile?
    @State private var showAll = false
    @State private var filePassword = ""
    @State private var showDirect = false
    @ObservedObject private var exchange = CredentialExchangeInbox.shared
    private var inSettings: Bool { entry == .settings }

    /// Debug builds only: `-BBDebugImportFile <path>` is the file for any pick; `-BBDebugImportDir <dir>` holds one file per
    /// source named by its slug (1password.1pux, chrome.csv, ...), so a driver can run every source without the system picker.
    private func debugFile(for s: ImportSource) -> String? {
        #if DEBUG
        if let p = UserDefaults.standard.string(forKey: "BBDebugImportFile") { return p }
        guard let dir = UserDefaults.standard.string(forKey: "BBDebugImportDir"),
              let f = ((try? FileManager.default.contentsOfDirectory(atPath: dir)) ?? []).first(where: { ($0 as NSString).deletingPathExtension == s.slug })
        else { return nil }
        return (dir as NSString).appendingPathComponent(f)
        #else
        return nil
        #endif
    }

    /// Data the system handed over (Credential Exchange): previewed like a picked file.
    private func takeExchange() {
        guard CredentialExchange.importEnabled else { return }
        #if DEBUG
        if exchange.pending == nil, let p = UserDefaults.standard.string(forKey: "BBDebugCXFFixture"), let d = FileManager.default.contents(atPath: p) { exchange.put(d) }
        #endif
        let from = exchange.exporterName
        if let d = exchange.take() { Task { await model.loadCXF(d, exporter: from) } }
    }

    private func pick(_ s: ImportSource) {
        if s == .appleDirect { showDirect = true; return }
        if let path = debugFile(for: s) { Task { await model.load(URL(fileURLWithPath: path), source: s) } }
        else { model.picking = s }
    }

    var body: some View {
        Group {
            switch model.screen {
            case .offer: offer
            case .password(let f): passwordStep(f)
            case .preview(let p): preview(p)
            case .running(let p): running(p)
            case .done(let d): done(d)
            case .failed(let s, let msg): failed(s, msg)
            }
        }
        .fileImporter(isPresented: Binding(get: { model.picking != nil }, set: { if !$0 { model.picking = nil } }),
                      allowedContentTypes: [.item]) { result in
            model.finishPick(result)
        }
        .sheet(item: $shared) { f in ShareFileSheet(url: f.url) { try? FileManager.default.removeItem(at: f.url); shared = nil } }
        .alert("Move from another app", isPresented: $showDirect) {
            Button("OK", role: .cancel) {}
        } message: { Text("In Passwords, Proton Pass or another app that supports it, choose Export Data to Another App, then pick Pass. No file is made.") }
        .onChange(of: exchange.pending) { _, _ in takeExchange() }
        .modifier(SettingsImportChrome(active: inSettings, atOffer: { if case .offer = model.screen { return true } else { return false } }(),
                                       back: { filePassword = ""; model.screen = .offer }))
        .onAppear {
            model.session = app.session
            model.app = app
            model.targetVaultId = app.selected?.id
            takeExchange()
            #if DEBUG
            if let n = app.debugStageName, n.hasPrefix("import-") { model.debug(n) }
            #endif
        }
    }

    // PI-K14 (setup: four rows, then "More sources") and the Settings list (every source, each with its support link)
    private var shownSources: [ImportSource] { inSettings || showAll ? ImportSource.all : ImportSource.setupList }

    private func sourceRow(_ s: ImportSource) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { pick(s) } label: {
                HStack(spacing: 14) {
                    Text(s.letter).font(.subheadline.weight(.bold)).frame(width: 36, height: 36)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: 9)).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(s.rowTitle).font(.body); Text(s.sub).font(.callout).foregroundStyle(t.textTertiary)
                    }
                    Spacer()
                    Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
                }.padding(.horizontal, 16).padding(.vertical, 12).contentShape(Rectangle())
            }.buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("import-source-\(s.slug)")
            if inSettings && s != .appleDirect {
                Link(destination: s.help) {
                    Text("How to export from \(s.name)").font(.footnote).underline().foregroundStyle(t.textSecondary)
                        .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
                }.padding(.leading, 66).padding(.trailing, 16).padding(.bottom, 6).accessibilityIdentifier("import-help-\(s.slug)")
            }
        }
    }

    private var offer: some View {
        let list = VStack(alignment: .leading, spacing: Space.lg) {
            if !inSettings { LocalHeader(lit: 5, name: "Import").padding(.top, Space.md) }
            ScreenTitle(title: inSettings ? String(localized: "Import passwords") : String(localized: "Bring your passwords"),
                        sub: inSettings ? String(localized: "Choose where your passwords are now. You pick the file next.")
                                        : String(localized: "Import from another password manager now, or start with an empty vault."))
            VStack(spacing: 0) {
                ForEach(Array(shownSources.enumerated()), id: \.element) { i, s in
                    if i > 0 { Divider().padding(.leading, 70) }
                    sourceRow(s)
                }
            }.card(t)
            if !inSettings && !showAll {
                TextAction(title: String(localized: "More sources"), id: "import-more-sources") { showAll = true }
            }
            Text("The file is read and encrypted on this iPhone. Nothing is sent anywhere.").font(.subheadline).foregroundStyle(t.textTertiary)
            ErrorLine(text: app.error)
        }
        return Group {
            if inSettings {
                ScrollView { list.padding(.horizontal, 20).padding(.bottom, 12) }
            } else {
                VStack(alignment: .leading, spacing: Space.lg) {
                    ScrollView { list }
                    PrimaryButton(title: String(localized: "Open my vault"), busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
                    Text("You can import later from Settings > Data.").font(.subheadline).foregroundStyle(t.textTertiary).frame(maxWidth: .infinity)
                }.padding(.horizontal, 20).padding(.bottom, 12)
            }
        }
    }

    /// A password-protected file: its own password, asked here, never stored.
    private func passwordStep(_ f: ImportLocked) -> some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            if !inSettings { LocalHeader(lit: 5, name: "Import") }
            ScreenTitle(title: String(localized: "This file has a password"),
                        sub: String(localized: "Enter the password you set when you exported \(f.fileName). It is used on this iPhone only."))
            BBField(label: String(localized: "File password"), icon: "lock", text: $filePassword, secure: true, id: "import-file-password",
                    onSubmit: { Task { await openLocked(f) } }) { EmptyView() }
            if f.wrong { Text("That password didn't open the file. Check it and try again.").font(.subheadline).foregroundStyle(t.red).accessibilityIdentifier("import-wrong-password") }
            Spacer(minLength: 0)
            PrimaryButton(title: String(localized: "Open file"), busy: false, id: "import-open-file") { Task { await openLocked(f) } }
                .disabled(filePassword.isEmpty)
        }.padding(.horizontal, 20).padding(.bottom, 12)
        .modifier(SetupBack(active: !inSettings) { filePassword = ""; model.screen = .offer })
    }

    private func openLocked(_ f: ImportLocked) async {
        let pw = filePassword
        guard !pw.isEmpty else { return }
        await model.preview(f, password: pw)
        if case .password = model.screen {} else { filePassword = "" }
    }

    private func countsLine(_ p: ImportPreview) -> String {
        func n(_ v: UInt64, _ one: String, _ many: String) -> String? { v == 0 ? nil : "\(v) \(v == 1 ? one : many)" }
        return [n(p.logins, "login", "logins"), n(p.notes, "note", "notes"), n(p.cards, "card", "cards"),
                n(p.identities, "identity", "identities"), n(p.other, "other", "other")].compactMap { $0 }.joined(separator: ", ")
    }

    // PI-O60
    private func preview(_ p: ImportPending) -> some View {
        let groups = Dictionary(grouping: p.preview.skipped, by: { $0.reason }).sorted { $0.value.count > $1.value.count || ($0.value.count == $1.value.count && $0.key < $1.key) }
        return VStack(alignment: .leading, spacing: Space.lg) {
            if !inSettings { LocalHeader(lit: 5, name: "Import") }
            ScreenTitle(title: p.title, sub: "Read and encrypted on this iPhone. Nothing is sent anywhere.")
            VStack(alignment: .leading, spacing: 8) {
                sectionLabel("FILE")
                HStack(spacing: 14) {
                    Image(systemName: "doc").font(.title3.weight(.light)).foregroundStyle(t.textSecondary).frame(width: 28)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.fileName).font(.body).lineLimit(1)
                        Text(p.source == .appleDirect ? "Direct from \(p.fileName) · \(ImportModel.sizeText(p.size))" : "From Files · \(ImportModel.sizeText(p.size))").font(.callout).foregroundStyle(t.textTertiary)
                    }.accessibilityIdentifier("preview-file")
                    Spacer()
                }.padding(.horizontal, 16).padding(.vertical, 12).card(t)
            }
            VStack(alignment: .leading, spacing: 8) {
                sectionLabel("\(p.found) FOUND, \(p.preview.skipped.count) SKIPPED").accessibilityIdentifier("preview-found")
                VStack(spacing: 0) {
                    HStack(spacing: 14) {
                        Image(systemName: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(t.green)
                            .frame(width: 36, height: 36).background(t.green.opacity(0.16), in: RoundedRectangle(cornerRadius: 9))
                        VStack(alignment: .leading, spacing: 1) {
                            Text("\(p.preview.total) ready to import").font(.body)
                            Text(countsLine(p.preview)).font(.callout).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 0)
                    }.padding(.horizontal, 16).padding(.vertical, 12).accessibilityIdentifier("preview-ready")
                    if p.keepsVaults {
                        Divider().padding(.leading, 66)
                        HStack(alignment: .top, spacing: 14) {
                            Image(systemName: "square.stack.3d.up").font(.callout).foregroundStyle(t.textSecondary)
                                .frame(width: 36, height: 36).background(t.tile, in: RoundedRectangle(cornerRadius: 9))
                            VStack(alignment: .leading, spacing: 1) {
                                Text("\(p.preview.vaults.count) \(p.preview.vaults.count == 1 ? "vault stays a vault" : "vaults stay vaults")").font(.body)
                                Text(p.preview.vaults.map { "\($0.name) (\($0.items))" }.joined(separator: ", ")).font(.callout)
                                    .foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
                            }
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 16).padding(.vertical, 10).accessibilityIdentifier("preview-vaults")
                    } else if !p.preview.collections.isEmpty {
                        Divider().padding(.leading, 66)
                        HStack(alignment: .top, spacing: 14) {
                            Image(systemName: "tag").font(.callout).foregroundStyle(t.textSecondary)
                                .frame(width: 36, height: 36).background(t.tile, in: RoundedRectangle(cornerRadius: 9))
                            VStack(alignment: .leading, spacing: 1) {
                                Text("\(p.preview.collections.count) \(p.preview.collections.count == 1 ? "collection" : "collections") become tags").font(.body)
                                Text(p.preview.collections.map { "\($0.name) (\($0.count))" }.joined(separator: ", ")).font(.callout)
                                    .foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
                            }
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 16).padding(.vertical, 10).accessibilityIdentifier("preview-collections")
                    }
                    ForEach(groups, id: \.key) { g in
                        Divider().padding(.leading, 66)
                        HStack(spacing: 14) {
                            Image(systemName: "info.circle").font(.callout).foregroundStyle(t.textSecondary)
                                .frame(width: 36, height: 36).background(t.tile, in: RoundedRectangle(cornerRadius: 9))
                            Text("\(g.value.count) skipped: \(g.key)").font(.body)
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 16).padding(.vertical, 10)
                    }
                }.card(t)
            }
            if !p.preview.vaults.isEmpty { keepVaultsRow(p) }
            if app.vaults.count > 1 { targetPicker }
            modeRow(p)
            Spacer(minLength: 0)
            PrimaryButton(title: "Import \(p.preview.total) \(p.preview.total == 1 ? "item" : "items")", busy: false, id: "import-commit") {
                guard let vid = model.targetVaultId ?? app.selected?.id else {
                    model.screen = .failed(p.source, "That file couldn't be read. Choose another file, or pick another source.")
                    return
                }
                let s = app.session
                Task { await model.commit(p, session: s, vaultId: vid) }
            }
        }.padding(.horizontal, 20).padding(.bottom, 12)
        .modifier(SetupBack(active: !inSettings) { model.screen = .offer })
    }

    /// "Keep Proton's vaults": on, each source vault becomes a vault; off, everything goes into the chosen vault with the vault names as tags.
    private func keepVaultsRow(_ p: ImportPending) -> some View {
        Toggle(isOn: Binding(get: { p.keepVaults }, set: { model.setKeepVaults($0) })) {
            VStack(alignment: .leading, spacing: 1) {
                Text("Keep \(p.source.name == "Proton Pass" ? "Proton's" : "the source's") vaults").font(.body)
                Text(p.keepVaults ? "Each vault is made here, or filled if you have one with that name." : "Everything goes into one vault. The vault names become tags.")
                    .font(.callout).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
            }
        }.padding(.horizontal, 16).padding(.vertical, 12).card(t).accessibilityIdentifier("import-keep-vaults")
    }

    /// "Update matching items" (default on when the vault has items) or "Add everything as new", with the counts.
    private func modeRow(_ p: ImportPending) -> some View {
        let total = Int(p.preview.total)
        let sub: String
        if let c = p.plan, p.updateMatching {
            sub = String(localized: "\(c.updated) will be updated, \(c.added) added, \(c.unchanged) unchanged")
                + (c.duplicatesFound > 0 ? String(localized: ". \(c.duplicatesFound) duplicates found, left as they are.") : "")
        } else if p.updateMatching {
            sub = String(localized: "Checking what is already in your vault…")
        } else {
            sub = String(localized: "\(total) will be added as new items. Items already in your vault stay as they are.")
        }
        return VStack(alignment: .leading, spacing: 8) {
            sectionLabel(String(localized: "IF ITEMS ARE ALREADY IN YOUR VAULT"))
            Toggle(isOn: Binding(get: { p.updateMatching }, set: { model.setUpdateMatching($0) })) {
                VStack(alignment: .leading, spacing: 1) {
                    Text("Update matching items").font(.body)
                    Text(sub).font(.callout).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("import-mode-counts")
                }
            }.padding(.horizontal, 16).padding(.vertical, 12).card(t).accessibilityIdentifier("import-update-matching")
        }
    }

    private var targetPicker: some View {
        let writable = app.vaults.filter { $0.role == nil || $0.role == "owner" || $0.role == "manager" || $0.role == "editor" }
        let current = writable.first { $0.id == model.targetVaultId } ?? writable.first
        return VStack(alignment: .leading, spacing: 8) {
            sectionLabel(String(localized: "IMPORT INTO"))
            Menu {
                ForEach(writable) { v in Button(v.name) { model.targetVaultId = v.id } }
            } label: {
                HStack {
                    Text(current?.name ?? "").font(.body)
                    Spacer()
                    Image(systemName: "chevron.up.chevron.down").font(.footnote).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
                }.padding(.horizontal, 16).padding(.vertical, 14).card(t).foregroundStyle(t.text)
            }.accessibilityIdentifier("import-target-vault")
        }
    }

    private func sectionLabel(_ s: String) -> some View {
        Text(s).font(.footnote).foregroundStyle(t.textTertiary).padding(.leading, 16)
    }

    // PI-O61: no live count (the crate has no progress callback yet).
    private func running(_ p: ImportPending) -> some View {
        VStack(spacing: Space.md) {
            Spacer()
            Spinner()
            Text("Importing from \(p.source.name)").font(.largeTitle.weight(.bold)).tracking(-0.8).multilineTextAlignment(.center)
                .padding(.top, Space.md)
            Text("Encrypting \(p.preview.total) \(p.preview.total == 1 ? "item" : "items"). Keep Pass open.")
                .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-progress")
            Text("Everything stays on this iPhone. Nothing is sent anywhere.").font(.subheadline).foregroundStyle(t.textTertiary)
                .multilineTextAlignment(.center).padding(.top, 4)
            Spacer(); Spacer()
        }.padding(.horizontal, 20)
    }

    // PI-O62 / PI-O62b
    private func done(_ d: ImportDone) -> some View {
        let skipped = d.skipped.count
        let title = d.partial ? "Imported most of it"
            : d.updated > 0 ? "\(d.imported) added, \(d.updated) updated"
            : "\(d.imported) \(d.imported == 1 ? "item" : "items") imported"
        let body: String
        if d.partial { body = "\(d.imported) of \(d.found) imported. The \(skipped) skipped are listed with a reason. Nothing else was changed." }
        else if d.updated > 0 || d.unchanged > 0 { body = "\(d.unchanged) were already up to date." + (d.duplicates > 0 ? " \(d.duplicates) duplicates found in your vault were left as they are." : "") }
        else if skipped > 0 { body = "They're encrypted in your vault on this iPhone. The \(skipped) skipped are in the report." }
        else { body = "They're encrypted in your vault on this iPhone." }
        return VStack(spacing: Space.lg) {
            Spacer().frame(height: 60)
            tile(d.partial ? "info.circle" : "checkmark", fill: d.partial ? t.tile : t.green.opacity(0.16), tint: d.partial ? t.text : t.green)
            Text(title).font(.largeTitle.weight(.bold)).tracking(-0.8).multilineTextAlignment(.center).accessibilityIdentifier("import-done-title")
            Text(body).font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-done-body")
            if skipped > 0 {
                Button { shareReport(d.skipped) } label: {
                    HStack(spacing: 14) {
                        Image(systemName: "arrow.down.to.line").font(.body.weight(.light)).foregroundStyle(t.textSecondary).frame(width: 28)
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Skipped items report").font(.body)
                            Text("import-report.csv · \(skipped) \(skipped == 1 ? "row" : "rows")").font(.system(.footnote, design: .monospaced)).foregroundStyle(t.textTertiary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary)
                    }.padding(.horizontal, 16).padding(.vertical, 12).card(t)
                }.buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("skipped-report")
            }
            if !d.vaults.isEmpty {
                VStack(spacing: 0) {
                    ForEach(Array(d.vaults.enumerated()), id: \.offset) { i, v in
                        if i > 0 { Divider().padding(.leading, 16) }
                        HStack(spacing: 8) {
                            Text("\(v.name): \(v.imported) added" + (v.updated > 0 ? ", \(v.updated) updated" : "")).font(.body)
                            if v.created { Text("new").font(.footnote.weight(.semibold)).foregroundStyle(t.green)
                                .padding(.horizontal, 7).padding(.vertical, 2).background(t.green.opacity(0.16), in: Capsule()) }
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 16).padding(.vertical, 12).accessibilityElement(children: .combine)
                         .accessibilityIdentifier("import-done-vault-\(v.name)")
                    }
                }.card(t)
            }
            if d.source != .appleDirect { HStack(alignment: .top, spacing: 12) {
                Image(systemName: "trash").font(.body.weight(.light)).foregroundStyle(t.textSecondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Delete the export file").font(.callout.weight(.semibold))
                    Text("\(d.fileName) holds your passwords unencrypted. Delete it from Files.").font(.callout).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 0)
            }.padding(14).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("delete-note") }
            Spacer()
            if inSettings {
                PrimaryButton(title: String(localized: "Done"), busy: false, id: "import-done") { Task { await app.loadVaults(); dismiss() } }
            } else {
                PrimaryButton(title: String(localized: "Open my vault"), busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
            }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    // PI-O62c
    private func failed(_ s: ImportSource, _ msg: String) -> some View {
        VStack(spacing: Space.lg) {
            Spacer().frame(height: 60)
            tile("info.circle", fill: t.red.opacity(0.16), tint: t.red)
            Text("Nothing was imported").font(.largeTitle.weight(.bold)).tracking(-0.8).multilineTextAlignment(.center)
            Text(msg).font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-failed-body")
            Spacer()
            PrimaryButton(title: "Choose another file", busy: false, id: "choose-another") {
                #if DEBUG
                if let path = debugFile(for: s) { Task { await model.load(URL(fileURLWithPath: path), source: s) }; return }
                #endif
                model.picking = s
            }
            TextAction(title: "Pick another source", id: "pick-another") { model.screen = .offer }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    private func tile(_ icon: String, fill: Color, tint: Color) -> some View {
        Image(systemName: icon).font(.largeTitle.weight(.light)).foregroundStyle(tint)
            .frame(width: 72, height: 72).background(fill, in: RoundedRectangle(cornerRadius: 22))
    }

    /// import-report.csv: label and reason per skipped item, no field values. Deleted after the share sheet closes.
    private func shareReport(_ skipped: [SkippedItem]) {
        func q(_ s: String) -> String { "\"" + s.replacingOccurrences(of: "\"", with: "\"\"") + "\"" }
        let csv = "label,reason\n" + skipped.map { "\(q($0.label)),\(q($0.reason))" }.joined(separator: "\n") + "\n"
        if let u = tempFile("import-report.csv", csv) { shared = SharedFile(url: u) }
    }
}

/// PI-O61 ring: a grey track and a dark arc that turns.
private struct Spinner: View {
    @Environment(\.theme) private var t
    @State private var spin = false
    var body: some View {
        ZStack {
            Circle().stroke(t.cardBorder, lineWidth: 4)
            Circle().trim(from: 0, to: 0.72).stroke(t.text, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                .rotationEffect(.degrees(spin ? 360 : 0))
        }.frame(width: 64, height: 64)
        .onAppear { withAnimation(.linear(duration: 1).repeatForever(autoreverses: false)) { spin = true } }
        .accessibilityLabel("Working")
    }
}

/// The setup steps are switched by state, so they carry their own back button (the system bar of `localNav`).
private struct SetupBack: ViewModifier {
    let active: Bool
    let action: () -> Void
    func body(content: Content) -> some View {
        if active { content.localNav(back: String(localized: "Back"), id: "preview-back", action: action) } else { content }
    }
}

/// Settings > Import is pushed: a system title, and a back button that steps back to the source list from the later screens.
private struct SettingsImportChrome: ViewModifier {
    let active: Bool
    let atOffer: Bool
    let back: () -> Void
    func body(content: Content) -> some View {
        if active {
            content
                .navigationTitle("Import").navigationBarTitleDisplayMode(.inline)
                .navigationBarBackButtonHidden(!atOffer)
                .toolbar {
                    if !atOffer {
                        ToolbarItem(placement: .topBarLeading) {
                            Button(String(localized: "Back"), systemImage: "chevron.left", action: back).accessibilityIdentifier("import-back")
                        }
                    }
                }
                // On a background anchor: an id on the container overwrote every Text child's id ("import-done-title" read
                // as "import-screen" in the proof run), as in UpgradeFlow.
                .background(Color.clear.accessibilityElement().accessibilityIdentifier("import-screen"))
        } else { content }
    }
}
