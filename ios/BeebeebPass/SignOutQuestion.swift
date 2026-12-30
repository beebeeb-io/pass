import BeebeebWide
import SwiftUI

/// PI-A57-words: the question before signing out. The line opens the Beebeeb Pass entry with its 12 words; nobody is signed out.
/// Shown only for an account whose vault is open and whose entry holds the words, also when its session ended. Otherwise the question stays as it was.
@MainActor
enum SignOutWords {
    /// The entry when it holds the words. Reads the key entry off the main thread so the line is there before the question opens.
    static func entry(app: AppModel) async -> VaultItem? {
        guard app.stage == .unlocked, !app.localUnlocked else { return nil }
        if app.readOnly || app.sessionEnded { return held(app) }   // the server answers nothing any more: what is on this iPhone
        let s = app.session
        let info = await Task.detached(priority: .userInitiated) { try? s.keyEntry() }.value
        guard let info else { return held(app) }   // no pull in offline or without a network: what is on screen
        guard info.hasWords else { return nil }
        let row = app.items.first { $0.id == info.itemId } ?? VaultIndex.shared.all.first { $0.id == info.itemId }
        return row.flatMap { EntryWords.of($0.item).isEmpty ? nil : $0 } ?? held(app)   // the page it opens shows this row
    }

    /// The entry with the 12 words as it stands on this iPhone, in any vault of one's own. No request.
    static func held(_ app: AppModel) -> VaultItem? { app.ownEntries.first { !EntryWords.of($0.item).isEmpty } }
}

/// One-shot hand-off from the line to AccountEntryView: the entry asks for Face ID or the password on appear, once.
@MainActor
enum SignOutWordsRequest {
    private static var pending: String?
    static func arm(_ itemId: String) { pending = itemId }
    static func armed(for itemId: String) -> Bool { pending == itemId }
    static func disarm() { pending = nil }
}

/// The quiet underlined line under the sentence, at the size of the sentence. Its tap area is 44 pt without moving what is drawn.
struct SignOutWordsLink: View {
    @Environment(\.theme) private var t
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Text("See your 12 words first")
                .font(.body)
                .foregroundStyle(t.text)
                .underline()
                .frame(minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
                .padding(.vertical, -11)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("sign-out-see-words")
    }
}

/// PI-A57-words: Pass's own card at the bottom, because a system alert cannot hold the line under its sentence.
/// Same title and text, the line close to the sentence, then Cancel and Sign out side by side.
struct SignOutQuestionCard: View {
    @Environment(\.theme) private var t
    @Environment(\.bbWidth) private var width
    let title: String
    let text: String
    let note: String?
    let confirmTitle: String
    let onSeeWords: () -> Void
    let onCancel: () -> Void
    let onConfirm: () -> Void

    var body: some View {
        ZStack(alignment: .bottom) {
            Color.black.opacity(0.3).ignoresSafeArea().accessibilityHidden(true)
            ViewThatFits(in: .vertical) {
                card
                ScrollView { card }
            }
            .background(t.surface, in: RoundedRectangle(cornerRadius: 30))
            .overlay(RoundedRectangle(cornerRadius: 30).stroke(t.cardBorder, lineWidth: 0.5))
            .padding(.horizontal, 12).padding(.bottom, 8)
            .frame(maxWidth: width == .narrow ? nil : 560)
        }
        .onAppear { PassKeys.asking = true }.onDisappear { PassKeys.asking = false }
        .accessibilityAddTraits(.isModal)
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            VStack(alignment: .leading, spacing: 6) {
                Text(verbatim: title).font(.title2.weight(.bold)).foregroundStyle(t.text)
                    .accessibilityAddTraits(.isHeader)
                Text(verbatim: text).font(.body).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                if let note {
                    Text(verbatim: note).font(.body).foregroundStyle(t.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("sign-out-unsaved")
                }
                SignOutWordsLink(action: onSeeWords)
            }
            HStack(spacing: Space.md) {
                QuietButton(title: String(localized: "Cancel"), id: "security-confirm-cancel", action: onCancel).keyboardShortcut(.cancelAction)
                Button(action: onConfirm) { Text(verbatim: confirmTitle) }
                    .buttonStyle(.mainDanger)
                    .accessibilityIdentifier("security-confirm-confirm")
            }
        }
        .padding(20)
    }
}
