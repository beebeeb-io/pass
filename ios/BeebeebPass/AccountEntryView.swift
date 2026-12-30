import BeebeebWide
import SwiftUI

/// The words fields of the Beebeeb Pass entry.
enum EntryWords {
    static let earlier = "Earlier master key"
    static func split(_ s: String) -> [String] { s.split(whereSeparator: { $0.isWhitespace }).map(String.init) }
    /// The words of the entry's "Master key", empty when it has none.
    static func of(_ item: PassItem) -> [String] { split(item.fields.first { $0.name == "Master key" }?.value ?? "") }
}

extension AppModel {
    /// The Beebeeb Pass entries in vaults of this account itself: the selected vault's first, then those of the others.
    var ownEntries: [VaultItem] {
        let shown = items.filter { $0.item.type == "account" }
        let rest = VaultIndex.shared.all.filter { r in r.item.type == "account" && !shown.contains { $0.id == r.id } }
        let own = Set((vaults + VaultIndex.shared.vaults).filter(\.isOwn).map(\.id))
        return (shown + rest).filter { own.contains($0.vaultId) && !$0.isOthersEntry(vaults) }
    }
    /// For Settings > Master key: the words of the first entry that has a "Master key"; without one, whether an entry
    /// holds only words that this account does not open.
    var entryWords: (words: [String]?, locked: Bool) {
        let own = ownEntries
        if let w = own.map({ EntryWords.of($0.item) }).first(where: { !$0.isEmpty }) { return (w, false) }
        return (nil, own.contains { $0.item.lockedWords })
    }
}

/// The 12 words, numbered, on the entry's page and in the Master key sheets. A word is never cut off: three columns up to the
/// normal text size, two above it, one at the accessibility sizes.
struct WordsGrid: View {
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    let words: [String]
    var shown = true
    @Environment(\.bbWidth) private var width
    static func columns(_ size: DynamicTypeSize) -> Int { size.isAccessibilitySize ? 1 : size > .large ? 2 : 3 }
    var body: some View {
        // In a wide window two columns, read down as on paper: 1 to 6, then 7 to 12.
        let down = width != .narrow && !typeSize.isAccessibilitySize, half = (words.count + 1) / 2
        let order = down ? (0..<half).flatMap { [$0, $0 + half] }.filter { $0 < words.count } : Array(words.indices)
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: down ? 2 : Self.columns(typeSize)), spacing: 8) {
            ForEach(order, id: \.self) { i in
                let w = words[i]
                HStack(spacing: 4) {
                    Text(verbatim: "\(i + 1)").font(.caption2.monospaced()).foregroundStyle(t.textTertiary)
                        .frame(minWidth: 14, alignment: .trailing)
                    Text(verbatim: shown ? w : "••••••").font(.callout.monospaced()).lineLimit(1).minimumScaleFactor(0.6)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }.padding(.horizontal, 6).padding(.vertical, 8)
                .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(shown
                    ? Text("Word \(i + 1): \(w)", comment: "One of the 12 master key words, read by VoiceOver")
                    : Text("Word \(i + 1): hidden", comment: "One of the 12 master key words, hidden, read by VoiceOver"))
            }
        }
    }
}

/// The eye of a hidden value on the entry's page: `ask` checks who you are before it shows or is copied.
@MainActor
private struct EntrySecret {
    let id: String
    let shown: Bool
    let show: Text, hide: Text
    let ask: (@escaping @MainActor () -> Void) -> Void
    let set: (Bool) -> Void
}

/// The Beebeeb Pass entry in the vault (item type "account", title "Beebeeb Pass"; PI-L07): the 12 master key words
/// (masked, shown after Face ID or the password; PI-K10's grid), then the account's email, password (asks the same way)
/// and server with "Manage account". It can't be deleted. Never a login (`isLoginBearing`).
struct AccountEntryView: View {
    let itemId: String
    @EnvironmentObject var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.theme) private var t
    @State private var reveal = false
    @State private var copied: String?
    @State private var wordsShown = false
    /// Ids of the "Earlier master key" fields shown in clear.
    @State private var earlierShown: Set<String> = []
    /// Ids of the other hidden fields shown in clear.
    @State private var fieldsShown: Set<String> = []
    @State private var gate: IdentityRequest?
    @State private var addWords = false
    private static let wordInsets = EdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12)

    private var words: [String] { EntryWords.split(field("Master key") ?? "") }
    /// Words that stood in this entry before, sealed with it like the others.
    private var earlier: [ItemField] { (item?.fields ?? []).filter { $0.name == EntryWords.earlier && !$0.value.isEmpty } }
    /// The entry of the person who owns this vault, not this account's.
    private var isOthers: Bool { stored?.isOthersEntry(app.vaults) ?? false }
    /// 12 words are in this entry, and this account's master key does not open them.
    private var isLocked: Bool { item?.lockedWords ?? false }
    /// Words can be added unless they are locked here and another entry of this account has a "Master key".
    private var canAdd: Bool { !isLocked || !isOthers && app.ownEntries.allSatisfy { $0.id == itemId || EntryWords.of($0.item).isEmpty } }
    private var missingCopy: String {
        if !isLocked { return String(localized: "Your 12 words are not on this \(BBDevice.word). They were shown when the vault was made; Beebeeb cannot show them.") }
        return isOthers ? String(localized: "These 12 words are locked with another person's account. You can't see them here.")
            : String(localized: "The 12 words in this entry are locked. They open only in the account they belong to.")
    }
    private var hasAccount: Bool { !(field("Email") ?? "").isEmpty }

    /// Face ID (biometrics only) or the password, then `then`. Asked every time: nothing is remembered.
    private func authorize(_ sheetId: String = "reauth-master-key-entry", title: String = String(localized: "Master key"),
                           reason: String = String(localized: "Show your master key", comment: "Face ID prompt reason"),
                           _ then: @escaping @MainActor () -> Void) {
        gate = .destructive(sheetId, title: title, reason: reason, here: true) { _ in then() }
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
                VStack(alignment: .leading, spacing: 12) {
                    Text(verbatim: missingCopy)
                        .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier(isLocked ? "master-key-locked" : "master-key-missing")
                    if canAdd, app.mayWrite, !app.readOnly {
                        Button { addWords = true } label: { Text("Add your 12 words").font(.headline).frame(maxWidth: .infinity) }
                            .buttonStyle(OutlineButtonStyle()).tint(t.text)
                            .accessibilityIdentifier("add-words-open")
                    }
                }.listRowBackground(t.card)
            } else {
                WordsGrid(words: words, shown: wordsShown).listRowInsets(Self.wordInsets).listRowBackground(t.card).accessibilityIdentifier("master-key-words")
                HStack(spacing: 12) {
                    Button { if wordsShown { wordsShown = false } else { authorize { wordsShown = true } } } label: {
                        Label(wordsShown ? "Hide" : "Show", systemImage: wordsShown ? "eye.slash" : "eye")
                    }.accessibilityIdentifier("master-key-reveal")
                    Button { if wordsShown { copyWords() } else { authorize { copyWords() } } } label: {
                        if copied == "words" { Label("Copied", systemImage: "checkmark").accessibilityIdentifier("copied-pill") }
                        else { Label("Copy", systemImage: "doc.on.doc") }
                    }.accessibilityIdentifier("master-key-copy")
                }.buttonStyle(.bordered).tint(t.text).listRowBackground(t.card)
                if isLocked {
                    Text("Another set of 12 words is kept here, locked. It opens in the account it belongs to.")
                        .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                        .listRowBackground(t.card).accessibilityIdentifier("master-key-locked-other")
                }
            }
        } header: { Text("Master key") } footer: {
            if !(words.isEmpty && isLocked) {
                Text("These 12 words open your vault if you forget your password. Keep them on paper, away from this \(BBDevice.word).").sectionText()
            }
        }
    }

    /// Words of an earlier account or vault: one row until Show, then their own grid with Hide and Copy.
    private func earlierSection(_ f: ItemField) -> some View {
        let copyId = "earlier-\(f.id)"
        return Section {
            if earlierShown.contains(f.id) {
                let list = EntryWords.split(f.value)
                WordsGrid(words: list).listRowInsets(Self.wordInsets).listRowBackground(t.card).accessibilityIdentifier("earlier-key-words")
                HStack(spacing: 12) {
                    Button { earlierShown.remove(f.id) } label: { Label("Hide", systemImage: "eye.slash") }
                        .accessibilityIdentifier("earlier-key-hide")
                    Button { copyToClipboard(list.joined(separator: " "), as: copyId) } label: {
                        if copied == copyId { Label("Copied", systemImage: "checkmark").accessibilityIdentifier("copied-pill") }
                        else { Label("Copy", systemImage: "doc.on.doc") }
                    }.accessibilityIdentifier("earlier-key-copy")
                }.buttonStyle(.bordered).tint(t.text).listRowBackground(t.card)
            } else {
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Earlier master key").font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary)
                        Text(verbatim: "••••••••••••").font(.bbMono).accessibilityLabel(Text("Hidden"))
                    }.accessibilityElement(children: .combine)
                    Spacer(minLength: 0)
                    Button { authorize { _ = earlierShown.insert(f.id) } } label: { Label("Show", systemImage: "eye") }
                        .buttonStyle(.bordered).tint(t.text).accessibilityIdentifier("earlier-key-reveal")
                }.padding(.vertical, 4).listRowBackground(t.card)
            }
        } header: { Text("Earlier master key") } footer: {
            Text("These 12 words were in this entry before. They open an earlier account or vault, not this one.").sectionText()
        }
    }

    /// The selected vault's list, else the every-vault index (Home and All items open it from any vault).
    private var stored: VaultItem? { app.items.first { $0.id == itemId } ?? index.all.first { $0.id == itemId } }
    private var item: PassItem? { stored?.item }
    private func field(_ name: String) -> String? { item?.fields.first { $0.name == name }?.value }

    private var server: String {
        let raw = field("API base") ?? ""
        return URL(string: raw)?.host ?? raw
    }
    private var created: String {
        guard let ms = field("Created").flatMap({ Int64($0) }) ?? item?.created else { return "" }
        return Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .long, time: .shortened)
    }

    /// `lines`: nil shows the whole value.
    private func row(_ label: String, _ value: String, id: String, mono: Bool = false, copy: String? = nil, lines: Int? = 2,
                     secret: EntrySecret? = nil) -> some View {
        let hidden = secret.map { !$0.shown } ?? false
        return VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: label).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary)
            HStack(spacing: 10) {
                Text(verbatim: hidden ? String(repeating: "•", count: min(max(value.count, 8), 16)) : value)
                    .font(mono ? .bbMono : .body).lineLimit(lines).textSelection(.disabled)
                    .accessibilityLabel(hidden ? Text("Hidden") : Text(verbatim: value)).accessibilityIdentifier(id)
                Spacer(minLength: 0)
                if let secret {
                    IconButton(systemName: hidden ? "eye" : "eye.slash", label: hidden ? secret.show : secret.hide, id: secret.id) {
                        if hidden { secret.ask { secret.set(true) } } else { secret.set(false) }
                    }.foregroundStyle(t.textSecondary)
                }
                if let copy {
                    if copied == id {
                        Label("Copied", systemImage: "checkmark").font(.footnote.weight(.semibold)).foregroundStyle(t.greenText)
                            .accessibilityIdentifier("copied-pill")
                    } else {
                        IconButton(systemName: "doc.on.doc", label: Text("Copy \(label)", comment: "VoiceOver: the copy button of a field; the field's name"), id: "copy-\(id)") {
                            // A secret that is not on screen asks first, as the words do.
                            if let secret, hidden { secret.ask { copyToClipboard(copy, as: id) } }
                            else { copyToClipboard(copy, as: id) }
                        }.foregroundStyle(t.textSecondary)
                    }
                }
            }
        }
        .padding(.vertical, 4).listRowBackground(t.card)
    }

    private var passwordSecret: EntrySecret {
        EntrySecret(id: "reveal", shown: reveal, show: Text("Show password"), hide: Text("Hide password"),
                    ask: { authorizePassword($0) }, set: { reveal = $0 })
    }

    /// What else is in the entry: fields a person or another app added, the notes and the files.
    private var others: [ItemField] {
        (item?.fields ?? []).filter { !$0.value.isEmpty && !Self.known.contains($0.name.lowercased()) }
    }
    /// The fields that have a place of their own on this page.
    private static let known: Set<String> = ["master key", "earlier master key", "email", "password", "api base", "created"]

    private func secret(of f: ItemField) -> EntrySecret? {
        guard f.kind == "hidden" || f.kind == "pin" || f.kind == "otp" else { return nil }
        return EntrySecret(id: "reveal-\(f.name)", shown: fieldsShown.contains(f.id),
                           show: Text("Show \(f.name)", comment: "VoiceOver: reveal a hidden field; the field's name"),
                           hide: Text("Hide \(f.name)", comment: "VoiceOver: mask a field again; the field's name"),
                           ask: { authorize("reauth-account-field", title: f.name, reason: String(localized: "Show this field", comment: "Face ID prompt reason"), $0) },
                           set: { if $0 { _ = fieldsShown.insert(f.id) } else { _ = fieldsShown.remove(f.id) } })
    }

    @ViewBuilder private var otherSections: some View {
        let notes = item?.notes ?? ""
        if !others.isEmpty || !notes.isEmpty {
            Section {
                ForEach(others) { f in
                    let hidden = secret(of: f)
                    row(f.name, f.value, id: "account-field-\(f.id)", mono: hidden != nil, copy: f.value, lines: nil, secret: hidden)
                }
                if !notes.isEmpty { row(String(localized: "Notes"), notes, id: "account-notes", copy: notes, lines: nil) }
            }
        }
        if let stored, let files = item?.attachments, !files.isEmpty { AttachmentRows(row: stored, files: files, canWrite: false) }
    }

    var body: some View {
        List {
            Section {
                HStack(spacing: 14) {
                    Image(systemName: "person.crop.circle").font(.title).foregroundStyle(t.textSecondary).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Beebeeb Pass").font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
                        Text(hasAccount && !app.localUnlocked ? "Syncs this vault across your devices." : "Your offline vault's master key.").font(.footnote).foregroundStyle(t.textSecondary)
                    }
                }.listRowBackground(t.card).accessibilityElement(children: .combine)
            }
            wordsSection
            ForEach(earlier) { earlierSection($0) }
            if hasAccount {
            Section {
                row(String(localized: "Email"), field("Email") ?? item?.title ?? "", id: "account-email", copy: field("Email"))
                if let p = field("Password"), !p.isEmpty {
                    row(String(localized: "Password"), p, id: "account-password", mono: true, copy: p, secret: passwordSecret)
                }
                if !server.isEmpty { row(String(localized: "Server"), server, id: "account-server", mono: true) }
                if !created.isEmpty { row(String(localized: "Created"), created, id: "account-created", mono: true) }
            } header: {
                // After Go offline the copied entry still holds the account the vault came from; an account that waits for its
                // plan is in the entry too, and is not an earlier one.
                if app.localUnlocked { PendingAccount.email(in: app) == nil ? Text("Your earlier account") : Text("Your Beebeeb account") }
            } footer: {
                if let p = field("Password"), !p.isEmpty { Text("Saved earlier. If you changed your password since, this one no longer works.").sectionText() }
            }
            if !app.localUnlocked {
            Section {
                BBLink { AccountView() } label: {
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
            }
            otherSections
            Section {
                Text(hasAccount
                     ? "This entry can't be deleted. It holds what you need to get back in."
                     : "This entry holds your 12 words, so it can't be deleted.")
                    .font(.footnote)
                    .foregroundStyle(t.textSecondary).listRowBackground(Color.clear).accessibilityIdentifier("entry-protected")
            }
            Section {
                Label("Encrypted on this device. Beebeeb can't read this item.", systemImage: "shield").font(.footnote)
                    .foregroundStyle(t.textSecondary).listRowBackground(Color.clear)
            }
        }
        .bbList(t).bbColumn()
        .navigationTitle(Text("Beebeeb Pass")).navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("beebeeb-account-screen")
        .remaskOnBackground { reveal = false; wordsShown = false; earlierShown = []; fieldsShown = [] }
        .identityGate($gate)
        .bbSheet(isPresented: $addWords) { AddWordsSheet().environmentObject(app).bbSheetSize() }
        .onAppear {
            // PI-A57-words: coming from "See your 12 words first", ask who you are once, as the Show tap does.
            // If the person cancels, the entry stays open with dots.
            guard SignOutWordsRequest.armed(for: itemId) else { return }
            SignOutWordsRequest.disarm()
            guard !wordsShown else { return }
            Task {
                try? await Task.sleep(nanoseconds: 350_000_000)
                if !wordsShown { authorize { wordsShown = true } }
            }
        }
    }
}
