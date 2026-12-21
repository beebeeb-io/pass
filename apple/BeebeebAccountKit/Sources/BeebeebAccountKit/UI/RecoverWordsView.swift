import SwiftUI

/// Trouble signing in (PI-K53), the 12 words (PI-K50, wrong words K51), then the new password.
/// One box per word; pasting the whole phrase into any box spreads it. Words and passwords are cleared as each step ends
/// and are never logged.
public struct RecoverWordsView: View {
    enum Stage: Equatable { case options, words, password, lost }

    let backend: any AuthBackend
    let onDone: () -> Void
    var onBack: (() -> Void)?
    var onOtherDevice: (() -> Void)?

    @Environment(\.theme) private var t
    @State private var stage: Stage
    @State private var email: String
    @State private var words: [String]
    @State private var password = ""
    @State private var busy = false
    @State private var issue: AuthIssue?
    @FocusState private var focus: Int?

    public init(backend: any AuthBackend, onDone: @escaping () -> Void, email: String = "", onBack: (() -> Void)? = nil,
                onOtherDevice: (() -> Void)? = nil) {
        self.init(backend: backend, onDone: onDone, email: email, onBack: onBack, onOtherDevice: onOtherDevice,
                  stage: .options, words: Array(repeating: "", count: 12), issue: nil)
    }

    init(backend: any AuthBackend, onDone: @escaping () -> Void, email: String, onBack: (() -> Void)?, onOtherDevice: (() -> Void)?,
         stage: Stage, words: [String], issue: AuthIssue?) {
        self.backend = backend; self.onDone = onDone; self.onBack = onBack; self.onOtherDevice = onOtherDevice
        _email = State(initialValue: email); _stage = State(initialValue: stage); _words = State(initialValue: words); _issue = State(initialValue: issue)
    }

    private var phrase: [String] { words.map { $0.trimmingCharacters(in: .whitespaces) } }
    private var complete: Bool { !phrase.contains(where: \.isEmpty) && !email.isEmpty }
    private var wrong: Bool { if case .wrongWords = issue { return true }; return false }
    private var flaggedWord: Int? { if case .wrongWords(let i) = issue, let i, (1...12).contains(i) { return i - 1 }; return nil }

    private func restore() {
        guard complete, !busy else { return }
        busy = true; issue = nil
        let e = email.trimmingCharacters(in: .whitespaces), w = phrase
        Task { @MainActor in
            do { try await backend.recoverStart(email: e, words: w); words = Array(repeating: "", count: 12); busy = false; stage = .password }
            catch { busy = false; issue = AuthIssue(error) }
        }
    }

    private func finish() {
        guard password.count >= backend.minLength, !busy else { return }
        busy = true; issue = nil
        let p = password
        Task { @MainActor in
            do { try await backend.recoverFinish(newPassword: p); password = ""; busy = false; onDone() }
            catch { busy = false; issue = AuthIssue(error) }
        }
    }

    private func back() {
        issue = nil
        switch stage {
        case .options: onBack?()
        case .words, .lost: stage = .options
        case .password: break
        }
    }

    private func spread(_ i: Int, _ v: String) {
        let parts = v.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
        let endsOpen = v.last?.isWhitespace == true
        if parts.count > 1 {
            let start = parts.count >= 12 ? 0 : i
            for (k, p) in parts.enumerated() where start + k < 12 { words[start + k] = p }
            focus = min(start + parts.count, 11)
        } else if let p = parts.first, endsOpen {
            words[i] = p; focus = min(i + 1, 11)
        } else {
            words[i] = parts.first ?? ""
        }
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            if stage != .password, stage == .options ? onBack != nil : true {
                AccBack(label: "Sign in", id: "recover-back", action: back)
            }
            switch stage {
            case .options: options
            case .words: wordsStep
            case .password: passwordStep
            case .lost: lostStep
            }
        }
        .padding(.horizontal, 20).padding(.top, Space.sm).padding(.bottom, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(t.bg)
    }

    // PI-K53
    private var options: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Trouble signing in?").font(.largeTitle.bold())
            Text("Choose the option that applies to you.").font(.body).foregroundStyle(t.textSecondary)
            card("key", "I have my master key", "The 12 words from account setup. Use them to set a new password.") {
                AccPrimaryButton(title: "Use my master key", id: "use-master-key") { stage = .words }.frame(minHeight: 36)
            }
            if let onOtherDevice {
                card("iphone", "I have another device signed in", "Approve this iPhone from a signed-in device. No master key needed.") {
                    Button(action: onOtherDevice) { Text("Sign in with another device").font(.headline).frame(maxWidth: .infinity) }
                        .buttonStyle(OptionButtonStyle(t: t)).accessibilityIdentifier("recover-other-device")
                }
            }
            card("xmark", "I have neither", "We'll explain what that means for your data.") {
                Button { stage = .lost } label: { Text("Show my options").font(.headline).frame(maxWidth: .infinity) }
                    .buttonStyle(OptionButtonStyle(t: t)).accessibilityIdentifier("recover-neither")
            }
        }
    }

    private func card<C: View>(_ icon: String, _ title: LocalizedStringKey, _ text: LocalizedStringKey, @ViewBuilder _ action: () -> C) -> some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Label(title, systemImage: icon).font(.headline)
            Text(text).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            action()
        }
        .padding(Space.lg).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    // PI-K50 / K51
    private var wordsStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Set up this device").font(.largeTitle.bold())
            Text("Enter your master key: the 12 words from account setup. Paste all 12 into any box.")
                .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            if wrong { AccBanner(icon: "exclamationmark.circle", title: "These words don't match your master key", text: "Check them against what you saved. Nothing was restored.", red: true).accessibilityIdentifier("words-wrong") }
            if issue == .offline { AccBanner(icon: "icloud.slash", title: "You're offline", text: "Connect to continue. Nothing was sent.") }
            if let line = issue?.line, !wrong { Text(line).font(.footnote).foregroundStyle(t.redText) }
            AccField(label: "Email", icon: "envelope", text: $email, id: "email", keyboard: .emailAddress, contentType: .username)
            VStack(spacing: 8) {
                ForEach(0..<4, id: \.self) { row in
                    HStack(spacing: 8) { ForEach(0..<3, id: \.self) { col in box(row * 3 + col) } }
                }
            }
            Spacer(minLength: 0)
            AccPrimaryButton(title: "Restore keys", systemImage: "key", busy: busy, id: "recover", action: restore).disabled(!complete || busy)
            Button("I've lost my master key") { stage = .lost }
                .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity).accessibilityIdentifier("lost-phrase")
        }
        .task { try? await Task.sleep(for: .milliseconds(350)); if focus == nil, stage == .words, !email.isEmpty { focus = 0 } }
    }

    private func box(_ i: Int) -> some View {
        let flagged = flaggedWord == i
        return HStack(spacing: Space.sm) {
            Text("\(i + 1)").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(minWidth: 14, alignment: .leading)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.system(.subheadline, design: .monospaced)).focused($focus, equals: i)
                .textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(i == 11 ? .go : .next)
                .onSubmit { if i == 11 { restore() } else { focus = i + 1 } }
                .accessibilityLabel(Text("Word \(i + 1)")).accessibilityIdentifier("word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(maxWidth: .infinity, minHeight: 40)
        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.lg))
        .overlay(RoundedRectangle(cornerRadius: Radius.lg)
            .stroke(flagged ? t.errorOutline : focus == i ? t.accentDeep : t.cardBorder, lineWidth: flagged || focus == i ? 1.5 : 0.5))
    }

    private var passwordStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Choose a new password").font(.largeTitle.bold())
            Text("Your words are right. Pick a new password of at least \(backend.minLength) characters.")
                .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            AccField(label: "New password", icon: "lock", text: $password, secure: true, id: "new-password", contentType: .newPassword, onSubmit: finish)
            if let line = issue?.line { Text(line).font(.footnote).foregroundStyle(t.redText) }
            Spacer(minLength: 0)
            AccPrimaryButton(title: "Set password", busy: busy, id: "set-password", action: finish).disabled(password.count < backend.minLength || busy)
        }
    }

    private var lostStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Without your master key").font(.largeTitle.bold())
            Text("Beebeeb can't read your files, so we can't reset the keys for you. If you have no master key and no signed-in device, your encrypted data can't be opened. Check where you saved the 12 words, or sign in on a device that still has access.")
                .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// PI-K53's secondary buttons: page-paper fill (darker than the card in dark), hairline, as tall as the amber button.
private struct OptionButtonStyle: ButtonStyle {
    let t: AccountKitTheme
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(t.text)
            .frame(maxWidth: .infinity, minHeight: 50)
            .background(t.bg, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            .opacity(configuration.isPressed ? 0.6 : 1)
            .contentShape(RoundedRectangle(cornerRadius: Radius.xl))
    }
}
