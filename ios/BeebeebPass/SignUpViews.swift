import SwiftUI
import UniformTypeIdentifiers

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
