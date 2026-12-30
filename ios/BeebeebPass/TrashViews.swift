import BeebeebWide
import SwiftUI

// pass-ios-launch 150: Vaults > Trash. What Delete, "Delete imported items" and "Find duplicates" moved to Trash, per
// vault, with Restore and Delete for good. Offline and synced vaults; restoring and deleting many at once goes through
// core's paced queues (trashRestore / trashDelete). List and red closing action as PI-22, the question as PI-20.

private struct TrashReply: Decodable {
    struct Entry: Decodable { let id: String; let deleted: Bool; let item: PassItem? }
    let items: [Entry]
}

extension Decode {
    /// The items of a vault that are in its Trash, last trashed first. Decode.items leaves exactly these out.
    static func trashed(_ json: String, vault: String) throws -> [VaultItem] {
        try JSONDecoder().decode(TrashReply.self, from: Data(json.utf8)).items.compactMap { e in
            guard !e.deleted, let it = e.item, it.trashed != nil else { return nil }
            return VaultItem(id: e.id, vaultId: vault, item: it)
        }.sorted { ($0.item.trashed ?? 0, $1.item.title) > ($1.item.trashed ?? 0, $0.item.title) }
    }
}

struct TrashVault: Identifiable, Equatable {
    let vault: VaultInfo
    let items: [VaultItem]
    var id: String { vault.id }
}

@MainActor final class TrashModel: ObservableObject {
    enum Action { case restore, delete }

    /// The vaults that have something in Trash; nil until read.
    @Published private(set) var vaults: [TrashVault]?
    @Published private(set) var run: EraseRun?
    @Published private(set) var running: Action?
    /// What the last action did.
    @Published private(set) var note: String?
    @Published private(set) var error: String?

    var all: [VaultItem] { (vaults ?? []).flatMap(\.items) }
    /// Without the Beebeeb Pass entry: another device may have put it in Trash, and it can only be restored.
    var deletable: [VaultItem] { all.filter { $0.item.type != "account" } }

    /// Without a Beebeeb Pass entry in a vault that somebody else owns: only the owner changes it.
    var restorable: [VaultItem] { let own = (vaults ?? []).map(\.vault); return all.filter { !$0.isOthersEntry(own) } }

    /// Reads the Trash of every vault this person can change; a viewer can neither restore nor delete.
    func load(_ app: AppModel) async {
        let s = app.session, local = app.localUnlocked, ids = Set(DuplicatesModel.writable(app.vaults)), list = app.vaults.filter { ids.contains($0.id) }
        let got: (vaults: [TrashVault], error: String?) = await Task.detached(priority: .userInitiated) { () -> (vaults: [TrashVault], error: String?) in
            var out: [TrashVault] = [], err: String?
            for v in list {
                do {
                    let json: String
                    if local { json = try s.pullItems(vaultId: v.id, since: 0) }
                    else {
                        ItemCache.hold(session: s, vaultId: v.id)
                        do { json = try s.itemsNow(vaultId: v.id) }
                        catch where ItemCache.keepsCopy(error) { json = try s.pullItems(vaultId: v.id, since: 0) }
                    }
                    let items = try Decode.trashed(json, vault: v.id)
                    if !items.isEmpty { out.append(TrashVault(vault: v, items: items)) }
                } catch { err = AppModel.message(error) }
            }
            return (out, err)
        }.value
        guard app.session === s else { return }
        vaults = got.vaults
        if let e = got.error { error = app.editorSignedOutCopy ?? e }
        else if running == nil { error = nil }   // read again without a fault; what an action just said stays
    }

    func restore(_ app: AppModel, _ rows: [VaultItem]) async { await act(app, .restore, rows) }
    func deleteForGood(_ app: AppModel, _ rows: [VaultItem]) async { await act(app, .delete, rows) }

    private func act(_ app: AppModel, _ action: Action, _ rows: [VaultItem]) async {
        guard running == nil, !rows.isEmpty else { return }
        running = action; note = nil; error = nil
        TrashSweep.shared.pause()
        defer { TrashSweep.shared.resume() }
        run = EraseRun(total: UInt64(rows.count))
        let bg = BackgroundWork.begin("pass-trash")
        defer { BackgroundWork.end(bg) }
        let s = app.session, total = UInt64(rows.count)
        // Written down first: what does not get out of Trash now, by a fault, a lock or a closed app, is not emptied later.
        let kept: TrashWatchFile = app.localUnlocked ? .offline : .account
        if action == .restore { kept.askRestore(Set(rows.map(\.id))) }
        var done: UInt64 = 0, left: UInt64 = 0, gone = 0, base: UInt64 = 0
        for (vault, items) in Dictionary(grouping: rows, by: \.vaultId) {
            let ids = items.map(\.id), from = base
            let sink = EraseProgressSink { r in
                Task { @MainActor in if self.running != nil { self.run = EraseRun(done: from + r.done, total: total, waiting: r.waiting) } }
            }
            do {
                let o: (done: UInt64, left: Int, gone: Int, ended: Set<String>) = try await Task.detached(priority: .userInitiated) { () throws -> (done: UInt64, left: Int, gone: Int, ended: Set<String>) in
                    switch action {
                    case .restore:
                        let r = try s.trashRestore(vaultId: vault, itemIds: ids, progress: sink)
                        let left = r.failed.count + r.pending.count
                        if left == 0, Int(r.restored) == ids.count { return (r.restored, 0, 0, Set(ids)) }
                        // Some failed, or were not in Trash any more: restored on another device, or deleted for good. Only the last is a loss.
                        let now = (try? s.pullItems(vaultId: vault, since: 0)).flatMap { try? JSONDecoder().decode(TrashReply.self, from: Data($0.utf8)) }
                        let back = Set((now?.items ?? []).filter { e in !e.deleted && e.item.map { $0.trashed == nil } == true }.map(\.id))
                        let ended = back.intersection(ids)
                        guard Int(r.restored) + left < ids.count else { return (r.restored, left, 0, ended) }
                        return (r.restored, left, now.map { Set(ids).subtracting($0.items.filter { !$0.deleted }.map(\.id)).count } ?? 0, ended)
                    case .delete:
                        let r = try s.trashDelete(vaultId: vault, itemIds: ids, progress: sink)
                        let left = r.failed.count + r.pending.count
                        return (r.deleted, left, 0, left == 0 ? Set(ids) : [])
                    }
                }.value
                done += o.done; left += UInt64(o.left); gone += o.gone
                kept.restoreEnded(o.ended)
            } catch { self.error = app.editorSignedOutCopy ?? AppModel.message(error) }
            base += UInt64(ids.count)
        }
        // The Undo toast of an item handled here would only fail now.
        if let p = UndoToast.shared.pending, rows.contains(where: { $0.id == p.itemId }) { UndoToast.shared.clear() }
        if done > 0 {
            switch (action, done == 1) {
            case (.restore, true): note = String(localized: "1 item restored.", comment: "Trash: after Restore")
            case (.restore, false): note = String(localized: "\(done) items restored.", comment: "Trash: after Restore")
            case (.delete, true): note = String(localized: "1 item deleted for good.", comment: "Trash: after Delete for good")
            case (.delete, false): note = String(localized: "\(done) items deleted for good.", comment: "Trash: after Delete for good")
            }
        }
        if left > 0 {
            error = left == 1 ? String(localized: "1 item could not be changed. It is still in Trash; try again.", comment: "Trash: an item failed")
                              : String(localized: "\(left) items could not be changed. They are still in Trash; try again.", comment: "Trash: some items failed")
        }
        if gone > 0 {
            let lost = gone == 1 ? String(localized: "1 item was already deleted for good, so it could not be restored.", comment: "Trash: after Restore, an item was gone")
                                 : String(localized: "\(gone) items were already deleted for good, so they could not be restored.", comment: "Trash: after Restore, some items were gone")
            error = [error, lost].compactMap { $0 }.joined(separator: " ")
        }
        await app.loadItems()
        await load(app)
        run = nil; running = nil
    }
}

struct TrashView: View {
    /// What the delete sheet asks about: one item, or everything in Trash.
    private struct Question: Identifiable { let id = UUID(); let rows: [VaultItem]; let everything: Bool }

    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var m = TrashModel()
    @ObservedObject private var sweep = TrashSweep.shared
    /// Nothing is deleted by itself while this screen is open: every row on it can still be restored.
    @State private var hold: TrashSweep.Hold?
    @State private var question: Question?
    @State private var confirmed: Question?
    @State private var gate: IdentityRequest?

    private var busy: Bool { m.running != nil }

    var body: some View {
        List {
            if let r = m.run { progress(r) }
            if let n = m.note, m.run == nil {
                Section {
                    Label { Text(verbatim: n) } icon: { Image(systemName: "checkmark.circle").foregroundStyle(t.green) }
                        .accessibilityIdentifier("trash-note")
                }
            }
            if m.error != nil { Section { ErrorLine(text: m.error) } }
            if let vaults = m.vaults {
                if vaults.isEmpty {
                    if m.error == nil {
                        Section {
                            ContentUnavailableView("Trash is empty", systemImage: "trash",
                                                   description: Text("Items you delete come here first. You can restore them for 30 days."))
                                .listRowBackground(Color.clear).accessibilityIdentifier("trash-empty")
                        }
                    }
                } else { filled(vaults) }
            } else {
                Section { SkeletonRows(count: 3) }
            }
        }
        .bbList(t)
        .navigationTitle("Trash").navigationBarTitleDisplayMode(.inline)
        .onAppear { if hold == nil { hold = TrashSweep.Hold() } }
        .onDisappear { hold = nil }
        .task { await m.load(app) }
        .refreshable { await m.load(app) }
        .onChange(of: sweep.swept) { if !busy { Task { await m.load(app) } } }
        .bbSheet(item: $question, onDismiss: { if let q = confirmed { confirmed = nil; delete(q) } }) { q in
            DeleteSheet(title: title(q), message: message(q),
                        action: String(localized: "Delete for good"), id: "trash-delete-confirm") {
                confirmed = q; question = nil
            } cancel: { question = nil }
            .bbSheetSize()
        }
        .identityGate($gate)
    }

    @ViewBuilder private func filled(_ vaults: [TrashVault]) -> some View {
        if app.mayWrite, !m.restorable.isEmpty {
            Section {
                Button { Task { await m.restore(app, m.restorable) } } label: {
                    Text("Restore all (\(m.restorable.count))", comment: "Trash: restores every item").frame(maxWidth: .infinity, alignment: .leading)
                }.disabled(busy).accessibilityIdentifier("trash-restore-all")
            }
        }
        ForEach(vaults) { v in
            Section {
                ForEach(v.items) { row($0, others: $0.isOthersEntry([v.vault])) }
            } header: { Text(verbatim: v.vault.name).sectionText() }
        }
        if !app.mayWrite { Section { Text("Restoring an item needs a Beebeeb plan.").font(.footnote).foregroundStyle(t.textSecondary).listRowBackground(Color.clear).accessibilityIdentifier("trash-plan-note") } }
        else if m.deletable.isEmpty { Section { Text("Restore puts an item back in its vault, as it was.").font(.footnote).foregroundStyle(t.textSecondary).listRowBackground(Color.clear) } }
        else { Section {
            Button(role: .destructive) { question = Question(rows: m.deletable, everything: true) } label: {
                Text("Delete all for good").font(.body.weight(.semibold)).foregroundStyle(t.redText)
                    .frame(maxWidth: .infinity, minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain).disabled(busy).listRowBackground(Color.clear).accessibilityIdentifier("trash-delete-all")
        } header: {
            // At least: the days are counted on this iPhone itself, so it can take longer.
            Text("Restore puts an item back in its vault, as it was. After at least 30 days in Trash an item is deleted for good.")
                .font(.footnote).textCase(nil).sectionText().accessibilityIdentifier("trash-footer")
        } }
    }

    /// `others`: the entry of the person who owns this vault, which cannot be restored here.
    private func row(_ r: VaultItem, others: Bool) -> some View {
        let entry = r.item.type == "account"
        return AdaptiveStack(spacing: Space.md) {
            if r.item.type == "card" { IconTile(systemName: "creditcard", tint: t.textSecondary) } else { IconTile(text: String(r.item.title.prefix(1)).uppercased()) }
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: r.item.title.isEmpty ? String(localized: "Untitled") : r.item.title).font(.body.weight(.medium)).fitLines()
                Text("Deleted \(day(r))", comment: "Trash: when an item was moved to Trash; a date").font(.subheadline).foregroundStyle(t.textSecondary).fitLines()
                if others { Text(verbatim: AppModel.entryNotYoursCopy).font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true) }
                else if entry { Text("This entry holds your 12 words, so it can't be deleted.").font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true) }
            }
            Spacer(minLength: 0)
            if app.mayWrite, !others {
                Button { Task { await m.restore(app, [r]) } } label: {
                    Text("Restore", comment: "Trash: takes one item out of Trash").font(.caption.weight(.semibold)).foregroundStyle(t.text)
                        .padding(.horizontal, 10).padding(.vertical, 6).background(t.badge, in: Capsule())
                        .frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.borderless).padding(.vertical, -8).disabled(busy)
                .accessibilityLabel(Text("Restore \(r.item.title)", comment: "VoiceOver: takes an item out of Trash; its title"))
                .accessibilityIdentifier("trash-restore-\(r.item.title)")
            }
        }
        .accessibilityElement(children: .contain).accessibilityIdentifier("trash-row-\(r.item.title)")
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            // Not role: .destructive: that removes the row before the question is answered (as in the Vaults list).
            if app.mayWrite, !busy, !entry { Button("Delete", systemImage: "trash") { ask(r) }.tint(.red) }
        }
        .contextMenu {
            if app.mayWrite {
                if !others { Button("Restore", systemImage: "arrow.uturn.backward") { Task { await m.restore(app, [r]) } }.disabled(busy) }
                if !entry { Button("Delete for good", systemImage: "trash", role: .destructive) { ask(r) }.disabled(busy) }
            }
        }
        .accessibilityActions { if app.mayWrite, !entry { Button("Delete for good") { if !busy { ask(r) } } } }
    }

    private func progress(_ r: EraseRun) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 8) {
                ProgressView(value: Double(min(r.done, r.total)), total: Double(max(r.total, 1)))
                Text(m.running == .delete ? "Deleting \(r.done) of \(r.total)" : "Restoring \(r.done) of \(r.total)").font(.subheadline)
                if r.waiting > 0 {
                    Text("The server asked to wait \(r.waiting) seconds. Pass continues on its own.").font(.footnote).foregroundStyle(t.textSecondary)
                }
            }.accessibilityElement(children: .combine).accessibilityIdentifier("trash-progress")
        }
    }

    private func ask(_ r: VaultItem) { question = Question(rows: [r], everything: false) }

    private func title(_ q: Question) -> String {
        q.everything && q.rows.count > 1 ? String(localized: "Delete \(q.rows.count) items for good?", comment: "Trash: the question before deleting everything")
                     : String(localized: "Delete \(q.rows.first?.item.title ?? "") for good?", comment: "Trash: the question before deleting one item; its title")
    }

    private func message(_ q: Question) -> String {
        guard q.rows.count > 1 else { return "\(VaultDeletion.reach(local: app.localUnlocked)) " + String(localized: "This cannot be undone.") }
        return app.localUnlocked
            ? String(localized: "They are deleted on this \(BBDevice.word). This cannot be undone.")
            : String(localized: "They are deleted on this \(BBDevice.word) and on Beebeeb, so on every device signed in to your account. This cannot be undone.")
    }

    /// Emptying the whole Trash asks who is there first, as Erase all items does.
    private func delete(_ q: Question) {
        guard q.everything else { Task { await m.deleteForGood(app, q.rows) }; return }
        gate = .destructive("reauth-trash", title: String(localized: "Delete all for good"),
                            reason: String(localized: "Delete everything in Trash")) { _ in await m.deleteForGood(app, q.rows) }
    }

    private func day(_ r: VaultItem) -> String {
        Date(timeIntervalSince1970: Double(r.item.trashed ?? 0) / 1000).formatted(date: .abbreviated, time: .omitted)
    }
}

/// "Open Trash", under what moved items there.
struct OpenTrashLink: View {
    var body: some View {
        BBLink { TrashView() } label: { Label("Open Trash", systemImage: "trash") }.accessibilityIdentifier("open-trash")
    }
}
