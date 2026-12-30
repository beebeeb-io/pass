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
        var error: String?
        var secondsLeft = 0
        var password: String?
        var again = ""
        var agreed = false
        var understood = false
        var autoFocus = true
    }

    let backend: any AuthBackend
    let onCreated: () -> Void
    /// The account is made on the key of a vault that is already on this device: the first step says that no new words come.
    let keepsMasterKey: Bool
    /// Tells the host the password step is working (the host disables its own back item meanwhile).
    public var onBusy: ((Bool) -> Void)?
    /// Leaves the flow from the first step. With it Back is the item in the page's navigation bar on every step, named
    /// `leaveTitle` on the first (PI-L02); without it Back stands above the steps and the first step has none.
    public var onLeave: (() -> Void)?
    public var leaveTitle = "Back"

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
    @State private var reveal: Bool
    private let autoFocus: Bool
    @FocusState private var focus: Field?
    @State private var codeFocused = false
    /// The text fields, and with `code` and `error` the places a step that scrolls brings into sight.
    private enum Field { case email, password, again, code, error }
    /// Height of what the step shows and of the room for it: only a step that does not fit scrolls.
    @State private var contentHeight: CGFloat = 0
    @State private var roomHeight: CGFloat = 0
    /// What a step that scrolls keeps in sight: the field or the error that came last.
    @State private var target: Field?
    @ScaledMetric(relativeTo: .callout) private var iconSize: CGFloat = 16

    /// `passwordFor`: the host comes back for another password; the flow opens on that step, for this email with the terms accepted
    /// and `passwordError`, what was wrong with the last one, under the fields.
    /// `codeRefusedFor`: the host comes back because the email code was refused after these steps; the flow opens on the code step
    /// with its error line, the terms accepted and the password still typed.
    public init(backend: any AuthBackend, onCreated: @escaping () -> Void, passwordFor email: String? = nil, passwordError: String? = nil,
                codeRefusedFor refused: (email: String, password: String)? = nil, keepsMasterKey: Bool = false) {
        let start = refused.map { Start(step: .code, email: $0.email, codeError: true, password: $0.password, again: $0.password, agreed: true, understood: true) }
            ?? email.map { Start(step: .password, email: $0, error: passwordError, agreed: true, understood: true) } ?? Start()
        self.init(backend: backend, onCreated: onCreated, start: start, keepsMasterKey: keepsMasterKey)
    }

    init(backend: any AuthBackend, onCreated: @escaping () -> Void, start s: Start, keepsMasterKey: Bool = false) {
        self.backend = backend; self.onCreated = onCreated; self.keepsMasterKey = keepsMasterKey
        _step = State(initialValue: s.step); _email = State(initialValue: s.email); _code = State(initialValue: s.code)
        _codeError = State(initialValue: s.codeError)
        _error = State(initialValue: s.codeError ? Self.wrongCode : s.error)
        _secondsLeft = State(initialValue: s.secondsLeft)
        _agreed = State(initialValue: s.agreed); _understood = State(initialValue: s.understood)
        _password = State(initialValue: s.password ?? "")
        _again = State(initialValue: s.again)
        _reveal = State(initialValue: false)
        autoFocus = s.autoFocus
    }

    static let wrongCode = "That code is not right, or it has expired."

    public var body: some View {
        #if os(iOS)
        ByWindow { blockPage } phone: { NavigationStack { phonePage.navigationBarTitleDisplayMode(.inline) } }
            .task(id: secondsLeft > 0) { await countdown() }   // each new wait starts it again
            .onChange(of: busy) { _, b in onBusy?(b) }
        #else
        phonePage
            .task(id: secondsLeft > 0) { await countdown() }   // each new wait starts it again
            .onChange(of: busy) { _, b in onBusy?(b) }
        #endif
    }

    #if os(iOS)
    private var wayBack: (@MainActor () -> Void)? {
        if busy || (onLeave == nil && step == .email) { return nil }
        return { back() }
    }

    /// The same parts in a large window, as one block.
    private var blockPage: some View {
        NavigationStack {
            ScrollViewReader { scroll in
                BlockPage(ground: t.bg, back: wayBack, backLabel: step == .email ? leaveTitle : String(localized: "Back")) {
                    header.blockPart(.head)
                    blockHeading.blockPart(.head)
                    blockStep
                    stepButton
                }
                .id(step)   // each step starts at its top
                // The keyboard is up, or something is wrong: the field with its line comes into sight.
                .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.bottom } action: { _ in show(scroll) }
                // As on the iPhone: an error that is there when the keyboard comes up stays in sight; typing moves on to the field.
                .onChange(of: focused) { old, f in target = shownError != nil && (old == nil || f == nil) ? .error : f; show(scroll) }
                .onChange(of: [password, again]) { target = focused; show(scroll) }
                .onChange(of: shownError) { _, e in
                    target = e == nil ? focused : .error
                    if e != nil { show(scroll) }
                }
            }
        }
    }

    private var blockHeading: some View {
        let (head, lead) = heading
        return VStack(alignment: .leading, spacing: Space.md) {
            Text(head).font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("signup-title").accessibilityAddTraits(.isHeader)
            Text(lead).font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private var heading: (title: String, sub: String) {
        switch step {
        case .email: ("Create your Beebeeb account", keepsMasterKey ? "Sync needs an account. This vault keeps its master key: no new words to write down." : "Sync needs an account.")
        case .code: ("Check your email", "If this address can be used, we sent an email. Open it to continue. If you already have an account, the email says so and links to sign-in.")
        case .terms: ("Terms and privacy", "Two things to read, and one to understand.")
        case .password: ("Choose your master password", "You sign in with it on your other devices and on beebeeb.io, and it unlocks your vault.")
        }
    }

    @ViewBuilder private var blockStep: some View {
        switch step {
        case .email:
            VStack(alignment: .leading, spacing: Self.fieldGap) {
                label("Email")
                fieldBox("envelope", focused: focus == .email) {
                    TextField("", text: $email).keyboardType(.emailAddress).textContentType(.emailAddress)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .focused($focus, equals: .email).submitLabel(.next).onSubmit(sendCode)
                        .accessibilityIdentifier("signup-email").padding(.vertical, Space.sm)
                }.id(Field.email)
                emailNote.padding(.leading, Space.xs)
            }
            .onAppear { if autoFocus { focus = .email } }
            blockErrorLine
        case .code:
            VStack(alignment: .leading, spacing: Self.fieldGap) {
                label("\(backend.codeLength)-digit code")
                box(failed: codeError, focused: codeFocused) {
                    CodeField(code: $code, focused: $codeFocused, length: backend.codeLength, id: "signup-code", autoFocus: autoFocus) { c in verify(c) }
                }.id(Field.code)
                .onChange(of: code) { _, _ in if codeError { codeError = false; error = nil } }
                blockErrorLine.padding(.leading, Space.xs)
            }
            blockCodeLinks
        case .terms:
            blockTerms
        case .password:
            blockPassword
            passwordNote
            blockErrorLine
        }
    }

    private var emailNote: some View {
        Text("We'll send \(Self.article(backend.codeLength)) \(backend.codeLength)-digit code to this address.")
            .font(.footnote).foregroundStyle(t.textTertiary)
    }

    private var passwordNote: some View {
        Text("Mix upper and lowercase, and add a number or symbol.")
            .font(.footnote).foregroundStyle(t.textTertiary).fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var blockPassword: some View {
        VStack(alignment: .leading, spacing: Self.fieldGap) {
            label("Password")
            fieldBox("lock", focused: focus == .password) {
                Group {
                    if reveal { TextField("", text: $password).textInputAutocapitalization(.never).autocorrectionDisabled() }
                    else { SecureField("", text: $password) }
                }
                .textContentType(.newPassword).focused($focus, equals: .password).accessibilityIdentifier("signup-password")
                .padding(.vertical, Space.sm)
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").font(.callout).foregroundStyle(t.textTertiary)
                    .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                    .accessibilityLabel(reveal ? Text("Hide password") : Text("Show password"))
                    .padding(.trailing, -7)
            }.id(Field.password)
            phoneStrength
        }
        .onAppear { if autoFocus { focus = .password } }
        VStack(alignment: .leading, spacing: Self.fieldGap) {
            label("Confirm password")
            fieldBox("lock", failed: !again.isEmpty && again != password, focused: focus == .again) {
                Group { if reveal { TextField("", text: $again).textInputAutocapitalization(.never).autocorrectionDisabled() }
                        else { SecureField("", text: $again) } }
                    .textContentType(.newPassword).focused($focus, equals: .again).submitLabel(.go).onSubmit(setPassword)
                    .accessibilityIdentifier("signup-password-again").padding(.vertical, Space.sm)
            }.id(Field.again)
            if !again.isEmpty && again != password {
                Text("The two passwords differ.").font(.footnote).foregroundStyle(t.redText).padding(.leading, Space.xs)
                    .accessibilityIdentifier("password-differ")
            }
        }
    }

    @ViewBuilder private var blockTerms: some View {
        card {
            VStack(spacing: 0) {
                phoneLink("doc.text", "Terms of Service", "Opens beebeeb.io/terms", "https://beebeeb.io/terms", id: "signup-terms-link")
                Divider().padding(.leading, 52)
                phoneLink("shield", "Privacy Policy", "Opens beebeeb.io/privacy", "https://beebeeb.io/privacy", id: "signup-privacy-link")
            }
        }
        card {
            VStack(alignment: .leading, spacing: Space.md) {
                phoneCheck($agreed, "I accept the Terms of Service and the Privacy Policy.", id: "signup-agree")
                phoneCheck($understood, "I understand that Beebeeb can't recover my account if I forget my password and lose my master key.", id: "signup-understand")
            }.padding(14)
        }
        blockErrorLine
    }

    private var blockErrorLine: some View {
        Group {
            if let s = shownError {
                Text(s).font(.footnote).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("signup-error").id(Field.error)
            }
        }
    }

    private var blockCodeLinks: some View {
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
        }
        .font(.body).frame(maxWidth: .infinity)
    }
    #endif

    private var phonePage: some View {
        // The button stays above the keyboard; what is over it scrolls once it does not fit (large text, a small iPhone).
        VStack(spacing: 0) {
            if onLeave == nil, step != .email { backButton }
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: Space.lg) {
                        header
                        switch step {
                        case .email: phoneEmailStep
                        case .code: phoneCodeStep
                        case .terms: phoneTermsStep
                        case .password: phonePasswordStep
                        }
                    }
                    .padding(.horizontal, Space.xl).padding(.top, Space.md).padding(.bottom, Space.lg)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0; phoneShow(scroll) }   // a line that appears
                }
                .scrollBounceBehavior(.basedOnSize)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { roomHeight = $0; phoneShow(scroll) }
                .id(step)   // each step starts at its top
                // An error that is there when the keyboard comes up (the host came back with it) stays in sight; typing moves on to the field.
                .onChange(of: focused) { old, f in target = shownError != nil && (old == nil || f == nil) ? .error : f; phoneShow(scroll) }
                .onChange(of: [password, again]) { target = focused; phoneShow(scroll) }
                .onChange(of: shownError) { _, e in
                    target = e == nil ? focused : .error
                    if e != nil { phoneShow(scroll) }
                }
            }
            stepButton.padding(.horizontal, Space.xl).padding(.bottom, Space.lg)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(t.bg)
        .toolbar {
            if onLeave != nil {
                ToolbarItem(placement: .topBarLeading) {
                    Button { back() } label: { Label(step == .email ? leaveTitle : "Back", systemImage: "chevron.left").labelStyle(.titleAndIcon) }
                        .disabled(busy).accessibilityIdentifier("signup-back")
                }
            }
        }
    }

    /// The error line of this step.
    private var shownError: String? { step == .code && codeError ? Self.wrongCode : error }

    #if os(iOS)
    /// A turn later, so the new layout is there.
    private func show(_ scroll: ScrollViewProxy) {
        Task { @MainActor in
            guard let target else { return }
            withAnimation { scroll.scrollTo(target, anchor: target == .error ? nil : .center) }
        }
    }
    #endif

    private var stepName: String {
        switch step { case .email: "Email"; case .code: "Verify"; case .terms: "Terms"; case .password: "Password" }
    }

    private func primary(_ title: String, id: String, enabled: Bool, action: @escaping () -> Void) -> some View {
        AmberButton(title: title, sub: nil, busy: busy, id: id, action: action).disabled(!enabled || busy)
    }

    @ViewBuilder private var stepButton: some View {
        switch step {
        case .email: primary("Send the code", id: "signup-send", enabled: emailOK, action: sendCode)
        case .code: primary("Verify", id: "signup-verify", enabled: code.count == backend.codeLength) { verify(code) }
        case .terms:
            primary("Continue", id: "signup-terms", enabled: agreed && understood) {
                run { try await backend.acceptTerms() } done: { step = .password }
            }
        case .password: primary("Continue", id: "signup-set-password", enabled: ready, action: setPassword)
        }
    }

    // MARK: step 1, email (PI-L02)

    private var emailOK: Bool { email.contains("@") && !email.trimmingCharacters(in: .whitespaces).isEmpty }

    private func sendCode() {
        guard emailOK, !busy else { return }
        let e = email.trimmingCharacters(in: .whitespaces)
        run { try await backend.signUpStart(email: e) } done: {
            email = e; code = ""; resent = false; secondsLeft = Self.resendWait; step = .code
        }
    }

    // MARK: step 2, code (PI-L03, PI-L03b)

    private func verify(_ c: String) {
        guard c.count == backend.codeLength, !busy else { return }
        run({ try await backend.verifyEmail(code: c) }, wrongCode: true) { step = .terms }
    }

    private func resend() {
        guard !busy else { return }
        // The old code no longer counts: an empty field takes the new one at once.
        run { try await backend.resendCode() } done: { code = ""; resent = true; secondsLeft = Self.resendWait }
    }

    // MARK: step 4, password (PI-L05, PI-L05b)

    private var min: Int { backend.minLength }
    private var ready: Bool { password.count >= min && again == password }

    private var level: Int { Self.strength(password, min: min) }

    private func setPassword() {
        guard ready, !busy else { return }
        let p = password
        run { try await backend.setPassword(p) } done: { onCreated() }
    }

    // MARK: phone page pieces

    /// The field that has the keyboard.
    private var focused: Field? { step == .code ? (codeFocused ? .code : nil) : focus }

    /// Brings `target` into sight, a turn later so the new layout and the last target are there; a step that fits stays as it is.
    /// It scrolls no further than needed, so the title stays in view as long as there is room for it.
    private func phoneShow(_ scroll: ScrollViewProxy) {
        Task { @MainActor in
            guard let target, contentHeight > roomHeight else { return }
            withAnimation { scroll.scrollTo(target) }
        }
    }

    /// Back stays in place while the step scrolls. Its size is limited so the field keeps its room.
    private var backButton: some View {
        Button { back() } label: { Label("Back", systemImage: "chevron.left").labelStyle(.titleAndIcon).font(.body) }
            .disabled(busy).foregroundStyle(t.text).accessibilityIdentifier("signup-back")
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            .padding(.horizontal, Space.xl).padding(.top, Space.md).padding(.bottom, Space.lg - Space.md)   // with the top of the step: one gap
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var header: some View {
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

    private func title(_ text: String, _ sub: String) -> some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text(text).font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("signup-title").accessibilityAddTraits(.isHeader)
            Text(sub).font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    /// From a label to its field and from the field to the line under it.
    private static let fieldGap: CGFloat = 6

    /// A field with its icon (PI-L02, PI-L05b).
    private func fieldBox<C: View>(_ icon: String, failed: Bool = false, focused: Bool, @ViewBuilder _ c: () -> C) -> some View {
        box(failed: failed, focused: focused) {
            HStack(spacing: 10) {
                Image(systemName: icon).resizable().scaledToFit().frame(width: iconSize, height: iconSize)
                    .foregroundStyle(t.textTertiary).accessibilityHidden(true)
                c()
            }.padding(.horizontal, 13).tint(t.accentDeep)
        }
    }

    private func box<C: View>(failed: Bool, focused: Bool, @ViewBuilder _ c: () -> C) -> some View {
        FieldBox(failed: failed, focused: focused, content: c())
    }

    /// A field and the line under it: a step that scrolls brings them into sight together, a little free of the button.
    private func inSight<C: View>(_ field: Field, @ViewBuilder _ c: () -> C) -> some View {
        VStack(alignment: .leading, spacing: Self.fieldGap) { c() }
            .padding(.top, FieldRing.width).padding(.bottom, Space.sm).id(field)
            .padding(.top, -FieldRing.width).padding(.bottom, -Space.sm)
    }

    private func label(_ s: String) -> some View {
        Text(s).font(.footnote.weight(.medium)).foregroundStyle(t.textTertiary).padding(.leading, Space.xs)
    }

    private func phoneErrorLine(_ s: String?) -> some View {
        Group { if let s { Text(s).font(.footnote).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("signup-error").id(Field.error) } }
    }

    private var phoneEmailStep: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Create your Beebeeb account", keepsMasterKey ? "Sync needs an account. This vault keeps its master key: no new words to write down." : "Sync needs an account.")
            VStack(alignment: .leading, spacing: Self.fieldGap) {
                label("Email")
                fieldBox("envelope", focused: focus == .email) {
                    TextField("", text: $email).keyboardType(.emailAddress).textContentType(.emailAddress)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .focused($focus, equals: .email).submitLabel(.next).onSubmit(sendCode)
                        .accessibilityIdentifier("signup-email").padding(.vertical, Space.sm)
                }.padding(.vertical, FieldRing.width).id(Field.email).padding(.vertical, -FieldRing.width)
                Text("We'll send \(Self.article(backend.codeLength)) \(backend.codeLength)-digit code to this address.").font(.footnote).foregroundStyle(t.textTertiary)
                    .padding(.leading, Space.xs)
            }
            phoneErrorLine(shownError)
        }
        .onAppear { if autoFocus { focus = .email } }
    }

    private var phoneCodeStep: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Check your email", "If this address can be used, we sent an email. Open it to continue. If you already have an account, the email says so and links to sign-in.")
            VStack(spacing: Space.md) {
                VStack(alignment: .leading, spacing: Self.fieldGap) {
                    label("\(backend.codeLength)-digit code")
                    inSight(.code) {
                        box(failed: codeError, focused: codeFocused) {
                            CodeField(code: $code, focused: $codeFocused, length: backend.codeLength, id: "signup-code", autoFocus: autoFocus) { c in verify(c) }
                        }
                        .onChange(of: code) { _, _ in if codeError { codeError = false; error = nil } }
                        phoneErrorLine(shownError).padding(.leading, Space.xs)
                    }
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
            }
        }
    }

    private var phoneTermsStep: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            title("Terms and privacy", "Two things to read, and one to understand.")
            card {
                VStack(spacing: 0) {
                    phoneLink("doc.text", "Terms of Service", "Opens beebeeb.io/terms", "https://beebeeb.io/terms", id: "signup-terms-link")
                    Divider().padding(.leading, 52)
                    phoneLink("shield", "Privacy Policy", "Opens beebeeb.io/privacy", "https://beebeeb.io/privacy", id: "signup-privacy-link")
                }
            }
            card {
                VStack(alignment: .leading, spacing: Space.md) {
                    phoneCheck($agreed, "I accept the Terms of Service and the Privacy Policy.", id: "signup-agree")
                    phoneCheck($understood, "I understand that Beebeeb can't recover my account if I forget my password and lose my master key.", id: "signup-understand")
                }.padding(14)
            }
            phoneErrorLine(shownError)
        }
    }

    private func card<C: View>(@ViewBuilder _ c: () -> C) -> some View {
        c().frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    private func phoneLink(_ icon: String, _ name: String, _ sub: String, _ url: String, id: String) -> some View {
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

    private func phoneCheck(_ on: Binding<Bool>, _ text: String, id: String) -> some View {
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

    /// The person types and confirms their own master password: no path makes one they never saw.
    private var phonePasswordStep: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            title("Choose your master password", "You sign in with it on your other devices and on beebeeb.io, and it unlocks your vault.")
            VStack(alignment: .leading, spacing: Self.fieldGap) {
                label("Password")
                inSight(.password) {
                    fieldBox("lock", focused: focus == .password) {
                        Group {
                            if reveal { TextField("", text: $password).textInputAutocapitalization(.never).autocorrectionDisabled() }
                            else { SecureField("", text: $password) }
                        }
                        .textContentType(.newPassword).focused($focus, equals: .password).accessibilityIdentifier("signup-password")
                        .padding(.vertical, Space.sm)
                        Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").font(.callout).foregroundStyle(t.textTertiary)
                            .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                            .accessibilityLabel(reveal ? Text("Hide password") : Text("Show password"))
                            .padding(.trailing, -7)   // the icon sits as drawn, its tap area stays 44 pt
                    }
                    phoneStrength
                }
            }
            VStack(alignment: .leading, spacing: Self.fieldGap) {
                label("Confirm password")
                inSight(.again) {
                    fieldBox("lock", failed: !again.isEmpty && again != password, focused: focus == .again) {
                        Group { if reveal { TextField("", text: $again).textInputAutocapitalization(.never).autocorrectionDisabled() }
                                else { SecureField("", text: $again) } }
                            .textContentType(.newPassword).focused($focus, equals: .again).submitLabel(.go).onSubmit(setPassword)
                            .accessibilityIdentifier("signup-password-again").padding(.vertical, Space.sm)
                    }
                    if !again.isEmpty && again != password {
                        Text("The two passwords differ.").font(.footnote).foregroundStyle(t.redText).padding(.leading, Space.xs)
                            .accessibilityIdentifier("password-differ")
                    }
                    // In the field's block, so the step scrolls both into sight above the keyboard.
                    Text("Mix upper and lowercase, and add a number or symbol.").font(.footnote).foregroundStyle(t.textTertiary)
                        .fixedSize(horizontal: false, vertical: true).padding(.top, Space.md - Self.fieldGap)
                }
            }
            phoneErrorLine(shownError)
        }
        .onAppear { if autoFocus { focus = .password } }
    }

    /// The bars with their line beside them; with large text the line goes under them, or it would push the step off the screen.
    private var phoneStrength: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.sm) { phoneStrengthBars; phoneStrengthLine.fixedSize() }
            VStack(alignment: .leading, spacing: Space.sm) { phoneStrengthBars; phoneStrengthLine.fixedSize(horizontal: false, vertical: true) }
        }.padding(.horizontal, Space.xs)
    }

    private var phoneStrengthBars: some View {
        HStack(spacing: Space.sm) {
            ForEach(0..<4, id: \.self) { i in
                Capsule().fill(i < level ? (level <= 1 ? t.red : level == 2 ? t.accent : t.green) : t.separatorStrong).frame(height: 3)
            }
        }
    }

    @ViewBuilder private var phoneStrengthLine: some View {
        if !password.isEmpty {
            Text(password.count < min ? "Needs at least \(min) characters, \(min - password.count) more."
                 : ["", "Weak.", "Fair.", "Good.", "Strong."][level])
                .font(.footnote).foregroundStyle(t.textTertiary)
                .accessibilityIdentifier(password.count < min ? "password-short" : "password-strength")
        }
    }

    // MARK: behaviour

    private func back() {
        error = nil; codeError = false
        switch step {
        case .email: onLeave?()
        case .code: step = .email
        case .terms: step = .code
        case .password: step = .terms
        }
    }

    /// One backend call: busy while it runs, its error shown calmly, `done` on success.
    private func run(_ call: @escaping () async throws -> Void, wrongCode: Bool = false, done: @escaping () -> Void) {
        busy = true; error = nil; codeError = false
        Task { @MainActor in
            defer { busy = false }
            do { try await call(); done() }
            catch {
                let msg = Self.message(error)
                if msg == Self.wrongCode {
                    codeError = true; self.error = nil
                    // A backend that checks the code with the password: back to the code step, empty for the next one. The rest stays.
                    if step == .password { code = ""; step = .code }
                } else { self.error = msg }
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
    /// "an 8-digit code", "a 6-digit code".
    static func article(_ n: Int) -> String { [8, 11, 18].contains(n) ? "an" : "a" }
    static func clock(_ s: Int) -> String { String(format: "%d:%02d", s / 60, s % 60) }

    /// Core's error codes to calm copy; raw server text never reaches the person.
    public static func message(_ e: Error) -> String {
        let c = ((e as? AccountKitError)?.code ?? "\(e)").lowercased()
        if c.contains("code") && (c.contains("invalid") || c.contains("expired") || c.contains("wrong")) { return wrongCode }
        if c.contains("rate") { return "Too many tries. Wait a moment and try again." }
        if c.contains("network") || c.contains("offline") { return "You're offline. Check your connection and try again." }
        if c.contains("password_breached") { return "This password is in a data breach. Choose another one." }
        if c.contains("breach_check_failed") { return "We couldn't check this password. Try again in a moment." }
        if c.contains("region_unavailable") { return "Beebeeb isn't available in your region. No account was made." }
        if c.contains("disposable_email") { return "Beebeeb doesn't take temporary email addresses. Use an address that you keep." }
        if c.contains("account_exists") { return "There is already an account with this email address. Go back and sign in with it." }
        if c.contains("signup_web_only") { return "You can't make an account in this app right now. If you have one already, go back and sign in with it." }
        if c.contains("invalid_email") { return "Enter a valid email address." }
        if c.contains("first_password") { return "Your account was already made with the password you typed before. Enter that password to go on." }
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
}

/// The soft ring outside a `FieldBox`.
enum FieldRing { static let width: CGFloat = 3.5 }

/// The box of a field as drawn (PI-L02 to PI-L05b, PI-K57): 44 pt, and with the keyboard or an error a 1 pt line with a soft
/// ring outside it. No padding: the code field insets its own text, so the whole box takes the tap and the hold.
struct FieldBox<C: View>: View {
    @Environment(\.theme) private var t
    let failed: Bool
    let focused: Bool
    let content: C

    init(failed: Bool, focused: Bool, content: C) { self.failed = failed; self.focused = focused; self.content = content }

    var body: some View {
        content.frame(minHeight: 44)
            .background(focused ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.lg))
            .overlay(RoundedRectangle(cornerRadius: Radius.lg)
                .strokeBorder(failed ? t.errorOutline : (focused ? t.accentDeep : t.cardBorder), lineWidth: failed || focused ? 1 : 0.5)
                .allowsHitTesting(false))
            .overlay(RoundedRectangle(cornerRadius: Radius.lg + FieldRing.width)
                .strokeBorder(failed ? t.errorOutline.opacity(0.16) : (focused ? t.accent.opacity(0.3) : .clear), lineWidth: FieldRing.width)
                .padding(-FieldRing.width).allowsHitTesting(false))
    }
}
