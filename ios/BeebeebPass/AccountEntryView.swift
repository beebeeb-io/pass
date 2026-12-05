import SwiftUI

/// The Beebeeb account entry in the vault (item type "account"): who the account is, and the account password when
/// Pass generated it (masked, with reveal and copy as on PI-04). "Manage account" opens Settings > Account (PI-A51).
/// Built from the Undrawn proposal; the entry never holds the master key, the words or a session token.
struct AccountEntryView: View {
    let itemId: String
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var reveal = false
    @State private var copied: String?

    private var item: PassItem? { app.items.first { $0.id == itemId }?.item }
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
                     toggle: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary)
            HStack(spacing: 10) {
                Text(hidden ? String(repeating: "•", count: min(max(value.count, 8), 16)) : value)
                    .font(mono ? .bbMono : .body).lineLimit(2).textSelection(.disabled)
                    .accessibilityLabel(hidden ? Text("Hidden") : Text(verbatim: value)).accessibilityIdentifier(id)
                Spacer(minLength: 0)
                if toggle {
                    IconButton(systemName: reveal ? "eye.slash" : "eye", label: reveal ? Text("Hide password") : Text("Show password"), id: "reveal") { reveal.toggle() }
                        .foregroundStyle(t.textSecondary)
                }
                if let copy {
                    if copied == id {
                        Label("Copied", systemImage: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(t.green)
                            .accessibilityIdentifier("copied-pill")
                    } else {
                        IconButton(systemName: "doc.on.doc", label: Text("Copy \(label)", comment: "VoiceOver: the copy button of a field; the field's name"), id: "copy-\(id)") {
                            UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: copy]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
                            copied = id
                            UIAccessibility.post(notification: .announcement, argument: String(localized: "Copied"))
                            Task { try? await Task.sleep(nanoseconds: 4_000_000_000); if copied == id { copied = nil } }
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
                        Text("Beebeeb account").font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
                        Text("Syncs this vault across your devices.").font(.footnote).foregroundStyle(t.textSecondary)
                    }
                }.listRowBackground(t.card).accessibilityElement(children: .combine)
            }
            Section {
                row(String(localized: "Email"), field("Email") ?? item?.title ?? "", id: "account-email", copy: field("Email"))
                row(String(localized: "Server"), server, id: "account-server", mono: true)
                row(String(localized: "Created"), created, id: "account-created", mono: true)
                if let p = field("Password"), !p.isEmpty {
                    row(String(localized: "Password"), p, id: "account-password", mono: true, copy: p, hidden: !reveal, toggle: true)
                }
            } footer: {
                if field("Password") != nil { Text("Pass made this password for you. Anyone with it can sign in to your account.").sectionText() }
            }
            Section {
                NavigationLink { AccountView() } label: {
                    Label("Manage account", systemImage: "gearshape").foregroundStyle(t.text)
                }.listRowBackground(t.card).accessibilityIdentifier("account-manage")
            }
            Section {
                Label("Encrypted on this device. Beebeeb can't read this item.", systemImage: "shield").font(.footnote)
                    .foregroundStyle(t.textSecondary).listRowBackground(Color.clear)
            }
        }
        .bbList(t)
        .navigationTitle(Text("Beebeeb account")).navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("beebeeb-account-screen")
        .remaskOnBackground { reveal = false }
    }
}
