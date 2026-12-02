import SwiftUI
import os

/// Search (P1W-04b, pass-ios-design-1pw 07): the full-screen search of every vault, opened by the round search button with
/// the keyboard up. The matching is `VaultIndex.search` over the texts prepared once per refresh, so a key costs one pass
/// over folded strings, not over every field.
struct SearchView: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @StateObject private var shares = ShareModel()
    @FocusState private var focused: Bool
    @State private var query = ""
    @State private var types: Set<String> = []
    @State private var hasCode = false
    @State private var results: [VaultItem] = []
    @State private var opened: VaultItem?
    #if DEBUG
    @State private var lastMs = ""   // the proof reads the time of the last key from the accessibility tree
    #endif
    @ScaledMetric(relativeTo: .body) private var control: CGFloat = 44

    private static let log = Logger(subsystem: "io.beebeeb.pass.timing", category: "search")

    private var scopeVault: VaultInfo? {
        if case .vault(let id) = index.scope { return index.vaults.first { $0.id == id } }
        return nil
    }
    private var prompt: String {
        scopeVault.map { String(localized: "Search \($0.name)") } ?? String(localized: "Search all vaults")
    }
    private var typed: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty || !types.isEmpty || hasCode }

    var body: some View {
        VStack(spacing: Space.md) {
            topRow
            chips
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) { content }
                    .padding(.horizontal, Space.lg).padding(.bottom, Space.xl)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(t.bg)
        .toolbar(.hidden, for: .navigationBar)
        .navigationDestination(item: $opened) { row in ItemView(row: row).environmentObject(shares) }
        .task { try? await Task.sleep(for: .milliseconds(250)); focused = true }
        .onAppear { recompute(timed: false) }
        .onChange(of: query) { _, _ in recompute(timed: true) }
        .onChange(of: types) { _, _ in recompute(timed: false) }
        .onChange(of: hasCode) { _, _ in recompute(timed: false) }
        .onChange(of: index.scope) { _, _ in recompute(timed: false) }
        .onChange(of: index.all.count) { _, _ in recompute(timed: false) }
        #if DEBUG
        .overlay(alignment: .bottomTrailing) {
            Text(verbatim: lastMs).font(.caption2).opacity(0.02).frame(width: 40, height: 10).accessibilityIdentifier("search-ms")
        }
        #endif
    }

    private func recompute(timed: Bool) {
        let start = DispatchTime.now().uptimeNanoseconds
        results = typed ? index.search(query, types: types, hasCode: hasCode) : []
        if timed {
            let ms = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
            #if DEBUG
            lastMs = String(format: "%.2f", ms)
            #endif
            Self.log.notice("t07 key len=\(query.count, privacy: .public) results=\(results.count, privacy: .public) ms=\(ms, format: .fixed(precision: 2), privacy: .public)")
        }
    }

    // MARK: top row and chips

    private var topRow: some View {
        HStack(spacing: Space.md) {
            AccountMenuButton()
            HStack(spacing: Space.sm) {
                Image(systemName: "magnifyingglass").font(.body).foregroundStyle(t.textSecondary).accessibilityHidden(true)
                TextField("", text: $query, prompt: Text(verbatim: prompt).foregroundStyle(t.textSecondary))
                    .font(.body).foregroundStyle(t.text).tint(t.accent)
                    .focused($focused).submitLabel(.search)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .accessibilityIdentifier("search-field")
            }
            .padding(.horizontal, Space.md).frame(minHeight: control)
            .background(t.card, in: Capsule()).overlay(Capsule().strokeBorder(t.cardBorder, lineWidth: 1))
            Button { dismiss() } label: {
                Text("Cancel").font(.body).foregroundStyle(t.accent).frame(minHeight: control)
            }
            .accessibilityIdentifier("search-cancel")
        }
        .padding(.horizontal, Space.lg).padding(.top, Space.sm)
    }

    private var chips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.sm) {
                Menu {
                    Button { index.scope = .all } label: { tick(Text("All vaults"), index.scope == .all) }
                    ForEach(app.vaults) { v in
                        Button { index.scope = .vault(v.id) } label: { tick(Text(verbatim: v.name), index.scope == .vault(v.id)) }
                    }
                } label: {
                    chipLabel(Text(verbatim: scopeVault?.name ?? String(localized: "All vaults")), on: true)
                }
                .accessibilityIdentifier("search-chip-vault")
                toggle("Logins", id: "search-chip-login", on: types.contains("login")) { flip("login") }
                toggle("Notes", id: "search-chip-note", on: types.contains("note")) { flip("note") }
                toggle("Cards", id: "search-chip-card", on: types.contains("card")) { flip("card") }
                toggle("Has 2FA", id: "search-chip-2fa", on: hasCode) { hasCode.toggle() }
            }
            .padding(.horizontal, Space.lg)
        }
    }

    @ViewBuilder private func tick(_ title: Text, _ ticked: Bool) -> some View {
        if ticked { Label { title } icon: { Image(systemName: "checkmark") } } else { title }
    }

    private func flip(_ type: String) {
        if types.contains(type) { types.remove(type) } else { types.insert(type) }
    }

    private func toggle(_ title: LocalizedStringKey, id: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) { chipLabel(Text(title), on: on, accent: true) }
            .buttonStyle(.plain).accessibilityIdentifier(id)
            .accessibilityAddTraits(on ? .isSelected : [])
    }

    /// The vault chip is the frame's filled one; a toggled type chip takes the accent.
    private func chipLabel(_ title: Text, on: Bool, accent: Bool = false) -> some View {
        let fill = accent ? t.accent : t.text, ink = accent ? t.accentTextOn : t.bg
        return title.font(.subheadline.weight(.medium)).foregroundStyle(on ? ink : t.text).lineLimit(1)
            .padding(.horizontal, Space.md + 4).frame(minHeight: control * 0.82)
            .background(Capsule().fill(on ? fill : Color.clear))
            .overlay(Capsule().strokeBorder(on ? Color.clear : t.cardBorder, lineWidth: 1))
            .contentShape(Capsule())
    }

    // MARK: content

    @ViewBuilder private var content: some View {
        if !typed {
            let recent = index.recentlyAdded(limit: 5)
            if !recent.isEmpty {
                PassCard("Recently added", systemImage: "clock", iconTint: Color.blue) { rows(recent) }
            }
        } else if results.isEmpty {
            none
        } else {
            Text("\(results.count) RESULTS").font(.footnote.monospaced()).foregroundStyle(t.textSecondary)
                .padding(.horizontal, Space.sm).accessibilityIdentifier("search-count")
            PassCard { rows(results) }
            Text("Search runs on this iPhone, over titles, usernames, websites and tags.")
                .font(.footnote.monospaced()).foregroundStyle(t.textSecondary).padding(.horizontal, Space.sm)
        }
    }

    private func rows(_ list: [VaultItem]) -> some View {
        LazyVStack(spacing: 0) {
            ForEach(Array(list.enumerated()), id: \.element.id) { i, row in
                if i > 0 { Rectangle().fill(t.cardBorder).frame(height: 1).accessibilityHidden(true) }
                resultRow(row)
            }
        }
    }

    private func resultRow(_ row: VaultItem) -> some View {
        let lead = ItemMonogram.host(row.item) ?? row.item.username ?? row.item.field("email") ?? row.item.typeLabel
        let sub = [lead, index.vault(of: row)?.name].compactMap { $0 }.joined(separator: " · ")
        return Button {
            Task { await app.focus(vaultOf: row); opened = row }
        } label: {
            HStack(spacing: Space.md) {
                ItemMonogram(row: row)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: row.item.title).font(.body.weight(.medium)).foregroundStyle(t.text)
                    Text(verbatim: sub).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 16).padding(.vertical, 14).frame(minHeight: 68)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("search-row-\(row.item.title)")
    }

    /// PI-03d: nothing matches.
    private var none: some View {
        VStack(spacing: Space.md) {
            Image(systemName: "magnifyingglass").font(.title2).foregroundStyle(t.text)
                .frame(width: 52, height: 52).background(t.tile, in: RoundedRectangle(cornerRadius: 14, style: .continuous)).accessibilityHidden(true)
            Text("No match for \u{201C}\(query)\u{201D}").font(.title3.weight(.semibold)).foregroundStyle(t.text).multilineTextAlignment(.center)
            Text("Search looks at titles, usernames, websites and field names. It runs on this iPhone, so nothing you type is sent.")
                .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity).padding(.top, Space.xxl * 2).padding(.horizontal, Space.lg)
        .accessibilityElement(children: .contain).accessibilityIdentifier("search-none")
    }
}
