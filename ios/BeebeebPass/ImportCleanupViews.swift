import BeebeebWide
import SwiftUI

/// Settings > Data > "Delete imported items...": removes what imports wrote, after counting it and asking.
/// Nothing is erased for good: items are moved to the vault's Trash and can be restored there (TrashViews.swift).
///
/// Three scopes, from safest to widest:
///  - marked: items an import wrote with this version or later (they carry a source id or an import marker);
///  - legacy: the same plus a best guess for older builds, which left no marker: unedited items that were all
///    created at the same instant, which is what one import commit produced;
///  - all: every item in the vault, behind a typed confirmation.
struct ImportCleanupView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var scan: CleanupScan?
    @State private var busy = false
    @State private var pending: String?          // "marked" | "legacy" | "all" awaiting confirmation
    @State private var typed = ""
    @State private var result: String?
    @State private var error: String?
    /// The vault this page was opened for. It stays the same when the selected vault changes.
    @State private var vault: VaultInfo?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.closePage) private var closePage

    private var vaultName: String { (vault ?? app.selected)?.name ?? "" }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                ScreenTitle(title: String(localized: "Delete imported items"),
                            sub: String(localized: "Removes what an import added to \"\(vaultName)\", for example before importing again. Items are moved to Trash. You can restore them there for 30 days: Vaults, then Trash."))
                if let s = scan {
                    option(id: "cleanup-marked", title: String(localized: "Imported items"),
                           detail: s.marked == 0
                               ? String(localized: "None found. Earlier versions of Pass did not mark imported items, so only items imported with this version or later can be told apart.")
                               : bbPlural("^[\(Int(s.marked)) item](inflect: true) were added by an import and have not been told apart from your own since."),
                           button: bbPlural("Delete ^[\(Int(s.marked)) imported item](inflect: true)"), count: s.marked) { pending = "marked" }
                    if s.legacyBatches > 0 {
                        option(id: "cleanup-legacy", title: String(localized: "Imported by an earlier version (best guess)"),
                               detail: bbPlural("^[\(Int(s.legacyBatches)) more item](inflect: true) were created at the very same moment and never edited. That is what one import looks like, but earlier versions left no mark, so this is a guess. Anything you added by hand is created at its own time and is not in this group."),
                               button: bbPlural("Delete ^[\(Int(s.marked + s.legacyBatches)) item](inflect: true)"), count: s.marked + s.legacyBatches) { pending = "legacy" }
                    }
                    option(id: "cleanup-all", title: String(localized: "Everything in this vault"),
                           detail: bbPlural("All ^[\(Int(s.total)) item](inflect: true), imported or not. You confirm by typing the vault name."),
                           button: bbPlural("Delete all ^[\(Int(s.total)) item](inflect: true)…"), count: s.total, destructiveStrong: true) { typed = ""; pending = "all" }
                } else if error != nil {
                    Button("Try again") { Task { await load() } }
                        .buttonStyle(.bordered).accessibilityIdentifier("cleanup-retry")
                        .frame(maxWidth: .infinity).padding(.top, 40)
                } else { ProgressView().frame(maxWidth: .infinity).padding(.top, 40) }
                if let result {
                    Text(result).font(.body).foregroundStyle(t.greenText).accessibilityIdentifier("cleanup-result")
                    OpenTrashLink().padding(16).frame(maxWidth: .infinity, alignment: .leading).card(t)
                }
                ErrorLine(text: error)
            }.padding(.horizontal, 20).padding(.bottom, 24)
        }
        .bbColumn(680)
        .navigationBarTitleDisplayMode(.inline)
        .task { if vault == nil { vault = app.selected }; await load() }
        // Its vault went away (travel mode, left): the page closes with its question.
        .onChange(of: app.vaults.contains { $0.id == vault?.id }) { was, here in
            if was, !here, app.stage == .unlocked { pending = nil; if !closePage("settings:import-cleanup") { dismiss() } }
        }
        .alert(pending == "all" ? String(localized: "Delete every item?") : String(localized: "Delete these items?"),
               isPresented: Binding(get: { pending != nil && pending != "all" }, set: { if !$0 { pending = nil } })) {
            Button("Move to Trash", role: .destructive) { if let p = pending { Task { await run(p) } } }.accessibilityIdentifier("cleanup-confirm")
            Button("Cancel", role: .cancel) { pending = nil }
        } message: { Text("They are moved to Trash in \"\(vaultName)\". You can restore them there for 30 days.") }
        .bbSheet(isPresented: Binding(get: { pending == "all" }, set: { if !$0 { pending = nil } })) { typedConfirm.bbSheetSize() }
    }

    private func option(id: String, title: String, detail: String, button: String, count: UInt64, destructiveStrong: Bool = false,
                        action: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.headline)
            Text(detail).font(.callout).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
            Button(role: .destructive, action: action) { Text(button).frame(maxWidth: .infinity, minHeight: 36).redWords() }
                .buttonStyle(.bordered).disabled(count == 0 || busy).accessibilityIdentifier(id)
        }.padding(16).frame(maxWidth: .infinity, alignment: .leading).card(t)
    }

    /// Typed confirmation for "everything": the vault name, or DELETE.
    private var typedConfirm: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Text("Delete every item?").font(.title2.weight(.bold))
            Text(bbPlural("Type \"\(vaultName)\" or DELETE to move all ^[\(Int(scan?.total ?? 0)) item](inflect: true) to Trash. You can restore them there for 30 days.")).font(.body).foregroundStyle(t.textSecondary)
            TextField("", text: $typed).textFieldStyle(.roundedBorder).autocorrectionDisabled().textInputAutocapitalization(.never)
                .accessibilityIdentifier("cleanup-typed")
            Button(role: .destructive) { Task { await run("all") } } label: { Text("Move all to Trash") }
                .buttonStyle(MainButtonStyle(danger: true, busy: busy)).disabled(!matches || busy).accessibilityIdentifier("cleanup-all-confirm")
            Button("Cancel") { pending = nil }.keyboardShortcut(.cancelAction).frame(maxWidth: .infinity)
            Spacer()
        }.padding(20).presentationDetents([.medium])
    }

    private var matches: Bool {
        let s = typed.trimmingCharacters(in: .whitespaces)
        return s == "DELETE" || (!vaultName.isEmpty && s.caseInsensitiveCompare(vaultName) == .orderedSame)
    }

    private func load(clearError: Bool = true) async {
        guard let vid = vault?.id else { return }
        if clearError { error = nil }
        let s = app.session
        do { scan = try await Task.detached { try s.importCleanupScan(vaultId: vid) }.value }
        catch { self.error = AppModel.message(error) }
    }

    private func run(_ scope: String) async {
        guard let vid = vault?.id, !busy else { return }
        let job = LongJob.begin("pass-import-cleanup"); defer { LongJob.end(job) }
        busy = true; pending = nil; error = nil; result = nil
        let s = app.session
        do {
            let o = try await Task.detached(priority: .userInitiated) { try s.importCleanupRun(vaultId: vid, scope: scope) }.value
            result = o.failed.isEmpty ? bbPlural("^[\(Int(o.trashed)) item](inflect: true) moved to Trash.")
                                      : bbPlural("^[\(Int(o.trashed)) item](inflect: true) moved to Trash, \(o.failed.count) could not be changed.")
            await app.loadItems()
            await load(clearError: false)
        } catch { self.error = AppModel.message(error) }
        busy = false
    }
}

/// Progress of a running erase, for the "Deleting 412 of 973" row.
struct EraseRun: Equatable { var done: UInt64 = 0; var total: UInt64 = 0; var waiting: UInt64 = 0 }

final class EraseProgressSink: ImportProgress, @unchecked Sendable {
    private let report: @Sendable (EraseRun) -> Void
    init(_ report: @escaping @Sendable (EraseRun) -> Void) { self.report = report }
    func onProgress(saved: UInt64, total: UInt64, waitingSecs: UInt64) { report(EraseRun(done: saved, total: total, waiting: waitingSecs)) }
}

/// Settings > Danger zone > "Erase all items…": deletes every item (also those in Trash) of one owned vault or of
/// every owned vault, for good, so a clean import can follow. The vaults stay; vaults shared with you are never touched.
/// Two steps: a system confirmation dialog, then a sheet where the word ERASE is typed. A synced vault's deletes reach
/// the server and so every device; core paces them under the server's write limit (about 270 a minute).
struct EraseItemsView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    /// "" = every vault this account owns, else one vault id.
    @State private var scope = ""
    @State private var scan: EraseScan?
    @State private var confirm = false
    @State private var typing = false
    @State private var typed = ""
    @State private var run: EraseRun?
    @State private var outcome: EraseOutcome?
    @State private var error: String?
    @State private var gate: IdentityRequest?
    @State private var onScreen = false

    private var owned: [VaultInfo] { app.vaults.filter { $0.role == nil || $0.role == "owner" } }
    private var scopeName: String {
        scope.isEmpty ? String(localized: "all your vaults") : (owned.first { $0.id == scope }?.name ?? "")
    }
    private var count: UInt64 { scan?.items ?? 0 }
    private var busy: Bool { run != nil }
    private var whereText: String {
        (scan?.synced ?? !app.localUnlocked)
            ? String(localized: "They are deleted on this \(BBDevice.word) and on Beebeeb, so also on every device signed in to your account.")
            : String(localized: "They are deleted on this \(BBDevice.word).")
    }

    var body: some View {
        List {
            Section {
                Picker(selection: $scope) {
                    Text("All vaults").tag("")
                    ForEach(owned) { v in Text(verbatim: v.name).tag(v.id) }
                } label: { Text("Erase from") }
                    .disabled(busy).accessibilityIdentifier("erase-scope")
            } footer: {
                Group {
                    if let s = scan {
                        Text(bbPlural("^[\(Int(s.items)) item](inflect: true) in \(s.vaults) vaults, including items in Trash. The vaults themselves stay. Vaults shared with you are not touched."))
                    } else if error != nil {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("Couldn't count the items.")
                            Button("Try again") { Task { await load() } }.accessibilityIdentifier("erase-retry")
                        }
                    } else { Text("Counting…") }
                }.sectionText().accessibilityIdentifier("erase-count")
            }
            Section {
                Button(role: .destructive) { confirm = true } label: {
                    Text("Erase all items…").frame(maxWidth: .infinity, alignment: .leading).redWords(busy: busy)
                }.disabled(count == 0 || busy || scan == nil).accessibilityIdentifier("erase-start")
            } footer: { Text("Deletes for good, for example before importing everything again. This cannot be undone.").sectionText() }
            if let r = run {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        ProgressView(value: Double(r.done), total: Double(max(r.total, 1)))
                        Text("Deleting \(r.done) of \(r.total)").font(.subheadline)
                        if r.waiting > 0 {
                            Text("The server asked to wait \(r.waiting) seconds. Erasing continues on its own.")
                                .font(.footnote).foregroundStyle(.secondary)
                        }
                    }.accessibilityElement(children: .combine).accessibilityIdentifier("erase-progress")
                } footer: { Text("Keep this screen open until it finishes.").sectionText() }
            }
            if let o = outcome { resultSection(o) }
            if error != nil { Section { ErrorLine(text: error) } }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Erase all items").navigationBarTitleDisplayMode(.inline)
        .task(id: scope) { await load() }
        .onAppear { onScreen = true }.onDisappear { onScreen = false }
        .confirmationDialog(bbPlural("Erase ^[\(Int(count)) item](inflect: true) from \(scopeName)?"), isPresented: $confirm, titleVisibility: .visible) {
            Button("Continue…", role: .destructive) { typed = ""; typing = true }.accessibilityIdentifier("erase-continue")
            Button("Cancel", role: .cancel) {}
        } message: { Text("\(whereText) This cannot be undone.") }
        .bbSheet(isPresented: $typing) { typedConfirm.bbSheetSize() }
        .interactiveDismissDisabled(busy)
    }

    @ViewBuilder private func resultSection(_ o: EraseOutcome) -> some View {
        Section {
            LabeledContent("Deleted") { Text(verbatim: "\(o.deleted)") }.accessibilityIdentifier("erase-deleted")
            if !o.failed.isEmpty { LabeledContent("Could not be deleted") { Text(verbatim: "\(o.failed.count)") }.accessibilityIdentifier("erase-failed") }
            if !o.pending.isEmpty { LabeledContent("Not deleted yet") { Text(verbatim: "\(o.pending.count)") }.accessibilityIdentifier("erase-pending") }
            ForEach(Array((o.failed + o.pending).prefix(50).enumerated()), id: \.offset) { _, s in
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: s.label)
                    Text(verbatim: s.reason).font(.footnote).foregroundStyle(.secondary)
                }
            }
        } header: { Text("Result") } footer: {
            if !o.pending.isEmpty { Text("The server kept asking to wait. Erase again to delete the rest.").sectionText() }
        }
    }

    /// The second step: the word ERASE, typed.
    private var typedConfirm: some View {
        NavigationStack {
            Form {
                Section {
                    Text(bbPlural("This deletes all ^[\(Int(count)) item](inflect: true) in \(scopeName), including items in Trash. \(whereText) The vaults stay. This cannot be undone."))
                }
                Section {
                    TextField("ERASE", text: $typed).autocorrectionDisabled().textInputAutocapitalization(.characters)
                        .accessibilityIdentifier("erase-typed")
                } header: { Text("Type ERASE to confirm") }
                Section {
                    Button(role: .destructive) {
                        gate = .destructive("reauth-erase", title: String(localized: "Erase all items"),
                                            reason: String(localized: "Erase all items")) { _ in typing = false; await erase() }
                    } label: {
                        Text(bbPlural("Erase ^[\(Int(count)) item](inflect: true)")).frame(maxWidth: .infinity).redWords()
                    }.disabled(typed.trimmingCharacters(in: .whitespaces) != "ERASE").accessibilityIdentifier("erase-confirm")
                }
            }
            .navigationTitle("Erase all items?").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { typing = false }.keyboardShortcut(.cancelAction) } }
            .identityGate($gate)
        }.presentationDetents([.medium, .large])
    }

    private func load() async {
        scan = nil; error = nil
        let s = app.session, v: String? = scope.isEmpty ? nil : scope
        do { scan = try await Task.detached { try s.eraseScan(vaultId: v) }.value } catch { self.error = AppModel.message(error) }
    }

    private func erase() async {
        guard !busy, count > 0 else { return }
        let job = LongJob.begin("pass-erase"); defer { LongJob.end(job) }
        outcome = nil; error = nil
        run = EraseRun(total: count)
        let s = app.session, v: String? = scope.isEmpty ? nil : scope
        let sink = EraseProgressSink { r in Task { @MainActor in if run != nil { run = r } } }
        do {
            let o = try await Task.detached(priority: .userInitiated) { try s.eraseItems(vaultId: v, progress: sink) }.value
            outcome = o
            // Another page took its place beside the list: what is not deleted is said there.
            if !onScreen, app.session === s, !o.pending.isEmpty || !o.failed.isEmpty {
                app.actionFailed = o.pending.isEmpty ? String(localized: "Could not be deleted") + ": \(o.failed.count)"
                    : String(localized: "The server kept asking to wait. Erase again to delete the rest.")
            }
        } catch {
            self.error = AppModel.message(error)
            if !onScreen, app.session === s { app.actionFailed = AppModel.message(error) }
        }
        run = nil
        await app.loadItems()
        await load()
    }
}
