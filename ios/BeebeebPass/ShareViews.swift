import SwiftUI

/// Share state: vault members (for the avatars on rows) and items shared with this account.
@MainActor
final class ShareModel: ObservableObject {
    @Published var members: [VaultMember] = []
    @Published var shared: [SharedItemRow] = []
    @Published var titles: [String: String] = [:]   // shareId -> item title (opened, decrypted on device)
    @Published var error: String?
    /// Item ids shared out from this device's session (the server has no per-item "shared with" list in the exports).
    @Published var sharedOut: [String: [String]] = [:]

    func refresh(app: AppModel) async {
        let s = app.session, vid = app.selected?.id
        let r: (String?, String?) = await Task.detached {
            (vid.flatMap { try? s.members(vaultId: $0) }, try? s.sharedItems())
        }.value
        if let j = r.0, let m = try? Decode.members(j) { members = m }
        if let j = r.1, let list = try? Decode.shared(j) { shared = list }
    }

    func openTitle(_ row: SharedItemRow, app: AppModel) async -> PassItem? {
        let s = app.session, id = row.shareId
        let json: String? = await Task.detached { try? s.openSharedItem(shareId: id) }.value
        guard let json, let o = try? Decode.sharedOpened(json) else { return nil }
        titles[id] = o.item.title
        return o.item
    }

    /// Returns nil on success, else a message.
    func share(app: AppModel, vault: String, item: String, email: String, role: String) async -> String? {
        let s = app.session
        let err: String? = await Task.detached {
            // The safety-number compare screen is not drawn yet: core refuses a first share to an address
            // (compare_required) unless the recipient was compared before, so show that instead of a raw code.
            do { try s.shareItem(vaultId: vault, itemId: item, email: email, roleName: role, compared: false, keyFp: ""); return nil }
            catch {
                let m = AppModel.message(error)
                if m.contains("compare_required") { return "Sharing with a new contact needs a safety-number check first. That check isn't available in this version of the app yet." }
                if m.contains("peer_key_changed") { return "This contact's security key changed. Sharing is paused until you compare safety numbers." }
                if m.contains("unknown_recipient") { return "No Beebeeb account uses that address. Nothing was shared." }
                return m
            }
        }.value
        if err == nil, !(sharedOut[item] ?? []).contains(where: { $0.caseInsensitiveCompare(email) == .orderedSame }) { sharedOut[item, default: []].append(email) }
        return err
    }
}

private func initials(_ email: String) -> String { String(email.prefix(1)).uppercased() }

/// Small overlapping avatars for a row: the other members of the vault plus anyone this item was shared to.
struct SharedAvatars: View {
    @Environment(\.theme) private var t
    let emails: [String]
    var body: some View {
        if !emails.isEmpty {
            HStack(spacing: -6) {
                ForEach(Array(emails.prefix(3).enumerated()), id: \.offset) { _, e in
                    Text(initials(e)).font(.system(size: 10, weight: .bold)).frame(width: 20, height: 20)
                        .background(t.accent, in: Circle()).foregroundStyle(t.accentTextOn)
                        .overlay(Circle().stroke(t.card, lineWidth: 1.5))
                }
            }.accessibilityIdentifier("shared-avatars").accessibilityLabel("Shared with \(emails.count)")
        }
    }
}

/// PI-21..21d: share one item with a Beebeeb address.
struct ShareSheet: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let row: VaultItem
    @State private var email = ""
    @State private var canEdit = false
    @State private var working = false
    @State private var error: String?
    @State private var done: String?

    private var valid: Bool { email.contains("@") && email.contains(".") }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    if let done {
                        VStack(spacing: 10) {
                            Image(systemName: "checkmark.circle.fill").font(.system(size: 40)).foregroundStyle(t.green)
                            Text("Shared with \(done)").font(.system(size: 20, weight: .semibold)).multilineTextAlignment(.center)
                            Text("\(row.item.title) is re-encrypted for them. They see it under Shared with me.")
                                .font(.system(size: 15)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        }.frame(maxWidth: .infinity).padding(.top, 40).accessibilityIdentifier("share-done")
                    } else {
                        BBField(label: "Beebeeb address", icon: "envelope", text: $email, id: "share-email") {
                            EmptyView()
                        }
                        HStack {
                            Text("Permission").font(.system(size: 17))
                            Spacer()
                            Picker("Permission", selection: $canEdit) {
                                Text("Can view").tag(false); Text("Can edit").tag(true)
                            }.pickerStyle(.segmented).frame(width: 190).accessibilityIdentifier("share-permission")
                        }.padding(.top, 6)
                        Label("The recipient needs a Beebeeb account. They get \(row.item.title) re-encrypted for them; Beebeeb can't read it.",
                              systemImage: "info.circle")
                            .font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(12)
                            .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                        if let error {
                            Text(error).font(.system(size: 13)).foregroundStyle(t.redText).accessibilityIdentifier("share-error")
                        }
                        Button { Task { await send() } } label: {
                            Text(working ? "Sharing." : "Share").font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 50)
                                .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl)).foregroundStyle(t.accentTextOn)
                        }.disabled(!valid || working).opacity(valid ? 1 : 0.5).accessibilityIdentifier("share-submit")
                    }
                }.padding(16)
            }
            .background(t.surface)
            .navigationTitle("Share \(row.item.title)").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button(done == nil ? "Cancel" : "Close") { dismiss() }.accessibilityIdentifier("share-cancel") }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func send() async {
        working = true; error = nil; defer { working = false }
        let e = email.trimmingCharacters(in: .whitespaces).lowercased()
        if let m = await shares.share(app: app, vault: row.vaultId, item: row.id, email: e, role: canEdit ? "editor" : "viewer") {
            error = m
        } else { done = e }
    }
}

/// PI-22: items other people shared with this account.
struct SharedWithMeView: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var opened: [String: PassItem] = [:]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                if shares.shared.isEmpty {
                    Text("Nothing shared with you yet.").foregroundStyle(t.textTertiary).frame(maxWidth: .infinity).padding(.top, 60)
                        .accessibilityIdentifier("shared-empty")
                }
                VStack(spacing: 0) {
                    ForEach(Array(shares.shared.enumerated()), id: \.element.id) { i, s in
                        let item = opened[s.id]
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 12) {
                                Text(String((item?.title ?? s.fromEmail).prefix(1)).uppercased()).font(.system(size: 15, weight: .semibold))
                                    .frame(width: 34, height: 34).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(item?.title ?? "Shared item").font(.system(size: 17, weight: .medium)).accessibilityIdentifier("shared-title")
                                    Text("From \(s.fromEmail.contains("@") ? s.fromEmail : "another Beebeeb account") · \(s.role == "viewer" ? "can view" : "can edit")")
                                        .font(.system(size: 15)).foregroundStyle(t.textSecondary)
                                }
                                Spacer()
                            }
                            if let item {
                                ForEach(item.fields.filter { $0.kind != "hidden" && $0.kind != "pin" && !$0.value.isEmpty }) { f in
                                    Text("\(f.name): \(f.value)").font(.bbMono).foregroundStyle(t.textSecondary).padding(.leading, 46)
                                }
                            }
                        }.padding(.horizontal, 14).padding(.vertical, 10).accessibilityElement(children: .contain).accessibilityIdentifier("shared-row-\(s.fromEmail)")
                        if i < shares.shared.count - 1 { Divider().overlay(t.separator).padding(.leading, 60) }
                    }
                }
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }.padding(.horizontal, 16).padding(.bottom, 40)
        }
        .background(t.surface).navigationTitle("Shared with me").navigationBarTitleDisplayMode(.large)
        .task {
            await shares.refresh(app: app)
            for s in shares.shared where opened[s.id] == nil {
                if let it = await shares.openTitle(s, app: app) { opened[s.id] = it }
            }
        }
    }
}

extension ShareModel {
    /// Emails to show as avatars on a row: other vault members, plus anyone this item was just shared to.
    func avatars(for itemId: String, me: String) -> [String] {
        // Only a vault with more than one member shows member avatars.
        var out = members.count > 1 ? members.map(\.email).filter { !$0.isEmpty && $0.lowercased() != me.lowercased() } : []
        for e in sharedOut[itemId] ?? [] where !out.contains(e) { out.append(e) }
        return out
    }
}
