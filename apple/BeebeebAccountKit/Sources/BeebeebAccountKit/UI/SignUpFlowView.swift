import SwiftUI

/// "Create your Beebeeb account": email, code, terms, password (PI-L02 to PI-L05b). The master-key step is the host's:
/// the view ends by calling `onCreated` once `setPassword` has succeeded.
public struct SignUpFlowView: View {
    enum Step: Int { case email = 1, code, terms, password }

    /// Where the flow starts and what it shows; the snapshot tests set one, the app takes the default.
    struct Start {
        var step: Step = .email
        var email = ""
        var code = ""
        var codeError = false
        var secondsLeft = 0
        var ownPassword = false
        var password: String?
        var again = ""
        var agreed = false
        var understood = false
        var autoFocus = true
    }

    let backend: any AuthBackend
    let onCreated: () -> Void
    /// Called with the password just set, and whether this view made it, before `onCreated` (a host that keeps it).
    public var onPasswordSet: ((String, Bool) -> Void)?

    @Environment(\.theme) private var t
    @State private var step: Step
    @State private var email: String
    @State private var code: String
    @State private var codeError: Bool
    @State private var error: String?
    @State private var busy = false
    @State private var resent = false
    @State private var secondsLeft: Int
    @State private var agreed: Bool
    @State private var understood: Bool
    @State private var password: String
    @State private var again: String
    @State private var own: Bool
    @State private var reveal: Bool
    @State private var generated: String
    private let autoFocus: Bool
    @FocusState private var focus: Field?
    private enum Field { case email, password, again }

    public init(backend: any AuthBackend, onCreated: @escaping () -> Void) {
        self.init(backend: backend, onCreated: onCreated, start: Start())
    }

    init(backend: any AuthBackend, onCreated: @escaping () -> Void, start s: Start) {
        self.backend = backend; self.onCreated = onCreated
        let made = s.password ?? Self.generate()
        _step = State(initialValue: s.step); _email = State(initialValue: s.email); _code = State(initialValue: s.code)
        _codeError = State(initialValue: s.codeError)
        _error = State(initialValue: s.codeError ? Self.wrongCode : nil)
        _secondsLeft = State(initialValue: s.secondsLeft)
        _agreed = State(initialValue: s.agreed); _understood = State(initialValue: s.understood)
        _own = State(initialValue: s.ownPassword)
        _generated = State(initialValue: made)
        _password = State(initialValue: s.ownPassword ? (s.password ?? "") : made)
        _again = State(initialValue: s.again)
        _reveal = State(initialValue: false)
        autoFocus = s.autoFocus
    }

    static let wrongCode = "That code is not right, or it has expired."

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            header
            switch step {
            case .email: emailStep
            case .code: codeStep
            case .terms: termsStep
            case .password: passwordStep
            }
        }
        .padding(.horizontal, Space.xl).padding(.top, Space.md).padding(.bottom, Space.lg)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(t.bg)
        .task(id: step) { await countdown() }
    }

    // MARK: pieces

    private var header: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            if step != .email {
                Button { back() } label: { Label("Back", systemImage: "chevron.left").labelStyle(.titleAndIcon).font(.body) }
                    .foregroundStyle(t.text).accessibilityIdentifier("signup-back")
            }
            HStack(spacing: Space.sm) {
                HStack(spacing: Space.sm) {
                    ForEach(1...5, id: \.self) { i in
                        Capsule().fill(i <= step.rawValue ? t.text : t.separatorStrong).frame(height: 3)
                    }
                }
                Text("\(step.rawValue) of 5").font(.system(.footnote, design: .monospaced)).foregroundStyle(t.textTertiary)
                    .accessibilityIdentifier("signup-step")
                Text(stepName).font(.system(.footnote, design: .monospaced)).foregroundStyle(t.textTertiary)
            }
        }
    }

    private var stepName: String {
        switch step { case .email: "Email"; case .code: "Verify"; case .terms: "Terms"; case .password: "Password" }
    }

    private func title(_ text: String, _ sub: String) -> some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text(text).font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("signup-title").accessibilityAddTraits(.isHeader)
            Text(sub).font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private func fieldBox<C: View>(failed: Bool = false, focused: Bool = false, @ViewBuilder _ c: () -> C) -> some View {
        c().padding(.horizontal, Space.lg).frame(minHeight: 48)
            .background(t.surface, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl)
                .stroke(failed ? t.red : (focused ? t.accent : t.cardBorder), lineWidth: failed || focused ? 2 : 0.5))
    }

    private func label(_ s: String) -> some View {
        Text(s).font(.subheadline.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, Space.xs)
    }

    private func errorLine(_ s: String?) -> some View {
        Group { if let s { Text(s).font(.footnote).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("signup-error") } }
    }

    private func primary(_ title: String, id: String, enabled: Bool, action: @escaping () -> Void) -> some View {
        AmberButton(title: title, sub: nil, busy: busy, id: id, action: action).disabled(!enabled || busy)
    }

    // MARK: step 1, email (PI-L02)

    private var emailOK: Bool { email.contains("@") && !email.trimmingCharacters(in: .whitespaces).isEmpty }

    private var emailStep: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Create your Beebeeb account", "Sync needs an account. This vault keeps its master key: no new words to write down.")
            VStack(alignment: .leading, spacing: Space.sm) {
                label("Email")
                fieldBox(focused: autoFocus) {
                    HStack(spacing: Space.md) {
                        Image(systemName: "envelope").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                        TextField("", text: $email).keyboardType(.emailAddress).textContentType(.emailAddress)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .focused($focus, equals: .email).submitLabel(.next).onSubmit(sendCode)
                            .accessibilityIdentifier("signup-email")
                    }
                }
                Text("We'll send a \(backend.codeLength)-digit code to this address.").font(.footnote).foregroundStyle(t.textTertiary)
                    .padding(.leading, Space.xs)
            }
            errorLine(error)
            Spacer(minLength: 0)
            primary("Send the code", id: "signup-send", enabled: emailOK, action: sendCode)
        }
        .onAppear { if autoFocus { focus = .email } }
    }

    private func sendCode() {
        guard emailOK, !busy else { return }
        let e = email.trimmingCharacters(in: .whitespaces)
        run { try await backend.signUpStart(email: e) } done: {
            email = e; code = ""; codeError = false; resent = false; secondsLeft = Self.resendWait; step = .code
        }
    }

    // MARK: step 2, code (PI-L03, PI-L03b)

    private var codeStep: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Check your email", "If this address can be used, we sent an email. Open it to continue. If you already have an account, the email says so and links to sign-in.")
            VStack(alignment: .leading, spacing: Space.sm) {
                label("\(backend.codeLength)-digit code")
                CodeBoxes(code: $code, length: backend.codeLength, failed: codeError, id: "signup-code", autoFocus: autoFocus) { c in verify(c) }
                    .onChange(of: code) { _, _ in if codeError { codeError = false; error = nil } }
                if codeError { Text(Self.wrongCode).font(.footnote).foregroundStyle(t.redText).padding(.leading, Space.xs)
                    .accessibilityIdentifier("signup-error") }
                else if let error { Text(error).font(.footnote).foregroundStyle(t.redText).padding(.leading, Space.xs)
                    .accessibilityIdentifier("signup-error") }
            }
            VStack(spacing: Space.sm) {
                if secondsLeft > 0 {
                    Text("You can ask for a new code in \(Text(Self.clock(secondsLeft)).font(.system(.body, design: .monospaced)))")
                        .foregroundStyle(t.textTertiary).accessibilityIdentifier("signup-resend-wait")
                } else {
                    Button("Send a new code") { resend() }.foregroundStyle(t.text).accessibilityIdentifier("signup-resend")
                }
                if resent { Text("If this address can be used, a new email is on its way.").font(.footnote).foregroundStyle(t.textTertiary) }
                Button("Use a different email") { error = nil; codeError = false; step = .email }.underline().foregroundStyle(t.text)
                    .accessibilityIdentifier("signup-different-email")
            }.font(.body).frame(maxWidth: .infinity)
            Spacer(minLength: 0)
            primary("Verify", id: "signup-verify", enabled: code.count == backend.codeLength) { verify(code) }
        }
    }

    private func verify(_ c: String) {
        guard c.count == backend.codeLength, !busy else { return }
        run({ try await backend.verifyEmail(code: c) }, wrongCode: true) { error = nil; codeError = false; step = .terms }
    }

    private func resend() {
        guard !busy else { return }
        run { try await backend.resendCode() } done: { resent = true; secondsLeft = Self.resendWait }
    }

    // MARK: step 3, terms (PI-L04)

    private var termsStep: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Terms and privacy", "Two things to read, and one to understand.")
            card {
                VStack(spacing: 0) {
                    link("doc.text", "Terms of Service", "Opens beebeeb.io/terms", "https://beebeeb.io/terms", id: "signup-terms-link")
                    Divider().padding(.leading, 52)
                    link("shield", "Privacy Policy", "Opens beebeeb.io/privacy", "https://beebeeb.io/privacy", id: "signup-privacy-link")
                }
            }
            card {
                VStack(alignment: .leading, spacing: Space.md) {
                    check($agreed, "I accept the Terms of Service and the Privacy Policy.", id: "signup-agree")
                    check($understood, "I understand that Beebeeb can't recover my account if I forget my password and lose my master key.", id: "signup-understand")
                }.padding(14)
            }
            errorLine(error)
            Spacer(minLength: 0)
            primary("Continue", id: "signup-terms", enabled: agreed && understood) {
                run { try await backend.acceptTerms() } done: { step = .password }
            }
        }
    }

    private func card<C: View>(@ViewBuilder _ c: () -> C) -> some View {
        c().frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    private func link(_ icon: String, _ name: String, _ sub: String, _ url: String, id: String) -> some View {
        Group {
            if let u = URL(string: url) {
                Link(destination: u) {
                    HStack(spacing: 14) {
                        Image(systemName: icon).foregroundStyle(t.textSecondary).frame(width: 24).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(name).font(.body).foregroundStyle(t.text)
                            Text(sub).font(.subheadline).foregroundStyle(t.textSecondary)
                        }
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
                    }.padding(.horizontal, 14).padding(.vertical, 10).contentShape(Rectangle())
                }.accessibilityIdentifier(id)
            }
        }
    }

    private func check(_ on: Binding<Bool>, _ text: String, id: String) -> some View {
        Button { on.wrappedValue.toggle() } label: {
            HStack(alignment: .top, spacing: Space.md) {
                ZStack {
                    RoundedRectangle(cornerRadius: 5).fill(on.wrappedValue ? t.accent : t.surface)
                    RoundedRectangle(cornerRadius: 5).stroke(on.wrappedValue ? t.accentDeep : t.separatorStrong, lineWidth: 1.5)
                    if on.wrappedValue { Image(systemName: "checkmark").font(.system(size: 13, weight: .bold)).foregroundStyle(t.accentTextOn) }
                }.frame(width: 22, height: 22)
                Text(text).font(.footnote).foregroundStyle(t.text).multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
            }.contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityIdentifier(id)
        .accessibilityElement(children: .combine).accessibilityAddTraits(on.wrappedValue ? [.isButton, .isSelected] : .isButton)
    }

    // MARK: step 4, password (PI-L05, PI-L05b)

    private var min: Int { backend.minLength }
    private var ready: Bool { password.count >= min && (!own || again == password) }

    private var passwordStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            title("Account password", own ? "You sign in with it on your other devices and on beebeeb.io."
                  : "You sign in with it on your other devices and on beebeeb.io. We made a strong one for you.")
            VStack(alignment: .leading, spacing: Space.sm) {
                label("Password")
                fieldBox(focused: own && autoFocus) {
                    HStack(spacing: Space.md) {
                        Image(systemName: "lock").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                        Group {
                            if own && !reveal { SecureField("", text: $password) }
                            else if own { TextField("", text: $password).textInputAutocapitalization(.never).autocorrectionDisabled() }
                            else { Text(reveal ? password : String(repeating: "\u{2022}", count: password.count)).lineLimit(1) }
                        }
                        .font(own && !reveal ? .body : .system(.body, design: .monospaced)).textContentType(.newPassword)
                        .focused($focus, equals: .password).accessibilityIdentifier("signup-password")
                        Spacer(minLength: 0)
                        Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                            .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                            .accessibilityLabel(reveal ? Text("Hide password") : Text("Show password"))
                        if !own {
                            Button { password = Self.generate(); generated = password } label: { Image(systemName: "arrow.clockwise")
                                .foregroundStyle(t.textTertiary).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                                .accessibilityLabel(Text("Make another")).accessibilityIdentifier("signup-regenerate")
                        }
                    }
                }
                strength
            }
            if own {
                VStack(alignment: .leading, spacing: Space.sm) {
                    label("Confirm password")
                    fieldBox(failed: !again.isEmpty && again != password) {
                        HStack(spacing: Space.md) {
                            Image(systemName: "lock").foregroundStyle(t.textTertiary).accessibilityHidden(true)
                            Group { if reveal { TextField("", text: $again).textInputAutocapitalization(.never).autocorrectionDisabled() }
                                    else { SecureField("", text: $again) } }
                                .textContentType(.newPassword).focused($focus, equals: .again).submitLabel(.go).onSubmit(setPassword)
                                .accessibilityIdentifier("signup-password-again")
                        }
                    }
                    if !again.isEmpty && again != password {
                        Text("The two passwords differ.").font(.footnote).foregroundStyle(t.redText).padding(.leading, Space.xs)
                            .accessibilityIdentifier("password-differ")
                    }
                }
                Text("Mix upper and lowercase, and add a number or symbol.").font(.footnote).foregroundStyle(t.textTertiary)
                Button("Use a password from Pass") { own = false; password = generated; again = ""; reveal = false }
                    .underline().foregroundStyle(t.text).accessibilityIdentifier("signup-use-generated")
            } else {
                Text("It is saved for you with this account, and your master key doesn't change.").font(.footnote).foregroundStyle(t.textTertiary)
                Button("Choose my own password") { own = true; password = ""; again = ""; reveal = false; if autoFocus { focus = .password } }
                    .underline().foregroundStyle(t.text).accessibilityIdentifier("signup-own-password")
            }
            errorLine(error)
            Spacer(minLength: 0)
            primary("Continue", id: "signup-set-password", enabled: ready, action: setPassword)
        }
    }

    private var level: Int { Self.strength(password, min: min) }

    private var strength: some View {
        HStack(spacing: Space.sm) {
            HStack(spacing: Space.sm) {
                ForEach(0..<4, id: \.self) { i in
                    Capsule().fill(i < level ? (level <= 1 ? t.red : level == 2 ? t.accent : t.green) : t.separatorStrong).frame(height: 3)
                }
            }
            if !password.isEmpty {
                Text(password.count < min ? "Needs at least \(min) characters, \(min - password.count) more."
                     : ["", "Weak.", "Fair.", "Good.", "Strong."][level])
                    .font(.footnote).foregroundStyle(t.textTertiary).fixedSize()
                    .accessibilityIdentifier(password.count < min ? "password-short" : "password-strength")
            }
        }.padding(.horizontal, Space.xs)
    }

    private func setPassword() {
        guard ready, !busy else { return }
        let p = password, made = !own
        run { try await backend.setPassword(p) } done: { onPasswordSet?(p, made); onCreated() }
    }

    // MARK: behaviour

    private func back() {
        error = nil; codeError = false
        switch step {
        case .email: break
        case .code: step = .email
        case .terms: step = .code
        case .password: step = .terms
        }
    }

    /// One backend call: busy while it runs, its error shown calmly, `done` on success.
    private func run(_ call: @escaping () async throws -> Void, wrongCode: Bool = false, done: @escaping () -> Void) {
        busy = true; error = nil
        Task { @MainActor in
            defer { busy = false }
            do { try await call(); done() }
            catch {
                let msg = Self.message(error)
                if msg == Self.wrongCode { codeError = true; self.error = nil } else { self.error = msg }
            }
        }
    }

    private func countdown() async {
        while secondsLeft > 0 {
            try? await Task.sleep(nanoseconds: 1_000_000_000)
            if Task.isCancelled { return }
            secondsLeft -= 1
        }
    }

    static let resendWait = 60
    static func clock(_ s: Int) -> String { String(format: "%d:%02d", s / 60, s % 60) }

    /// Core's error codes to calm copy; raw server text never reaches the person.
    static func message(_ e: Error) -> String {
        let c = ((e as? AccountKitError)?.code ?? "\(e)").lowercased()
        if c.contains("code") && (c.contains("invalid") || c.contains("expired") || c.contains("wrong")) { return wrongCode }
        if c.contains("rate") { return "Too many tries. Wait a moment and try again." }
        if c.contains("network") || c.contains("offline") { return "You're offline. Check your connection and try again." }
        if c.contains("weak") || c.contains("short") { return "That password is too weak. Make it longer." }
        return "That didn't work. Try again in a moment."
    }

    /// 0...4: too short is 1 (red), then the classes present once long enough.
    static func strength(_ p: String, min: Int) -> Int {
        if p.isEmpty { return 0 }
        if p.count < min { return 1 }
        let classes = [p.contains { $0.isLowercase }, p.contains { $0.isUppercase }, p.contains { $0.isNumber },
                       p.contains { !$0.isLetter && !$0.isNumber }].filter { $0 }.count
        return Swift.min(4, Swift.max(2, classes + (p.count >= min + 6 ? 1 : 0)))
    }

    /// 24 characters from the system generator.
    static func generate() -> String {
        let pool = Array("abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789!$-_")
        var g = SystemRandomNumberGenerator()
        return String((0..<24).map { _ in pool.randomElement(using: &g)! })
    }
}
