import SwiftUI

/// PI-03: vault list. Title, vault switcher line, search, a grouped list, a tab bar.
struct VaultListView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var query = ""
    @State private var openItem: VaultItem?
    @State private var adding = false

    private var filtered: [VaultItem] {
        query.isEmpty ? app.items : app.items.filter {
            $0.item.title.localizedCaseInsensitiveContains(query) || $0.subtitle.localizedCaseInsensitiveContains(query)
        }
    }
    private var groups: [(String, [VaultItem])] {
        Dictionary(grouping: filtered) { String($0.item.title.first.map { $0.isLetter ? Character($0.uppercased()) : "#" } ?? "#") }
            .sorted { $0.key < $1.key }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    HStack {
                        Text("Vault").font(.system(size: 34, weight: .bold)).tracking(-0.8)
                        Spacer()
                        Button { adding = true } label: {
                            Image(systemName: "plus").font(.system(size: 18, weight: .semibold)).frame(width: 40, height: 40)
                                .background(t.accent, in: Circle()).foregroundStyle(t.accentTextOn)
                        }.accessibilityIdentifier("add-item").accessibilityLabel("New item")
                    }.padding(.top, 6)
                    Text("\(app.selected?.name ?? "Personal") · \(app.items.count) items")
                        .font(.system(size: 17)).foregroundStyle(t.textSecondary).accessibilityIdentifier("vault-subtitle")
                    HStack(spacing: 8) {
                        Image(systemName: "magnifyingglass").foregroundStyle(t.textTertiary)
                        TextField("Search \(app.items.count) items", text: $query).accessibilityIdentifier("search")
                    }
                    .padding(.horizontal, 12).frame(height: 40)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                    if app.items.isEmpty && !app.busy {
                        Text("No items yet.").foregroundStyle(t.textTertiary).padding(.top, 40).frame(maxWidth: .infinity)
                    }
                    ForEach(groups, id: \.0) { letter, rows in
                        Text(letter).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textTertiary).padding(.top, 8)
                        VStack(spacing: 0) {
                            ForEach(Array(rows.enumerated()), id: \.element.id) { i, row in
                                Button { openItem = row } label: { ItemRow(row: row) }.buttonStyle(.plain)
                                    .accessibilityIdentifier("row-\(row.item.title)")
                                if i < rows.count - 1 { Divider().overlay(t.separator).padding(.leading, 60) }
                            }
                        }
                        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    }
                }
                .padding(.horizontal, 16).padding(.bottom, 100)
            }
            .refreshable { await app.loadItems() }
            .background(t.surface)
            .navigationDestination(item: $openItem) { ItemView(row: $0) }
            .sheet(isPresented: $adding) { NewItemFlow() }
            .safeAreaInset(edge: .bottom) { TabBar() }
        }
    }
}

struct ItemRow: View {
    @Environment(\.theme) private var t
    let row: VaultItem
    var body: some View {
        HStack(spacing: 12) {
            Text(String(row.item.title.prefix(1)).uppercased()).font(.system(size: 15, weight: .semibold))
                .frame(width: 34, height: 34).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            VStack(alignment: .leading, spacing: 2) {
                Text(row.item.title).font(.system(size: 17, weight: .medium)).lineLimit(1)
                Text(row.subtitle).font(.system(size: 15)).foregroundStyle(t.textSecondary).lineLimit(1)
            }
            Spacer()
            Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary)
        }
        .padding(.horizontal, 14).padding(.vertical, 10).contentShape(Rectangle())
    }
}

struct TabBar: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var autofillHowTo = false
    var body: some View {
        HStack {
            tab("key", "Vault", on: true)
            // Activity and Settings come with later tasks; Settings carries Lock and Sign out for now.
            Menu {
                Button("Turn on AutoFill", systemImage: "key.viewfinder") { autofillHowTo = true }
                    .accessibilityIdentifier("autofill-setup")
                Button("Lock", systemImage: "lock") { app.lock() }.accessibilityIdentifier("lock")
                Button("Sign out", systemImage: "rectangle.portrait.and.arrow.right", role: .destructive) {
                    Task { await app.signOut() }
                }.accessibilityIdentifier("sign-out")
            } label: { tab("gearshape", "Settings", on: false) }.accessibilityIdentifier("settings")
        }
        .padding(6).background(.regularMaterial, in: Capsule())
        .overlay(Capsule().stroke(t.cardBorder, lineWidth: 0.5))
        .padding(.horizontal, 16).padding(.bottom, 4)
        .sheet(isPresented: $autofillHowTo) { AutoFillSetupView().presentationDetents([.medium, .large]) }
    }
    private func tab(_ icon: String, _ title: String, on: Bool) -> some View {
        VStack(spacing: 2) {
            Image(systemName: icon).font(.system(size: 20))
            Text(title).font(.system(size: 11, weight: .medium))
        }
        .foregroundStyle(on ? t.text : t.textSecondary)
        .frame(maxWidth: .infinity).padding(.vertical, 8)
        .background(on ? t.selection : .clear, in: Capsule())
    }
}

/// PI-04 / PI-04b: a login, masked and revealed.
struct ItemView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let row: VaultItem
    @Environment(\.dismiss) private var dismiss
    @State private var reveal = false
    @State private var revealed: Set<String> = []
    @State private var editing: Draft?
    @State private var confirmDelete = false
    @State private var now = Date()
    private let tick = Timer.publish(every: 1, on: .main, in: .common).autoconnect()

    /// The current copy (a save reloads the list), falling back to the row we were opened with.
    var item: PassItem { app.items.first { $0.id == row.id }?.item ?? row.item }
    private var shownFields: [ItemField] {
        item.fields.filter { !["username", "password"].contains($0.name) && !$0.value.isEmpty }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                HStack(spacing: 14) {
                    Text(String(item.title.prefix(1)).uppercased()).font(.system(size: 26, weight: .semibold))
                        .frame(width: 52, height: 52).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                    VStack(alignment: .leading, spacing: 6) {
                        Text(item.title).font(.system(size: 30, weight: .bold)).tracking(-0.6).lineLimit(2)
                        pill(item.typeLabel)
                    }
                }
                if let u = item.username { fieldRow("Username", u, id: "field-username") }
                if let p = item.password {
                    fieldRow("Password", reveal ? p : String(repeating: "•", count: min(max(p.count, 8), 16)),
                             mono: true, id: "field-password", copy: p) {
                        Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye") }
                            .accessibilityIdentifier("reveal")
                    }
                }
                if let secret = item.totp, let st = app.totp(secret) {
                    let _ = now
                    fieldRow("One-time code", spaced(st.code), mono: true, id: "field-totp", copy: st.code) {
                        Text("\(st.remaining)").font(.system(size: 12, weight: .semibold)).frame(width: 30, height: 30)
                            .overlay(Circle().trim(from: 0, to: Double(st.remaining) / Double(max(st.period, 1)))
                                .stroke(t.text, lineWidth: 2).rotationEffect(.degrees(-90)))
                    }
                }
                ForEach(shownFields) { f in
                    let hide = (f.kind == "hidden" || f.kind == "pin") && !revealed.contains(f.id)
                    fieldRow(f.name, hide ? String(repeating: "•", count: min(max(f.value.count, 8), 16)) : f.value,
                             mono: f.kind == "hidden" || f.kind == "pin", id: "field-\(f.name)", copy: f.value) {
                        if f.kind == "hidden" || f.kind == "pin" {
                            Button { if revealed.contains(f.id) { revealed.remove(f.id) } else { revealed.insert(f.id) } }
                            label: { Image(systemName: hide ? "eye" : "eye.slash") }
                        }
                    }
                }
                if let w = item.urls.first { fieldRow("Website", w, mono: true, id: "field-url", copy: w) }
                if !item.notes.isEmpty { fieldRow("Notes", item.notes, id: "field-notes", copy: item.notes) }
                VStack(alignment: .leading, spacing: 2) {
                    Text("Created \(date(item.created))")
                    Text("Changed \(date(item.updated))")
                }.font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textTertiary).padding(.top, 6)
                Label("Encrypted on this device. Beebeeb can't read this item.", systemImage: "shield")
                    .font(.system(size: 13)).foregroundStyle(t.accentDeep)
            }.padding(.horizontal, 16).padding(.bottom, 40)
        }
        .background(t.surface).navigationBarTitleDisplayMode(.inline)
        .onReceive(tick) { now = $0 }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button("Edit", systemImage: "pencil") { Task { editing = await app.draft(for: row) } }.accessibilityIdentifier("edit")
                    Button("Delete", systemImage: "trash", role: .destructive) { confirmDelete = true }.accessibilityIdentifier("delete")
                } label: { Image(systemName: "ellipsis.circle") }.accessibilityIdentifier("item-menu")
            }
        }
        .sheet(item: $editing.asIdentified) { box in NavigationStack { ItemEditor(draft: box.draft) } }
        .confirmationDialog("Delete \"\(item.title)\"?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { Task { if await app.delete(row) { dismiss() } } }.accessibilityIdentifier("confirm-delete")
            Button("Cancel", role: .cancel) {}
        } message: { Text("This removes it from every device.") }
    }

    private func spaced(_ c: String) -> String {
        c.count == 6 ? "\(c.prefix(3)) \(c.suffix(3))" : c
    }
    private func date(_ ms: Int64) -> String {
        let f = DateFormatter(); f.dateFormat = "d MMM yyyy, HH:mm"
        return f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
    private func pill(_ s: String) -> some View {
        Text(s).font(.system(size: 12, weight: .medium)).padding(.horizontal, 8).padding(.vertical, 3)
            .background(t.badge, in: Capsule())
    }
    private func fieldRow(_ label: String, _ value: String, mono: Bool = false, id: String, copy: String? = nil,
                          @ViewBuilder extra: () -> some View = { EmptyView() }) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: 12) {
                Text(value).font(mono ? .bbMono : .system(size: 17)).frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier(id)
                extra().foregroundStyle(t.textSecondary)
                if let copy {
                    Button { UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: copy]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true]) }
                    label: { Image(systemName: "doc.on.doc") }.foregroundStyle(t.textSecondary)
                }
            }
            .padding(.horizontal, 14).padding(.vertical, 12)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }
    }
}

struct DraftBox: Identifiable { let draft: Draft; var id: String { draft.itemId } }
extension Binding where Value == Draft? {
    /// A sheet(item:) binding for an optional draft.
    var asIdentified: Binding<DraftBox?> {
        Binding<DraftBox?>(get: { wrappedValue.map { DraftBox(draft: $0) } }, set: { if $0 == nil { wrappedValue = nil } })
    }
}
