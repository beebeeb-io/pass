import SwiftUI
import UniformTypeIdentifiers

/// Auth screens that go back: the system toolbar back button inside the screen's own NavigationStack.
private struct AuthBack: ViewModifier {
    let label: String
    let id: String
    let action: () -> Void
    func body(content: Content) -> some View {
        NavigationStack {
            content.navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button(action: action) { Label(label, systemImage: "chevron.left") }.accessibilityIdentifier(id)
                    }
                }
        }
    }
}

/// The frames' secondary button: a field-coloured pill with a hairline border (the system glass reads light grey in dark).
private struct OutlineButtonStyle: ButtonStyle {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, 14).padding(.vertical, 11).frame(minHeight: 44)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.75))
            .opacity(configuration.isPressed ? 0.6 : enabled ? 1 : 0.5)
            .contentShape(RoundedRectangle(cornerRadius: Radius.xl))
    }
}

private extension View {
    func authBack(_ label: String, id: String, action: @escaping () -> Void) -> some View {
        modifier(AuthBack(label: label, id: id, action: action))
    }
}

/// PI-A03 (sign in), PI-A18..20 states (working, wrong password, offline) and the second-factor step.
struct SignInView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var email = ""
    @State private var password = ""
    @State private var reveal = false

    private func submit() {
        guard !email.isEmpty, !password.isEmpty, !app.busy else { return }
        Task { await app.signIn(email: email.trimmingCharacters(in: .whitespaces), password: password) }
    }

    private static let mismatchCopy = "That email and password do not match an account. Nothing was unlocked."
    private var mismatch: Bool { app.error == "Wrong email or password." }
    private static let endedNotice = "Sign in again"
    private static let web = "https://app.beebeeb.io"

    private func viaDevice() {
        guard !app.busy else { return }
        guard !email.isEmpty, !password.isEmpty else { app.error = "Enter your email and password first. Another device approves a sign-in for this account."; return }
        Task { await app.signInViaDevice(email: email.trimmingCharacters(in: .whitespaces), password: password) }
    }

    var body: some View {
        if app.link != nil { DeviceLinkView() } else {
            form.fullScreenCover(isPresented: Binding(get: { app.continueState != .idle }, set: { if !$0 { app.cancelContinue() } })) {
                ContinueAsView()
            }
        }
    }

    private var otherDeviceButton: some View {
        Button(action: viaDevice) {
            Label("Sign in with another device", systemImage: "laptopcomputer")
                .font(.headline).multilineTextAlignment(.center)
                .lineLimit(nil).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity)
        }
        .buttonStyle(OutlineButtonStyle()).accessibilityIdentifier("sign-in-other-device")
        .tint(t.text).disabled(app.busy)
    }

    private func divider(_ label: String) -> some View {
        HStack(spacing: 10) {
            Rectangle().fill(t.separator).frame(height: 0.5)
            Text(label).font(.caption).foregroundStyle(t.textTertiary).fixedSize()
            Rectangle().fill(t.separator).frame(height: 0.5)
        }
    }

    /// The secondary "Sign in" under the Drive card (PI-A02b): the card holds the one amber button.
    private var secondarySignIn: some View {
        Button(action: submit) { Text("Sign in").font(.headline).frame(maxWidth: .infinity) }
            .buttonStyle(OutlineButtonStyle()).accessibilityIdentifier("sign-in")
            .tint(t.text).foregroundStyle(t.text).disabled(app.busy || email.isEmpty || password.isEmpty)
    }

    private var fields: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            BBField(label: "Email", icon: "envelope", text: $email, id: "email") { EmptyView() }
                .keyboardType(.emailAddress).textContentType(.username)
            BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "password", onSubmit: submit) {
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary) }
            }.textContentType(.password)
            .overlay(alignment: .bottom) {
                if mismatch { RoundedRectangle(cornerRadius: Radius.xl).stroke(t.redText, lineWidth: 1.5).frame(height: 46).allowsHitTesting(false) }
            }
            if mismatch {
                // PI-A19: the field error sits directly under the password field, before the links.
                Text(Self.mismatchCopy).font(.footnote).foregroundStyle(t.redText)
                    .fixedSize(horizontal: false, vertical: true).padding(.leading, 4).padding(.top, -6)
                    .accessibilityIdentifier("error")
            }
            HStack {
                if let u = URL(string: Self.web + "/forgot-password") {
                    Link("Forgot password?", destination: u).underline().accessibilityIdentifier("forgot-password")
                }
                Spacer(minLength: 0)
                // "Use a passkey" does nothing yet: hidden under the NEEDS DATA rule (PI-A03 shows it once passkeys exist).
            }.font(.subheadline).fixedSize(horizontal: false, vertical: true).foregroundStyle(t.textSecondary)
            ErrorLine(text: mismatch || (app.error ?? "").hasPrefix(Self.endedNotice) ? nil : app.error)
        }
    }

    private var createAccount: some View {
        HStack(spacing: 4) {
            Text("New to Beebeeb?").foregroundStyle(t.textTertiary)
            Button("Create an account") { app.startSignUp() }
                .underline().foregroundStyle(t.text).accessibilityIdentifier("create-account")
        }.font(.subheadline).frame(maxWidth: .infinity)
    }

    private var form: some View {
        GeometryReader { geo in
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    Wordmark()
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Sign in to Pass").font(.largeTitle.bold())
                        Text("One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
                            .font(.body).foregroundStyle(t.textSecondary)
                            .lineLimit(nil).fixedSize(horizontal: false, vertical: true)
                    }
                    if let notice = app.error, notice.hasPrefix(Self.endedNotice) {
                        ContinueNotice(title: notice, text: "Your iPhone passcode was turned off. Nothing in your vault was lost.", id: "session-ended")
                    }
                    if let card = app.driveCard {
                        DriveContinueCard(card: card)
                        otherDeviceButton
                        divider("or use email and password")
                        fields
                        secondarySignIn
                        createAccount
                    } else {
                        fields
                        Spacer(minLength: 0)
                        PrimaryButton(title: "Sign in", busy: app.busy, id: "sign-in", action: submit)
                            .disabled(email.isEmpty || password.isEmpty)
                            .padding(.bottom, -6.7)
                        divider("or")
                            .padding(.bottom, -4.7)
                        otherDeviceButton
                            .padding(.bottom, -2)
                        createAccount
                    }
                }
                .padding(.horizontal, 20).padding(.bottom, 12)
                .frame(minHeight: geo.size.height, alignment: .top)
            }.scrollDismissesKeyboard(.interactively)
        }
        .authBack("Welcome", id: "signin-back") { app.error = nil; app.showSignIn = false }
    }
}

/// Six digit boxes (PI-A26) fed by one hidden field; the sixth digit submits. Backup codes use a plain field.
struct SecondFactorView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var code = ""
    @State private var backup = false
    @FocusState private var focused: Bool

    private func change(_ v: String) {
        guard !backup else { return }
        let d = String(v.filter(\.isNumber).prefix(6))
        if d != v { code = d }
        if d.count == 6, !app.busy { Task { await app.verifySecondFactor(d) } }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Text(backup ? "Use a backup code" : "Two-factor authentication").font(.largeTitle.bold())
            Text(backup ? "Enter one of the backup codes you saved when you turned on two-factor."
                        : "Your account is protected with two-factor. Enter the 6-digit code from your authenticator app.")
                .font(.body).foregroundStyle(t.textSecondary)
            if backup {
                BBField(label: "Backup code", icon: "key", text: $code, id: "code", onSubmit: { Task { await app.verifySecondFactor(code) } }) { EmptyView() }
            } else {
                ZStack {
                    HStack(spacing: 10) {
                        ForEach(0..<6, id: \.self) { i in
                            let chars = Array(code)
                            ZStack {
                                RoundedRectangle(cornerRadius: Radius.xl).fill(t.field)
                                RoundedRectangle(cornerRadius: Radius.xl)
                                    .stroke(i == chars.count && focused ? t.accent : t.cardBorder, lineWidth: i == chars.count && focused ? 2 : 0.5)
                                if i < chars.count { Text(String(chars[i])).font(.system(.title2, design: .monospaced, weight: .medium)) }
                            }.frame(height: 52)
                        }
                    }
                    TextField("", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode)
                        .focused($focused).opacity(0.02).accessibilityIdentifier("code")
                }
                .contentShape(Rectangle()).onTapGesture { focused = true }
                Text("The code is checked as soon as you type the sixth digit.")
                    .font(.footnote).foregroundStyle(t.textTertiary)
            }
            Button(backup ? "Use the 6-digit code" : "Use a backup code") { code = ""; backup.toggle(); app.error = nil }
                .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("toggle-backup")
            ErrorLine(text: app.error)
            Spacer()
            PrimaryButton(title: "Verify", busy: app.busy, id: "verify") { Task { await app.verifySecondFactor(code) } }
                .disabled(backup ? code.isEmpty : code.count < 6)
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
        .onChange(of: code) { _, v in change(v) }
        .onAppear { focused = true }
        .authBack("Sign in", id: "second-factor-back") { Task { await app.signOut() } }
    }
}

/// PI-A23/A24: first sign-in on this device, the 12 words bring the master key. One box per word; pasting
/// the whole phrase into any box spreads it across the boxes.
struct RecoveryView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var words = Array(repeating: "", count: 12)
    @FocusState private var focus: Int?

    private var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " ") }
    private var complete: Bool { !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }

    private func spread(_ i: Int, _ v: String) {
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { words[i] = parts[0]; focus = i + 1; return }
        guard parts.count > 1 else { words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        for (k, p) in parts.enumerated() where i + k < 12 { words[i + k] = p }
        focus = min(i + parts.count, 11)
    }

    private func box(_ i: Int) -> some View {
        HStack(spacing: 8) {
            Text("\(i + 1)").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 16, alignment: .trailing)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.bbMono).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(i == 11 ? .go : .next)
                .focused($focus, equals: i)
                .onSubmit { if i < 11 { focus = i + 1 } else if complete { go() } }
                .accessibilityIdentifier(i == 0 ? "phrase" : "word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(height: 44)
        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focus == i ? t.accent : t.cardBorder, lineWidth: focus == i ? 2 : 0.5))
    }

    private func go() { Task { await app.finishWithPhrase(phrase) } }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                Text("Set up this device").font(.largeTitle.bold())
                Text("This iPhone doesn't have your vault key yet. Enter your 12-word recovery phrase. Beebeeb never sees it.")
                    .font(.body).foregroundStyle(t.textSecondary)
                Text("Your phrase, one word per box. Paste all 12 words into any box to fill them.")
                    .font(.footnote).foregroundStyle(t.textTertiary)
                VStack(spacing: 8) {
                    ForEach(0..<4, id: \.self) { r in
                        HStack(spacing: 8) { ForEach(0..<3, id: \.self) { c in box(r * 3 + c) } }
                    }
                }
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            VStack(alignment: .leading, spacing: Space.md) {
            ErrorLine(text: app.error)
            PrimaryButton(title: "Unlock", busy: app.busy, id: "recover", action: go).disabled(!complete)
            Button("I lost my recovery phrase") { if let u = URL(string: "https://app.beebeeb.io/recover-with-phrase") { UIApplication.shared.open(u) } }
                .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("lost-phrase")
            }.padding(.horizontal, 20).padding(.vertical, 10).background(t.bg)
        }
        .authBack("Sign in", id: "recover-back") { Task { await app.signOut() } }
    }
}

/// PI-02 locked, with the password (Face ID comes with the Keychain task).
struct UnlockView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var password = ""
    @State private var usePassword = false
    private func submit() {
        guard !password.isEmpty, !app.busy else { return }
        let pw = password; password = ""
        Task { await app.unlock(password: pw) }
    }
    private static let headerTop: CGFloat = 92, logoToTitle: CGFloat = 2, titleToSub: CGFloat = 0
    var body: some View {
        VStack(spacing: Space.lg) {
            VStack(spacing: 0) {
                Wordmark()
                Text("Pass is locked").font(.largeTitle.bold()).padding(.top, Self.logoToTitle)
                Text("Your vault is encrypted on this iPhone.").font(.subheadline).foregroundStyle(t.textSecondary)
                    .multilineTextAlignment(.center).padding(.top, Self.titleToSub)
                if app.isLinked && app.faceIdFailed {
                    ContinueNotice(title: "Face ID didn't recognize you",
                                   text: "Nothing was unlocked. Try again; your iPhone then asks for its passcode.",
                                   red: true, id: "faceid-failed").padding(.top, 28)
                }
            }.padding(.top, Self.headerTop)
            Spacer()
            if !app.isLinked && app.faceIdFailed {
                ContinueNotice(title: "Face ID didn't recognize you",
                               text: "Nothing was unlocked. Try again, or use your password.",
                               red: true, id: "faceid-failed")
            }
            ErrorLine(text: app.error)
            if app.isLinked {
                ContinueButton(title: app.faceIdFailed ? "Try Face ID again" : "Unlock with Face ID", icon: "faceid", busy: app.busy, id: "unlock-linked") {
                    Task { await app.unlockLinked() }
                }
            } else if app.faceIdEnabled && !usePassword {
                PrimaryButton(title: app.faceIdFailed ? "Try Face ID again" : "Unlock with Face ID", busy: app.busy, id: "faceid-unlock") {
                    Task { await app.unlockWithFaceID() }
                }
                Button("Use password") { usePassword = true }.foregroundStyle(t.textTertiary).accessibilityIdentifier("use-password")
            } else {
                BBField(label: "Password", icon: "lock", text: $password, secure: true, id: "unlock-password", onSubmit: submit) { EmptyView() }
                PrimaryButton(title: "Unlock", busy: app.busy, id: "unlock", action: submit)
                    .disabled(password.isEmpty)
            }
            if !app.isLinked {
                Button("Sign out") { Task { await app.signOut() } }.foregroundStyle(t.textTertiary).accessibilityIdentifier("unlock-sign-out")
            }
        }.padding(.horizontal, 20).padding(.bottom, 12)
        .task {
            if app.isLinked { if app.debugStageName == nil { await app.unlockLinked() } }
            else if app.faceIdEnabled { await app.unlockWithFaceID() }
        }
    }
}

/// PI-A31..A44: create an account in the app. Steps run in order through the uniffi sign-up; the phrase is
/// shown once (A39); a checkbox, not typed words, is the only step before Continue.
struct SignUpView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var email = ""
    @State private var code = ""
    @State private var agreed = false
    @State private var understood = false
    @State private var password = ""
    @State private var again = ""
    @State private var reveal = false
    @State private var saved = false
    @State private var copied = false
    @State private var shared: SharedFile?
    @State private var device = UIDevice.current.name
    @FocusState private var emailFocused: Bool
    @FocusState private var focus: String?

    private var step: Int { min(app.signUpStep.rawValue, 6) }
    private func name(_ s: SignUpStep) -> String {
        switch s {
        case .email: "Email"
        case .verify: "Verify"
        case .terms: "Terms"
        case .password: "Password"
        case .phrase: "Master key"
        default: "This device"
        }
    }

    private func back() {
        app.error = nil
        switch app.signUpStep {
        case .password: app.signUpStep = .terms
        case .device:
            app.restartSignUp(message: "Your master key was already shown, so sign-up restarts. Enter your email to begin again.")
        case .phrase:
            app.restartSignUp(message: "Your password and master key were already created, so sign-up restarts. Enter your email to begin again.")
        default: app.cancelSignUp()
        }
    }

    private func title(_ s: String, _ sub: String) -> some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text(s).font(.largeTitle.bold())
            Text(sub).font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    /// The frames' focused field: an amber ring on the field (the label above it stays outside the ring).
    @ViewBuilder private func ring(_ on: Bool, bad: Bool = false) -> some View {
        if on || bad { RoundedRectangle(cornerRadius: Radius.xl).stroke(bad ? t.red : t.accent, lineWidth: 1.5).frame(height: 46).allowsHitTesting(false) }
    }

    /// PI-A33: the frame's words for a wrong or expired sign-up code (the model's text is the generic one).
    private var codeError: String? {
        guard let e = app.error else { return nil }
        return e == "That code is wrong or expired. Check it or ask for a new one." ? "That code is not right, or it has expired." : e
    }

    private func hint(_ s: String) -> some View {
        Text(s).font(.footnote).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true).padding(.leading, 4)
    }

    private func card<C: View>(@ViewBuilder _ c: () -> C) -> some View {
        c().frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    /// PI-A35: one row of the "two things to read" card.
    private func linkRow(_ icon: String, _ name: String, _ sub: String) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).foregroundStyle(t.textSecondary).frame(width: 24)
            VStack(alignment: .leading, spacing: 1) {
                Text(name).font(.body).foregroundStyle(t.text)
                Text(sub).font(.subheadline).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary)
        }.padding(.horizontal, 14).padding(.vertical, 10).contentShape(Rectangle())
    }

    var body: some View {
        if app.signUpStep == .done { done } else if app.signUpStep == .creating { creating } else {
            ScrollView {
                VStack(alignment: .leading, spacing: app.signUpStep == .password ? 8 : Space.lg) {
                    StepProgress(step: step, total: 6, name: name(app.signUpStep))
                    content
                }.padding(.horizontal, 20).padding(.bottom, 12)
            }.scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .bottom) {
                // PI-A32..A42: the step's one amber button sits at the bottom, above the keyboard when it is up.
                if app.signUpStep != .email {
                    VStack(alignment: .leading, spacing: Space.md) {
                        if app.signUpStep != .verify { ErrorLine(text: app.error) }
                        action
                    }.padding(.horizontal, 20).padding(.vertical, 10)
                }
            }
            .sheet(item: $shared) { f in ShareFileSheet(url: f.url) { try? FileManager.default.removeItem(at: f.url); shared = nil } }
            .authBack("Back", id: "signup-back", action: back)
        }
    }

    @ViewBuilder private var action: some View {
        switch app.signUpStep {
        case .verify:
            PrimaryButton(title: "Verify", busy: app.busy, id: "signup-verify", action: verify).disabled(code.count < app.codeLength)
        case .terms:
            PrimaryButton(title: "Continue", id: "signup-terms") { app.signUpAcceptTerms() }.disabled(!agreed || !understood)
        case .password:
            PrimaryButton(title: "Continue", busy: app.busy, id: "signup-set-password", action: setPassword)
                .disabled(password.count < app.minPassword || again != password)
        case .phrase:
            PrimaryButton(title: "Continue", busy: app.busy, id: "signup-phrase-continue") { Task { await app.signUpPhraseSaved() } }
                .disabled(!saved)
        case .device:
            PrimaryButton(title: "Create my account", busy: app.busy, id: "signup-create", action: finish)
                .disabled(device.trimmingCharacters(in: .whitespaces).isEmpty)
        default: EmptyView()
        }
    }

    @ViewBuilder private var content: some View {
        switch app.signUpStep {
        case .email:
            title("Create your Beebeeb account", "Start with your email. Everything you store is encrypted on this iPhone before it leaves it, so we can't read any of it. The same account works in Drive, Pass, VPN, Chat and Mail.")
            BBField(label: "Email", icon: "envelope", text: $email, id: "signup-email", onSubmit: sendEmail) { EmptyView() }
                .keyboardType(.emailAddress).textContentType(.emailAddress)
                .focused($emailFocused)
                .overlay(alignment: .bottom) {
                    if emailFocused { RoundedRectangle(cornerRadius: Radius.xl).stroke(t.accent, lineWidth: 1.5).frame(height: 46).allowsHitTesting(false) }
                }
            Text("We'll send an 8-digit code to this address.").font(.footnote).foregroundStyle(t.textTertiary)
                .fixedSize(horizontal: false, vertical: true)
            ErrorLine(text: app.error)
            PrimaryButton(title: "Send the code", busy: app.busy, id: "signup-continue", action: sendEmail).disabled(email.isEmpty)
        case .verify:
            title("Check your email", "If this address can be used, we sent an email. Open it to continue. If you already have an account, the email says so and links to sign-in.")
            BBField(label: "\(app.codeLength)-digit code", icon: "", text: $code, id: "signup-code", onSubmit: verify) { EmptyView() }
                .keyboardType(.numberPad).textContentType(.oneTimeCode)
                .focused($focus, equals: "code").overlay(alignment: .bottom) { ring(focus == "code" && codeError == nil, bad: codeError != nil) }
            // PI-A33 / PI-A34: the error or the resent notice sits directly under the field, small, no icon.
            if let e = codeError {
                Text(e).font(.footnote).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 4).accessibilityIdentifier("error")
            } else if app.resent {
                hint("If this address can be used, a new email is on its way.").accessibilityIdentifier("code-resent")
            }
            // PI-A32's "You can ask for a new code in 0:42" has no timer source (NEEDS DATA): the link is always on.
            VStack(spacing: Space.sm) {
                Button("Send a new code") { Task { await app.signUpResend() } }
                    .foregroundStyle(t.textTertiary).accessibilityIdentifier("signup-resend")
                Button("Use a different email") { app.restartSignUp(message: ""); app.error = nil }
                    .underline().foregroundStyle(t.text).accessibilityIdentifier("signup-different-email")
            }.font(.subheadline).frame(maxWidth: .infinity)
        case .terms:
            title("Terms and privacy", "Two things to read, and one to understand.")
            card {
                VStack(spacing: 0) {
                    if let u = URL(string: "https://beebeeb.io/terms") {
                        Link(destination: u) { linkRow("doc.text", "Terms of Service", "Opens beebeeb.io/terms") }.accessibilityIdentifier("signup-terms-link")
                    }
                    Rectangle().fill(t.separator).frame(height: 0.5).padding(.leading, 52)
                    if let u = URL(string: "https://beebeeb.io/privacy") {
                        Link(destination: u) { linkRow("shield", "Privacy Policy", "Opens beebeeb.io/privacy") }.accessibilityIdentifier("signup-privacy-link")
                    }
                }
            }
            card {
                VStack(alignment: .leading, spacing: Space.md) {
                    Toggle(isOn: $agreed) {
                        Text("I accept the Terms of Service and the Privacy Policy.").font(.footnote)
                    }.toggleStyle(CheckToggle(small: true)).accessibilityIdentifier("signup-agree")
                    Toggle(isOn: $understood) {
                        Text("I understand that Beebeeb cannot recover my account if I lose both my password and my recovery phrase.").font(.footnote)
                    }.toggleStyle(CheckToggle(small: true)).accessibilityIdentifier("signup-understand")
                }.padding(14)
            }
        case .password:
            title("Set a password", "It unlocks your vault on this iPhone. Your recovery phrase stays the ultimate backup.")
            BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "signup-password") {
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary) }
            }.textContentType(.newPassword)
                .focused($focus, equals: "password").overlay(alignment: .bottom) { ring(focus == "password") }
            if !password.isEmpty && password.count < app.minPassword {
                // PI-A37: "Needs at least 12 characters, 2 more." (the strength meter beside it has no source: NEEDS DATA).
                hint("Needs at least \(app.minPassword) characters, \(app.minPassword - password.count) more.")
                    .accessibilityIdentifier("password-short")
            }
            // PI-A36's strength meter and its known-breaches footnote have no source in the app (NEEDS DATA): left out.
            BBField(label: "Confirm password", icon: "lock", text: $again, secure: true, reveal: reveal, id: "signup-password-again", onSubmit: setPassword) { EmptyView() }
                .textContentType(.newPassword)
                .focused($focus, equals: "again").overlay(alignment: .bottom) { ring(focus == "again") }
            if !again.isEmpty && again != password {
                Text("The two passwords differ.").font(.footnote).foregroundStyle(t.redText).accessibilityIdentifier("password-differ")
            } else if !password.isEmpty && password.count < app.minPassword {
                hint("Mix upper and lowercase, and add a number or symbol.")
            }
        case .phrase:
            phrase
        case .device:
            title("Name this iPhone", "You'll see this name in Devices and sessions, and when you approve a sign-in on another device.")
            BBField(label: "Device name", icon: "iphone", text: $device, id: "signup-device", onSubmit: finish) { EmptyView() }
                .focused($focus, equals: "device").overlay(alignment: .bottom) { ring(focus == "device") }
            hint("The system name is suggested. You can change it later in Devices and sessions.")
        default: EmptyView()
        }
    }

    private var phrase: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Your master key words", "These 12 words are the only way back into your vault. Save them somewhere safe.")
            VStack(spacing: 8) {
                ForEach(0..<4, id: \.self) { r in
                    HStack(spacing: 8) {
                        ForEach(0..<3, id: \.self) { c in
                            let i = r * 3 + c
                            HStack(spacing: 8) {
                                Text("\(i + 1)").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textQuaternary)
                                    .frame(width: 16, alignment: .trailing)
                                Text(i < app.recoveryPhrase.count ? app.recoveryPhrase[i] : "").font(.bbMono)
                                    .lineLimit(1).minimumScaleFactor(0.6)
                                    .accessibilityIdentifier("phrase-word-\(i + 1)")
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 10).frame(height: 44)
                            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                        }
                    }
                }
            }
            // PI-A39: the red notice box.
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: "exclamationmark.circle").foregroundStyle(t.redText)
                VStack(alignment: .leading, spacing: 2) {
                    Text("We can't show it again or reset it").font(.subheadline.weight(.semibold)).foregroundStyle(t.text)
                    Text("Anyone with these 12 words can open your account. Write them on paper. Don't screenshot them or send them.")
                        .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
            .background(t.red.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.xl))
            .accessibilityElement(children: .combine).accessibilityIdentifier("signup-phrase-notice")
            HStack(spacing: 10) {
                Button(action: copyWords) { Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc").font(.headline) }
                    .buttonStyle(OutlineButtonStyle()).tint(t.text).accessibilityIdentifier("signup-copy")
                Button(action: saveWords) { Label("Save as file", systemImage: "square.and.arrow.down").font(.headline) }
                    .buttonStyle(OutlineButtonStyle()).tint(t.text).accessibilityIdentifier("signup-save")
                Spacer(minLength: 0)
            }
            Toggle(isOn: $saved) { Text("I saved my master key").font(.footnote) }
                .toggleStyle(CheckToggle(small: true)).accessibilityIdentifier("signup-saved")
        }
    }

    private func copyWords() {
        UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: app.recoveryPhrase.joined(separator: " ")]],
                                      options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
        copied = true
    }

    private func saveWords() {
        let body = "Beebeeb master key\n\n" + app.recoveryPhrase.enumerated().map { "\($0.offset + 1). \($0.element)" }.joined(separator: "\n")
            + "\n\nAnyone with these words can open your vault. Keep this file somewhere safe, outside Beebeeb.\n"
        if let u = tempFile("beebeeb-master-key.txt", body) { shared = SharedFile(url: u) }
    }

    private var creating: some View {
        VStack(spacing: Space.lg) {
            Spacer()
            ProgressView().controlSize(.large)
            Text("Creating your account").font(.title2.bold())
            Text("Making your keys on this iPhone. This takes a moment.").font(.subheadline).foregroundStyle(t.textSecondary)
            Spacer()
        }.padding(.horizontal, 20).accessibilityIdentifier("signup-creating")
    }

    private var done: some View {
        VStack(spacing: Space.lg) {
            Spacer()
            ZStack {
                RoundedRectangle(cornerRadius: 18).fill(t.accent).frame(width: 64, height: 64)
                Image(systemName: "checkmark").font(.title.bold()).foregroundStyle(t.accentTextOn)
            }
            Text("You're in").font(.title.bold())
            Text(app.email).font(.subheadline).foregroundStyle(t.textTertiary)
            Spacer()
            PrimaryButton(title: "Continue", id: "signup-done") { app.signUpDone() }
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }

    private func sendEmail() {
        guard !email.isEmpty, !app.busy else { return }
        Task { await app.signUpEmail(email.trimmingCharacters(in: .whitespaces)) }
    }
    private func verify() {
        guard code.count >= app.codeLength, !app.busy else { return }
        Task { await app.signUpVerify(code) }
    }
    private func setPassword() {
        guard password.count >= app.minPassword, again == password, !app.busy else { return }
        Task { await app.signUpPassword(password) }
    }
    private func finish() {
        guard !app.busy else { return }
        Task { await app.signUpFinish(deviceName: device.trimmingCharacters(in: .whitespaces)) }
    }
}

struct CheckToggle: ToggleStyle {
    /// PI-A35/A39: the frames' small amber box beside footnote text. Off keeps the large system box.
    var small = false
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(alignment: small ? .firstTextBaseline : .center, spacing: 10) {
                if small { SmallCheck(on: configuration.isOn) } else {
                    Image(systemName: configuration.isOn ? "checkmark.square.fill" : "square").font(.title2)
                }
                configuration.label.multilineTextAlignment(.leading)
            }
        }.buttonStyle(.plain)
    }
}

private struct SmallCheck: View {
    @Environment(\.theme) private var t
    let on: Bool
    var body: some View {
        if on {
            Image(systemName: "checkmark.square.fill").symbolRenderingMode(.palette).foregroundStyle(t.accentTextOn, t.accent)
        } else {
            Image(systemName: "square").foregroundStyle(t.textTertiary)
        }
    }
}
