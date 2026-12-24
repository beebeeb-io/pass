import SwiftUI

/// The Beebeeb Pass entry in the vault (item type "account", title "Beebeeb Pass"; PI-L07): the 12 master key words
/// (masked, shown after Face ID or the password; PI-K10's grid), then the account's email, password (asks the same way)
/// and server with "Manage account". Delete lives here only, behind a warning and a typed DELETE. Never a login (`isLoginBearing`).
struct AccountEntryView: View {
    let itemId: String
    @EnvironmentObject var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.theme) private var t
    @State private var reveal = false
    @State private var copied: String?
    @State private var wordsShown = false
    @State private var gate: IdentityRequest?
    @State private var confirmDelete = false
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    private var words: [String] {
        (field("Master key") ?? "").split(whereSeparator: { $0.isWhitespace }).map(String.init)
    }
    private var hasAccount: Bool { !(field("Email") ?? "").isEmpty }

    /// Face ID (biometrics only) or the password, then `then`. Asked every time: nothing is remembered.
    private func authorize(_ sheetId: String = "reauth-master-key-entry", title: String = String(localized: "Master key"),
                           reason: String = String(localized: "Show your master key", comment: "Face ID prompt reason"),
                           _ then: @escaping @MainActor () -> Void) {
        gate = .destructive(sheetId, title: title, reason: reason) { _ in then() }
    }
    private func authorizePassword(_ then: @escaping @MainActor () -> Void) {
        authorize("reauth-account-password", title: String(localized: "Password"),
                  reason: String(localized: "Show your password", comment: "Face ID prompt reason"), then)
    }
    private func copyToClipboard(_ value: String, as id: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: value]],
                                      options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
        copied = id
        UIAccessibility.post(notification: .announcement, argument: String(localized: "Copied"))
        Task { try? await Task.sleep(nanoseconds: 4_000_000_000); if copied == id { copied = nil } }
    }
    private func copyWords() { copyToClipboard(words.joined(separator: " "), as: "words") }

    @ViewBuilder private var wordsSection: some View {
        Section {
            if words.isEmpty {
                Text("Your 12 words are not on this iPhone. They were shown when the vault was made; Beebeeb cannot show them.")
                    .font(.subheadline).foregroundStyle(t.textSecondary).listRowBackground(t.card)
                    .accessibilityIdentifier("master-key-missing")
            } else {
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: typeSize.isAccessibilitySize ? 1 : 3), spacing: 8) {
                    ForEach(Array(words.enumerated()), id: \.offset) { i, w in
                        HStack(spacing: 8) {
                            Text(verbatim: "\(i + 1)").font(.caption2.monospaced()).foregroundStyle(t.textTertiary)
                                .frame(minWidth: 18, alignment: .trailing)
                            Text(verbatim: wordsShown ? w : "••••••").font(.callout.monospaced()).lineLimit(1).minimumScaleFactor(0.7)
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 10).padding(.vertical, 8)
                        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel(wordsShown
                            ? Text("Word \(i + 1): \(w)", comment: "One of the 12 master key words, read by VoiceOver")
                            : Text("Word \(i + 1): hidden", comment: "One of the 12 master key words, hidden, read by VoiceOver"))
                    }
                }.listRowBackground(t.card).accessibilityIdentifier("master-key-words")
                HStack(spacing: 12) {
                    Button { if wordsShown { wordsShown = false } else { authorize { wordsShown = true } } } label: {
                        Label(wordsShown ? "Hide" : "Show", systemImage: wordsShown ? "eye.slash" : "eye")
                    }.accessibilityIdentifier("master-key-reveal")
                    Button { if wordsShown { copyWords() } else { authorize { copyWords() } } } label: {
                        if copied == "words" { Label("Copied", systemImage: "checkmark").accessibilityIdentifier("copied-pill") }
                        else { Label("Copy", systemImage: "doc.on.doc") }
                    }.accessibilityIdentifier("master-key-copy")
                }.buttonStyle(.bordered).tint(t.text).listRowBackground(t.card)
            }
        } header: { Text("Master key") } footer: {
            Text("These 12 words open your vault if you forget your password. Keep them on paper, away from this iPhone.").sectionText()
        }
    }

    /// The selected vault's list, else the every-vault index (Home and All items open it from any vault).
    private var item: PassItem? { (app.items.first { $0.id == itemId } ?? index.all.first { $0.id == itemId })?.item }
    private func field(_ name: String) -> String? { item?.fields.first { $0.name == name }?.value }

    private var server: String {
        let raw = field("API base") ?? ""
        return URL(string: raw)?.host ?? raw
    }
    private var created: String {
        guard let ms = field("Created").flatMap({ Int64($0) }) ?? item?.created else { return "" }
        return Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .long, time: .shortened)
    }

    private func row(_ label: String, _ value: String, id: String, mono: Bool = false, copy: String? = nil, hidden: Bool = false,
                     secret: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary)
            HStack(spacing: 10) {
                Text(hidden ? String(repeating: "•", count: min(max(value.count, 8), 16)) : value)
                    .font(mono ? .bbMono : .body).lineLimit(2).textSelection(.disabled)
                    .accessibilityLabel(hidden ? Text("Hidden") : Text(verbatim: value)).accessibilityIdentifier(id)
                Spacer(minLength: 0)
                if secret {
                    IconButton(systemName: reveal ? "eye.slash" : "eye", label: reveal ? Text("Hide password") : Text("Show password"), id: "reveal") {
                        if reveal { reveal = false } else { authorizePassword { reveal = true } }
                    }.foregroundStyle(t.textSecondary)
                }
                if let copy {
                    if copied == id {
                        Label("Copied", systemImage: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(t.green)
                            .accessibilityIdentifier("copied-pill")
                    } else {
                        IconButton(systemName: "doc.on.doc", label: Text("Copy \(label)", comment: "VoiceOver: the copy button of a field; the field's name"), id: "copy-\(id)") {
                            // A secret that is not on screen asks first, as the words do.
                            if secret && !reveal { authorizePassword { copyToClipboard(copy, as: id) } }
                            else { copyToClipboard(copy, as: id) }
                        }.foregroundStyle(t.textSecondary)
                    }
                }
            }
        }
        .padding(.vertical, 4).listRowBackground(t.card)
    }

    var body: some View {
        List {
            Section {
                HStack(spacing: 14) {
                    Image(systemName: "person.crop.circle").font(.title).foregroundStyle(t.textSecondary).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Beebeeb Pass").font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
                        Text(hasAccount ? "Syncs this vault across your devices." : "Your offline vault's master key.").font(.footnote).foregroundStyle(t.textSecondary)
                    }
                }.listRowBackground(t.card).accessibilityElement(children: .combine)
            }
            wordsSection
            if hasAccount {
            Section {
                row(String(localized: "Email"), field("Email") ?? item?.title ?? "", id: "account-email", copy: field("Email"))
                if let p = field("Password"), !p.isEmpty {
                    row(String(localized: "Password"), p, id: "account-password", mono: true, copy: p, hidden: !reveal, secret: true)
                }
                if !server.isEmpty { row(String(localized: "Server"), server, id: "account-server", mono: true) }
                if !created.isEmpty { row(String(localized: "Created"), created, id: "account-created", mono: true) }
            } footer: {
                if let p = field("Password"), !p.isEmpty { Text("Saved earlier. If you changed your password since, this one no longer works.").sectionText() }
            }
            Section {
                NavigationLink { AccountView() } label: {
                    HStack(spacing: 12) {
                        Image(systemName: "gearshape").foregroundStyle(t.text)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Manage account").foregroundStyle(t.text)
                            Text("Settings › Account", comment: "Where Manage account leads").font(.footnote).foregroundStyle(t.textSecondary)
                        }
                    }
                }.listRowBackground(t.card).accessibilityIdentifier("account-manage")
            }
            }
            Section {
                Button(role: .destructive) { confirmDelete = true } label: { Label("Delete this entry", systemImage: "trash") }
                    .listRowBackground(t.card).accessibilityIdentifier("delete")
            }
            Section {
                Label("Encrypted on this device. Beebeeb can't read this item.", systemImage: "shield").font(.footnote)
                    .foregroundStyle(t.textSecondary).listRowBackground(Color.clear)
            }
        }
        .bbList(t)
        .navigationTitle(Text("Beebeeb Pass")).navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("beebeeb-account-screen")
        .remaskOnBackground { reveal = false; wordsShown = false }
        .identityGate($gate)
        .sheet(isPresented: $confirmDelete) {
            DeleteKeyEntrySheet { confirmDelete = false } onDelete: {
                confirmDelete = false
                if let row = app.items.first(where: { $0.id == itemId }) { Task { if await app.delete(row) { dismiss() } } }
            }
        }
    }
}

/// The warning before the key entry goes: the words go with it, and DELETE has to be typed.
private struct DeleteKeyEntrySheet: View {
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    let cancel: () -> Void
    let onDelete: () -> Void
    @State private var typed = ""
    private var ok: Bool { typed.trimmingCharacters(in: .whitespaces) == "DELETE" }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Delete the master key entry?").font(.title2.weight(.bold)).accessibilityAddTraits(.isHeader)
                Text("The 12 words go with it. Beebeeb cannot show them again. If you have not written them down, nothing can open this vault when the password is forgotten.")
                    .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("delete-key-warning")
                Text("Type DELETE to confirm.").font(.subheadline).foregroundStyle(t.textSecondary)
                TextField("DELETE", text: $typed).font(.callout.monospaced())
                    .textInputAutocapitalization(.characters).autocorrectionDisabled()
                    .padding(.horizontal, 12).padding(.vertical, 10)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    .accessibilityLabel(Text("Type DELETE")).accessibilityIdentifier("delete-key-typed")
                Button(action: onDelete) {
                    Label("Delete entry", systemImage: "trash").font(.body.weight(.semibold)).foregroundStyle(.white)
                        .frame(maxWidth: .infinity).padding(.vertical, 14)
                        .background(t.red.opacity(ok ? 1 : 0.4), in: RoundedRectangle(cornerRadius: Radius.xl))
                }.buttonStyle(.plain).disabled(!ok).accessibilityIdentifier("confirm-delete-key")
                Button(action: cancel) {
                    Text("Cancel").font(.body.weight(.semibold)).foregroundStyle(t.text)
                        .frame(maxWidth: .infinity).padding(.vertical, 14).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                }.buttonStyle(.plain).accessibilityIdentifier("cancel-delete-key")
            }.padding(.horizontal, Space.lg).padding(.top, Space.xl)
        }
        .background(t.bg.ignoresSafeArea())
        .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.medium, .large]).presentationDragIndicator(.visible)
    }
}
