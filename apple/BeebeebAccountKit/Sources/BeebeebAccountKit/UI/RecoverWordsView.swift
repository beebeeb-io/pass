import BeebeebWide
import SwiftUI

/// Why the new password was not accepted. Every line says whether the password changed; `unsure` is the one case nobody knows yet.
enum PasswordTrouble: Equatable, CaseIterable {
    case offline, breached, short, unchecked, rateLimited, unsure, other

    init(_ error: Error) {
        let c = ((error as? AccountKitError)?.code ?? "").lowercased()
        self = switch c {
        case "network": .offline
        case "password_breached": .breached
        case "weak_password": .short
        case "breach_check_failed": .unchecked
        case "rate_limited": .rateLimited
        case "recovery_unsure": .unsure
        default: .other
        }
    }

    var title: LocalizedStringKey {
        switch self {
        case .offline: "You're offline"
        case .breached: "This password is in a data breach"
        case .short: "This password is too short"
        case .unchecked: "We couldn't check this password"
        case .rateLimited: "Too many tries"
        case .unsure: "We lost the connection"
        case .other: "Something went wrong"
        }
    }

    var text: LocalizedStringKey {
        switch self {
        case .offline: "Your password was not changed. Connect and try again."
        case .breached: "Choose another one. Your password was not changed."
        case .short: "Make it longer. Your password was not changed."
        case .unchecked: "Your password was not changed. Try again in a moment."
        case .rateLimited: "Your password was not changed. Wait an hour, then try again."
        case .unsure: "Your password may have changed already. Connect and check again to find out."
        case .other: "Your password was not changed. Try again."
        }
    }
}

/// Trouble signing in (PI-K53), the email and 12 words (PI-K55, wrong words K56), the new password (PI-K57), the two-step code
/// when the account has one (PI-A26), then "Password updated" (PI-A50).
/// One box per word; pasting all 12 into any box spreads it. Words and passwords are cleared as each step ends
/// and are never logged.
public struct RecoverWordsView: View {
    /// `changed`: the new password works but this recovery could not open the vault with it.
    enum Stage: Equatable { case options, words, password, code, done, changed, lost }

    /// Where Back goes. `nil`: this step has no Back of its own (the first one leaves the screen, the ending ones have a button).
    static func before(_ s: Stage) -> Stage? {
        switch s {
        case .words, .lost: .options
        case .password: .words
        case .code: .changed
        case .options, .done, .changed: nil
        }
    }

    let backend: any AuthBackend
    let onDone: () -> Void
    var onBack: (() -> Void)?
    var onOtherDevice: (() -> Void)?
    /// The app these screens are in, named in the last step.
    let appName: String

    @Environment(\.theme) private var t
    @State private var stage: Stage
    @State private var email: String
    @State private var words: [String]
    @State private var password = ""
    @State private var again = ""
    @State private var busy = false
    @State private var issue: AuthIssue?
    @State private var trouble: PasswordTrouble?
    /// Boxes 0...11, then the two password fields.
    @FocusState private var focus: Int?
    private static let newField = 12, againField = 13

    public init(backend: any AuthBackend, onDone: @escaping () -> Void, email: String = "", onBack: (() -> Void)? = nil,
                onOtherDevice: (() -> Void)? = nil, appName: String = "Pass") {
        self.init(backend: backend, onDone: onDone, email: email, onBack: onBack, onOtherDevice: onOtherDevice,
                  stage: .options, words: Array(repeating: "", count: 12), issue: nil, trouble: nil, password: "", appName: appName)
    }

    init(backend: any AuthBackend, onDone: @escaping () -> Void, email: String, onBack: (() -> Void)?, onOtherDevice: (() -> Void)?,
         stage: Stage, words: [String], issue: AuthIssue?, trouble: PasswordTrouble? = nil, password: String = "",
         appName: String = "Pass") {
        self.backend = backend; self.onDone = onDone; self.onBack = onBack; self.onOtherDevice = onOtherDevice; self.appName = appName
        _email = State(initialValue: email); _stage = State(initialValue: stage); _words = State(initialValue: words); _issue = State(initialValue: issue)
        _trouble = State(initialValue: trouble); _password = State(initialValue: password); _again = State(initialValue: password)
    }

    private var phrase: [String] { words.map { $0.trimmingCharacters(in: .whitespaces) } }
    private var complete: Bool { !phrase.contains(where: \.isEmpty) && !email.isEmpty }
    private var wrong: Bool { if case .wrongWords = issue { return true }; return false }
    private var flaggedWord: Int? { if case .wrongWords(let i) = issue, let i, (1...12).contains(i) { return i - 1 }; return nil }

    private func restore() {
        guard complete, !busy else { return }
        busy = true; issue = nil; focus = nil
        let e = email.trimmingCharacters(in: .whitespaces), w = phrase
        Task { @MainActor in
            do { try await backend.recoverStart(email: e, words: w); words = Array(repeating: "", count: 12); busy = false; stage = .password }
            catch { busy = false; issue = AuthIssue(error) }
        }
    }

    private var ready: Bool { password.count >= backend.minLength && again == password }

    private func finish() {
        guard ready, !busy else { return }
        busy = true; trouble = nil; focus = nil
        let p = password
        Task { @MainActor in
            do { try await backend.recoverFinish(newPassword: p); end(.done) }
            catch {
                switch (error as? AccountKitError)?.code {
                case "second_factor_required": end(.code)
                case "password_changed": end(.changed)
                default: busy = false; trouble = PasswordTrouble(error)
                }
            }
        }
    }

    /// The password is changed: nothing typed stays.
    private func end(_ s: Stage) {
        password = ""; again = ""; busy = false; stage = s
        if s == .changed { Task { await backend.recoverCancel() } }
    }

    private func back() {
        issue = nil; trouble = nil
        guard let to = Self.before(stage) else { onBack?(); return }
        // The words were accepted: leaving forgets them, and a next try starts with them again.
        if stage == .password || stage == .code { password = ""; again = ""; Task { await backend.recoverCancel() } }
        stage = to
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

    /// Where a field stands in the scroll view: the rows of boxes have number ids of their own.
    private static func place(_ field: Int) -> String { "field-\(field)" }

    /// Keeps the field with the keyboard free of the button, a turn later so the new layout is there.
    private func show(_ scroll: ScrollViewProxy) {
        Task { @MainActor in
            guard let focus else { return }
            withAnimation { scroll.scrollTo(Self.place(focus), anchor: .center) }
        }
    }

    public var body: some View {
        #if os(iOS)
        // The code step chooses its own form: what is typed stands in it.
        if stage == .code { code } else { ByWindow { blockPage } phone: { phonePage } }
        #else
        phonePage
        #endif
    }

    private var hasBack: Bool { Self.before(stage) != nil || (stage == .options && onBack != nil) }

    private var backLabel: String {
        switch stage {
        case .options: String(localized: "Sign in")
        case .password: String(localized: "Back")
        default: String(localized: "Recovery options")
        }
    }

    /// The way back, in the bar; none while something runs.
    private var wayBack: (@MainActor () -> Void)? {
        guard hasBack, !busy else { return nil }
        return { back() }
    }

    #if os(iOS)
    /// The same parts in a large window, as one block.
    private var blockPage: some View {
        NavigationStack {
            ScrollViewReader { scroll in
                BlockPage(ground: t.bg, back: wayBack, backLabel: backLabel) {
                    switch stage {
                    case .options:
                        Text("Trouble signing in?").font(.largeTitle.bold()).blockPart(.head)
                        Text("Choose the option that applies to you.").font(.body).foregroundStyle(t.textSecondary).blockPart(.head)
                        cards
                    case .words:
                        heading("Recover with your master key", "Enter your email and your master key (12 words).").blockPart(.head)
                        wordsFields
                            .task { try? await Task.sleep(for: .milliseconds(350)); if focus == nil, stage == .words, !email.isEmpty { focus = 0 } }
                    case .password:
                        heading("Set a new password", "Your master key was verified. Choose a strong password for your account.").blockPart(.head)
                        passwordFields
                    case .done:
                        phoneEnding("Password updated", "Your vault is unlocked with your new password. Your files are unchanged. Other devices were signed out.", top: false).blockPart(.head)
                    case .changed:
                        phoneEnding("Password updated", "Sign in with your new password to open \(appName). Your files are unchanged. Other devices were signed out.", top: false).blockPart(.head)
                    case .lost:
                        lostTitle.blockPart(.head)
                        lostContent
                    case .code: EmptyView()
                    }
                    actions(inBlock: true)
                }
                // Less room: the keyboard came up after the focus did.
                .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.bottom } action: { _ in show(scroll) }
                .onChange(of: focus) { show(scroll) }
                .onChange(of: password) { if trouble != .unsure { trouble = nil } }
                .id(stage)   // each step starts at its top
            }
        }
    }
    #endif

    private var phonePage: some View {
        Group {
            if stage == .code {
                BeebeebAccountKit.SecondFactorView(backend: backend, onDone: { stage = .done }, onBack: back)
            } else {
                ScrollViewReader { scroll in
                    ScrollView {
                        VStack(alignment: .leading, spacing: Space.md) {
                            switch stage {
                            case .options: phoneOptions
                            case .words: phoneWordsStep
                            case .password: phonePasswordStep
                            case .done: phoneEnding("Password updated", "Your vault is unlocked with your new password. Your files are unchanged. Other devices were signed out.")
                            case .changed: phoneEnding("Password updated", "Sign in with your new password to open \(appName). Your files are unchanged. Other devices were signed out.")
                            case .lost: phoneLostStep
                            case .code: EmptyView()
                            }
                        }
                        .padding(.horizontal, 20).padding(.top, Space.sm).padding(.bottom, Space.sm)
                        .frame(maxWidth: .infinity, alignment: .top)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    // Less room: the keyboard came up after the focus did.
                    .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.bottom } action: { _ in show(scroll) }
                    .onChange(of: focus) { show(scroll) }
                }
                .safeAreaInset(edge: .top, spacing: 0) { header }
                .safeAreaInset(edge: .bottom, spacing: 0) { footer }
            }
        }
        .background(t.bg)
    }

    private var code: some View {
        BeebeebAccountKit.SecondFactorView(backend: backend, onDone: { stage = .done }, onBack: back)
    }

    // MARK: phone page pieces

    /// Back stays under the status bar while the step scrolls.
    @ViewBuilder private var header: some View {
        if hasBack {
            AccBack(label: stage == .options ? "Sign in" : stage == .password ? "Back" : "Recovery options", id: "recover-back", action: back)
                .disabled(busy)
                .padding(.horizontal, 20).padding(.top, Space.sm).padding(.bottom, Space.xs)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(t.bg)
        }
    }

    /// The step's button, above the keyboard while it is up.
    private var footer: some View {
        VStack(spacing: Space.xs) {
            actions(inBlock: false)
        }
        .padding(.horizontal, 20).padding(.top, Space.sm).padding(.bottom, 12)
        .background(t.bg)
    }

    @ViewBuilder private func actions(inBlock: Bool) -> some View {
        switch stage {
        case .words:
            AccPrimaryButton(title: "Verify master key", systemImage: "key", busy: busy, id: "recover", action: restore).disabled(!complete || busy)
            // The keyboard leaves room for one button above it. In a block no button stays above it.
            if focus == nil || inBlock {
                Button { stage = .lost } label: { Text("I don't have it").font(.headline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity, minHeight: 44) }
                    .disabled(busy).accessibilityIdentifier("lost-phrase")
            }
        case .password:
            AccPrimaryButton(title: trouble == .unsure ? "Check again" : "Set new password", busy: busy, id: "set-password", action: finish).disabled(!ready || busy)
        case .done:
            AccPrimaryButton(title: "Continue to \(appName)", id: "recover-continue") { Task { await backend.recoverOpen(); onDone() } }
        case .changed:
            AccPrimaryButton(title: "Sign in", id: "recover-sign-in") { onBack?() }
        case .lost:
            AccPrimaryButton(title: "Back to recovery options", outlined: true, minHeight: 50, id: "recover-options", action: back)
        case .options, .code: EmptyView()
        }
    }

    // PI-K53
    private var phoneOptions: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Trouble signing in?").font(.largeTitle.bold())
            Text("Choose the option that applies to you.").font(.body).foregroundStyle(t.textSecondary)
            cards
        }
    }

    @ViewBuilder private var cards: some View {
        card("key", "I have my master key", "The 12 words from account setup. Use them to set a new password.") {
            AccPrimaryButton(title: "Use my master key", id: "use-master-key") { stage = .words }.frame(minHeight: 36)
        }
        if let onOtherDevice {
            card("iphone", "I have another device signed in", "Approve this \(BBDevice.word) from a signed-in device. No master key needed.") {
                Button(action: onOtherDevice) { Text("Sign in with another device").font(.headline).frame(maxWidth: .infinity) }
                    .buttonStyle(OptionButtonStyle(t: t)).accessibilityIdentifier("recover-other-device")
            }
        }
        card("xmark", "I have neither", "We'll explain what that means for your data.") {
            Button { stage = .lost } label: { Text("Show my options").font(.headline).frame(maxWidth: .infinity) }
                .buttonStyle(OptionButtonStyle(t: t)).accessibilityIdentifier("recover-neither")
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

    // PI-K55 / K56
    private var phoneWordsStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            heading("Recover with your master key", "Enter your email and your master key (12 words).")
            wordsFields
        }
        .task { try? await Task.sleep(for: .milliseconds(350)); if focus == nil, stage == .words, !email.isEmpty { focus = 0 } }
    }

    @ViewBuilder private var wordsFields: some View {
        if wrong { AccBanner(icon: "info.circle", title: "These words don't match your master key", text: "Check them against what you saved. Nothing was changed, and your password is as it was.", red: true).accessibilityIdentifier("words-wrong") }
        if issue == .offline { AccBanner(icon: "icloud.slash", title: "You're offline", text: "Connect to continue. Nothing was sent.") }
        if issue == .rateLimited { AccBanner(icon: "info.circle", title: "Too many tries", text: "Wait an hour, then try again. Nothing was changed.", red: true) }
        else if issue != nil, !wrong, issue != .offline { AccBanner(icon: "info.circle", title: "Something went wrong", text: "Check your email address and try again. Nothing was changed.", red: true) }
        AccField(label: "Email", icon: "envelope", text: $email, id: "email", keyboard: .emailAddress, contentType: .username)
        VStack(spacing: 8) {
            ForEach(0..<4, id: \.self) { row in
                HStack(spacing: 8) { ForEach(0..<3, id: \.self) { col in phoneBox(row * 3 + col) } }
            }
        }
    }

    private func phoneBox(_ i: Int) -> some View {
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
        .background(focus == i ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.lg))
        .overlay(RoundedRectangle(cornerRadius: Radius.lg)
            .stroke(flagged ? t.errorOutline : focus == i ? t.accentDeep : t.cardBorder, lineWidth: flagged || focus == i ? 1.5 : 0.5))
        .id(Self.place(i))
    }

    private func heading(_ title: LocalizedStringKey, _ text: LocalizedStringKey) -> some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text(title).font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
            Text(text).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    private var level: Int { SignUpFlowView.strength(password, min: backend.minLength) }

    // PI-K57
    private var phonePasswordStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            heading("Set a new password", "Your master key was verified. Choose a strong password for your account.")
            passwordFields
        }
        .onChange(of: password) { if trouble != .unsure { trouble = nil } }
    }

    @ViewBuilder private var passwordFields: some View {
        if let trouble {
            AccBanner(icon: trouble == .offline || trouble == .unsure ? "icloud.slash" : "info.circle", title: trouble.title, text: trouble.text, red: trouble != .offline)
                .accessibilityIdentifier("password-trouble")
        }
        // Unsure: only the password that was sent can tell whether it arrived.
        Group {
            VStack(alignment: .leading, spacing: Space.sm) {
                PhonePasswordBox(label: "New password", text: $password, focused: focus == Self.newField, id: "new-password", onSubmit: { focus = Self.againField })
                    .focused($focus, equals: Self.newField).id(Self.place(Self.newField))
                phoneMeter
            }
            PhonePasswordBox(label: "Confirm password", text: $again, flagged: !again.isEmpty && again != password, focused: focus == Self.againField,
                             id: "new-password-again", onSubmit: finish)
                .focused($focus, equals: Self.againField).id(Self.place(Self.againField))
        }
        .disabled(busy || trouble == .unsure)
        if !again.isEmpty, again != password {
            Text("The two passwords differ.").font(.footnote).foregroundStyle(t.redText).padding(.leading, Space.xs).accessibilityIdentifier("password-differ")
        }
    }

    private var phoneMeter: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.sm) { phoneMeterBars; phoneMeterLine.fixedSize() }
            VStack(alignment: .leading, spacing: Space.sm) { phoneMeterBars; phoneMeterLine.fixedSize(horizontal: false, vertical: true) }
        }
        .padding(.horizontal, 2)
    }

    private var phoneMeterBars: some View { HStack(spacing: Space.xs) { ForEach(0..<4, id: \.self) { i in Capsule().fill(i < level ? (level <= 1 ? t.red : level == 2 ? t.accent : t.green) : t.separatorStrong).frame(height: 4) } } }

    @ViewBuilder private var phoneMeterLine: some View {
        if !password.isEmpty {
            let missing = backend.minLength - password.count
            Group {
                if missing > 0 { Text("\(missing) more characters") }
                else { Text(level == 2 ? "Fair." : level == 3 ? "Good." : "Strong.") }
            }
            .font(.footnote).foregroundStyle(t.textTertiary).accessibilityIdentifier("password-strength")
        }
    }

    private func phoneEnding(_ title: LocalizedStringKey, _ text: LocalizedStringKey, top: Bool = true) -> some View {
        VStack(spacing: Space.sm) {
            Image(systemName: "checkmark").font(.system(size: 28, weight: .medium)).foregroundStyle(t.green)
                .frame(width: 72, height: 72).background(t.greenTint, in: RoundedRectangle(cornerRadius: 20))
                .padding(.top, top ? 134 : 0).padding(.bottom, Space.md).accessibilityHidden(true)
            Text(title).font(.largeTitle.bold()).accessibilityIdentifier("recover-updated")
            Text(text).font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity)
    }

    private var phoneLostStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            lostTitle
            lostContent
        }
    }

    private var lostTitle: some View {
        Text("We cannot recover your account").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader).accessibilityIdentifier("recover-lost")
    }

    @ViewBuilder private var lostContent: some View {
        AccBanner(icon: "shield", title: "Beebeeb is zero-knowledge by design",
                  text: "We never see your password or your encryption keys. Without your master key or a signed-in device, we have no way to restore access to your data.", deeper: true)
            .blockPart(.aside)
        Text("Your files are encrypted with keys only you hold. Even with a court order we could not hand over your data in readable form.")
            .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        VStack(alignment: .leading, spacing: Space.sm) {
            Text("What we can still do").font(.headline).accessibilityAddTraits(.isHeader)
            Text("We can't decrypt your files or reset your vault. We can help you close the account, confirm what was stored, and answer billing questions.")
                .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            if let mail = URL(string: "mailto:support@beebeeb.io") {
                Link(destination: mail) {
                    HStack(spacing: Space.sm) {
                        Image(systemName: "envelope").font(.subheadline).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                        Text(verbatim: "support@beebeeb.io").font(.body).underline().foregroundStyle(t.text)
                    }
                    .padding(.vertical, 11).contentShape(Rectangle()).padding(.vertical, -11)
                }.accessibilityIdentifier("recover-support")
            }
            Text("Include the account email. Never send us your master key: it is useless to us and dangerous to send.")
                .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// PI-K57: a password field in the box of the sign-up fields: white with the amber ring while it has the keyboard.
private struct PhonePasswordBox: View {
    @Environment(\.theme) private var t
    let label: LocalizedStringKey
    @Binding var text: String
    var flagged = false
    let focused: Bool
    let id: String
    let onSubmit: () -> Void
    @State private var reveal = false
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote).foregroundStyle(t.textSecondary).padding(.leading, Space.xs)
            FieldBox(failed: flagged, focused: focused, content: HStack(spacing: Space.md) {
                Image(systemName: "lock").font(.subheadline).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                Group {
                    if reveal { TextField("", text: $text) } else { SecureField("", text: $text) }
                }
                .textContentType(.newPassword).textInputAutocapitalization(.never).autocorrectionDisabled()
                .submitLabel(.go).onSubmit(onSubmit).tint(t.accentDeep).padding(.vertical, Space.sm)
                .accessibilityIdentifier(id).accessibilityLabel(Text(label))
                Button { reveal.toggle() } label: {
                    Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                        .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                }.accessibilityLabel(reveal ? "Hide" : "Show")
            }.padding(.leading, 14))
        }
    }
}

/// PI-K53's secondary buttons: page-paper fill (darker than the card in dark), hairline, as tall and as round as the amber button.
private struct OptionButtonStyle: ButtonStyle {
    let t: AccountKitTheme
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(t.text)
            .frame(maxWidth: .infinity, minHeight: 50)
            .background(t.bg, in: RoundedRectangle(cornerRadius: Radius.main))
            .overlay(RoundedRectangle(cornerRadius: Radius.main).stroke(t.cardBorder, lineWidth: 0.5))
            .opacity(configuration.isPressed ? 0.6 : 1)
            .contentShape(RoundedRectangle(cornerRadius: Radius.main))
    }
}
