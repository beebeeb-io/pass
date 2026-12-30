import BeebeebWide
import SwiftUI

// pass-ios-launch 119 (Guus 12-19): Settings > Data > "Find duplicates". Runs on this iPhone over the decrypted items
// (core \`duplicates_scan\` / \`duplicates_merge\`): only the usual edit (the kept item) and trash (the others) sync. Native
// List and detail (Guus 12-17); no frame.

/// What a merge run did, for the "Merged 12 items into 5" line and its Undo.
struct DuplicatesSummary {
    /// Every item of the merged groups, the kept ones included.
    var items: Int
    /// Groups merged (= items kept).
    var into: Int
    var failed: Int
    var outcomes: [DuplicateMergeOutcome]

    var text: String {
        failed == 0
            ? String(localized: "Merged \(items) items into \(into).", comment: "Find duplicates: the summary after a merge")
            : String(localized: "Merged \(items) items into \(into). \(failed) could not be moved to Trash.", comment: "Find duplicates: the summary when some items failed")
    }
}

@MainActor final class DuplicatesModel: ObservableObject {
    @Published var groups: [DuplicateGroupFfi]?
    @Published var busy = false
    @Published var error: String?
    @Published var summary: DuplicatesSummary?
    @Published var undone: String?

    /// The vaults this account can write: its own, and shared ones it manages or edits. Viewers are left out.
    static func writable(_ vaults: [VaultInfo]) -> [String] {
        vaults.filter { $0.role == nil || ["owner", "manager", "editor"].contains($0.role ?? "") }.map(\.id)
    }

    var exact: [DuplicateGroupFfi] { (groups ?? []).filter(\.exact) }
    var differs: [DuplicateGroupFfi] { (groups ?? []).filter { !$0.exact } }

    func scan(_ app: AppModel) async {
        let s = app.session, ids = Self.writable(app.vaults)
        error = nil
        do { groups = try await Task.detached(priority: .userInitiated) { try s.duplicatesScan(vaultIds: ids) }.value }
        catch { self.error = AppModel.message(error); groups = groups ?? [] }
    }

    /// Merges each group into its keep (the first item when \`keep\` has no entry for it), one group at a time, then
    /// rescans. Ends with the summary.
    func merge(_ app: AppModel, _ picks: [(group: DuplicateGroupFfi, keep: String)]) async {
        guard !busy, !picks.isEmpty else { return }
        let job = LongJob.begin("pass-duplicates"); defer { LongJob.end(job) }
        busy = true; error = nil; undone = nil
        let s = app.session
        var outcomes: [DuplicateMergeOutcome] = [], items = 0, failed = 0
        for p in picks {
            let vault = p.group.vaultId, keep = p.keep
            let others = p.group.items.map(\.itemId).filter { $0 != keep }
            do {
                let o = try await Task.detached(priority: .userInitiated) {
                    try s.duplicatesMerge(vaultId: vault, keepId: keep, otherIds: others)
                }.value
                items += 1 + o.trashed.count
                failed += o.failed.count
                outcomes.append(o)
            } catch { self.error = AppModel.message(error) }
        }
        summary = outcomes.isEmpty ? nil : DuplicatesSummary(items: items, into: outcomes.count, failed: failed, outcomes: outcomes)
        await app.loadItems()
        await scan(app)
        busy = false
    }

    /// Takes the last run's trashed items out of the trash and puts each kept item back as it was.
    func undo(_ app: AppModel) async {
        guard !busy, let sum = summary else { return }
        let job = LongJob.begin("pass-duplicates-undo"); defer { LongJob.end(job) }
        busy = true; error = nil
        let s = app.session
        var restored = 0
        for o in sum.outcomes.reversed() {
            do {
                let u = try await Task.detached(priority: .userInitiated) { try s.duplicatesUndo(outcome: o) }.value
                restored += Int(u.restored)
            } catch { self.error = AppModel.message(error) }
        }
        summary = nil
        undone = bbPlural(LocalizedStringResource("^[\(restored) item](inflect: true) restored from Trash.", comment: "Find duplicates: after Undo"))
        await app.loadItems()
        await scan(app)
        busy = false
    }
}

/// One line of a group in the list: the kept item's title, then how many and what they share.
private struct DuplicateGroupRow: View {
    @Environment(\.theme) private var t
    let group: DuplicateGroupFfi
    let vaultName: String?
    var body: some View {
        let first = group.items.first
        VStack(alignment: .leading, spacing: 2) {
            Text(verbatim: first?.title.isEmpty == false ? first!.title : String(localized: "Untitled")).foregroundStyle(t.text)
            Text(verbatim: DuplicateText.subtitle(group, vaultName: vaultName)).font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(2)
        }
    }
}

enum DuplicateText {
    static func typeName(_ type: String) -> String {
        switch type {
        case "login": return String(localized: "Login")
        case "note": return String(localized: "Secure note")
        case "card": return String(localized: "Card")
        case "identity": return String(localized: "Identity")
        default: return type
        }
    }

    /// "3 items · bob@example.com · example.com".
    static func subtitle(_ g: DuplicateGroupFfi, vaultName: String?) -> String {
        var parts = [String(localized: "\(g.items.count) items", comment: "Find duplicates: how many items a group holds")]
        if let f = g.items.first {
            if !f.username.isEmpty { parts.append(f.username) }
            if let w = f.websites.first { parts.append(w) } else if g.itemType != "login" { parts.append(typeName(g.itemType)) }
        }
        if let vaultName { parts.append(vaultName) }
        return parts.joined(separator: " · ")
    }

    static func edited(_ ms: Int64) -> String {
        Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened)
    }
}

/// Settings > Data > Find duplicates.
struct DuplicatesView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var m = DuplicatesModel()
    @State private var confirmAll = false

    /// The vault's name beside a group, when more than one vault is searched.
    private func vaultName(_ id: String) -> String? {
        DuplicatesModel.writable(app.vaults).count > 1 ? app.vaults.first { $0.id == id }?.name : nil
    }

    private var exactCount: Int { m.exact.reduce(0) { $0 + $1.items.count } }

    var body: some View {
        List {
            if let sum = m.summary {
                Section {
                    Label { Text(verbatim: sum.text) } icon: { Image(systemName: "checkmark.circle").foregroundStyle(t.green) }
                        .accessibilityIdentifier("dup-summary")
                    Button("Undo") { Task { await m.undo(app) } }.disabled(m.busy).accessibilityIdentifier("dup-undo")
                    OpenTrashLink()
                } footer: { Text("Merged items are in Trash. Undo restores them and puts the kept items back as they were. After you leave this screen, restore them within 30 days from Vaults, then Trash.").sectionText() }
            }
            if let u = m.undone {
                Section { Text(verbatim: u).accessibilityIdentifier("dup-undone") }
            }
            if let groups = m.groups {
                if groups.isEmpty {
                    Section {
                        Label("No duplicates found", systemImage: "checkmark.seal").foregroundStyle(t.text).accessibilityIdentifier("dup-empty")
                    } footer: { Text("Logins match on their websites and username; notes, cards and identities on their title and content.").sectionText() }
                }
                if !m.exact.isEmpty {
                    Section {
                        Button { confirmAll = true } label: {
                            Text("Merge all exact (\(m.exact.count))", comment: "Find duplicates: merges every group whose items are the same")
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }.disabled(m.busy).accessibilityIdentifier("dup-merge-all")
                        ForEach(Array(m.exact.enumerated()), id: \.offset) { i, g in
                            BBLink { DuplicateGroupView(group: g, model: m) } label: { DuplicateGroupRow(group: g, vaultName: vaultName(g.vaultId)) }
                                .accessibilityIdentifier("dup-exact-\(i)")
                        }
                    } header: { Text("Exact duplicates") } footer: {
                        Text("Same website, username and password (or the same content). Merging keeps the most recently edited one.").sectionText()
                    }
                }
                if !m.differs.isEmpty {
                    Section {
                        ForEach(Array(m.differs.enumerated()), id: \.offset) { i, g in
                            BBLink { DuplicateGroupView(group: g, model: m) } label: { DuplicateGroupRow(group: g, vaultName: vaultName(g.vaultId)) }
                                .accessibilityIdentifier("dup-differs-\(i)")
                        }
                    } header: { Text("Differ") } footer: {
                        Text("Same website and username, but another password, one-time code or detail. Open one to choose which to keep.").sectionText()
                    }
                }
            } else {
                Section {
                    HStack(spacing: 12) { ProgressView(); Text("Looking for duplicates…").foregroundStyle(t.textSecondary) }
                        .accessibilityIdentifier("dup-scanning")
                }
            }
            if m.error != nil { Section { ErrorLine(text: m.error) } }
            Section {} footer: {
                Text("This runs on this \(BBDevice.word). Nothing is lost: websites, tags and fields of the merged items are added to the one you keep, a different password is kept as \"Old password\", and the others go to Trash, where they stay for 30 days.").sectionText()
            }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Find duplicates").navigationBarTitleDisplayMode(.inline)
        .overlay { if m.busy { ProgressView().controlSize(.large).accessibilityIdentifier("dup-busy") } }
        .task { if m.groups == nil { await m.scan(app) } }
        .refreshable { await m.scan(app) }
        .confirmationDialog("Merge \(exactCount) items into \(m.exact.count)?", isPresented: $confirmAll, titleVisibility: .visible) {
            Button("Merge all exact") { Task { await m.merge(app, m.exact.map { (group: $0, keep: $0.items.first?.itemId ?? "") }) } }
                .accessibilityIdentifier("dup-merge-all-confirm")
            Button("Cancel", role: .cancel) {}
        } message: { Text("In each group the most recently edited item is kept; the others go to Trash, where they stay for 30 days.") }
    }
}

/// One group: pick the item to keep (default: the first, the most recently edited), then Merge.
struct DuplicateGroupView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let group: DuplicateGroupFfi
    @ObservedObject var model: DuplicatesModel
    @State private var keep: String?
    @State private var confirm = false

    private var keepId: String { keep ?? group.items.first?.itemId ?? "" }
    /// An item with attachments can only be the one kept (its files live under it).
    private var blockedByFiles: Bool { group.items.contains { $0.itemId != keepId && $0.hasAttachments } }

    var body: some View {
        List {
            Section {
                ForEach(group.items, id: \.itemId) { it in
                    Button { keep = it.itemId } label: { member(it) }
                        .buttonStyle(.plain).hoverEffect(.highlight)
                        .accessibilityIdentifier("dup-keep-\(group.items.firstIndex { $0.itemId == it.itemId } ?? 0)")
                        .accessibilityAddTraits(it.itemId == keepId ? .isSelected : [])
                }
            } header: { Text("Keep") } footer: {
                Text(group.exact
                     ? LocalizedStringKey("These are the same. The others' websites, tags and fields are added to the one you keep.")
                     : LocalizedStringKey("These differ. Nothing is lost: what the one you keep lacks is added to it, and a different password is kept as \"Old password\"."))
                    .sectionText()
            }
            Section {
                Button { confirm = true } label: {
                    Text("Merge \(group.items.count) items", comment: "Find duplicates: merges one group").frame(maxWidth: .infinity, alignment: .leading)
                }.disabled(model.busy || blockedByFiles).accessibilityIdentifier("dup-merge")
            } footer: {
                if blockedByFiles { Text("An item with attachments can only be the one you keep.").sectionText() }
                else { Text("The others go to Trash. You can restore them there for 30 days: Vaults, then Trash.").sectionText() }
            }
            if model.error != nil { Section { ErrorLine(text: model.error) } }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle(DuplicateText.typeName(group.itemType)).navigationBarTitleDisplayMode(.inline)
        .confirmationDialog("Merge \(group.items.count) items into one?", isPresented: $confirm, titleVisibility: .visible) {
            Button("Merge") {
                Task {
                    await model.merge(app, [(group: group, keep: keepId)])
                    if model.error == nil { dismiss() }
                }
            }.accessibilityIdentifier("dup-merge-confirm")
            Button("Cancel", role: .cancel) {}
        } message: { Text("The others go to Trash, where they stay for 30 days.") }
    }

    private func member(_ it: DuplicateItemFfi) -> some View {
        HStack(spacing: 12) {
            Image(systemName: it.itemId == keepId ? "checkmark.circle.fill" : "circle")
                .foregroundStyle(it.itemId == keepId ? t.accent : t.textTertiary).font(.title3).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: it.title.isEmpty ? String(localized: "Untitled") : it.title).foregroundStyle(t.text)
                if !it.username.isEmpty { Text(verbatim: it.username).font(.subheadline).foregroundStyle(t.textSecondary) }
                if !it.websites.isEmpty { Text(verbatim: it.websites.joined(separator: ", ")).font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(2) }
                Text("Edited \(DuplicateText.edited(it.updated))", comment: "Find duplicates: when an item was last edited")
                    .font(.footnote).foregroundStyle(t.textTertiary)
                if !group.exact {
                    Text(it.sameSecrets ? LocalizedStringKey("Same password and code as the first") : LocalizedStringKey("Different password or code"))
                        .font(.footnote).foregroundStyle(it.sameSecrets ? t.textTertiary : t.redText)
                }
                if it.hasAttachments { Label("Has attachments", systemImage: "paperclip").font(.footnote).foregroundStyle(t.textTertiary) }
            }
            Spacer(minLength: 0)
        }.contentShape(Rectangle())
    }
}
