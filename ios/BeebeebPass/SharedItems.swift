import Combine
import Foundation
import SwiftUI

/// The items other people shared with this account one by one, opened, for Search. In memory only: `clear()` drops them at a lock and a sign-out.
@MainActor
final class SharedItems: ObservableObject {
    static let shared = SharedItems()

    struct Entry: Identifiable, Hashable {
        let share: SharedItemRow
        let item: PassItem
        var id: String { share.shareId }
        var row: VaultItem { VaultItem(id: share.itemId, vaultId: share.vaultId, item: item) }
    }

    @Published private(set) var entries: [Entry] = []
    /// Bumped by `clear()`: a refresh that began before it publishes nothing.
    private var generation = 0
    /// The generation of the read that runs. One that a lock cut off can still wait for the server: the next unlock starts its own.
    private var running: Int?
    private var readAt: Date?
    /// The ids of the shares that are there now, sent when they are known: the page of one that is not among them closes.
    let listed = PassthroughSubject<Set<String>, Never>()

    /// It publishes only when something was held: a write of an empty value still fires objectWillChange, and Home observes this object.
    func clear() {
        generation += 1
        readAt = nil
        if !entries.isEmpty { entries = [] }
    }

    /// `ids`: the shares that are there now. One that was left, taken back or hidden goes at once, not at the next read.
    func keepOnly(_ ids: Set<String>) {
        if entries.contains(where: { !ids.contains($0.id) }) {
            generation += 1
            readAt = nil
            entries = entries.filter { ids.contains($0.id) }
        }
        listed.send(ids)
    }

    func put(_ e: [Entry]) {
        let sorted = e.sorted { $0.item.title.localizedCaseInsensitiveCompare($1.item.title) == .orderedAscending }
        if sorted != entries { entries = sorted }
    }

    /// Reads and opens the shared items off the main actor, at most once a minute. The offline vault has none.
    /// When the list can't be read, what was held stays: Search goes on with it, and "Shared with me" is where an error is said.
    func refresh(app: AppModel) async {
        guard app.stage == .unlocked, !app.localUnlocked, running != generation else { return }
        if let readAt, Date().timeIntervalSince(readAt) <= 60 { return }
        let s = app.session, gen = generation
        running = gen
        defer { if running == gen { running = nil } }
        let read: [Entry]? = await Task.detached(priority: .utility) { () -> [Entry]? in
            guard let list = try? Decode.shared(try s.sharedItems()) else { return nil }
            return list.compactMap { r in
                // An item that can't be opened (yet) has no title to search; "Shared with me" lists it.
                guard let j = try? s.openSharedItem(shareId: r.shareId), let o = try? Decode.sharedOpened(j), o.item.trashed == nil else { return nil }
                return Entry(share: r, item: o.item)
            }
        }.value
        guard let read, gen == generation, app.session === s else { return }
        put(read)
        readAt = Date()
    }

    /// The rule of `VaultIndex.hits`. A shared item is in none of this person's vaults, so with one vault picked there are none.
    func hits(_ query: String, types: Set<String>, hasCode: Bool, scope: VaultScope) -> [Entry] {
        guard scope == .all, !entries.isEmpty else { return [] }
        let words = VaultIndex.fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        let own = Set(VaultIndex.shared.all.map(\.id))   // the whole vault is shared too: the item is in the list already
        return entries.filter { e in
            if own.contains(e.share.itemId) { return false }
            if !types.isEmpty, !types.contains(e.item.type), !(types.contains("passkey") && e.item.hasPasskey) { return false }
            if hasCode, (e.item.totp ?? "").isEmpty { return false }
            let text = VaultIndex.searchText(e.item)
            return words.allSatisfy { text.contains($0) }
        }
    }
}

/// A found item that somebody shared, in Search and in Home's search: it opens and copies. It is not this person's, so no star, move or delete.
struct SharedHitRow: View {
    @EnvironmentObject var shares: ShareModel
    let entry: SharedItems.Entry

    var body: some View {
        let row = entry.row
        NavigationLink {
            ItemView(row: row, sharedBy: entry.share).environmentObject(shares)
        } label: {
            HStack(spacing: 12) {
                ItemMonogram(row: row)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: entry.item.title).font(.body)
                    Text(verbatim: "\(row.subtitle) · \(senderLabel(entry.share.fromEmail))").font(.subheadline).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .accessibilityIdentifier("search-shared-\(entry.item.title)")
        .contextMenu {
            if let u = entry.item.username, !u.isEmpty { Button("Copy username", systemImage: "person") { HomeView.copyText(u) } }
            if let p = entry.item.password, !p.isEmpty { Button("Copy password", systemImage: "key") { HomeView.copyText(p) } }
        }
    }
}
