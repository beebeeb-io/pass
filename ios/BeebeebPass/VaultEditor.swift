import SwiftUI

/// New vault (`vault` nil) or edit vault: name, icon and colour (06), a sheet in the PI-07 editor style: Cancel and Save
/// in the bar, a live VaultBadge preview, the name, the 13 icons and the 8 colours. Only an owner or a manager edits a
/// vault. Icon and colour live in the sealed vault meta (createVaultWithColor, updateVaultMetaWithColor).
struct VaultEditor: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @EnvironmentObject private var app: AppModel
    let vault: VaultInfo?

    @State private var name: String
    @State private var icon: VaultIcon
    @State private var color: VaultColor
    /// The revision the next save is based on; a conflict replaces it with the reloaded vault's.
    @State private var base: UInt64
    @State private var saving = false
    @State private var notice: String?
    @State private var failure: String?
    @FocusState private var nameFocused: Bool
    /// DEBUG only: `-BBDebugEditVault <name>` turns the New vault sheet into the editor of that vault, so a proof can reach
    /// the edit screen before the Vaults tab (05) offers it. Compiled out of Release.
    @State private var debugTarget: VaultInfo?
    private var current: VaultInfo? { vault ?? debugTarget }
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 48
    @ScaledMetric(relativeTo: .body) private var swatch: CGFloat = 40

    init(vault: VaultInfo?) {
        self.vault = vault
        _name = State(initialValue: vault?.name ?? "")
        _icon = State(initialValue: vault.map { VaultIcon.of($0) } ?? .vault)
        _color = State(initialValue: vault.map { VaultColor.of($0) } ?? .vault1)
        _base = State(initialValue: vault?.revision ?? 0)
    }

    /// Owner and manager only; a new vault and the offline vault (listed as owner) always.
    private var allowed: Bool {
        guard let r = current?.role, !r.isEmpty else { return true }
        return r == "owner" || r == "manager"
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var taken: Bool {
        app.vaults.contains { $0.id != current?.id && $0.name.trimmingCharacters(in: .whitespacesAndNewlines).caseInsensitiveCompare(trimmed) == .orderedSame }
    }
    private var valid: Bool { !trimmed.isEmpty && !taken }
    private var preview: VaultInfo { VaultInfo(id: current?.id ?? "preview", name: trimmed, icon: icon.rawValue, color: color.rawValue) }
    private var title: String { current == nil ? String(localized: "New vault") : String(localized: "Edit vault") }

    var body: some View {
        NavigationStack {
            Group {
                if allowed { form } else { locked }
            }
            .background(t.bg.ignoresSafeArea())
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }.foregroundStyle(t.text).accessibilityIdentifier("vault-cancel")
                }
                if allowed {
                    ToolbarItem(placement: .confirmationAction) {
                        Button { Task { await save() } } label: {
                            if saving { ProgressView() } else { Text("Save").foregroundStyle(t.accentTextOn) }
                        }
                        .buttonStyle(.glassProminent).tint(t.accent)
                        .disabled(!valid || saving).accessibilityLabel("Save").accessibilityIdentifier("vault-save")
                    }
                }
            }
        }
        .interactiveDismissDisabled(saving)
        .onAppear {
            #if DEBUG
            if vault == nil, let n = UserDefaults.standard.string(forKey: "BBDebugEditVault"),
               let v = app.vaults.first(where: { $0.name == n }) {
                debugTarget = v; name = v.name; icon = VaultIcon.of(v); color = VaultColor.of(v); base = v.revision ?? 0
                return
            }
            #endif
            if vault == nil { nameFocused = true }
        }
    }

    private var locked: some View {
        VStack(spacing: 12) {
            Image(systemName: "lock").font(.largeTitle).foregroundStyle(t.textSecondary).accessibilityHidden(true)
            Text("Only the owner or a manager can edit this vault.").font(.body).foregroundStyle(t.textSecondary)
                .multilineTextAlignment(.center)
        }
        .padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityIdentifier("vault-readonly")
    }

    private var form: some View {
        ScrollView {
            VStack(spacing: 22) {
                VaultBadge(vault: preview, size: 72).padding(.top, 8)
                    .accessibilityHidden(true).accessibilityIdentifier("vault-preview")
                section(String(localized: "Name")) {
                    TextField("Vault name", text: $name)
                        .focused($nameFocused).submitLabel(.done).autocorrectionDisabled()
                        .padding(.horizontal, 16).frame(minHeight: 48)
                        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
                        .accessibilityIdentifier("vault-name")
                    if taken {
                        Label("You already have a vault with this name.", systemImage: "exclamationmark.circle")
                            .font(.subheadline).foregroundStyle(t.redText).accessibilityIdentifier("vault-name-taken")
                    }
                }
                section(String(localized: "Icon")) {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: tile), spacing: 10)], spacing: 10) {
                        ForEach(VaultIcon.allCases) { i in iconButton(i) }
                    }
                    .padding(14).background(t.card, in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
                }
                section(String(localized: "Colour")) {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: swatch), spacing: 12)], spacing: 12) {
                        ForEach(Array(VaultColor.allCases.enumerated()), id: \.element) { n, c in swatchButton(c, n + 1) }
                    }
                    .padding(14).background(t.card, in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
                }
                if let notice { Label(notice, systemImage: "arrow.triangle.2.circlepath").font(.subheadline).foregroundStyle(t.text)
                    .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("vault-conflict") }
                ErrorLine(text: failure)
            }
            .padding(.horizontal, 16).padding(.bottom, 24)
        }
        .scrollDismissesKeyboard(.interactively)
    }

    private func section<C: View>(_ title: String, @ViewBuilder content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                .accessibilityAddTraits(.isHeader)
            content()
        }
    }

    private func iconButton(_ i: VaultIcon) -> some View {
        let on = i == icon
        return Button { icon = i } label: {
            Image(systemName: i.symbol).font(.title3.weight(.medium))
                .foregroundStyle(color.fg(t)).frame(width: tile, height: tile)
                .background(on ? color.tint(t) : t.tile, in: RoundedRectangle(cornerRadius: tile * 13 / 44, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: tile * 13 / 44, style: .continuous).strokeBorder(on ? color.fg(t) : .clear, lineWidth: 2))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Self.iconName(i)).accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("vault-icon-\(i.rawValue)")
    }

    private func swatchButton(_ c: VaultColor, _ n: Int) -> some View {
        let on = c == color
        return Button { color = c } label: {
            Circle().fill(c.fg(t)).frame(width: swatch, height: swatch)
                .overlay { if on { Image(systemName: "checkmark").font(.subheadline.weight(.bold)).foregroundStyle(t.dark ? Color.black : Color.white) } }
                .padding(3).overlay(Circle().strokeBorder(on ? t.text : .clear, lineWidth: 2))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(String(localized: "Colour \(n)")).accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("vault-color-\(n)")
    }

    static func iconName(_ i: VaultIcon) -> String {
        switch i {
        case .vault: return String(localized: "Vault")
        case .lock: return String(localized: "Lock")
        case .key: return String(localized: "Key")
        case .card: return String(localized: "Card")
        case .identity: return String(localized: "Identity")
        case .note: return String(localized: "Note")
        case .all: return String(localized: "Stack")
        case .login: return String(localized: "Login")
        case .home: return String(localized: "Home")
        case .work: return String(localized: "Work")
        case .heart: return String(localized: "Heart")
        case .shield: return String(localized: "Shield")
        case .activity: return String(localized: "Activity")
        }
    }

    private func save() async {
        guard valid, !saving else { return }
        saving = true; failure = nil; notice = nil
        let s = app.session, n = trimmed, ic = icon.rawValue, co = color.rawValue
        let id = current?.id, rev = base
        do {
            try await Task.detached { () -> Void in
                if let id { _ = try s.updateVaultMetaWithColor(vaultId: id, name: n, icon: ic, color: co, baseRevision: rev) }
                else { _ = try s.createVaultWithColor(name: n, icon: ic, color: co) }
            }.value
            await app.loadVaults()
            await VaultIndex.shared.refresh(app: app)
            saving = false
            dismiss()
        } catch PassFfiError.Conflict {
            // Someone changed the vault meanwhile: take their revision, keep this choice on screen, save nothing.
            await app.loadVaults()
            if let id, let fresh = app.vaults.first(where: { $0.id == id }) { base = fresh.revision ?? base }
            notice = String(localized: "This vault was changed elsewhere. Your choices are still here; check them and save again.")
            saving = false
        } catch {
            failure = AppModel.message(error)
            saving = false
        }
    }
}
