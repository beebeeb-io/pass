import SwiftUI

/// PI-A03 (sign in), PI-A18..20 states (working, wrong password, offline) and the second-factor step.
/// The board's `laptop` glyph (board-drive-signin.html GL.laptop): two paths in a 24-unit box, drawn as Btn's 16 pt icon.
private struct LaptopGlyph: Shape {
    func path(in r: CGRect) -> Path {
        let k = r.width / 24
        func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: r.minX + x * k, y: r.minY + y * k) }
        var p = Path()
        p.move(to: pt(5.5, 5)); p.addLine(to: pt(18.5, 5))
        p.addArc(tangent1End: pt(20, 5), tangent2End: pt(20, 6.5), radius: 1.5 * k)
        p.addLine(to: pt(20, 15)); p.addLine(to: pt(4, 15)); p.addLine(to: pt(4, 6.5))
        p.addArc(tangent1End: pt(4, 5), tangent2End: pt(5.5, 5), radius: 1.5 * k)
        p.closeSubpath()
        p.move(to: pt(2.5, 19)); p.addLine(to: pt(21.5, 19))
        return p
    }
}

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
            Label { Text("Sign in with another device") } icon: { LaptopGlyph().stroke(style: StrokeStyle(lineWidth: 1.6 * 16 / 24, lineCap: .round, lineJoin: .round)).frame(width: 16, height: 16) }
                .font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 34)
                .background(t.dark ? t.surface : t.card, in: RoundedRectangle(cornerRadius: Radius.lg))
                .overlay(RoundedRectangle(cornerRadius: Radius.lg).stroke(t.cardBorder, lineWidth: 0.5))
        }.foregroundStyle(t.text).disabled(app.busy).accessibilityIdentifier("sign-in-other-device")
    }

    private func divider(_ label: String) -> some View {
        HStack(spacing: 10) {
            Rectangle().fill(t.separator).frame(height: 0.5)
            Text(label).font(.system(size: 12)).foregroundStyle(t.textTertiary).fixedSize()
            Rectangle().fill(t.separator).frame(height: 0.5)
        }
    }

    /// The white "Sign in" under the Drive card (PI-A02b): the card holds the one amber button.
    private var secondarySignIn: some View {
        Button(action: submit) {
            ZStack {
                if app.busy { ProgressView() } else { Text("Sign in").font(.system(size: 17, weight: .semibold)) }
            }
            .frame(maxWidth: .infinity).frame(height: 50).foregroundStyle(t.text)
            .background(t.dark ? t.surface : t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        }.disabled(app.busy || email.isEmpty || password.isEmpty).accessibilityIdentifier("sign-in")
    }

    private var fields: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            BBField(label: "Email", icon: "envelope", text: $email, id: "email") { EmptyView() }
                .keyboardType(.emailAddress).textContentType(.username)
            BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "password", onSubmit: submit) {
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").font(.system(size: 16)).foregroundStyle(t.textTertiary) }
            }.textContentType(.password)
            HStack {
                if let u = URL(string: Self.web + "/forgot-password") {
                    Link("Forgot password?", destination: u).underline().accessibilityIdentifier("forgot-password")
                }
                Spacer()
                Button {} label: { Label("Use a passkey", systemImage: "person.badge.key").underline() }
                    .accessibilityIdentifier("use-passkey")
            }.font(.system(size: 15)).foregroundStyle(t.textSecondary)
            ErrorLine(text: (app.error ?? "").hasPrefix(Self.endedNotice) ? nil : app.error)
        }
    }

    private var createAccount: some View {
        HStack(spacing: 4) {
            Text("New to Beebeeb?").foregroundStyle(t.textTertiary)
            Button("Create an account") { app.startSignUp() }
                .underline().foregroundStyle(t.text).accessibilityIdentifier("create-account")
        }.font(.system(size: 15)).frame(maxWidth: .infinity)
    }

    private var form: some View {
        GeometryReader { geo in
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    Button { app.error = nil; app.showSignIn = false } label: { Label("Welcome", systemImage: "chevron.left").font(.system(size: 17)) }
                        .foregroundStyle(t.text).padding(.top, Space.lg).accessibilityIdentifier("signin-back")
                    Wordmark(size: 30)
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Sign in to Pass").font(.system(size: 34, weight: .bold)).tracking(-0.8)
                        Text("One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
                            .font(.system(size: 15)).foregroundStyle(t.textSecondary)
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
            Button { Task { await app.signOut() } } label: {
                Label("Sign in", systemImage: "chevron.left").font(.system(size: 17))
            }.foregroundStyle(t.text).padding(.top, Space.lg).accessibilityIdentifier("second-factor-back")
            Text(backup ? "Use a backup code" : "Two-factor authentication").font(.system(size: 34, weight: .bold)).tracking(-0.8)
            Text(backup ? "Enter one of the backup codes you saved when you turned on two-factor."
                        : "Your account is protected with two-factor. Enter the 6-digit code from your authenticator app.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary)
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
                                if i < chars.count { Text(String(chars[i])).font(.system(size: 24, weight: .medium, design: .monospaced)) }
                            }.frame(height: 52)
                        }
                    }
                    TextField("", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode)
                        .focused($focused).opacity(0.02).accessibilityIdentifier("code")
                }
                .contentShape(Rectangle()).onTapGesture { focused = true }
                Text("The code is checked as soon as you type the sixth digit.")
                    .font(.system(size: 13)).foregroundStyle(t.textTertiary)
            }
            Button(backup ? "Use the 6-digit code" : "Use a backup code") { code = ""; backup.toggle(); app.error = nil }
                .underline().font(.system(size: 15)).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("toggle-backup")
            ErrorLine(text: app.error)
            Spacer()
            PrimaryButton(title: "Verify", busy: app.busy, id: "verify") { Task { await app.verifySecondFactor(code) } }
                .disabled(backup ? code.isEmpty : code.count < 6)
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
        .onChange(of: code) { _, v in change(v) }
        .onAppear { focused = true }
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
            Text("\(i + 1)").font(.system(size: 11, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 16, alignment: .trailing)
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
                Button { Task { await app.signOut() } } label: {
                    Label("Sign in", systemImage: "chevron.left").font(.system(size: 17))
                }.foregroundStyle(t.text).padding(.top, Space.lg).accessibilityIdentifier("recover-back")
                Text("Set up this device").font(.system(size: 34, weight: .bold)).tracking(-0.8)
                Text("This iPhone doesn't have your vault key yet. Enter your 12-word recovery phrase. Beebeeb never sees it.")
                    .font(.system(size: 17)).foregroundStyle(t.textSecondary)
                Text("Your phrase, one word per box. Paste all 12 words into any box to fill them.")
                    .font(.system(size: 13)).foregroundStyle(t.textTertiary)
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
                .underline().font(.system(size: 15)).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("lost-phrase")
            }.padding(.horizontal, 20).padding(.vertical, 10).background(t.bg)
        }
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
                Wordmark(size: 44)
                Text("Pass is locked").font(.system(size: 34, weight: .bold)).tracking(-0.8).padding(.top, Self.logoToTitle)
                Text("Your vault is encrypted on this iPhone.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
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
/// shown once (A39), then three words confirm it (A40/A41).
struct SignUpView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var email = ""
    @State private var code = ""
    @State private var agreed = false
    @State private var password = ""
    @State private var reveal = false
    @State private var saved = false
    @State private var confirming = false
    @State private var answers = ["", "", ""]
    @State private var device = UIDevice.current.name

    private var step: Int { min(app.signUpStep.rawValue, 6) }
    private func name(_ s: SignUpStep) -> String {
        switch s {
        case .email: "Your email"
        case .verify: "Verify"
        case .terms: "Terms"
        case .password: "Password"
        case .phrase: confirming ? "Confirm the phrase" : "Recovery phrase"
        default: "Name this device"
        }
    }

    private func back() {
        app.error = nil
        switch app.signUpStep {
        case .password: app.signUpStep = .terms
        case .device:
            app.restartSignUp(message: "Your recovery phrase was already confirmed, so sign-up restarts. Enter your email to begin again.")
        case .phrase where confirming: confirming = false
        case .phrase:
            app.restartSignUp(message: "Your password and phrase were already created, so sign-up restarts. Enter your email to begin again.")
        default: app.cancelSignUp()
        }
    }

    private func title(_ s: String, _ sub: String) -> some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text(s).font(.system(size: 34, weight: .bold)).tracking(-0.8)
            Text(sub).font(.system(size: 17)).foregroundStyle(t.textSecondary)
        }
    }

    var body: some View {
        if app.signUpStep == .done { done } else if app.signUpStep == .creating { creating } else {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    StepHeader(step: step, name: name(app.signUpStep), back: back).padding(.top, Space.lg)
                    content
                }.padding(.horizontal, 20).padding(.bottom, 12)
            }.scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .bottom) {
                if app.signUpStep == .phrase && confirming {
                    VStack(alignment: .leading, spacing: Space.md) {
                        ErrorLine(text: app.error)
                        PrimaryButton(title: "Confirm", busy: app.busy, id: "signup-confirm") { Task { await app.signUpConfirm(answers) } }
                            .disabled(answers.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty })
                    }.padding(.horizontal, 20).padding(.vertical, 10).background(t.bg)
                }
            }
        }
    }

    @ViewBuilder private var content: some View {
        switch app.signUpStep {
        case .email:
            title("Create your account", "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
            BBField(label: "Email", icon: "envelope", text: $email, id: "signup-email", onSubmit: sendEmail) { EmptyView() }
                .keyboardType(.emailAddress).textContentType(.emailAddress)
            ErrorLine(text: app.error)
            PrimaryButton(title: "Continue", busy: app.busy, id: "signup-continue", action: sendEmail).disabled(email.isEmpty)
        case .verify:
            title("Verify your email", "We sent a \(app.codeLength)-digit code to \(app.email).")
            BBField(label: "Code", icon: "number", text: $code, id: "signup-code", onSubmit: verify) { EmptyView() }
                .keyboardType(.numberPad).textContentType(.oneTimeCode)
            ErrorLine(text: app.error)
            if app.resent && app.error == nil {
                Label("New code sent.", systemImage: "checkmark.circle").font(.system(size: 14)).foregroundStyle(t.textSecondary)
                    .accessibilityIdentifier("code-resent")
            }
            PrimaryButton(title: "Verify", busy: app.busy, id: "signup-verify", action: verify).disabled(code.count < app.codeLength)
            Button("Send a new code") { Task { await app.signUpResend() } }
                .underline().font(.system(size: 15)).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("signup-resend")
        case .terms:
            title("Terms and privacy", "Beebeeb is end-to-end encrypted. We can't read your vault, and we can't recover it for you.")
            Toggle(isOn: $agreed) {
                Text("I agree to the Terms of Service and the Privacy Policy.").font(.system(size: 15))
            }.toggleStyle(CheckToggle()).accessibilityIdentifier("signup-agree")
            HStack(spacing: 16) {
                if let u = URL(string: "https://beebeeb.io/terms") { Link("Terms", destination: u).underline() }
                if let u = URL(string: "https://beebeeb.io/privacy") { Link("Privacy", destination: u).underline() }
            }.font(.system(size: 15)).foregroundStyle(t.textSecondary)
            PrimaryButton(title: "Agree and continue", id: "signup-terms") { app.signUpAcceptTerms() }.disabled(!agreed)
        case .password:
            title("Set a password", "At least \(app.minPassword) characters. It unlocks Pass on this iPhone.")
            BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "signup-password", onSubmit: setPassword) {
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").font(.system(size: 16)).foregroundStyle(t.textTertiary) }
            }.textContentType(.newPassword)
            if !password.isEmpty && password.count < app.minPassword {
                Text("Too short. Use at least \(app.minPassword) characters.").font(.system(size: 14)).foregroundStyle(t.redText)
                    .accessibilityIdentifier("password-short")
            }
            ErrorLine(text: app.error)
            PrimaryButton(title: "Continue", busy: app.busy, id: "signup-set-password", action: setPassword)
                .disabled(password.count < app.minPassword)
        case .phrase:
            if confirming { confirm } else { phrase }
        case .device:
            title("Name this device", "So you can tell your devices apart in Settings.")
            BBField(label: "Device name", icon: "iphone", text: $device, id: "signup-device", onSubmit: finish) { EmptyView() }
            ErrorLine(text: app.error)
            PrimaryButton(title: "Create account", busy: app.busy, id: "signup-create", action: finish)
                .disabled(device.trimmingCharacters(in: .whitespaces).isEmpty)
        default: EmptyView()
        }
    }

    private var phrase: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Your recovery phrase", "These 12 words are the only way back into your vault. Write them down in order.")
            VStack(spacing: 8) {
                ForEach(0..<4, id: \.self) { r in
                    HStack(spacing: 8) {
                        ForEach(0..<3, id: \.self) { c in
                            let i = r * 3 + c
                            HStack(spacing: 8) {
                                Text("\(i + 1)").font(.system(size: 11, design: .monospaced)).foregroundStyle(t.textQuaternary)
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
            VStack(alignment: .leading, spacing: 2) {
                Text("Shown once").font(.system(size: 14, weight: .semibold))
                Text("Anyone with these words can open your vault. Beebeeb can't show them again or reset them for you.")
                    .font(.system(size: 14))
            }.foregroundStyle(t.redText).frame(maxWidth: .infinity, alignment: .leading)
            Toggle(isOn: $saved) { Text("I have written these words down.").font(.system(size: 15)) }
                .toggleStyle(CheckToggle()).accessibilityIdentifier("signup-saved")
            PrimaryButton(title: "Continue", id: "signup-phrase-continue") { answers = ["", "", ""]; app.error = nil; confirming = true }
                .disabled(!saved)
        }
    }

    private var confirm: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Confirm your phrase", "Type the words you wrote down.")
            ForEach(0..<3, id: \.self) { i in
                BBField(label: "Word \(i < app.challenge.count ? app.challenge[i] : 0)", icon: "textformat",
                        text: Binding(get: { answers[i] }, set: { answers[i] = $0 }), id: "signup-word-\(i + 1)", labelId: "signup-word-label-\(i + 1)") { EmptyView() }
            }
            Button("Show the words again") { confirming = false }
                .underline().font(.system(size: 14)).foregroundStyle(t.textSecondary).accessibilityIdentifier("signup-show-again")
        }
    }

    private var creating: some View {
        VStack(spacing: Space.lg) {
            Spacer()
            ProgressView().controlSize(.large)
            Text("Creating your account").font(.system(size: 22, weight: .bold))
            Text("Making your keys on this iPhone. This takes a moment.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
            Spacer()
        }.padding(.horizontal, 20).accessibilityIdentifier("signup-creating")
    }

    private var done: some View {
        VStack(spacing: Space.lg) {
            Spacer()
            ZStack {
                RoundedRectangle(cornerRadius: 18).fill(t.accent).frame(width: 64, height: 64)
                Image(systemName: "checkmark").font(.system(size: 28, weight: .bold)).foregroundStyle(t.accentTextOn)
            }
            Text("You're in").font(.system(size: 26, weight: .bold))
            Text(app.email).font(.system(size: 15)).foregroundStyle(t.textTertiary)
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
        guard password.count >= app.minPassword, !app.busy else { return }
        Task { await app.signUpPassword(password) }
    }
    private func finish() {
        guard !app.busy else { return }
        Task { await app.signUpFinish(deviceName: device.trimmingCharacters(in: .whitespaces)) }
    }
}

struct CheckToggle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 10) {
                Image(systemName: configuration.isOn ? "checkmark.square.fill" : "square").font(.system(size: 22))
                configuration.label
            }
        }.buttonStyle(.plain)
    }
}
