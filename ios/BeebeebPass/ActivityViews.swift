import SwiftUI

/// Builds the Activity feed: every revision of every item, newest first. Needs only the uniffi history export.
@MainActor
final class ActivityModel: ObservableObject {
    @Published var entries: [ActivityEntry] = []
    @Published var loading = false

    func load(app: AppModel) async {
        guard let v = app.selected else { entries = []; return }
        let s = app.session, items = app.items
        loading = true; defer { loading = false }
        let out: [ActivityEntry] = await Task.detached(priority: .userInitiated) {
            var all: [ActivityEntry] = []
            for row in items {
                let revs = ((try? s.itemHistory(vaultId: v.id, itemId: row.id)).flatMap { try? Decode.revisions($0) }) ?? []
                // History holds the past revisions only; the current copy is the newest line.
                let head: [(Int64, PassItem)] = revs.first?.item == row.item ? [] : [(row.item.updated, row.item)]
                let chain: [(Int64, PassItem)] = head + revs.map { ($0.createdAt, $0.item) }
                for (i, c) in chain.enumerated() {
                    let prev = i + 1 < chain.count ? chain[i + 1].1 : nil
                    all.append(ActivityEntry(id: "\(row.id)-\(i)", itemId: row.id, title: c.1.title,
                                             kind: prev == nil ? "created" : "edited",
                                             detail: Self.describe(c.1, prev), at: prev == nil ? c.1.created : c.0))
                }
            }
            // The current copy can repeat the newest history row; keep one line per item and time.
            var seen = Set<String>()
            return all.sorted { $0.at > $1.at }.filter { seen.insert("\($0.itemId)-\($0.at / 2000)").inserted }
        }.value
        entries = out
    }

    nonisolated static func describe(_ new: PassItem, _ old: PassItem?) -> String {
        guard let old else { return "Added \(new.typeLabel.lowercased())" }
        var changed: [String] = []
        if new.title != old.title { changed.append("title") }
        let names = Set(new.fields.map(\.name)).union(old.fields.map(\.name))
        for n in names.sorted() where new.field(n) != old.field(n) { changed.append(n) }
        if new.urls != old.urls { changed.append("website") }
        if new.notes != old.notes { changed.append("notes") }
        if new.totp != old.totp { changed.append("one-time code") }
        return changed.isEmpty ? "Edited" : "Changed " + changed.joined(separator: ", ")
    }
}

/// PI-14: Activity list; PI-14b when empty. Grouped by day.
struct ActivityView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var model = ActivityModel()
    @State private var chip = "All"
    private static let chips = ["All", "Created", "Edited"]

    private var shown: [ActivityEntry] {
        model.entries.filter { chip == "All" || $0.kind == chip.lowercased() }
    }
    private var days: [(String, [ActivityEntry])] {
        let cal = Calendar.current
        let f = DateFormatter(); f.dateFormat = "EEE, d MMM"
        var order: [Date] = []
        var buckets: [Date: [ActivityEntry]] = [:]
        for e in shown {
            let d = cal.startOfDay(for: Date(timeIntervalSince1970: Double(e.at) / 1000))
            if buckets[d] == nil { order.append(d) }
            buckets[d, default: []].append(e)
        }
        return order.map { d in
            let label = cal.isDateInToday(d) ? "Today, \(d.formatted(.dateTime.day().month(.abbreviated)))"
                : cal.isDateInYesterday(d) ? "Yesterday, \(d.formatted(.dateTime.day().month(.abbreviated)))" : f.string(from: d)
            return (label.uppercased(), buckets[d] ?? [])
        }
    }

    var body: some View {
        if app.localUnlocked { localBody } else { accountBody }
    }

    /// PI-O07: a local vault has no feed; the title, the Offline pill and the needs-sync card.
    private var localBody: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Activity").font(.system(size: 34, weight: .bold)).tracking(-0.8).padding(.top, 6)
                .accessibilityIdentifier("activity-local-title")
            HStack(spacing: 8) {
                OfflinePill()
                Text("On this iPhone only").font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    .accessibilityIdentifier("local-only-label")
            }
            NeedsSyncCard(area: "Activity", title: "Activity needs sync", icon: "waveform.path.ecg",
                          message: "Activity across your devices and agent approvals need a Beebeeb account. Your vault stays encrypted; we still can't read it.")
        }
        .padding(.horizontal, 16).background(t.surface).toolbar(.hidden, for: .navigationBar)
    }

    private var accountBody: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Activity").font(.system(size: 34, weight: .bold)).tracking(-0.8).padding(.top, 6)
                Text("Every change made to items in this vault.").font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    .accessibilityIdentifier("activity-subtitle")
                HStack(spacing: 8) {
                    ForEach(Self.chips, id: \.self) { c in
                        Button { chip = c } label: {
                            Text(c).font(.system(size: 13, weight: .semibold)).padding(.horizontal, 12).frame(height: 28)
                                .background(chip == c ? t.text : t.tile, in: Capsule())
                                .foregroundStyle(chip == c ? t.surface : t.text)
                        }.buttonStyle(.plain).accessibilityIdentifier("activity-chip-\(c)")
                    }
                }
                if shown.isEmpty {
                    VStack(spacing: 8) {
                        Image(systemName: "waveform.path.ecg").font(.system(size: 28)).foregroundStyle(t.textTertiary)
                        Text(model.loading ? "Loading." : "Nothing here yet").font(.system(size: 17, weight: .medium))
                        Text("Changes to your items show up here.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                    }.frame(maxWidth: .infinity).padding(.top, 60).accessibilityIdentifier("activity-empty")
                }
                ForEach(days, id: \.0) { label, rows in
                    Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textTertiary).padding(.top, 8)
                    VStack(spacing: 0) {
                        ForEach(Array(rows.enumerated()), id: \.element.id) { i, e in
                            row(e).accessibilityIdentifier("activity-row-\(e.title)")
                            if i < rows.count - 1 { Divider().overlay(t.separator).padding(.leading, 60) }
                        }
                    }
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                }
            }.padding(.horizontal, 16).padding(.bottom, 100)
        }
        .background(t.surface)
        .task { await model.load(app: app) }
        .refreshable { await model.load(app: app) }
    }

    private func row(_ e: ActivityEntry) -> some View {
        let created = e.kind == "created"
        return HStack(spacing: 12) {
            Image(systemName: created ? "plus" : "pencil").font(.system(size: 14, weight: .semibold))
                .foregroundStyle(created ? t.green : t.textSecondary).frame(width: 34, height: 34)
                .background(created ? t.green.opacity(0.15) : t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            VStack(alignment: .leading, spacing: 2) {
                Text(e.title).font(.system(size: 17, weight: .medium)).lineLimit(1)
                Text("\(e.detail) · \(time(e.at))").font(.system(size: 15)).foregroundStyle(t.textSecondary).lineLimit(1)
            }
            Spacer()
            Text(created ? "Added" : "Edited").font(.system(size: 12, weight: .semibold)).padding(.horizontal, 10).padding(.vertical, 4)
                .background(created ? t.green.opacity(0.15) : t.badge, in: Capsule())
                .foregroundStyle(created ? t.green : t.textSecondary)
        }.padding(.horizontal, 14).padding(.vertical, 10)
    }
    private func time(_ ms: Int64) -> String {
        let f = DateFormatter(); f.dateFormat = "HH:mm:ss"
        return f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
}
