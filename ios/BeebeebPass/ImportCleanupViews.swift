import SwiftUI

/// Settings > Data > "Delete imported items...": removes what imports wrote, after counting it and asking.
/// Nothing is erased for good: items are moved to the vault's Trash (`trashed` is set; the Pass apps that have a Trash
/// screen can restore them; this iPhone app does not show trashed items yet).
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

    private var vaultName: String { app.selected?.name ?? "" }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                ScreenTitle(title: String(localized: "Delete imported items"),
                            sub: String(localized: "Removes what an import added to \"\(vaultName)\", for example before importing again. Items are moved to Trash, not erased for good."))
                if let s = scan {
                    option(id: "cleanup-marked", title: String(localized: "Imported items"),
                           detail: s.marked == 0
                               ? String(localized: "None found. Earlier versions of Pass did not mark imported items, so only items imported with this version or later can be told apart.")
                               : String(localized: "\(s.marked) items were added by an import and have not been told apart from your own since."),
                           button: String(localized: "Delete \(s.marked) imported items"), count: s.marked) { pending = "marked" }
                    if s.legacyBatches > 0 {
                        option(id: "cleanup-legacy", title: String(localized: "Imported by an earlier version (best guess)"),
                               detail: String(localized: "\(s.legacyBatches) more items were created at the very same moment and never edited. That is what one import looks like, but earlier versions left no mark, so this is a guess. Anything you added by hand is created at its own time and is not in this group."),
                               button: String(localized: "Delete \(s.marked + s.legacyBatches) items"), count: s.marked + s.legacyBatches) { pending = "legacy" }
                    }
                    option(id: "cleanup-all", title: String(localized: "Everything in this vault"),
                           detail: String(localized: "All \(s.total) items, imported or not. You confirm by typing the vault name."),
                           button: String(localized: "Delete all \(s.total) items…"), count: s.total, destructiveStrong: true) { typed = ""; pending = "all" }
                } else { ProgressView().frame(maxWidth: .infinity).padding(.top, 40) }
                if let result { Text(result).font(.body).foregroundStyle(t.green).accessibilityIdentifier("cleanup-result") }
                ErrorLine(text: error)
            }.padding(.horizontal, 20).padding(.bottom, 24)
        }
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .alert(pending == "all" ? String(localized: "Delete every item?") : String(localized: "Delete these items?"),
               isPresented: Binding(get: { pending != nil && pending != "all" }, set: { if !$0 { pending = nil } })) {
            Button("Move to Trash", role: .destructive) { if let p = pending { Task { await run(p) } } }.accessibilityIdentifier("cleanup-confirm")
            Button("Cancel", role: .cancel) { pending = nil }
        } message: { Text("They are moved to Trash in \"\(vaultName)\".") }
        .sheet(isPresented: Binding(get: { pending == "all" }, set: { if !$0 { pending = nil } })) { typedConfirm }
    }

    private func option(id: String, title: String, detail: String, button: String, count: UInt64, destructiveStrong: Bool = false,
                        action: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.headline)
            Text(detail).font(.callout).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
            Button(role: .destructive, action: action) { Text(button).frame(maxWidth: .infinity, minHeight: 36) }
                .buttonStyle(.bordered).disabled(count == 0 || busy).accessibilityIdentifier(id)
        }.padding(16).frame(maxWidth: .infinity, alignment: .leading).card(t)
    }

    /// Typed confirmation for "everything": the vault name, or DELETE.
    private var typedConfirm: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Text("Delete every item?").font(.title2.weight(.bold))
            Text("Type \"\(vaultName)\" or DELETE to move all \(scan?.total ?? 0) items to Trash.").font(.body).foregroundStyle(t.textSecondary)
            TextField("", text: $typed).textFieldStyle(.roundedBorder).autocorrectionDisabled().textInputAutocapitalization(.never)
                .accessibilityIdentifier("cleanup-typed")
            Button(role: .destructive) { Task { await run("all") } } label: { Text("Move all to Trash").frame(maxWidth: .infinity, minHeight: 40) }
                .buttonStyle(.borderedProminent).disabled(!matches || busy).accessibilityIdentifier("cleanup-all-confirm")
            Button("Cancel") { pending = nil }.frame(maxWidth: .infinity)
            Spacer()
        }.padding(20).presentationDetents([.medium])
    }

    private var matches: Bool {
        let s = typed.trimmingCharacters(in: .whitespaces)
        return s == "DELETE" || (!vaultName.isEmpty && s.caseInsensitiveCompare(vaultName) == .orderedSame)
    }

    private func load() async {
        guard let vid = app.selected?.id else { return }
        let s = app.session
        scan = try? await Task.detached { try s.importCleanupScan(vaultId: vid) }.value
    }

    private func run(_ scope: String) async {
        guard let vid = app.selected?.id, !busy else { return }
        busy = true; pending = nil; error = nil; result = nil
        let s = app.session
        do {
            let o = try await Task.detached(priority: .userInitiated) { try s.importCleanupRun(vaultId: vid, scope: scope) }.value
            result = o.failed.isEmpty ? String(localized: "\(o.trashed) items moved to Trash.")
                                      : String(localized: "\(o.trashed) items moved to Trash, \(o.failed.count) could not be changed.")
            await app.loadItems()
            await load()
        } catch { self.error = AppModel.message(error) }
        busy = false
    }
}
