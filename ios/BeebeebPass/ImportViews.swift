import SwiftUI
import UniformTypeIdentifiers

/// Where the import was opened from: the last step of the offline setup, or Settings > Import.
enum ImportEntry { case setup, settings }

/// Import. The setup entry is the existing step (PI-K14); the Settings entry is a stub from pass-ios-launch 02 that
/// task 05 fills.
struct ImportView: View {
    let entry: ImportEntry
    var body: some View {
        switch entry {
        case .setup: LocalImportView()
        case .settings:
            List {
                Text("Coming soon").sectionText().accessibilityIdentifier("importView-coming-soon")
            }
            .listStyle(.insetGrouped)
            .navigationTitle("Import").navigationBarTitleDisplayMode(.inline)
            .accessibilityIdentifier("import-screen")
        }
    }
}

// MARK: import (PI-K14, PI-O60..O62c)

enum ImportSource: CaseIterable, Identifiable {
    case onePassword, bitwarden, chrome, onePasswordCsv
    var id: Self { self }
    var name: String {
        switch self {
        case .onePassword, .onePasswordCsv: return "1Password"
        case .bitwarden: return "Bitwarden"
        case .chrome: return "Chrome"
        }
    }
    var rowTitle: String { self == .onePasswordCsv ? "1Password CSV" : name }
    var sub: String {
        switch self {
        case .onePassword: return ".1pux export"
        case .bitwarden: return ".json export"
        case .chrome: return "Passwords .csv"
        case .onePasswordCsv: return ".csv export"
        }
    }
    var letter: String { self == .chrome ? "C" : self == .bitwarden ? "B" : "1" }
    var format: String {
        switch self {
        case .onePassword: return "1pux"
        case .bitwarden: return "bitwarden-json"
        case .chrome: return "chrome-csv"
        case .onePasswordCsv: return "1password-csv"
        }
    }
    var title: String { "Import from \(name)" }
}

struct ImportPending {
    let source: ImportSource
    let fileName: String
    let size: Int
    let data: Data
    let preview: ImportPreview
    var found: Int { Int(preview.total) + preview.skipped.count }
}

struct ImportDone {
    let source: ImportSource
    let fileName: String
    let imported: Int
    let found: Int
    let skipped: [SkippedItem]
    var partial: Bool
}

enum ImportScreen {
    case offer
    case preview(ImportPending)
    case running(ImportPending)
    case done(ImportDone)
    case failed(ImportSource, String)
}

@MainActor
final class ImportModel: ObservableObject {
    @Published var screen: ImportScreen = .offer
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
        do { data = try Data(contentsOf: url) } catch { screen = .failed(source, "That file couldn't be read. Choose another file, or pick another source."); return }
        let fmt = source.format
        let r: Result<ImportPreview, Error> = await Task.detached {
            do { return .success(try importPreview(format: fmt, data: data, password: nil)) } catch { return .failure(error) }
        }.value
        switch r {
        case .failure:
            screen = .failed(source, "That file isn't a \(source.name) export. Choose the file \(source.name) saved when you exported, or pick another source.")
        case .success(let p):
            if p.total == 0 {
                screen = .failed(source, "That file has no items to import. Choose the file \(source.name) saved when you exported, or pick another source.")
            } else { screen = .preview(ImportPending(source: source, fileName: name, size: data.count, data: data, preview: p)) }
        }
    }

    /// The picker's completion: loads with the source captured when the picker opened.
    func finishPick(_ result: Result<URL, Error>) {
        guard let s = pickedSource else { return }
        pickedSource = nil
        if case .success(let u) = result { Task { await load(u, source: s) } }
    }

    func chooseAnother() { picking = lastSource }

    /// Writes into "Personal" off the main thread. A thrown commit shows the failed screen with the error as body.
    func commit(_ p: ImportPending, session: PassSession, vaultId: String) async {
        screen = .running(p)
        let fmt = p.source.format, data = p.data
        let r: Result<ImportOutcome, Error> = await Task.detached(priority: .userInitiated) {
            do { return .success(try session.importCommit(vaultId: vaultId, format: fmt, data: data, password: nil)) } catch { return .failure(error) }
        }.value
        switch r {
        case .failure(let e): screen = .failed(p.source, AppModel.message(e))
        case .success(let o):
            let skipped = p.preview.skipped + o.failed
            screen = .done(ImportDone(source: p.source, fileName: p.fileName, imported: Int(o.imported), found: p.found,
                                      skipped: skipped, partial: !o.failed.isEmpty))
        }
    }

    #if DEBUG
    /// Frame demo data for the states the simulator cannot reach by hand (PI-O60..O62c).
    func debug(_ name: String) {
        let skips = [SkippedItem(label: "a", reason: "type not supported"), SkippedItem(label: "b", reason: "type not supported"),
                     SkippedItem(label: "c", reason: "type not supported"), SkippedItem(label: "d", reason: "no password"),
                     SkippedItem(label: "e", reason: "no password"), SkippedItem(label: "f", reason: "already in your vault")]
        let prev = ImportPreview(total: 206, logins: 171, notes: 14, cards: 12, identities: 0, other: 9, skipped: skips)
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
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var model = ImportModel()
    @State private var shared: SharedFile?

    private var debugFile: String? {
        #if DEBUG
        UserDefaults.standard.string(forKey: "BBDebugImportFile")
        #else
        nil
        #endif
    }

    private func pick(_ s: ImportSource) {
        if let path = debugFile { Task { await model.load(URL(fileURLWithPath: path), source: s) } }
        else { model.picking = s }
    }

    var body: some View {
        Group {
            switch model.screen {
            case .offer: offer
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
        .onAppear {
            #if DEBUG
            if let n = app.debugStageName, n.hasPrefix("import-") { model.debug(n) }
            #endif
        }
    }

    // PI-K14
    private var offer: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            LocalHeader(lit: 5, name: "Import").padding(.top, Space.md)
            ScreenTitle(title: "Bring your passwords", sub: "Import from another password manager now, or start with an empty vault.")
            VStack(spacing: 0) {
                ForEach(Array(ImportSource.allCases.enumerated()), id: \.element) { i, s in
                    if i > 0 { Divider().padding(.leading, 70) }
                    Button { pick(s) } label: {
                        HStack(spacing: 14) {
                            Text(s.letter).font(.subheadline.weight(.bold)).frame(width: 36, height: 36)
                                .background(t.tile, in: RoundedRectangle(cornerRadius: 9))
                            VStack(alignment: .leading, spacing: 1) {
                                Text(s.rowTitle).font(.body); Text(s.sub).font(.callout).foregroundStyle(t.textTertiary)
                            }
                            Spacer()
                            Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary)
                        }.padding(.horizontal, 16).padding(.vertical, 12).contentShape(Rectangle())
                    }.buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("import-source-\(s.format)")
                }
            }
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            Text("The file is read and encrypted on this iPhone. Nothing is sent anywhere.").font(.subheadline).foregroundStyle(t.textTertiary)
            ErrorLine(text: app.error)
            Spacer(minLength: 0)
            PrimaryButton(title: "Open my vault", busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
            Text("You can import later from Settings > Data.").font(.subheadline).foregroundStyle(t.textTertiary).frame(maxWidth: .infinity)
        }.padding(.horizontal, 20).padding(.bottom, 12)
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
            LocalHeader(lit: 5, name: "Import")
            ScreenTitle(title: p.source.title, sub: "Read and encrypted on this iPhone. Nothing is sent anywhere.")
            VStack(alignment: .leading, spacing: 8) {
                sectionLabel("FILE")
                HStack(spacing: 14) {
                    Image(systemName: "doc").font(.title3.weight(.light)).foregroundStyle(t.textSecondary).frame(width: 28)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.fileName).font(.body).lineLimit(1)
                        Text("From Files · \(ImportModel.sizeText(p.size))").font(.callout).foregroundStyle(t.textTertiary)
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
            Spacer(minLength: 0)
            PrimaryButton(title: "Import \(p.preview.total) \(p.preview.total == 1 ? "item" : "items")", busy: false, id: "import-commit") {
                guard let v = app.selected else {
                    model.screen = .failed(p.source, "That file couldn't be read. Choose another file, or pick another source.")
                    return
                }
                let s = app.session
                Task { await model.commit(p, session: s, vaultId: v.id) }
            }
        }.padding(.horizontal, 20).padding(.bottom, 12)
        .localNav(back: "Back", id: "preview-back") { model.screen = .offer }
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
        let title = d.partial ? "Imported most of it" : "\(d.imported) \(d.imported == 1 ? "item" : "items") imported"
        let body: String
        if d.partial { body = "\(d.imported) of \(d.found) imported. The \(skipped) skipped are listed with a reason. Nothing else was changed." }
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
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "trash").font(.body.weight(.light)).foregroundStyle(t.textSecondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Delete the export file").font(.callout.weight(.semibold))
                    Text("\(d.fileName) holds your passwords unencrypted. Delete it from Files.").font(.callout).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 0)
            }.padding(14).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityIdentifier("delete-note")
            Spacer()
            PrimaryButton(title: "Open my vault", busy: app.busy, id: "open-vault") { Task { await app.localOpenVault() } }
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
                if let path = debugFile { Task { await model.load(URL(fileURLWithPath: path), source: s) }; return }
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
