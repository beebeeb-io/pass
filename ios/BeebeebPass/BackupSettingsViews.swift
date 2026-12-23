import SwiftUI
import UIKit

/// This vault's backups as the place lists them, for what `BackupEngine.status` does not carry: the size, how many
/// copies are kept, and the last confirmed one while a new one is on its way. It only reads.
@MainActor
final class BackupCopies: ObservableObject {
    /// The place answered the last time it was asked. Signed out, it does not.
    @Published private(set) var listed = false
    /// Every file of this vault, newest first, confirmed or not.
    @Published private(set) var mine: [BackupFile] = []
    /// Those iCloud confirms it has, newest first.
    @Published private(set) var inCloud: [BackupFile] = []
    private var lineage: String?

    /// The model of this iPhone for a file it wrote itself; nil for the one the vault was restored from.
    func device(of file: BackupFile) -> String? { file.lineage == lineage ? BackupDevice.model : nil }

    func reload() async {
        // "This vault's" is what `turnOff(deleteCopies:)` deletes.
        guard let url = BackupLedger.defaultDirectory?.appendingPathComponent("ledger.json"),
              let data = try? Data(contentsOf: url),
              let ledger = try? JSONDecoder().decode(BackupLedger.self, from: data) else {
            (listed, mine, inCloud) = (false, [], [])
            return
        }
        lineage = ledger.lineage
        let place = BackupPlaces.current
        guard let all = try? await place.list() else { listed = false; return }
        let files = all.filter(ledger.isOurs).sorted { $0.ms > $1.ms }
        var confirmed: [BackupFile] = []
        for f in files {
            switch await place.state(name: f.name) {
            case .uploaded, .remote, .downloading: confirmed.append(f)
            case .local, .uploading, .failed: break
            }
        }
        (listed, mine, inCloud) = (true, files, confirmed)
    }
}

extension BackupStatus {
    var isOn: Bool { if case .off = self { return false } else { return true } }
    /// Changes when the files can have changed, not with every byte of an upload.
    var reloadKey: String {
        switch self {
        case .off: return "off"
        case .on(let last, let pending): return "on \(last?.timeIntervalSince1970 ?? 0) \(pending)"
        case .running: return "running"
        case .failed(let p, let last): return "failed \(p) \(last?.timeIntervalSince1970 ?? 0)"
        }
    }
}

/// How the backup screens write a time and a size.
enum BackupText {
    static func when(_ date: Date) -> String {
        guard Calendar.current.isDateInToday(date) else { return stamp(date) }
        return String(localized: "Today, \(date.formatted(date: .omitted, time: .shortened))", comment: "A backup's time; the value is the clock time")
    }
    /// Always with the date, so it also fits inside a sentence.
    static func stamp(_ date: Date) -> String { "\(day(date)), \(date.formatted(date: .omitted, time: .shortened))" }
    static func day(_ date: Date) -> String { date.formatted(.dateTime.day().month(.abbreviated).year()) }
    static func date(ms: Int64) -> Date { Date(timeIntervalSince1970: Double(ms) / 1000) }
    static func size(_ bytes: Int64) -> String { bytes.formatted(.byteCount(style: .file)) }
    static func progress(sent: Int64, total: Int64) -> String {
        let done = total >= 1_000_000 ? (Double(sent) / 1_000_000).formatted(.number.precision(.fractionLength(1))) : size(sent)
        return String(localized: "\(done) of \(size(total))", comment: "Upload progress: sent of total")
    }
}

/// Settings > iCloud backup (PI-B03..B03f, B09, B09b). Offline vaults only: Settings links here from the local list.
struct BackupSettingsView: View {
    @Environment(\.theme) private var t
    @ObservedObject private var engine = BackupEngine.shared
    @StateObject private var copies = BackupCopies()
    @State private var turnOn = false
    @State private var askOff = false
    @State private var askDelete = false
    @State private var deleting = false
    /// F15: the copies were to be deleted and are still there.
    @State private var deleteFailed = false
    @ScaledMetric(relativeTo: .body) private var step: CGFloat = 26

    var body: some View {
        List {
            switch engine.status {
            case .off(let kept): off(kept)
            case .on(let last, _): on(last)
            case .running(let sent, let total): running(sent: sent, total: total)
            case .failed(let problem, let last): failed(problem, last: last)
            }
        }
        .bbList(t)
        .listSectionSpacing(.compact)
        .navigationTitle("iCloud backup").navigationBarTitleDisplayMode(.inline)
        .task { await engine.check() }
        .task(id: engine.status.reloadKey) { await copies.reload() }
        .backupTurnOn($turnOn)
        .sheet(isPresented: $askOff) {
            TurnOffBackupSheet(keep: { askOff = false; turnOff(delete: false) },
                               delete: { askOff = false; turnOff(delete: true) },
                               cancel: { askOff = false })
        }
    }

    // MARK: states

    @ViewBuilder private func off(_ kept: BackupInfo?) -> some View {
        let has = kept != nil || engine.hasCopies || (copies.listed && !copies.mine.isEmpty)
        if deleteFailed && has {
            banner(.err, title: String(localized: "Couldn't delete the copies"),
                   text: String(localized: "They are still in iCloud. Try again when you're online."), id: "backup-delete-failed")
        }
        toggle(footer: has ? "Pass isn't backing up new changes."
                           : "Pass isn't backing up your vault. If you lose this iPhone, you can lose the vault.")
        if has {
            let newest = copies.inCloud.first
            // Listed: only a time iCloud confirms. Not listed (signed out): the engine's record.
            let ms = copies.listed ? newest?.ms : kept?.createdMs
            Section {
                backupRow(when: ms.map { BackupText.when(BackupText.date(ms: $0)) } ?? String(localized: "A copy of your vault"),
                          device: kept?.device, bytes: newest?.bytes)
                Button { askDelete = true } label: {
                    Label { Text("Delete the copies in iCloud").foregroundStyle(t.redText) } icon: {
                        if deleting { ProgressView() } else { Image(systemName: "trash").foregroundStyle(Color.primary) }
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain).disabled(deleting).accessibilityIdentifier("backup-delete-copies")
                .confirmationDialog("Delete the copies in iCloud?", isPresented: $askDelete, titleVisibility: .visible) {
                    Button("Delete the copies", role: .destructive) { turnOff(delete: true) }
                        .accessibilityIdentifier("backup-delete-confirm")
                    Button("Cancel", role: .cancel) {}
                } message: { Text("Your vault stays on this iPhone.") }
            } header: {
                head(copies.listed && !copies.inCloud.isEmpty
                     ? bbPlural("Still in iCloud: ^[\(copies.inCloud.count) copy](inflect: true)")
                     : String(localized: "Your copies"))
            } footer: { footer("Only your 12 words open them. Without them nobody can. Beebeeb can't help.") }
        }
    }

    @ViewBuilder private func on(_ last: Date?) -> some View {
        toggle(footer: last != nil && engine.largeChangesWait ? "Your newest changes aren't in the backup." : Self.onFooter)
        Section {
            if let last {
                lastRow(last)
            } else {
                iconRow("clock", title: Text("Not backed up yet"), sub: nil)
            }
            action(String(localized: "Back up now"), id: "backup-now")
        } header: { head(String(localized: "Last backup")) } footer: {
            if last != nil { footer(Self.openFooter) }
        }
    }

    @ViewBuilder private func running(sent: Int64, total: Int64) -> some View {
        toggle(footer: Self.onFooter)
        Section {
            HStack(spacing: 8) {
                iconRow("cloud", title: Text("Sending to iCloud"),
                        sub: total > 0 ? BackupText.progress(sent: sent, total: total) : nil)
                if total > 0 {
                    ZStack {
                        Circle().stroke(t.cardBorder, lineWidth: 3)
                        Circle().trim(from: 0, to: min(1, Double(sent) / Double(total)))
                            .stroke(t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round)).rotationEffect(.degrees(-90))
                    }.frame(width: 24, height: 24).accessibilityHidden(true)
                } else {
                    ProgressView()
                }
            }
            .accessibilityElement(children: .combine).accessibilityIdentifier("backup-running")
        } header: { head(String(localized: "Backing up")) } footer: { footer("You can keep using Pass.") }
        if let f = copies.inCloud.first {
            Section {
                lastRow(BackupText.date(ms: f.ms), device: copies.device(of: f))
            } header: { head(String(localized: "Last backup")) } footer: { footer(Self.openFooter) }
        }
    }

    @ViewBuilder private func failed(_ problem: BackupProblem, last: Date?) -> some View {
        let stale: String = switch engine.inCloud {
        case .nothing, .waiting: String(localized: "Your vault isn't backed up to iCloud yet.")
        case .outdated: String(localized: "Your newest changes aren't in the backup.")
        case .current: String(localized: "Your last backup is up to date, but new changes aren't backed up.")
        }
        switch problem {
        case .full:
            banner(.err, title: String(localized: "Not backed up: iCloud is full"), text: stale, id: "backup-problem")
        case .signedOut:
            banner(.err, title: String(localized: "Not backed up: iCloud is signed out"), text: stale, id: "backup-problem")
        case .offline:
            banner(.info, icon: "icloud.slash", title: String(localized: "Not backed up yet: no internet"),
                   text: stale + " " + String(localized: "Pass backs up by itself when you're online again."), id: "backup-problem")
        case .tooLarge:
            banner(.err, title: String(localized: "Not backed up"),
                   text: last == nil ? BackupCopy.tooLarge : BackupCopy.tooLarge + " " + stale, id: "backup-problem")
        case .other:
            banner(.info, icon: "icloud.slash", title: String(localized: "Not backed up yet"), text: stale, id: "backup-problem")
        }
        toggle(footer: nil)
        if problem == .full {
            Section {
                todo(1, "Make room in iCloud", path: "Settings › your name › iCloud")
                todo(2, "Come back and try again",
                     sub: copies.mine.first.map { String(localized: "Pass needs \(BackupText.size($0.bytes)).") })
            } header: { head(String(localized: "What to do")) }
        } else if problem == .signedOut {
            Section {
                todo(1, "Sign in to iCloud", path: "Settings › Apple Account")
                todo(2, "Turn on iCloud Drive", path: "Settings › your name › iCloud")
            } header: { head(String(localized: "What to do")) }
        }
        // Too large stays too large until the vault changes, and then Pass tries by itself.
        if last != nil || problem != .tooLarge {
            Section {
                if let last { lastRow(last) }
                if problem != .tooLarge { action(String(localized: "Try again"), id: "backup-retry") }
            } header: {
                if last != nil { head(String(localized: "Last backup")) }
            } footer: {
                if last != nil { footer("Only your 12 words open this older backup.") }
            }
        }
    }

    // MARK: parts

    private static let onFooter: LocalizedStringResource = "Pass backs up after every change. It's encrypted first, so Apple can't open it."
    private static let openFooter: LocalizedStringResource = "Only your 12 words open it. Without them nobody can. Beebeeb can't help."

    /// On goes through `BackupTurnOn`, off asks first: the switch itself only shows what the engine says.
    private func toggle(footer text: LocalizedStringResource?) -> some View {
        Section {
            Toggle(isOn: Binding(get: { engine.status.isOn }, set: { on in
                if on { deleteFailed = false; turnOn = true } else { askOff = true }
            })) {
                Label { Text("Back up to iCloud") } icon: { Image(systemName: "cloud").foregroundStyle(Color.primary) }
            }
            .tint(t.accent).disabled(deleting).accessibilityIdentifier("backup-switch")
        } footer: {
            if let text { footer(text) }
        }
    }

    private func banner(_ kind: InviteNotice.Kind, icon: String? = nil, title: String, text: String, id: String) -> some View {
        Section {
            InviteBanner(kind: kind, icon: icon, title: title, text: text, id: id)
                .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
        }
    }

    private func iconRow(_ icon: String, title: Text, sub: String?) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                title
                if let sub { Text(verbatim: sub).font(.subheadline).foregroundStyle(t.textSecondary) }
            }
        } icon: { Image(systemName: icon).foregroundStyle(Color.primary).accessibilityHidden(true) }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func backupRow(when: String, device: String?, bytes: Int64?) -> some View {
        let model = device ?? UIDevice.current.model
        return iconRow("clock", title: Text(verbatim: when),
                       sub: bytes.map { "\(model) · \(BackupText.size($0))" } ?? model)
            .accessibilityElement(children: .combine).accessibilityIdentifier("backup-last")
    }

    /// The engine's last backup is always one this iPhone made.
    private func lastRow(_ date: Date, device: String? = BackupDevice.model) -> some View {
        backupRow(when: BackupText.when(date), device: device, bytes: copies.inCloud.first?.bytes)
    }

    private func action(_ title: String, id: String) -> some View {
        Button { engine.backUpNow() } label: {
            iconRow("arrow.clockwise", title: Text(verbatim: title), sub: nil).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityIdentifier(id)
    }

    private func todo(_ n: Int, _ title: LocalizedStringResource, path: LocalizedStringResource? = nil, sub: String? = nil) -> some View {
        HStack(spacing: 12) {
            Text(verbatim: n.formatted()).font(.footnote.weight(.semibold)).foregroundStyle(t.textSecondary)
                .frame(width: step, height: step).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.control))
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                if let path { Text(path).font(.caption.monospaced()).foregroundStyle(t.textSecondary) }
                if let sub { Text(verbatim: sub).font(.subheadline).foregroundStyle(t.textSecondary) }
            }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }

    private func head(_ title: String) -> some View { Text(verbatim: title).font(.footnote).textCase(.uppercase).sectionText() }
    private func footer(_ text: LocalizedStringResource) -> some View { Text(text).sectionText() }

    private func turnOff(delete: Bool) {
        deleteFailed = false
        deleting = delete
        Task {
            await engine.turnOff(deleteCopies: delete)
            await copies.reload()
            deleting = false
            deleteFailed = delete && (engine.hasCopies || (copies.listed && !copies.mine.isEmpty))
        }
    }
}

/// PI-B09: what happens to the copies. A swipe down is Cancel.
private struct TurnOffBackupSheet: View {
    @Environment(\.theme) private var t
    let keep: () -> Void
    let delete: () -> Void
    let cancel: () -> Void
    @State private var height: CGFloat = 360

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Turn off iCloud backup?").font(.title2.bold()).accessibilityAddTraits(.isHeader)
                Text("Your vault stays on this iPhone. Copies you keep in iCloud still open with your 12 words, but no new ones are made.")
                    .font(.callout).foregroundStyle(t.textSecondary)
                VStack(spacing: 6) {
                    PrimaryButton(title: String(localized: "Turn off, keep the copies"), id: "backup-off-keep", action: keep)
                    Button(role: .destructive, action: delete) {
                        Text("Turn off, delete the copies").font(.headline).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.glassProminent).controlSize(.large).tint(t.red).foregroundStyle(.white)
                    .accessibilityIdentifier("backup-off-delete")
                    TextAction(title: String(localized: "Cancel"), id: "backup-off-cancel", action: cancel)
                }
                .padding(.top, Space.xs)
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 20).padding(.top, 28).padding(.bottom, 4)
            .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { height = $0 }
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationDetents([.height(height)])
        .bbSheet(t)
    }
}
