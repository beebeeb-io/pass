import BeebeebWide
import SwiftUI

/// Setup step 5 of 6 (PI-B01): the question, yes suggested. A yes is remembered even when iCloud is signed out; setup goes on.
struct BackupAskView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t

    private func yes() {
        // The words were ticked in step 1, which setup never stored.
        guard BackupTurnOn.wordsJustConfirmed(app) else { return }
        BackupEngine.shared.answer(true)
        app.localSetupBack(to: .importFiles)
    }

    private func no() {
        BackupEngine.shared.answer(false)
        app.localSetupBack(to: .importFiles)
    }

    private var backLabel: String { String(localized: "AutoFill") }
    private var sub: String { String(localized: "If this \(BBDevice.word) is lost or breaks, open your vault on a new one.") }

    private func goBack() { app.localSetupBack(to: .autofill) }

    var body: some View {
        ByWindow { blockPage } phone: { phonePage }
    }

    private var header: some View {
        LocalHeader(lit: 5, name: String(localized: "Backup", comment: "Offline setup: name of step 5"))
    }

    private var titleView: some View {
        ScreenTitle(title: String(localized: "Back up to iCloud?"), sub: sub)
    }

    private var facts: some View { BackupFacts() }
    private var footnote: some View { BackupFootnote() }
    private var errorLine: some View { ErrorLine(text: app.error) }
    private var answers: some View { BackupAnswers(yes: yes, no: no) }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: backLabel, go: goBack)) {
            header.blockPart(.head)
            titleView.blockPart(.head)
            facts.blockPart(.aside)
            footnote
            errorLine
            answers
        }
    }

    private var phonePage: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                header
                titleView
                facts
                footnote
                errorLine
            }
            .padding(.horizontal, 20).padding(.bottom, 12)
        }
        .scrollBounceBehavior(.basedOnSize)
        .safeAreaInset(edge: .bottom) {
            answers.padding(.horizontal, 20).padding(.bottom, 12)
        }
        .localNav(back: backLabel, id: "backup-back", action: goBack)
    }
}

/// Title, lead line, the three facts and the footnote, shared by PI-B01 and PI-B02.
private struct BackupQuestion: View {
    let sub: String
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            ScreenTitle(title: String(localized: "Back up to iCloud?"), sub: sub)
            BackupFacts()
            BackupFootnote()
        }
    }
}

private struct BackupFacts: View {
    @Environment(\.theme) private var t

    private func fact(_ icon: String, _ title: LocalizedStringKey, _ line: LocalizedStringKey, turn: Double = 0) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).rotationEffect(.degrees(turn)).font(.title3.weight(.light))
                .foregroundStyle(t.textSecondary).frame(width: 28).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.body)
                Text(line).font(.callout).foregroundStyle(t.textTertiary)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .accessibilityElement(children: .combine)
    }

    var body: some View {
        VStack(spacing: 0) {
            fact("lock", "Encrypted on this \(BBDevice.word) first", "Only then does it go to iCloud.")
            Divider().padding(.leading, 58)
            fact("cloud", "Apple can't open it", "Neither can Beebeeb.")
            Divider().padding(.leading, 58)
            fact("key.horizontal", "Only your 12 words open it", "Without them nobody can. Beebeeb can't help.", turn: -45)
        }
        .card(t)
    }
}

private struct BackupFootnote: View {
    @Environment(\.theme) private var t
    var body: some View {
        Text("iCloud is Apple's, not ours. Change this in Settings.").font(.footnote).foregroundStyle(t.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

private struct BackupAnswers: View {
    let yes: () -> Void
    let no: () -> Void
    var body: some View {
        VStack(spacing: 6) {
            PrimaryButton(title: String(localized: "Back up to iCloud"), id: "backup-yes", action: yes)
            TextAction(title: String(localized: "Not now"), id: "backup-not-now", action: no)
        }
    }
}

/// The 12 words on screen, held only while they are shown.
private struct ShownWords: Identifiable {
    let id = UUID()
    let words: [String]
}

/// The one path that turns the backup on, words check included: words not marked as saved are shown first
/// (identity gate, then PI-K10 with the tick). Leaving that screen leaves the backup off (`onDone(false)`).
/// Cancelling the identity gate, or the app going to the background, changes nothing and calls nothing.
struct BackupTurnOn: ViewModifier {
    @Binding var request: Bool
    var onDone: (Bool) -> Void
    @EnvironmentObject private var app: AppModel
    @State private var gate: IdentityRequest?
    @State private var shown: ShownWords?
    @State private var error: String?

    func body(content: Content) -> some View {
        content
            .onChange(of: request) { _, r in
                if r { request = false; start() }
            }
            .identityGate($gate)
            .fullScreenCover(item: $shown) { s in
                Themed {
                    LocalMasterKeyView(words: s.words, step: nil, back: String(localized: "Back"),
                                       onBack: { shown = nil; onDone(false) }, onSaved: saved, accountError: error)
                }
                .environmentObject(app)
                .remaskOnBackground { shown = nil }
            }
    }

    private func start() {
        guard app.localUnlocked else { onDone(false); return }
        if app.session.localPhraseSaved() { turnOn(); return }
        gate = .destructive("reauth-backup-words", title: String(localized: "Master key"),
                            reason: String(localized: "Show your master key", comment: "Face ID prompt reason")) { _ in
            do {
                error = nil
                shown = ShownWords(words: try app.session.localPhraseWords())
            } catch {
                app.error = AppModel.message(error)
                onDone(false)
            }
        }
    }

    private func saved() {
        do { try app.session.localMarkPhraseSaved() }
        catch { self.error = AppModel.message(error); return }
        shown = nil
        turnOn()
    }

    private func turnOn() {
        BackupEngine.shared.answer(true)
        onDone(true)
    }

    /// The words were typed or ticked a moment ago: they are marked as saved, so no screen is needed. False (with
    /// `app.error` set) when the mark could not be written.
    @discardableResult
    @MainActor static func wordsJustConfirmed(_ app: AppModel) -> Bool {
        do { try app.session.localMarkPhraseSaved(); return true }
        catch { app.error = AppModel.message(error); return false }
    }
}

/// PI-B02: asked once over the open vault. "Not now" and a swipe are a no; a lock is neither, so it is asked again.
private struct BackupAskHost: ViewModifier {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var engine = BackupEngine.shared
    @State private var asking = false

    private var due: Bool { engine.needsAsk && app.stage == .unlocked && app.localUnlocked }

    func body(content: Content) -> some View {
        content
            .onChange(of: due, initial: true) { _, d in asking = d }
            .sheet(isPresented: $asking, onDismiss: dismissed) {
                Themed { BackupAskSheet(close: { asking = false }) }.environmentObject(app).bbSheetSize()
            }
    }

    private func dismissed() {
        // Only a person's own dismissal is a no: after a yes `needsAsk` is false, after a lock the stage has changed.
        if engine.needsAsk, app.stage == .unlocked { engine.answer(false) }
    }
}

private struct BackupAskSheet: View {
    @Environment(\.theme) private var t
    let close: () -> Void
    @State private var turnOn = false
    @State private var height: CGFloat = 540

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                BackupQuestion(sub: String(localized: "Pass doesn't back up your vault yet. With a backup, you can open it on a new iPhone."))
                BackupAnswers(yes: { turnOn = true }, no: close).padding(.top, Space.lg)
            }
            .padding(.horizontal, 20).padding(.top, 36).padding(.bottom, 4)
            .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { height = $0 }
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.visible)
        .bbSheet(t)
        .backupTurnOn($turnOn) { on in
            // Left at the words screen: asked and not turned on. It does not come back; Settings can still turn it on.
            if !on { BackupEngine.shared.answer(false) }
            close()
        }
    }
}

extension View {
    /// Set `request` to turn the backup on; shows the words with the tick first when they are not marked as saved.
    func backupTurnOn(_ request: Binding<Bool>, onDone: @escaping (Bool) -> Void = { _ in }) -> some View {
        modifier(BackupTurnOn(request: request, onDone: onDone))
    }

    /// Attach once at the app root: the once-only question sheet for an existing vault (PI-B02).
    func backupAskHost() -> some View { modifier(BackupAskHost()) }
}
