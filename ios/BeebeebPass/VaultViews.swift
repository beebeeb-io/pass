import SwiftUI

/// PI-03: vault list on system chrome (large title, toolbar, searchable, inset-grouped list). The tab bar is MainTabs.
struct VaultListView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var query = ""
    @State private var sharingRow: VaultItem?
    @State private var deleting: VaultItem?
    @State private var adding = false
    @StateObject private var shares = ShareModel()
    @State private var sharedOpen = false
    @Environment(\.scenePhase) private var phase
    @State private var sharingVault = false
    @State private var chip = "All"
    private static let chips = ["All", "Logins", "Notes", "Servers", "Cards"]
    private func matches(_ i: VaultItem) -> Bool {
        switch chip {
        case "Logins": return i.item.type == "login"
        case "Notes": return i.item.type == "note"
        case "Servers": return i.item.type == "server" || i.item.type == "ssh" || i.item.type == "api_credential"
        case "Cards": return i.item.type == "card"
        default: return true
        }
    }
    /// Count of passwords used by more than one login (display only).
    private var reusedCount: Int {
        let pw = app.items.compactMap { $0.item.password }.filter { !$0.isEmpty }
        return Dictionary(grouping: pw, by: { $0 }).values.filter { $0.count > 1 }.reduce(0) { $0 + $1.count }
    }

    /// DEBUG stage for PI-22r: SIMCTL_CHILD_BB_DEBUG_LEFT_VAULT=1 shows the left-vault state without a real leave.
    private var debugLeft: Bool {
        #if DEBUG
        return ProcessInfo.processInfo.environment["BB_DEBUG_LEFT_VAULT"] == "1"
        #else
        return false
        #endif
    }

    /// PI-21m: the header share button shows for a vault the user owns (not one shared with me), also when it is empty.
    /// DEBUG: SIMCTL_CHILD_BB_DEBUG_SHARED_HEADER=1 treats the selected vault as shared with me.
    private var canShareVault: Bool {
        guard let v = app.selected, shares.sharedLoaded else { return false }
        #if DEBUG
        if ProcessInfo.processInfo.environment["BB_DEBUG_SHARED_HEADER"] == "1" { return false }
        #endif
        return !shares.sharedVaults.contains { $0.vaultId == v.id }
    }

    private var filtered: [VaultItem] {
        app.items.filter(matches).filter {
            query.isEmpty || $0.item.title.localizedCaseInsensitiveContains(query) || $0.subtitle.localizedCaseInsensitiveContains(query)
        }
    }
    private var groups: [(String, [VaultItem])] {
        Dictionary(grouping: filtered) { String($0.item.title.first.map { $0.isLetter ? Character($0.uppercased()) : "#" } ?? "#") }
            .sorted { $0.key < $1.key }
    }

    private var showLeft: Bool {
        (SharedGate.isLeftVault(app.error) && app.selected.map { app.sharedVaultIds.contains($0.id) } == true)
            || shares.leftVault != nil || (app.leftMarker != nil && app.selected == nil) || debugLeft
    }
    private var plainTop: Bool { chip == "All" && query.isEmpty }

    var body: some View {
        List {
            Section {
                if app.localUnlocked {
                    HStack(spacing: Space.sm) {
                        Text("On this iPhone only").font(.subheadline).foregroundStyle(t.textSecondary)
                            .accessibilityIdentifier("local-only-label")
                        OfflinePill()
                    }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                Menu {
                    ForEach(app.vaults) { v in
                        Button(v.name) { app.selected = v; Task { await app.loadItems() } }
                    }
                } label: {
                    Label("\(app.selected?.name ?? "Personal") · \(app.items.count) items", systemImage: "chevron.down")
                        .labelStyle(TrailingIconLabel()).font(.body).foregroundStyle(t.textSecondary)
                }
                .accessibilityIdentifier("vault-subtitle")
                .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Space.sm) {
                        ForEach(Self.chips, id: \.self) { c in
                            Button(c) { chip = c }
                                .buttonStyle(.bordered).buttonBorderShape(.capsule).controlSize(.small)
                                .tint(chip == c ? t.text : t.textSecondary)
                                .fontWeight(.semibold)
                                .accessibilityIdentifier("chip-\(c)")
                        }
                    }
                }
                .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
            }
            .listSectionSeparator(.hidden).listRowSeparator(.hidden)
            if (reusedCount > 0 || SharedGate.showRow(items: shares.shared.count, vaults: shares.sharedVaults.count)) && plainTop {
                Section {
                    if reusedCount > 0 {
                        HStack(spacing: Space.md) {
                            IconTile(systemName: "heart")
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Health").font(.body.weight(.medium))
                                Text("\(reusedCount) reused").font(.subheadline).foregroundStyle(t.textSecondary)
                            }
                        }
                        .accessibilityElement(children: .combine).accessibilityIdentifier("health-row")
                    }
                    if SharedGate.showRow(items: shares.shared.count, vaults: shares.sharedVaults.count) {
                        Button { sharedOpen = true } label: {
                            HStack(spacing: Space.md) {
                                IconTile(systemName: "person.2")
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("Shared with me").font(.body.weight(.medium))
                                    Text(SharedGate.rowSubtitle(items: shares.shared.count, vaults: shares.sharedVaults.count))
                                        .font(.subheadline).foregroundStyle(t.textSecondary)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary)
                            }.foregroundStyle(t.text)
                        }.accessibilityIdentifier("shared-with-me-row")
                    }
                }
            }
            if !query.isEmpty && groups.isEmpty {
                Section { ContentUnavailableView.search(text: query).listRowBackground(Color.clear) }
            }
            if showLeft {
                Section { LeftVaultView(from: shares.leftVault?.fromEmail ?? "").frame(minHeight: 360).listRowBackground(Color.clear) }
            } else if app.items.isEmpty && !app.busy {
                Section { Text("No items yet.").foregroundStyle(t.textTertiary).frame(maxWidth: .infinity).listRowBackground(Color.clear) }
            }
            ForEach(groups, id: \.0) { letter, rows in
                Section(letter) {
                    ForEach(rows) { row in
                        NavigationLink { ItemView(row: row).environmentObject(shares) } label: {
                            ItemRow(row: row, avatars: shares.avatars(for: row.id, me: app.email))
                        }
                        .accessibilityIdentifier("row-\(row.item.title)")
                        .swipeActions(edge: .trailing) {
                            Button("Delete", systemImage: "trash", role: .destructive) { deleting = row }
                        }
                        .contextMenu {
                            if let u = row.item.username, !u.isEmpty { Button("Copy username", systemImage: "person") { copy(u) } }
                            if let p = row.item.password, !p.isEmpty { Button("Copy password", systemImage: "key") { copy(p) } }
                            Button("Share", systemImage: "square.and.arrow.up") { sharingRow = row }
                            Button("Delete", systemImage: "trash", role: .destructive) { deleting = row }
                        }
                    }
                }
                .sectionIndexLabel(letter)
            }
        }
        .listStyle(.insetGrouped)
        .listSectionIndexVisibility(.visible)
        .accessibilityIdentifier("vault-list")
        .navigationTitle("Vault")
        .searchable(text: $query, prompt: "Search \(app.items.count) items")
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                if canShareVault {
                    Button { sharingVault = true } label: { Label("Share vault", systemImage: "point.3.connected.trianglepath.dotted") }
                        .accessibilityIdentifier("share-vault")
                }
                Button { adding = true } label: { Label("New item", systemImage: "plus") }
                    .accessibilityIdentifier("add-item")
            }
        }
        .refreshable { await app.loadVaults(); await shares.refresh(app: app) }
        .onChange(of: phase) { _, p in if p == .active, app.stage == .unlocked { Task { await app.loadVaults(); await shares.refresh(app: app) } } }
        .task(id: app.selected?.id) { if app.selected != nil { shares.leftVault = nil }; await shares.refresh(app: app) }
        .navigationDestination(isPresented: $sharedOpen) { SharedWithMeView().environmentObject(shares) }
        .sheet(isPresented: $sharingVault) {
            if let row = app.items.first ?? app.selected.flatMap({ VaultItem.anchor(vault: $0.id) }) { ShareSheet(row: row, startWhole: true).environmentObject(app).environmentObject(shares) }
        }
        .sheet(item: $sharingRow) { ShareSheet(row: $0).environmentObject(app).environmentObject(shares) }
        .confirmationDialog("Delete this item?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible) {
            Button("Delete", role: .destructive) { if let r = deleting { Task { _ = await app.delete(r) } }; deleting = nil }
        }
        .fullScreenCover(isPresented: $adding) { NewItemFlow().background(t.surface.ignoresSafeArea()) }
        .environmentObject(shares)
    }

    private func copy(_ s: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: s]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
    }
}

private struct TrailingIconLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 4) { configuration.title; configuration.icon.font(.caption.weight(.semibold)) }
    }
}

/// The 34 pt letter or symbol tile of a row, scaled with the text size.
struct IconTile: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 34
    var text: String? = nil
    var systemName: String? = nil
    var body: some View {
        Group {
            if let text { Text(text).font(.subheadline.weight(.semibold)) }
            else if let systemName { Image(systemName: systemName).foregroundStyle(t.accentDeep) }
        }
        .frame(width: side, height: side).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
        .accessibilityHidden(true)
    }
}

struct ItemRow: View {
    @Environment(\.theme) private var t
    let row: VaultItem
    var avatars: [String] = []
    var body: some View {
        HStack(spacing: Space.md) {
            IconTile(text: String(row.item.title.prefix(1)).uppercased())
            VStack(alignment: .leading, spacing: 2) {
                Text(row.item.title).font(.body.weight(.medium)).lineLimit(1)
                Text(row.subtitle).font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(1)
            }
            Spacer(minLength: 0)
            SharedAvatars(emails: avatars)
        }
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
    @State private var sharing = false
    @State var deletingPasskey: PassPasskey?
    @EnvironmentObject var shares: ShareModel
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
                        HStack(spacing: 6) {
                            pill(item.typeLabel)
                            pill(app.selected?.name ?? "Personal", icon: "lock")
                        }
                    }
                }
                if let u = item.username { fieldRow("Username", u, id: "field-username", copy: u, icon: u.contains("@") ? "envelope" : "person") }
                if let p = item.password {
                    fieldRow("Password", reveal ? p : String(repeating: "•", count: min(max(p.count, 8), 16)),
                             mono: true, id: "field-password", copy: p) {
                        Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye") }
                            .accessibilityIdentifier("reveal")
                    }
                }
                if let secret = item.totp, let st = app.totp(secret) {
                    let _ = now
                    fieldRow("One-time code", spaced(st.code), mono: true, id: "field-totp", copy: st.code, copyFirst: true) {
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
                if let w = item.urls.first {
                    fieldRow("Website", w, mono: true, id: "field-url", copy: w) {
                        if let url = URL(string: w.contains("://") ? w : "https://\(w)") {
                            Link(destination: url) { Image(systemName: "link") }.accessibilityLabel("Open link")
                        }
                    }
                }
                ForEach(item.passkeys, id: \.id) { passkeyBlock($0) }
                if !item.notes.isEmpty { fieldRow("Notes", item.notes, id: "field-notes", copy: item.notes) }
                VStack(alignment: .leading, spacing: 2) {
                    Text("Created \(date(item.created))")
                    Text("Changed \(date(item.updated))")
                }.font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textTertiary).padding(.top, 6)
                Label("Encrypted on this device. Beebeeb can't read this item.", systemImage: "shield")
                    .font(.system(size: 13)).foregroundStyle(t.accentDeep)
            }.padding(.horizontal, 16).padding(.bottom, 40)
        }
        .background(t.surface).navigationBarTitleDisplayMode(.inline).navigationBarBackButtonHidden(true)
        .onReceive(tick) { now = $0 }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button { dismiss() } label: {
                    HStack(spacing: 4) { Image(systemName: "chevron.left").font(.system(size: 15, weight: .semibold)); Text("Vault") }
                }.foregroundStyle(t.text).accessibilityIdentifier("back")
            }
            ToolbarItem(placement: .primaryAction) {
                Button { sharing = true } label: { Image(systemName: "square.and.arrow.up") }
                    .foregroundStyle(t.text).accessibilityIdentifier("share").accessibilityLabel("Share")
            }
            ToolbarItem(placement: .primaryAction) {
                Button("Edit") { Task { editing = await app.draft(for: row) } }.foregroundStyle(t.text).accessibilityIdentifier("edit-header")
            }
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button("Edit", systemImage: "pencil") { Task { editing = await app.draft(for: row) } }.accessibilityIdentifier("edit")
                    Button("Delete", systemImage: "trash", role: .destructive) { confirmDelete = true }.accessibilityIdentifier("delete")
                } label: { Image(systemName: "ellipsis.circle") }.foregroundStyle(t.text).accessibilityIdentifier("item-menu")
            }
        }
        .sheet(isPresented: $sharing) { ShareSheet(row: row).environmentObject(app).environmentObject(shares) }
        .fullScreenCover(item: $editing.asIdentified) { box in NavigationStack { ItemEditor(draft: box.draft) }.background(t.surface.ignoresSafeArea()) }
        .confirmationDialog("Delete \"\(item.title)\"?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { Task { if await app.delete(row) { dismiss() } } }.accessibilityIdentifier("confirm-delete")
            Button("Cancel", role: .cancel) {}
        } message: { Text("This removes it from every device.") }
        .confirmationDialog("Delete this passkey?", isPresented: Binding(get: { deletingPasskey != nil }, set: { if !$0 { deletingPasskey = nil } }),
                            titleVisibility: .visible) {
            Button("Delete passkey", role: .destructive) {
                if let p = deletingPasskey { Task { _ = await app.deletePasskey(row, passkeyId: p.id) } }
                deletingPasskey = nil
            }.accessibilityIdentifier("confirm-delete-passkey")
            Button("Cancel", role: .cancel) { deletingPasskey = nil }
        } message: { Text("You will not be able to sign in with it on \(deletingPasskey?.rpId ?? "this site") any more. The login stays.") }
    }

    private func spaced(_ c: String) -> String {
        c.count == 6 ? "\(c.prefix(3)) \(c.suffix(3))" : c
    }
    func date(_ ms: Int64) -> String {
        let f = DateFormatter(); f.dateFormat = "d MMM yyyy, HH:mm"
        return f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
    private func pill(_ s: String, icon: String? = nil) -> some View {
        HStack(spacing: 3) {
            if let icon { Image(systemName: icon).font(.system(size: 9)) }
            Text(s)
        }.font(.system(size: 12, weight: .medium)).padding(.horizontal, 8).padding(.vertical, 3)
            .background(t.badge, in: Capsule())
    }
    private func fieldRow(_ label: String, _ value: String, mono: Bool = false, id: String, copy: String? = nil, icon: String? = nil, copyFirst: Bool = false,
                          @ViewBuilder extra: () -> some View = { EmptyView() }) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: 12) {
                if let icon { Image(systemName: icon).foregroundStyle(t.textSecondary) }
                Text(value).font(mono ? .bbMono : .system(size: 17)).frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier(id)
                if copyFirst { copyButton(copy) }
                extra().foregroundStyle(t.textSecondary)
                if !copyFirst { copyButton(copy) }
            }
            .padding(.horizontal, 14).padding(.vertical, 12)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }
    }
}

extension ItemView {
    /// PI-18: a saved passkey. Website, user, created, and whether it is backed up. The offline vault is on this iPhone
    /// only, so it is "Not backed up"; an account vault syncs, so it is "Backed up".
    func passkeyBlock(_ p: PassPasskey) -> some View {
        VStack(alignment: .leading, spacing: Space.md) {
            HStack(spacing: 8) {
                Image(systemName: "person.badge.key").foregroundStyle(t.textSecondary)
                Text("Passkey").font(.system(size: 17, weight: .semibold))
            }.padding(.top, 6)
            fieldRow("Website", p.rpId, mono: true, id: "passkey-rp", copy: p.rpId)
            fieldRow("Username", p.userName, id: "passkey-user", copy: p.userName, icon: p.userName.contains("@") ? "envelope" : "person")
            fieldRow("Created", date(p.created), mono: true, id: "passkey-created", icon: "calendar")
            fieldRow("Backed up", app.localUnlocked ? "Not backed up" : "Backed up", id: "passkey-backed-up", icon: "icloud")
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "shield").foregroundStyle(t.accentDeep)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Stored encrypted").font(.system(size: 14, weight: .semibold))
                    Text("The passkey's private key is encrypted with your vault key. Beebeeb can't use it or read it.")
                        .font(.system(size: 13)).foregroundStyle(t.textSecondary)
                }
            }
            .padding(12).frame(maxWidth: .infinity, alignment: .leading)
            .background(t.accent.opacity(0.18), in: RoundedRectangle(cornerRadius: Radius.xl))
            Button(role: .destructive) { deletingPasskey = p } label: {
                Label("Delete passkey", systemImage: "trash").frame(maxWidth: .infinity).padding(.vertical, 12)
                    .foregroundStyle(t.redText)
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }.accessibilityIdentifier("delete-passkey")
        }
    }

    @ViewBuilder func copyButton(_ copy: String?) -> some View {
        if let copy {
            Button { UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: copy]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true]) }
            label: { Image(systemName: "doc.on.doc") }.foregroundStyle(t.textSecondary)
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
