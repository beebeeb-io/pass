import SwiftUI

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

    private static let web = "https://app.beebeeb.io"

    private func viaDevice() {
        guard !app.busy else { return }
        guard !email.isEmpty, !password.isEmpty else { app.error = "Enter your email and password first. Another device approves a sign-in for this account."; return }
        Task { await app.signInViaDevice(email: email.trimmingCharacters(in: .whitespaces), password: password) }
    }

    var body: some View {
        if app.link != nil { DeviceLinkView() } else { form }
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Button { app.error = nil; app.showSignIn = false } label: { Label("Welcome", systemImage: "chevron.left").font(.system(size: 17)) }
                .foregroundStyle(t.text).padding(.top, Space.lg).accessibilityIdentifier("signin-back")
            Wordmark()
            Text("Sign in to Pass").font(.system(size: 34, weight: .bold)).tracking(-0.8)
            Text("One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary)
            BBField(label: "Email", icon: "envelope", text: $email, id: "email") { EmptyView() }
                .keyboardType(.emailAddress).textContentType(.username)
            BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "password", onSubmit: submit) {
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary) }
            }.textContentType(.password)
            HStack {
                if let u = URL(string: Self.web + "/forgot-password") {
                    Link("Forgot password?", destination: u).underline().accessibilityIdentifier("forgot-password")
                }
                Spacer()
                Button {} label: { Label("Use a passkey", systemImage: "person.badge.key").underline() }
                    .accessibilityIdentifier("use-passkey")
            }.font(.system(size: 15)).foregroundStyle(t.textSecondary)
            ErrorLine(text: app.error)
            Spacer()
            PrimaryButton(title: "Sign in", busy: app.busy, id: "sign-in", action: submit)
            .disabled(email.isEmpty || password.isEmpty)
            HStack(spacing: 10) {
                Rectangle().fill(t.separator).frame(height: 0.5)
                Text("or").font(.system(size: 12)).foregroundStyle(t.textTertiary)
                Rectangle().fill(t.separator).frame(height: 0.5)
            }
            Button(action: viaDevice) {
                Label("Sign in with another device", systemImage: "laptopcomputer")
                    .font(.system(size: 17, weight: .medium)).frame(maxWidth: .infinity).frame(height: 36)
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }.foregroundStyle(t.text).disabled(app.busy).accessibilityIdentifier("sign-in-other-device")
            HStack(spacing: 4) {
                Text("New to Beebeeb?").foregroundStyle(t.textTertiary)
                Button("Create an account") { app.startSignUp() }
                    .underline().foregroundStyle(t.text).accessibilityIdentifier("create-account")
            }.font(.system(size: 15)).frame(maxWidth: .infinity)
        }
        .padding(.horizontal, 20).padding(.bottom, 12).tint(t.accentDeep)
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
        .tint(t.accentDeep).onChange(of: code) { _, v in change(v) }
        .onAppear { focused = true }
    }
}

/// PI-K50/K51 (and PI-A23/A24): first sign-in on this device, the 12 words bring the master key. One box per word;
/// pasting the whole phrase into any box spreads it across the boxes. "approve from another device" starts the link flow.
struct RecoveryView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var words = Array(repeating: "", count: 12)
    @FocusState private var focus: Int?

    private var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " ") }
    private var complete: Bool { !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }
    /// core's "invalid recovery phrase" arrives as this message (AppModel.message).
    private var wrongWords: Bool { app.error?.hasPrefix("These words don't match") == true }

    /// A box is wrong when its word is not a BIP39 word. When all 12 are list words core cannot say which is wrong.
    private func isWrong(_ i: Int) -> Bool {
        let w = words[i].trimmingCharacters(in: .whitespaces).lowercased()
        return wrongWords && !w.isEmpty && !localWordSuggestions(prefix: w, limit: 20).contains(w)
    }

    private func spread(_ i: Int, _ v: String) {
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { words[i] = parts[0]; focus = i + 1; return }
        guard parts.count > 1 else { words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        for (k, p) in parts.enumerated() where i + k < 12 { words[i + k] = p }
        focus = min(i + parts.count, 11)
    }

    private func box(_ i: Int) -> some View {
        let wrong = isWrong(i)
        return HStack(spacing: 6) {
            Text("\(i + 1)").font(.system(size: 10, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 14, alignment: .trailing)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.system(size: 13, design: .monospaced)).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(i == 11 ? .go : .next)
                .focused($focus, equals: i)
                .onSubmit { if i < 11 { focus = i + 1 } else if complete { go() } }
                .accessibilityIdentifier(i == 0 ? "phrase" : "word-\(i + 1)")
        }
        .padding(.horizontal, 8).frame(height: 37)
        .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl)
            .stroke(wrong ? t.errorOutline : focus == i ? t.accentDeep : t.cardBorder, lineWidth: wrong || focus == i ? 1.5 : 0.5))
    }

    private func go() { guard complete, !app.busy else { return }; Task { await app.finishWithPhrase(phrase) } }

    private var helper: Text {
        let a = AttributedString("Your password is right. Enter your master key (12 words; paste all 12 into any box), or ")
        var l = AttributedString("approve from another device")
        l.link = URL(string: "bb-link://approve")
        l.underlineStyle = .single
        return Text(a + l + AttributedString("."))
    }

    private var banner: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "exclamationmark.circle").font(.system(size: 14)).foregroundStyle(t.errorOutline).padding(.top, 1)
            VStack(alignment: .leading, spacing: 1) {
                Text("These words don't match your master key").font(.system(size: 13, weight: .bold))
                Text("Check them against what you saved. Nothing was restored.").font(.system(size: 13))
            }.foregroundStyle(t.text)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .background(t.errorTint, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier("wrong-words")
    }

    private var restore: some View {
        Button(action: go) {
            ZStack {
                if app.busy { ProgressView().tint(t.accentTextOn) } else {
                    Label("Restore keys", systemImage: "key").font(.system(size: 17, weight: .semibold))
                }
            }
            .frame(maxWidth: .infinity).frame(height: 50)
            .foregroundStyle(complete ? t.accentTextOn : t.dark ? Color(hex: 0x17130f) : t.accentTextOn.opacity(0.55))
            .background(complete ? t.accent : t.accentDim, in: RoundedRectangle(cornerRadius: Radius.xl))
        }.disabled(!complete || app.busy).accessibilityIdentifier("recover")
    }

    var body: some View {
        if app.link != nil { DeviceLinkView() } else { form }
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { Task { await app.signOut() } } label: {
                Label("Sign in", systemImage: "chevron.left").font(.system(size: 17))
            }.foregroundStyle(t.text).padding(.top, Space.lg).padding(.horizontal, 20).padding(.bottom, Space.md)
                .accessibilityIdentifier("recover-back")
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Set up this device").font(.system(size: 34, weight: .bold)).tracking(-0.8)
                        Text("This iPhone doesn't have your encryption keys yet. Restore them to continue.")
                            .font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    }
                    if wrongWords {
                        banner
                    } else {
                        helper.font(.system(size: 13)).foregroundStyle(t.textTertiary).tint(t.text)
                            .environment(\.openURL, OpenURLAction { _ in Task { await app.beginLink() }; return .handled })
                            .accessibilityIdentifier("approve-other-device")
                    }
                    VStack(spacing: 8) {
                        ForEach(0..<4, id: \.self) { r in
                            HStack(spacing: 8) { ForEach(0..<3, id: \.self) { c in box(r * 3 + c) } }
                        }
                    }
                    if !wrongWords { ErrorLine(text: app.error) }
                    restore
                    Button("I've lost my master key") { if let u = URL(string: "https://app.beebeeb.io/recover-with-phrase") { UIApplication.shared.open(u) } }
                        .underline().font(.system(size: 15)).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                        .accessibilityIdentifier("lost-phrase")
                }.padding(.horizontal, 20).padding(.bottom, 12)
            }.scrollDismissesKeyboard(.interactively)
        }
        .onChange(of: words) { _, _ in if app.error != nil { app.error = nil } }
        .tint(t.accentDeep).environment(\.colorScheme, t.dark ? .dark : .light)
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
    var body: some View {
        VStack(spacing: Space.lg) {
            Spacer()
            ZStack {
                RoundedRectangle(cornerRadius: 18).fill(t.accent).frame(width: 64, height: 64)
                Image(systemName: "lock.fill").font(.system(size: 28)).foregroundStyle(t.accentTextOn)
            }
            Text("Pass is locked").font(.system(size: 26, weight: .bold))
            Text(app.email).font(.system(size: 15)).foregroundStyle(t.textTertiary)
            Spacer()
            if app.faceIdFailed {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Face ID didn't recognize you").font(.system(size: 14, weight: .semibold))
                    Text("Nothing was unlocked. Try again, or use your password.").font(.system(size: 14))
                }.foregroundStyle(t.redText).frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("faceid-failed")
            }
            ErrorLine(text: app.error)
            if app.faceIdEnabled && !usePassword {
                PrimaryButton(title: app.faceIdFailed ? "Try Face ID again" : "Unlock with Face ID", busy: app.busy, id: "faceid-unlock") {
                    Task { await app.unlockWithFaceID() }
                }
                Button("Use password") { usePassword = true }.foregroundStyle(t.textTertiary).accessibilityIdentifier("use-password")
            } else {
                BBField(label: "Password", icon: "lock", text: $password, secure: true, id: "unlock-password", onSubmit: submit) { EmptyView() }
                PrimaryButton(title: "Unlock", busy: app.busy, id: "unlock", action: submit)
                    .disabled(password.isEmpty)
            }
            Button("Sign out") { Task { await app.signOut() } }.foregroundStyle(t.textTertiary).accessibilityIdentifier("unlock-sign-out")
        }.padding(.horizontal, 20).padding(.bottom, 12)
        .tint(t.accentDeep).task { if app.faceIdEnabled { await app.unlockWithFaceID() } }
    }
}

/// PI-A31..A44: create an account in the app. Steps run in order through the uniffi sign-up; the master key (12 words) shows first, then three words confirm it, then the password.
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
    @State private var again = ""
    @FocusState private var wordFocus: Int?

    /// The 4-step bar covers the master key (words, confirm 3) and the password; the account steps before it have none.
    private var step: Int { app.signUpStep == .phrase ? 1 : app.signUpStep == .password ? 2 : 0 }
    private func name(_ s: SignUpStep) -> String {
        switch s {
        case .email: "Your email"
        case .verify: "Verify"
        case .terms: "Terms"
        case .phrase: "Master key"
        case .password: "Password"
        default: "Your email"
        }
    }

    private func back() {
        app.error = nil
        switch app.signUpStep {
        case .password:
            app.restartSignUp(message: "Your master key was already confirmed, so sign-up restarts. Enter your email to begin again.")
        case .phrase where confirming: confirming = false
        case .phrase: app.signUpStep = .terms
        default: app.cancelSignUp()
        }
    }

    private var backLabel: String { app.signUpStep == .password || (app.signUpStep == .phrase && confirming) ? "Master key" : "Back" }

    /// Back, then the 4-step bar (1 Master key, 2 Password); the account steps before it show Back only.
    private var header: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Button(action: back) {
                Label(backLabel, systemImage: "chevron.left").font(.system(size: 17, weight: backLabel == "Back" ? .regular : .medium))
            }.foregroundStyle(t.text).accessibilityIdentifier("signup-back")
            if step > 0 {
                HStack(spacing: 4) {
                    ForEach(1...4, id: \.self) { i in Capsule().fill(i <= step ? t.text : t.cardBorder).frame(height: 2) }
                    Text("\(step) of 4  \(name(app.signUpStep))").font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(t.textTertiary).fixedSize().padding(.leading, 6)
                }
            }
        }
    }

    private func title(_ s: String, _ sub: String) -> some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text(s).font(.system(size: 34, weight: .bold)).tracking(-0.8)
            Text(sub).font(.system(size: 17)).foregroundStyle(t.textSecondary)
        }
    }

    var body: some View {
        Group { signUpBody }.tint(t.accentDeep).environment(\.colorScheme, t.dark ? .dark : .light)
    }

    @ViewBuilder private var signUpBody: some View {
        if app.signUpStep == .done { done } else if app.signUpStep == .creating { creating } else {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    header.padding(.top, Space.lg)
                    content
                }.padding(.horizontal, 20).padding(.bottom, 12)
            }.scrollDismissesKeyboard(.interactively)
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
        case .phrase:
            if confirming { confirm } else { phrase }
        case .password:
            let c = localPasswordCheck(password: password)
            title("Choose a password for this device", "Your password only unlocks your master key on this device.")
            PwField(label: "Password", text: $password, id: "signup-password", reveal: $reveal)
                .textContentType(.newPassword)
            StrengthBar(password: password, minLength: app.minPassword, score: Int(c.score))
            ConfirmPwField(text: $again, reveal: reveal, onSubmit: setPassword)
                .textContentType(.newPassword)
            if !again.isEmpty && password != again {
                Text("The two passwords don't match.").font(.system(size: 14)).foregroundStyle(t.redText)
                    .accessibilityIdentifier("password-mismatch")
            }
            Text("Checked against known breaches on Beebeeb's own servers. Only a short hash prefix leaves this iPhone, never the password.")
                .font(.system(size: 12)).foregroundStyle(t.textTertiary)
            ErrorLine(text: app.error)
            PrimaryButton(title: "Continue", busy: app.busy, id: "signup-set-password", action: setPassword)
                .modifier(DimWhenDisabled()).disabled(!passwordValid)
        default: EmptyView()
        }
    }

    private var phrase: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Your master key", "Your master key: 12 words. Your password only unlocks it on this device. Anyone with these words can open your vault; without them, a forgotten password means the data is gone. Beebeeb can't recover it.")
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
                Text("Write them on paper. Don't screenshot them or send them.")
                    .font(.system(size: 14))
            }.foregroundStyle(t.redText).frame(maxWidth: .infinity, alignment: .leading)
            Toggle(isOn: $saved) { Text("I have saved my master key somewhere safe, outside Beebeeb.").font(.system(size: 15)) }
                .toggleStyle(CheckToggle()).accessibilityIdentifier("signup-saved")
            PrimaryButton(title: "Continue", id: "signup-phrase-continue") { answers = ["", "", ""]; app.error = nil; confirming = true }
                .disabled(!saved)
        }
    }

    private var confirm: some View {
        let n = app.challenge.map(String.init)
        let list = n.count == 3 ? "\(n[0]), \(n[1]) and \(n[2])" : n.joined(separator: ", ")
        let prefix = wordFocus.map { answers[$0].trimmingCharacters(in: .whitespaces).lowercased() } ?? ""
        let hints = prefix.isEmpty ? [] : Array(localWordSuggestions(prefix: prefix, limit: 3))
        return VStack(alignment: .leading, spacing: Space.lg) {
            title("Confirm your master key", "Type words \(list) of your master key.")
            ForEach(0..<3, id: \.self) { i in
                wordField(i)
            }
            HStack(spacing: 8) {
                Text("Suggestions:").font(.system(size: 14)).foregroundStyle(t.textTertiary)
                ForEach(hints, id: \.self) { w in
                    Button { if let f = wordFocus { answers[f] = w; wordFocus = f < 2 ? f + 1 : nil } } label: {
                        Text(w).font(.system(size: 14, weight: .medium)).padding(.horizontal, 12).padding(.vertical, 6)
                            .background(t.badge, in: Capsule())
                    }.foregroundStyle(t.text).accessibilityIdentifier("suggestion-\(w)")
                }
                Spacer(minLength: 0)
                Button("Show the words again") { confirming = false }
                    .underline().font(.system(size: 14)).foregroundStyle(t.text).accessibilityIdentifier("signup-show-again")
            }
            ErrorLine(text: app.error)
            PrimaryButton(title: "Confirm", busy: app.busy, id: "signup-confirm") { Task { await app.signUpConfirm(answers) } }
                .modifier(DimWhenDisabled()).disabled(answers.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty })
        }
        .onAppear { wordFocus = 0 }
    }

    private func wordField(_ i: Int) -> some View {
        let focused = wordFocus == i
        return VStack(alignment: .leading, spacing: 6) {
            Text("Word \(i < app.challenge.count ? app.challenge[i] : 0)").font(.system(size: 13, weight: .medium))
                .foregroundStyle(t.textSecondary).padding(.leading, 4).accessibilityIdentifier("signup-word-label-\(i + 1)")
            TextField("", text: Binding(get: { answers[i] }, set: { answers[i] = $0 }))
                .font(.system(size: 17, design: .monospaced)).textInputAutocapitalization(.never).autocorrectionDisabled()
                .focused($wordFocus, equals: i).submitLabel(i == 2 ? .done : .next)
                .onSubmit { wordFocus = i < 2 ? i + 1 : nil }
                .accessibilityIdentifier("signup-word-\(i + 1)")
                .padding(.horizontal, 14).frame(height: 42)
                .background(focused ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focused ? t.accentDeep : t.cardBorder, lineWidth: focused ? 1.5 : 0.5))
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
    private var passwordValid: Bool { password.count >= app.minPassword && password == again }
    private func setPassword() {
        guard passwordValid, !app.busy else { return }
        Task { await app.signUpPassword(password) }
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

/// PI-K03 "Confirm password": lock and dots, no eye (the Password field above reveals both).
private struct ConfirmPwField: View {
    @Environment(\.theme) private var t
    @Binding var text: String
    var reveal: Bool
    var onSubmit: () -> Void
    @FocusState private var focused: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Confirm password").font(.system(size: 13, weight: .medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: 10) {
                Image(systemName: "lock").foregroundStyle(t.textTertiary).frame(width: 18)
                Group { if reveal { TextField("", text: $text) } else { SecureField("", text: $text) } }
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .focused($focused).accessibilityIdentifier("signup-password-again").submitLabel(.go).onSubmit(onSubmit)
            }
            .font(.system(size: 17)).padding(.horizontal, 14).frame(height: 46)
            .background(focused ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(focused ? t.accentDeep : t.cardBorder, lineWidth: focused ? 1.5 : 0.5))
        }
    }
}
