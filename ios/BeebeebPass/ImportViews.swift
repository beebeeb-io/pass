import BeebeebWide
import StoreKit
import SwiftUI
import UniformTypeIdentifiers

/// Where the import was opened from: the last step of the offline setup, or Settings > Import.
enum ImportEntry { case setup, settings }

/// Import. The setup entry is the existing step (PI-K14); the Settings entry lists every source.
struct ImportView: View {
    let entry: ImportEntry
    var model: @MainActor () -> ImportModel = { ImportModel() }
    var body: some View { LocalImportView(entry: entry, model: model) }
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
        case .beebeeb: return "beebeeb"
        case .appleDirect: return "apple-passwords-direct"
        default: return name.lowercased().replacingOccurrences(of: " ", with: "-")
        }
    }
    var title: String { self == .beebeeb ? "Import a Beebeeb backup" : "Import from \(name)" }
    /// Steps to get the file out, and whether it is made on a computer: core's one list, by slug.
    var steps: [String] { ImportSteps.steps(for: slug) }
    var computer: Bool { ImportSteps.computer(for: slug) }
    /// The name the steps speak of: core's name for the source, else the row's.
    var exportName: String { ImportSteps.name(for: slug) ?? rowTitle }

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
    /// The vault could not be read for a plan, or there is none to read: the import goes on without the counts.
    var planFailed = false
    /// Pass still looks at what the vault has; the import waits for it.
    var checking: Bool { plan == nil && !planFailed }
    /// What the import adds or changes: the plan's added and updated, or every item when all come in as new. Nil while the plan is worked out (or when there is none).
    var fresh: Int? {
        if !updateMatching { return Int(preview.total) }
        return plan.map { Int($0.added + $0.updated) }
    }
    /// "Update matching items" (on until a plan shows that the vault is empty, so nothing comes in twice) or "Add everything as new".
    var updateMatching = true
    /// The person set that switch: a count that comes after it leaves it alone.
    var setByHand = false
    /// "Keep Proton's vaults" (on by default when the file has vaults); off imports into the chosen vault with the vault names as tags.
    var keepVaults = true
    var keepsVaults: Bool { keepVaults && !preview.vaults.isEmpty }
    /// Items only: a line about a part of an item is no item.
    var found: Int { Int(preview.total) + preview.skipped.items.count }
    /// The exchange path names the sending app; file imports keep their source's title.
    var title: String { source == .appleDirect ? "Import from \(fileName)" : source.title }
}

/// What updating an item does to what is already there (core plan.rs `merged`), said before the import runs.
enum ImportCopy {
    static let keeps = String(localized: "Nothing you have in Pass is removed. Where a password differs, both are kept: one as \"Old password\".",
                              comment: "Import preview: what updating matching items does")
    /// Pass's own backup is no other app: details other than a password are replaced by the file's text, not kept beside it.
    static let otherDetails = String(localized: "Other details take the newest text.", comment: "Import preview: a Beebeeb backup replaces matching details other than the password with its own text")
    static func keepsText(for source: ImportSource) -> String { source == .beebeeb ? keeps + " " + otherDetails : keeps }

    /// The sentence under "imported" when nothing failed.
    static func done(_ d: ImportDone) -> String {
        var said: [String] = []
        if d.unchanged > 0 {
            said.append(d.unchanged == 1 ? String(localized: "1 item was already up to date.")
                                         : String(localized: "\(d.unchanged) items were already up to date."))
        }
        if d.duplicates > 0 {
            said.append(d.duplicates == 1 ? String(localized: "1 duplicate found in your vault was left as it is.")
                                          : String(localized: "\(d.duplicates) duplicates found in your vault were left as they are."))
        }
        if !said.isEmpty { return said.joined(separator: " ") }
        let out = d.skipped.count
        if out == 1 { return String(localized: "They're encrypted in your vault on this \(BBDevice.word). The skipped item is in the report.") }
        if out > 1 { return String(localized: "They're encrypted in your vault on this \(BBDevice.word). The \(out) skipped items are in the report.") }
        if d.imported == 1 && d.updated == 0 { return String(localized: "It's encrypted in your vault on this \(BBDevice.word).") }
        return String(localized: "They're encrypted in your vault on this \(BBDevice.word).")
    }
}

/// A reason and how many lines have it.
struct ImportReason: Equatable {
    /// How the crate begins the reason of an item it left out itself.
    static let notImported = "not imported: "
    /// The Beebeeb Pass entry of a backup that is in the vault: nothing to do, so not a failure.
    static let hasIt = notImported + "your vault already has it"
    let reason: String
    let count: Int

    /// Core's mark that a file is over the size limit: it says "MB" (older builds "MiB").
    static func overSize(_ reason: String) -> Bool {
        let l = reason.lowercased()
        return l.contains(" mb") || l.contains("mib")
    }

    /// An item the vault did not take, with words a person can use instead of those of the error. `waits`: not saved yet.
    static func saving(_ s: SkippedItem, waits: Bool = false) -> SkippedItem {
        let words: String
        if waits { words = String(localized: "Not saved yet. Import the same file again") }
        else if s.reason.hasPrefix(notImported) { words = s.reason }
        else if overSize(s.reason) { words = EditorAttachments.tooBigCopy }
        else if s.reason.hasPrefix("limit exceeded: item") { words = String(localized: "Too big to save. A long note is often the reason") }
        else if s.reason.hasPrefix("limit exceeded: vault") { words = String(localized: "This vault is full. Use another vault") }
        else { words = String(localized: "It could not be saved. Import the same file again") }
        return SkippedItem(label: s.label, reason: words, kept: s.kept)
    }
}

extension [SkippedItem] {
    /// The lines that are items: they stayed out whole.
    var items: [SkippedItem] { filter { !$0.kept } }
    /// The lines about a part of an item that did come in.
    var parts: [SkippedItem] { filter(\.kept) }
    /// Grouped by reason, the biggest group first.
    var byReason: [ImportReason] {
        Dictionary(grouping: self) { $0.reason.hasPrefix(ImportReason.notImported) ? String($0.reason.dropFirst(ImportReason.notImported.count)) : $0.reason }
            .map { ImportReason(reason: $0.key, count: $0.value.count) }
            .sorted { ($1.count, $0.reason) < ($0.count, $1.reason) }
    }
}

struct ImportDone {
    let source: ImportSource
    let fileName: String
    let imported: Int
    var updated = 0
    var unchanged = 0
    var duplicates = 0
    /// File items dropped because an identical one is earlier in the same file.
    var identical = 0
    /// Per vault, when the import kept the source's vaults.
    var vaults: [ImportVaultResult] = []
    let found: Int
    /// What the file could not give (parser), shown and reported as skipped.
    let skipped: [SkippedItem]
    /// Parts that stayed out of items that did come in: no items, so in no count.
    var parts: [SkippedItem] = []
    /// Items the vault refused for good.
    var failed: [SkippedItem] = []
    /// Items not saved yet because the server kept asking to wait; importing the same file again saves them.
    var pending: [SkippedItem] = []
    var partial: Bool

    /// Every found item in one bucket: added + updated + unchanged + identical + skipped + failed + not saved yet.
    var accounted: Int { imported + updated + unchanged + identical + skipped.count + failed.count + pending.count }

    /// Why items stayed out, for the page itself; what is not saved yet has its own sentence.
    var reasons: [ImportReason] { (skipped + failed).byReason }

    /// The report rows, grouped by kind then reason.
    var report: [(kind: String, item: SkippedItem)] {
        let kinds = [("skipped", skipped), ("failed", failed), ("not saved yet", pending), ("came in without a part", parts)]
        return kinds.flatMap { k, rows in rows.sorted { ($0.reason, $0.label) < ($1.reason, $1.label) }.map { (k, $0) } }
    }

    /// Nothing stayed out and nothing failed: the moment marketing P29 names for the question for a rating.
    var clean: Bool { !partial && skipped.isEmpty && parts.isEmpty && failed.isEmpty && pending.isEmpty }
}

extension ImportDone {
    /// What became of `p`: a line of a part is no item, and an item the vault had already is unchanged.
    init(_ p: ImportPending, imported: Int, updated: Int, unchanged: Int, duplicates: Int, identical: Int, vaults: [ImportVaultResult] = [],
         failed: [SkippedItem], pending: [SkippedItem]) {
        let lost = failed.filter { $0.reason != ImportReason.hasIt }
        self.init(source: p.source, fileName: p.fileName, imported: imported, updated: updated, unchanged: unchanged + failed.count - lost.count,
                  duplicates: duplicates, identical: identical, vaults: vaults, found: p.found, skipped: p.preview.skipped.items,
                  parts: p.preview.skipped.parts, failed: lost.map { ImportReason.saving($0) },
                  pending: pending.map { ImportReason.saving($0, waits: true) }, partial: !lost.isEmpty || !pending.isEmpty)
    }
}

/// The running import's progress, from the Rust push queue.
struct ImportRun: Equatable {
    var saved: UInt64 = 0
    var total: UInt64 = 0
    /// Seconds the server asked to wait (syncing); 0 while writing.
    var waiting: UInt64 = 0
}

/// Hands the push queue's progress to the model on the main actor.
final class ImportProgressSink: ImportProgress, @unchecked Sendable {
    private weak var model: ImportModel?
    init(_ model: ImportModel) { self.model = model }
    func onProgress(saved: UInt64, total: UInt64, waitingSecs: UInt64) {
        Task { @MainActor [weak model] in model?.run = ImportRun(saved: saved, total: total, waiting: waitingSecs) }
    }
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
    @Published var screen: ImportScreen = .offer {
        didSet {
            // An error stood on the screen: the question for a rating is not asked after this import (P29).
            if case .failed = screen { sawError = true }
            if case .password(let l) = screen, l.wrong { sawError = true }
        }
    }
    /// An error screen or a wrong file password was shown during this import.
    private(set) var sawError = false
    /// A picked file is being read or previewed: the picker page waits and takes no second tap.
    @Published private(set) var opening = false
    /// Progress of the import on the running screen.
    @Published var run = ImportRun()
    /// A lock stopped the last import before all of it was saved: its page is gone then.
    private(set) var cutOff = false
    /// Its page is on screen.
    var isShown = false
    /// Done was pressed: the next import begins at the sources.
    var isRead = false
    /// An import runs, or nobody read yet how it ended: who comes back to the page finds it again.
    var isKept: Bool { switch screen { case .running: true; case .done: !isRead; case .failed: run.total > 0; default: false } }
    /// The vault the import writes into: one of their own (set by the view), or the one picked.
    @Published var targetVaultId: String? { didSet { if oldValue != targetVaultId { refreshPlan() } } }
    /// Set by the view; the plan is worked out against this session's vault.
    var session: PassSession?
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
        guard !opening else { return }
        opening = true
        defer { opening = false }
        lastSource = source
        let name = url.lastPathComponent
        let data: Data
        do {
            // Reading a file that is still in iCloud can take long: off the main thread, with the security scope in that task.
            data = try await Task.detached {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                return try Data(contentsOf: url)
            }.value
        } catch { screen = .failed(source, String(localized: "That file couldn't be read. Choose another file, or pick another source.")); return }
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

    static func raw(_ e: Error) -> String {
        if case PassFfiError.Failed(let m) = e { return m }
        return "\(e)"
    }

    /// What a failed import says: the sentence about the size when core marks the limit, else the usual words.
    static func failureCopy(_ e: Error) -> String {
        if ImportReason.overSize(raw(e)) { return EditorAttachments.tooBigCopy }
        return AppModel.message(e)
    }

    /// Previews `f`; a password-protected file asks for its password (again, marked wrong, when it did not open).
    func preview(_ f: ImportLocked, password: String?) async {
        opening = true
        defer { opening = false }
        let fmt = f.format, data = f.data
        let r: Result<ImportPreview, Error> = await Task.detached {
            do { return .success(try importPreview(format: fmt, data: data, password: password)) } catch { return .failure(error) }
        }.value
        // Back was pressed, an earlier press opened the file, or another file waits for its password now: this answer is for a page that is gone.
        if password != nil { guard case .password(let now) = screen, now.data == data else { return } }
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
    /// file and Credential Exchange, end up here). Switches "Update matching items" off when the vault is empty.
    func refreshPlan() {
        planTask?.cancel()
        guard case .preview(var p) = screen else { return }
        // Another vault, or the source's vaults kept or not: the counts there were are not of this one. The import waits for the
        // new ones, and what an empty vault switched off goes on again.
        p.plan = nil
        if !p.setByHand { p.updateMatching = true }
        guard let s = session, let vid = targetVaultId else {
            p.planFailed = true
            screen = .preview(p)
            return
        }
        p.planFailed = false
        screen = .preview(p)
        let fmt = p.format, data = p.data, pw = p.password, keep = p.keepsVaults
        planTask = Task {
            // Keeping the source's vaults: the plan covers every vault the import writes, and matching looks in every
            // vault you own (items an earlier import put elsewhere are updated, not added again).
            let plan = try? await Task.detached(priority: .userInitiated) {
                keep ? try s.importPlanIntoVaults(fallbackVaultId: vid, format: fmt, data: data, password: pw)
                     : try s.importPlan(vaultId: vid, format: fmt, data: data, password: pw)
            }.value
            guard !Task.isCancelled, case .preview(var cur) = screen, cur.data == data else { return }
            cur.plan = plan
            cur.planFailed = plan == nil
            // Not read: "Update matching items" stays as it is, so what the vault has is not added again.
            if let plan, !cur.setByHand { cur.updateMatching = plan.existing > 0 }
            screen = .preview(cur)
        }
    }

    func setKeepVaults(_ on: Bool) {
        guard case .preview(var p) = screen else { return }
        p.keepVaults = on
        screen = .preview(p)
        refreshPlan()
    }

    func setUpdateMatching(_ on: Bool) {
        guard case .preview(var p) = screen else { return }
        p.updateMatching = on; p.setByHand = true
        screen = .preview(p)
    }

    /// The picker's completion: loads with the source captured when the picker opened.
    func finishPick(_ result: Result<URL, Error>) {
        guard let s = pickedSource else { return }
        pickedSource = nil
        switch result {
        case .success(let u): Task { await load(u, source: s) }
        case .failure(let e):
            if (e as? CocoaError)?.code == .userCancelled { return }
            screen = .failed(s, String(localized: "That file couldn't be read. Choose another file, or pick another source."))
        }
    }

    func chooseAnother() { picking = lastSource }

    /// Writes into the chosen vault off the main thread. A thrown commit shows the failed screen with the error as body.
    func commit(_ p: ImportPending, session: PassSession, vaultId: String) async {
        guard case .preview = screen else { return }
        let job = LongJob.begin("pass-import"); defer { LongJob.end(job) }
        TrashSweep.shared.pause()   // the import plans with items it read before
        defer { TrashSweep.shared.resume() }
        run = ImportRun(total: p.preview.total); cutOff = false
        screen = .running(p)
        let fmt = p.format, data = p.data, pw = p.password, upd = p.updateMatching
        let sink = ImportProgressSink(self)
        if p.keepsVaults {
            let v: Result<ImportVaultsOutcome, Error> = await Task.detached(priority: .userInitiated) {
                do {
                    return .success(try session.importCommitIntoVaultsProgress(fallbackVaultId: vaultId, format: fmt, data: data, password: pw,
                                                                               updateMatching: upd, progress: sink))
                } catch { return .failure(error) }
            }.value
            switch v {
            case .failure(let e):
                // New vaults would be hidden at once: refused before anything is written.
                screen = .failed(p.source, "\(e)".contains("travel_mode") ? String(localized: "Travel mode is on in your account. Turn it off, then try again.")
                                                                          : Self.failureCopy(e))
            case .success(let o):
                cutOff = o.pending.contains { $0.contains("Pass was locked") }
                func rows(_ l: [String], _ fallback: String) -> [SkippedItem] {
                    l.map { f in
                        // A title can hold a colon itself: the reason begins with one of these.
                        for start in [ImportReason.notImported, "limit exceeded: ", "rejected: ", "not saved yet", "http "] {
                            guard let r = f.range(of: ": " + start) else { continue }
                            return SkippedItem(label: String(f[..<r.lowerBound]), reason: start + f[r.upperBound...])
                        }
                        let parts = f.split(separator: ":", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
                        return SkippedItem(label: parts.first ?? f, reason: parts.count > 1 ? parts[1] : fallback)
                    }
                }
                screen = .done(ImportDone(p, imported: o.vaults.reduce(0) { $0 + Int($1.imported) }, updated: o.vaults.reduce(0) { $0 + Int($1.updated) },
                                          unchanged: o.vaults.reduce(0) { $0 + Int($1.unchanged) }, duplicates: Int(o.duplicatesFound),
                                          identical: Int(o.identicalInFile), vaults: o.vaults, failed: rows(o.failed, "save failed"),
                                          pending: rows(o.pending, "not saved yet")))
            }
            return
        }
        let r: Result<ImportOutcome, Error> = await Task.detached(priority: .userInitiated) {
            do { return .success(try session.importCommitProgress(vaultId: vaultId, format: fmt, data: data, password: pw, updateMatching: upd, progress: sink)) } catch { return .failure(error) }
        }.value
        switch r {
        case .failure(let e): screen = .failed(p.source, Self.failureCopy(e))
        case .success(let o):
            cutOff = o.pending.contains { $0.reason.contains("Pass was locked") }
            screen = .done(ImportDone(p, imported: Int(o.imported), updated: Int(o.updated), unchanged: Int(o.unchanged), duplicates: Int(o.duplicatesFound),
                                      identical: Int(o.identicalInFile), failed: o.failed, pending: o.pending))
        }
    }

    #if DEBUG
    /// Frame demo data for the states the simulator cannot reach by hand (PI-O60..O62c).
    func debug(_ name: String) {
        let skips = [SkippedItem(label: "a", reason: "type not supported"), SkippedItem(label: "b", reason: "type not supported"),
                     SkippedItem(label: "c", reason: "type not supported"), SkippedItem(label: "d", reason: "no password"),
                     SkippedItem(label: "e", reason: "no password"), SkippedItem(label: "f", reason: "already in your vault")]
        let prev = ImportPreview(total: 206, logins: 171, notes: 14, cards: 12, identities: 0, other: 9, skipped: skips, collections: [], vaults: [])
        var p = ImportPending(source: .onePassword, fileName: "1password-export.1pux", size: 2_100_000, data: Data(), preview: prev)
        p.updateMatching = false
        p.planFailed = true
        switch name {
        case "import-preview": screen = .preview(p)
        case "import-preview-on": var q = p; q.updateMatching = true; screen = .preview(q)
        case "import-progress": screen = .running(p)
        case "import-done": screen = .done(ImportDone(source: .onePassword, fileName: p.fileName, imported: 206, found: 212, skipped: skips, partial: false))
        case "import-partial":
            let two = [SkippedItem(label: "g", reason: "save failed"), SkippedItem(label: "h", reason: "save failed")]
            screen = .done(ImportDone(source: .onePassword, fileName: p.fileName, imported: 204, found: 212, skipped: skips, failed: two, partial: true))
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
    let entry: ImportEntry
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Environment(\.closePage) private var closePage
    @Environment(\.bbWidth) private var width
    @StateObject private var model: ImportModel
    @State private var shared: SharedFile?
    @State private var showAll = false
    @State private var filePassword = ""
    @State private var showDirect = false
    @State private var reportFailed = false
    /// The source whose steps are shown in the sheet.
    @State private var stepping: ImportSource?
    /// The source picked on the steps page; its file picker opens once that page is gone.
    @State private var chosen: ImportSource?
    @Environment(\.requestReview) private var requestReview
    @ObservedObject private var exchange = CredentialExchangeInbox.shared
    @ObservedObject private var backup = BackupEngine.shared
    init(entry: ImportEntry = .setup, model: @escaping @MainActor () -> ImportModel = { ImportModel() }) {
        self.entry = entry
        _model = StateObject(wrappedValue: model())
    }
    private var inSettings: Bool { entry == .settings }
    /// Setup is always the offline vault, also before it is opened.
    private var offline: Bool { !inSettings || app.localUnlocked }

    /// Where an imported file and its items go. "Nothing is sent" only for an offline vault without a running backup.
    private var readNote: String {
        if !offline { return String(localized: "The file is read and encrypted on this \(BBDevice.word). The items then sync to your Beebeeb account.") }
        if backup.status.isOn { return String(localized: "The file is read and encrypted on this \(BBDevice.word). Your iCloud backup gets the items, encrypted.") }
        return String(localized: "The file is read and encrypted on this \(BBDevice.word). Nothing is sent anywhere.")
    }
    private var runNote: String {
        if !offline { return String(localized: "Items are encrypted here, then synced to your Beebeeb account.") }
        if backup.status.isOn { return String(localized: "Items are encrypted here. Your iCloud backup gets them, encrypted.") }
        return String(localized: "Everything stays on this \(BBDevice.word). Nothing is sent anywhere.")
    }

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

    /// A press on a source shows the way there first; `.appleDirect` goes straight on, as before.
    private func press(_ s: ImportSource) {
        if s == .appleDirect { pick(s) } else { stepping = s }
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
        .bbSheet(item: $shared) { f in ShareFileSheet(url: f.url) { try? FileManager.default.removeItem(at: f.url); shared = nil } }
        .bbSheet(item: $stepping, onDismiss: { if let s = chosen { chosen = nil; pick(s) } }) { s in
            ImportStepsSheet(source: s, hasAccount: !offline,
                             close: { stepping = nil },
                             choose: { chosen = s; stepping = nil })
                .environment(\.theme, t).bbSheetSize()
        }
        .alert("Move from another app", isPresented: $showDirect) {
            Button("OK", role: .cancel) {}
        } message: { Text("In Passwords, Proton Pass or another app that supports it, choose Export Data to Another App, then pick Pass. No file is made.") }
        .onChange(of: exchange.pending) { _, _ in takeExchange() }
        .modifier(SettingsImportChrome(active: inSettings, atOffer: { if case .offer = model.screen { return true } else { return false } }(),
                                       running: { if case .running = model.screen { return true } else { return false } }(),
                                       back: {
                                           filePassword = ""
                                           // What came in is in the lists too, as with Done.
                                           if case .done = model.screen { Task { await app.loadVaults(); await VaultIndex.shared.refresh(app: app) } }
                                           model.screen = .offer
                                       }))
        // Beside the list another page can take its place: the import goes on, and what came in still gets into the lists.
        .onDisappear {
            model.isShown = false
            if case .done = model.screen, inSettings, width != .narrow { Task { await showInLists(app) } }
        }
        .onAppear {
            model.isShown = true
            model.session = app.session
            if model.targetVaultId == nil { model.targetVaultId = app.ownVaultId }   // coming back keeps the vault that was picked
            takeExchange()
            #if DEBUG
            if let n = app.debugStageName, n.hasPrefix("import-") { model.debug(n) }
            #endif
        }
    }

    // Setup (four rows, then "More sources") and the Settings list (every source; a press shows its steps)
    private var shownSources: [ImportSource] { inSettings || showAll ? ImportSource.all : ImportSource.setupList }

    private func sourceRow(_ s: ImportSource) -> some View {
        Button { press(s) } label: {
            HStack(spacing: 14) {
                Text(s.letter).font(.subheadline.weight(.bold)).frame(width: 36, height: 36)
                    .background(t.tile, in: RoundedRectangle(cornerRadius: 9)).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(s.rowTitle).font(.body); Text(s.sub).font(.callout).foregroundStyle(t.textTertiary)
                }
                Spacer()
                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
            }.padding(.horizontal, 16).padding(.vertical, 12).contentShape(Rectangle())
        }.buttonStyle(.plain).hoverEffect(.highlight).foregroundStyle(t.text).accessibilityIdentifier("import-source-\(s.slug)")
    }

    private var offer: some View {
        let list = VStack(alignment: .leading, spacing: Space.lg) {
            if !inSettings { LocalHeader(lit: 6, name: "Import").padding(.top, Space.md) }
            ScreenTitle(title: inSettings ? String(localized: "Import passwords") : String(localized: "Bring your passwords"),
                        sub: inSettings ? String(localized: "Choose where your passwords are now. You pick the file next.")
                                        : String(localized: "Import from another password manager now, or start with an empty vault."))
            VStack(spacing: 0) {
                ForEach(Array(shownSources.enumerated()), id: \.element) { i, s in
                    if i > 0 { Divider().padding(.leading, 70) }
                    sourceRow(s).disabled(model.opening)
                }
            }.card(t)
            if model.opening {
                HStack(spacing: 8) {
                    ProgressView()
                    Text("Opening the file…")
                }.font(.subheadline).foregroundStyle(t.textTertiary).frame(maxWidth: .infinity)
                    .accessibilityIdentifier("import-opening")
            }
            if !inSettings && !showAll {
                TextAction(title: String(localized: "More sources"), id: "import-more-sources") { showAll = true }
            }
            Text(readNote).font(.subheadline).foregroundStyle(t.textTertiary)
            ErrorLine(text: app.error)
        }
        return Group {
            if inSettings {
                ScrollView { list.padding(.horizontal, 20).padding(.bottom, 12) }.bbColumn(680)
            } else {
                VStack(alignment: .leading, spacing: Space.lg) {
                    ScrollView { list }
                    PrimaryButton(title: String(localized: "Open my vault"), busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
                    Text("You can import later from Settings > Data.").font(.subheadline).foregroundStyle(t.textTertiary).frame(maxWidth: .infinity)
                }.padding(.horizontal, 20).padding(.bottom, 12).bbColumn(680)
            }
        }
    }

    /// A password-protected file: its own password, asked here, never stored.
    private func passwordStep(_ f: ImportLocked) -> some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            if !inSettings { LocalHeader(lit: 6, name: "Import") }
            ScreenTitle(title: String(localized: "This file has a password"),
                        sub: String(localized: "Enter the password you set when you exported \(f.fileName). It is used on this \(BBDevice.word) only."))
            BBField(label: String(localized: "File password"), icon: "lock", text: $filePassword, secure: true, id: "import-file-password",
                    onSubmit: { Task { await openLocked(f) } }) { EmptyView() }
            if f.wrong { Text("That password didn't open the file. Check it and try again.").font(.subheadline).foregroundStyle(t.redText).accessibilityIdentifier("import-wrong-password") }
            Spacer(minLength: 0)
            PrimaryButton(title: String(localized: "Open file"), busy: model.opening, id: "import-open-file") { Task { await openLocked(f) } }
                .modifier(SaveKey(name: "Open file") { Task { await openLocked(f) } })
                .disabled(filePassword.isEmpty)
        }.padding(.horizontal, 20).padding(.bottom, 12).bbColumn()
        .modifier(SetupBack(active: !inSettings) { filePassword = ""; model.screen = .offer })
    }

    private func openLocked(_ f: ImportLocked) async {
        guard !model.opening else { return }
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
        let content = VStack(alignment: .leading, spacing: Space.lg) {
            if !inSettings { LocalHeader(lit: 6, name: "Import") }
            ScreenTitle(title: p.title, sub: readNote)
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
                sectionLabel("\(p.found) FOUND, \(p.preview.skipped.items.count) SKIPPED").accessibilityIdentifier("preview-found")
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
                        }.padding(.horizontal, 16).padding(.vertical, 10).accessibilityElement(children: .combine).accessibilityIdentifier("preview-vaults")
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
                    ForEach(p.preview.skipped.items.byReason, id: \.reason) { g in
                        Divider().padding(.leading, 66)
                        reasonRow(Text("\(g.count) skipped: \(g.reason)"))
                    }
                    ForEach(p.preview.skipped.parts.byReason, id: \.reason) { g in
                        Divider().padding(.leading, 66)
                        reasonRow(partText(g))
                    }
                }.card(t)
            }
            if !p.preview.vaults.isEmpty { keepVaultsRow(p) }
            if app.vaults.count > 1 || target?.isOwn != true && !writable.isEmpty { targetPicker }
            modeRow(p)
        }
        // What the import adds or changes; nothing new when the plan says so: Done closes without an import.
        let fresh = p.fresh
        let nothingNew = fresh == 0
        let canCommit = !p.checking && (target != nil || writable.isEmpty)
        return VStack(alignment: .leading, spacing: Space.lg) {
            ScrollView { content }
            if nothingNew {
                VStack(spacing: Space.sm) {
                    Text(nothingNewLine(p))
                        .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("import-nothing-new")
                    PrimaryButton(title: String(localized: "Done"), busy: false, id: "import-done") { finish(nil) }
                        .modifier(SaveKey(name: "Done") { finish(nil) })
                }
            } else {
                PrimaryButton(title: importTitle(fresh ?? Int(p.preview.total)), busy: p.checking, id: "import-commit") { commit(p) }
                    .modifier(SaveKey(name: "Import") { commit(p) })
                    .disabled(!canCommit)
            }
        }.padding(.horizontal, 20).padding(.bottom, 12).bbColumn(680)
        .modifier(SetupBack(active: !inSettings) { model.screen = .offer })
    }

    /// Nothing to import. Not "everything" while something of the file stayed out: that is only in the file then.
    private func nothingNewLine(_ p: ImportPending) -> String {
        if p.preview.skipped.isEmpty { return String(localized: "Everything in this file is in Pass already.") }
        let same = Int(p.plan?.unchanged ?? 0)
        if same == 0 { return String(localized: "There is nothing new to import.") }
        return same == 1 ? String(localized: "1 item was already up to date.") : String(localized: "\(same) items were already up to date.")
    }

    /// "Import 1,204 items" (the count is what is new); one item is "Import 1 item".
    private func importTitle(_ n: Int) -> String {
        let c = n.formatted()
        return n == 1 ? String(localized: "Import \(c) item") : String(localized: "Import \(c) items")
    }

    /// Back in the vault after the import: the lists are read again, the page closes, and in Settings the question for a
    /// rating may follow (marketing P29). Never in the setup: there "Done" opens the vault, as "Open my vault" does.
    /// `d` is nil when nothing was new and nothing was imported.
    private func finish(_ d: ImportDone?) {
        model.isRead = true
        if !inSettings { Task { await app.localOpenVault() }; return }
        let clean = d?.clean == true && app.error == nil
        Task {
            await app.loadVaults()
            await VaultIndex.shared.refresh(app: app)
            if !closePage("settings:import") { dismiss() }
            askForRating(clean: clean)
        }
    }

    /// The system's own question, nothing of ours around it: at most once per version, never the first three days,
    /// never when an error stood on the screen (P29).
    private func askForRating(clean: Bool) {
        guard inSettings, clean, app.stage == .unlocked, !model.sawError, app.error == nil, let v = RatingAsk.version else { return }
        guard RatingAsk.due(now: Date(), defaults: .standard, version: v, clean: true) else { return }
        RatingAsk.markAsked(version: v)
        requestReview()
    }

    private func commit(_ p: ImportPending) {
        guard let vid = target?.id else {
            model.screen = .failed(p.source, String(localized: "There is no vault on this \(BBDevice.word) now that you can add items to."))
            return
        }
        let s = app.session, offline = app.localUnlocked, m = app, job = model
        Task {
            await job.commit(p, session: s, vaultId: vid)
            // A sign-out also stops it, but gives the app another session: the next one to open Pass can be somebody else.
            if job.cutOff, offline || m.session === s { m.importStopped() }
            if !job.isShown, m.session === s { await showInLists(m) }
        }
    }

    /// Why something stays out, whole: the reason can be a sentence.
    private func reasonRow(_ text: Text) -> some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: "info.circle").font(.callout).foregroundStyle(t.textSecondary)
                .frame(width: 36, height: 36).background(t.tile, in: RoundedRectangle(cornerRadius: 9)).accessibilityHidden(true)
            text.font(.body).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
        }.padding(.horizontal, 16).padding(.vertical, 10).accessibilityElement(children: .combine)
    }

    /// Items that are in the vault without a file, a passkey or another part.
    private func partText(_ g: ImportReason) -> Text {
        Text(verbatim: bbPlural("\(g.count) came in without a part: \(g.reason)"))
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
            let double: String = c.duplicatesFound == 0 ? ""
                : c.duplicatesFound == 1 ? String(localized: ". 1 duplicate found, left as it is.")
                : String(localized: ". \(c.duplicatesFound) duplicates found, left as they are.")
            sub = String(localized: "\(c.updated) will be updated, \(c.added) added, \(c.unchanged) unchanged")
                + double
                + (c.updated > 0 ? "\n" + ImportCopy.keepsText(for: p.source) : "")
        } else if p.updateMatching {
            sub = p.checking ? String(localized: "Checking what is already in your vault…")
                             : String(localized: "Items you have already are updated, the rest is added.")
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

    /// The vaults an import may go into.
    private var writable: [VaultInfo] { app.vaults.filter { $0.role == nil || $0.role == "owner" || $0.role == "manager" || $0.role == "editor" } }

    /// The vault shown is the vault written to. Nil when it went away (travel mode, left), or when none is their own: then the person picks.
    private var target: VaultInfo? {
        let id = model.targetVaultId ?? app.ownVaultId
        return writable.first { $0.id == id }
    }

    private var targetPicker: some View {
        VStack(alignment: .leading, spacing: 8) {
            sectionLabel(String(localized: "IMPORT INTO"))
            Menu {
                ForEach(writable) { v in Button(v.name) { model.targetVaultId = v.id } }
            } label: {
                HStack {
                    Text(target?.name ?? String(localized: "Choose a vault", comment: "Import: no vault is picked yet")).font(.body)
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
            Group {
                if model.run.waiting > 0 {
                    Text("Syncing: \(model.run.saved) of \(model.run.total) saved. Pass could not send the rest yet and tries again in about \(model.run.waiting) seconds. Keep Pass open.")
                } else if model.run.saved > 0 {
                    Text("Saving \(model.run.saved) of \(model.run.total). Keep Pass open.")
                } else {
                    Text("Encrypting \(p.preview.total) \(p.preview.total == 1 ? "item" : "items"). Keep Pass open.")
                }
            }.font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-progress")
            Text(runNote).font(.subheadline).foregroundStyle(t.textTertiary)
                .multilineTextAlignment(.center).padding(.top, 4)
            Spacer(); Spacer()
        }.padding(.horizontal, 20).bbColumn()
    }

    // PI-O62 / PI-O62b
    private func done(_ d: ImportDone) -> some View {
        let rows = d.report.count
        let reasons = d.reasons, parts = d.parts.byReason
        let title = !d.pending.isEmpty ? "Not all saved yet"
            : d.partial ? (d.failed.count * 2 < d.found ? "Imported most of it" : "Not everything was saved")
            : d.updated > 0 ? "\(d.imported) added, \(d.updated) updated"
            : "\(d.imported) \(d.imported == 1 ? "item" : "items") imported"
        let body: String
        if d.partial {
            // Every found item is in exactly one part (ImportDone.accounted == found).
            let parts = [(d.imported, "added"), (d.updated, "updated"), (d.unchanged, "already up to date"),
                         (d.identical, "identical in the file"), (d.skipped.count, "skipped"), (d.failed.count, "failed"),
                         (d.pending.count, "not saved yet")].filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }
            body = "\(d.found) found: " + parts.joined(separator: ", ") + "."
                + (d.pending.isEmpty ? "" : " Pass could not send the rest now. Import the same file again with \"Update matching items\" to save it.")
                + (rows > 0 ? " The report lists each with a reason." : "")
        }
        else { body = ImportCopy.done(d) }
        let content = VStack(spacing: Space.lg) {
            Spacer().frame(height: 60)
            tile(d.partial ? "info.circle" : "checkmark", fill: d.partial ? t.tile : t.green.opacity(0.16), tint: d.partial ? t.text : t.green)
            Text(title).font(.largeTitle.weight(.bold)).tracking(-0.8).multilineTextAlignment(.center).accessibilityIdentifier("import-done-title")
            Text(body).font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).accessibilityIdentifier("import-done-body")
            if !reasons.isEmpty || !parts.isEmpty {
                VStack(spacing: 0) {
                    ForEach(reasons, id: \.reason) { g in
                        if g != reasons.first { Divider().padding(.leading, 66) }
                        reasonRow(Text(verbatim: bbPlural("\(g.count) not imported: \(g.reason)")))
                    }
                    ForEach(parts, id: \.reason) { g in
                        if !reasons.isEmpty || g != parts.first { Divider().padding(.leading, 66) }
                        reasonRow(partText(g))
                    }
                }.card(t).accessibilityIdentifier("import-done-reasons")
            }
            if rows > 0 {
                Button { shareReport(d.report) } label: {
                    HStack(spacing: 14) {
                        Image(systemName: "arrow.down.to.line").font(.body.weight(.light)).foregroundStyle(t.textSecondary).frame(width: 28)
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Skipped items report").font(.body)
                            Text("import-report.csv · \(rows) \(rows == 1 ? "row" : "rows")").font(.system(.footnote, design: .monospaced)).foregroundStyle(t.textTertiary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary)
                    }.padding(.horizontal, 16).padding(.vertical, 12).card(t)
                }.buttonStyle(.plain).hoverEffect(.highlight).foregroundStyle(t.text).accessibilityIdentifier("skipped-report")
                if reportFailed {
                    ErrorLine(text: String(localized: "The report couldn't be made. Check that this \(BBDevice.word) has free space, then try again."))
                }
            }
            if !d.vaults.isEmpty {
                VStack(spacing: 0) {
                    ForEach(Array(d.vaults.enumerated()), id: \.offset) { i, v in
                        if i > 0 { Divider().padding(.leading, 16) }
                        HStack(spacing: 8) {
                            Text("\(v.name): \(v.imported) added" + (v.updated > 0 ? ", \(v.updated) updated" : "")).font(.body)
                            if v.created { Text("new").font(.footnote.weight(.semibold)).foregroundStyle(t.greenText)
                                .padding(.horizontal, 7).padding(.vertical, 2).background(t.green.opacity(0.16), in: Capsule()) }
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 16).padding(.vertical, 12).accessibilityElement(children: .combine)
                         .accessibilityIdentifier("import-done-vault-\(v.name)")
                    }
                }.card(t)
            }
            // Not while something stayed out: the file may be the only place that has it. A backup of Pass itself is encrypted.
            if d.source != .appleDirect, d.source != .beebeeb, ![".kdbx", ".bbpass"].contains(where: { d.fileName.lowercased().hasSuffix($0) }), rows == 0 { HStack(alignment: .top, spacing: 12) {
                Image(systemName: "trash").font(.body.weight(.light)).foregroundStyle(t.textSecondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Delete the export file").font(.callout.weight(.semibold))
                    Text("\(d.fileName) holds your passwords unencrypted. Delete it from Files.").font(.callout).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 0)
            }.padding(14).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("delete-note") }
        }.frame(maxWidth: .infinity)
        return VStack(spacing: Space.lg) {
            ScrollView { content }
            if inSettings {
                PrimaryButton(title: String(localized: "Done"), busy: false, id: "import-done") { finish(d) }
            } else {
                PrimaryButton(title: String(localized: "Open my vault"), busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
            }
        }.padding(.horizontal, 20).padding(.bottom, 12).bbColumn()
    }

    private func showInLists(_ app: AppModel) async {
        guard app.stage == .unlocked else { return }
        await app.loadVaults()
        await VaultIndex.shared.refresh(app: app)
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
        }.padding(.horizontal, 20).padding(.bottom, 12).bbColumn()
    }

    private func tile(_ icon: String, fill: Color, tint: Color) -> some View {
        Image(systemName: icon).font(.largeTitle.weight(.light)).foregroundStyle(tint)
            .frame(width: 72, height: 72).background(fill, in: RoundedRectangle(cornerRadius: 22))
    }

    /// import-report.csv: kind, label and reason per item not added and per part that stayed out, grouped by kind then reason; no field values.
    /// Deleted after the share sheet closes.
    private func shareReport(_ rows: [(kind: String, item: SkippedItem)]) {
        func q(_ s: String) -> String { "\"" + s.replacingOccurrences(of: "\"", with: "\"\"") + "\"" }
        // The kind says already that it did not come in.
        func why(_ s: String) -> String { s.hasPrefix(ImportReason.notImported) ? String(s.dropFirst(ImportReason.notImported.count)) : s }
        let csv = "kind,label,reason\n" + rows.map { "\(q($0.kind)),\(q($0.item.label)),\(q(why($0.item.reason)))" }.joined(separator: "\n") + "\n"
        let file = tempFile("import-report.csv", csv)
        reportFailed = file == nil
        if let file { shared = SharedFile(url: file) }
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
    @Environment(\.bbWidth) private var width
    let active: Bool
    let atOffer: Bool
    let running: Bool   // items are being written: there is no way back until it says what came in
    let back: () -> Void
    func body(content: Content) -> some View {
        if active {
            content
                .navigationTitle("Import").navigationBarTitleDisplayMode(.inline)
                .toolbar(width == .side ? .automatic : .hidden, for: .tabBar)   // the bottom button sits where the floating bar is
                .navigationBarBackButtonHidden(!atOffer)
                .toolbar {
                    if !atOffer && !running {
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
