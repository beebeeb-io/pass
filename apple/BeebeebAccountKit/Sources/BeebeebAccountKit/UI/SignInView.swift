import BeebeebWide
import SwiftUI

/// What went wrong on an account screen, from core's error code. Screens show copy for the issue; the code itself is never shown or logged.
enum AuthIssue: Equatable {
    case offline, rateLimited, locked, deleted, wrongWords(Int?), mismatch, expired, other

    init(_ error: Error) {
        let c = ((error as? AccountKitError)?.code ?? "").lowercased()
        if c.contains("network") || c.contains("offline") || c.contains("connect") { self = .offline }
        else if c.contains("rate") || c.contains("429") || c.contains("too_many") { self = .rateLimited }
        else if c.contains("locked") { self = .locked }
        else if c.contains("deleted") { self = .deleted }
        else if c == "partial_token_expired" { self = .expired }   // the code came after the time the server waits for it
        else if c.contains("wrong_words") || c.contains("wrong_phrase") {
            self = .wrongWords(c.split(separator: ":").last.flatMap { Int($0) })
        }
        else if c.contains("wrong") || c.contains("invalid") || c.contains("credential") || c.contains("auth") || c.contains("unauthorized") || c.contains("401") { self = .mismatch }
        else { self = .other }
    }

    /// The line under the field (PI-A19, A21, A22).
    var line: LocalizedStringKey? {
        switch self {
        case .mismatch: "That email and password do not match an account. Nothing was unlocked."
        case .rateLimited: "Too many tries from this network. Wait 30 seconds, then try again. Nothing was unlocked."
        case .locked: "We couldn't sign you in. Nothing was unlocked."
        case .deleted: "This account was deleted. To use Beebeeb again, create an account with another email address."
        case .wrongWords: nil
        case .offline: nil
        case .expired, .other: "Something went wrong. Nothing was unlocked. Try again."
        }
    }
}

// MARK: - Shared pieces of the three screens

/// A labelled field: field-coloured, 44 pt, a leading icon, red outline when flagged (PI-A19).
struct AccField: View {
    @Environment(\.theme) private var t
    let label: LocalizedStringKey
    let icon: String
    @Binding var text: String
    var secure = false
    var flagged = false
    var id: String
    var keyboard: UIKeyboardType = .default
    var contentType: UITextContentType?
    var onSubmit: () -> Void = {}
    @State private var reveal = false
    @FocusState private var focused: Bool

    private var input: some View {
        Group {
            if secure && !reveal { SecureField("", text: $text) } else { TextField("", text: $text) }
        }
        .textContentType(contentType).keyboardType(keyboard)
        .textInputAutocapitalization(.never).autocorrectionDisabled()
        .submitLabel(.go).onSubmit(onSubmit)
        .accessibilityIdentifier(id).accessibilityLabel(Text(label))
    }

    private var eye: some View {
        Button {
            let typing = focused
            reveal.toggle()
            // Another field takes its place; the keyboard goes along.
            if typing { Task { @MainActor in focused = true } }
        } label: {
            Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }.accessibilityLabel(reveal ? "Hide" : "Show")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: Space.md) {
                Image(systemName: icon).font(.subheadline).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                input.focused($focused)
                if secure { eye }
            }
            .padding(.leading, 14).padding(.trailing, secure ? 0 : 14).frame(minHeight: 44)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(flagged ? t.errorOutline : t.cardBorder, lineWidth: flagged ? 1.5 : 0.5))
        }
    }
}

/// A banner: tint, icon, bold title, a line under it (PI-A20 offline, PI-K51 wrong words).
struct AccBanner: View {
    @Environment(\.theme) private var t
    let icon: String
    let title: LocalizedStringKey
    let text: LocalizedStringKey
    var red = false
    /// Offline: a darker tile than the page in light (PI-A20).
    var deeper = false
    var body: some View {
        HStack(alignment: .top, spacing: Space.md) {
            Image(systemName: icon).foregroundStyle(red ? t.redText : t.textSecondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.subheadline.weight(.semibold))
                Text(text).font(.footnote).foregroundStyle(t.textSecondary)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(Space.md).frame(maxWidth: .infinity, alignment: .leading)
        .background(red ? t.errorTint : (deeper && !t.dark ? t.field : t.tile), in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine)
    }
}

struct AccBack: View {
    @Environment(\.theme) private var t
    let label: LocalizedStringKey
    let id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) { Label(label, systemImage: "chevron.left").font(.body.weight(.medium)) }
            .tint(t.text).frame(minHeight: 44).accessibilityIdentifier(id)
    }
}

// MARK: - SignInView

/// PI-A03 sign in and its states PI-A18 (working), A19 (wrong password), A20 (offline), A21 (rate limited), A22 (locked); deleted
/// shows the same line under the field. The password is cleared once the step is over and nothing is logged.
public struct SignInView: View {
    struct Preview { var email = ""; var password = ""; var working = false; var issue: AuthIssue?; var continueAs: ContinueAs?; var passkey = false }

    let backend: any AuthBackend
    let onDone: () -> Void
    let onTrouble: () -> Void
    var appName: String = "Pass"
    var onOtherDevice: (() -> Void)?
    var onCreateAccount: (() -> Void)?
    var onSecondFactor: (() -> Void)?
    /// PI-A02: another Beebeeb app on this device is signed in; offers "Continue as <name> with Face ID". Nil hides the card.
    var continueAs: ContinueAs?
    var onContinue: (() -> Void)?
    /// PI-A03: "Use a passkey" at the right of "Forgot password?". Nil hides it.
    var onPasskey: (() -> Void)?

    /// Told the address as it is typed (and once when the screen appears), so Forgot password? starts with it.
    var onEmailNote: ((String) -> Void)?
    /// The app's own logo, left of the name. The package has no pictures; nil shows the name alone.
    var mark: Image?

    /// The way back, in the bar of the page; nil: none.
    private var back: (label: String, go: () -> Void)?
    /// What the app has to say first: why the person has to sign in again.
    private var notice: AnyView?
    public func back(_ label: String, _ action: @escaping () -> Void) -> SignInView { var v = self; v.back = (label, action); return v }
    public func notice(_ view: AnyView?) -> SignInView { var v = self; v.notice = view; return v }

    public struct ContinueAs: Equatable {
        public var name: String, email: String, signedInTo: String, faceID: Bool
        public init(name: String, email: String, signedInTo: String, faceID: Bool = true) {
            self.name = name; self.email = email; self.signedInTo = signedInTo; self.faceID = faceID
        }
    }

    public func passkey(_ action: @escaping () -> Void) -> SignInView { var v = self; v.onPasskey = action; return v }

    public func logo(_ image: Image) -> SignInView { var v = self; v.mark = image; return v }

    /// The address the field starts with: the account this device had. The person can change it.
    public func startingEmail(_ address: String) -> SignInView {
        var v = self
        if !address.isEmpty { v._email = State(initialValue: address) }
        return v
    }

    /// Called on every change of the email field and once when the screen appears.
    public func onEmail(_ note: @escaping (String) -> Void) -> SignInView { var v = self; v.onEmailNote = note; return v }

    /// Chainable setter for the Face ID card, so the public initialiser stays as it was.
    public func continueAs(_ who: ContinueAs?, action: @escaping () -> Void) -> SignInView {
        var v = self; v.continueAs = who; v.onContinue = action; return v
    }

    @Environment(\.theme) private var t
    @State private var email: String
    @State private var password: String
    @State private var working: Bool
    @State private var issue: AuthIssue?

    public init(backend: any AuthBackend, onDone: @escaping () -> Void, onTrouble: @escaping () -> Void,
                appName: String = "Pass", onOtherDevice: (() -> Void)? = nil, onCreateAccount: (() -> Void)? = nil,
                onSecondFactor: (() -> Void)? = nil) {
        self.init(backend: backend, onDone: onDone, onTrouble: onTrouble, appName: appName, onOtherDevice: onOtherDevice,
                  onCreateAccount: onCreateAccount, onSecondFactor: onSecondFactor, preview: Preview())
    }

    init(backend: any AuthBackend, onDone: @escaping () -> Void, onTrouble: @escaping () -> Void, appName: String,
         onOtherDevice: (() -> Void)?, onCreateAccount: (() -> Void)?, onSecondFactor: (() -> Void)?, preview: Preview) {
        self.backend = backend; self.onDone = onDone; self.onTrouble = onTrouble; self.appName = appName
        self.onOtherDevice = onOtherDevice; self.onCreateAccount = onCreateAccount; self.onSecondFactor = onSecondFactor
        _email = State(initialValue: preview.email); _password = State(initialValue: preview.password)
        _working = State(initialValue: preview.working); _issue = State(initialValue: preview.issue)
        self.continueAs = preview.continueAs; self.onContinue = {}
        self.onPasskey = preview.passkey ? {} : nil
    }

    /// Sign in is disabled while the offline banner shows; editing a field clears it and enables the button again.
    static func canSubmit(email: String, password: String, working: Bool, offline: Bool = false) -> Bool { !email.isEmpty && !password.isEmpty && !working && !offline }

    /// Editing either field clears the last error, offline included.
    static func issueAfterEdit(_ issue: AuthIssue?) -> AuthIssue? { nil }

    private var canSubmit: Bool { Self.canSubmit(email: email, password: password, working: working, offline: issue == .offline) }

    private func submit() {
        guard canSubmit else { return }
        working = true; issue = nil
        let e = email.trimmingCharacters(in: .whitespaces), p = password
        Task { @MainActor in
            do {
                let step = try await backend.signIn(email: e, password: p)
                password = ""; working = false
                if step == .secondFactor, let onSecondFactor { onSecondFactor() } else { onDone() }
            } catch {
                working = false; issue = AuthIssue(error)
            }
        }
    }

    public var body: some View {
        #if os(iOS)
        ByWindow { blockPage } phone: { phoneHost }
            .onChange(of: email) { _, value in issue = Self.issueAfterEdit(issue); onEmailNote?(value) }
            .onAppear { onEmailNote?(email) }
            .onChange(of: password) { _, _ in issue = Self.issueAfterEdit(issue) }
        #else
        phonePage
            .onChange(of: email) { _, value in issue = Self.issueAfterEdit(issue); onEmailNote?(value) }
            .onAppear { onEmailNote?(email) }
            .onChange(of: password) { _, _ in issue = Self.issueAfterEdit(issue) }
        #endif
    }

    #if os(iOS)
    /// The same parts in a large window, as one block.
    private var blockPage: some View {
        NavigationStack {
            BlockPage(ground: t.bg, back: wayBack?.go, backLabel: wayBack?.label ?? String(localized: "Back")) {
                brandRow.blockPart(.head)
                heading.blockPart(.head)
                if let notice { notice }
                offline
                if let continueAs, let onContinue {
                    phoneContinueCard(continueAs, onContinue).blockPart(.aside)
                    otherDeviceButton.blockPart(.aside)
                    orDivider("or use email and password")
                }
                emailField
                passwordField
                links
                signInButton
                if continueAs == nil {
                    if onOtherDevice != nil { orDivider("or") }
                    otherDeviceButton
                }
                newHere
            }
        }
    }

    /// The way back, in the bar; also while the sign-in runs, as on the iPhone: leaving ends it.
    private var wayBack: (label: String, go: @MainActor () -> Void)? {
        guard let back else { return nil }
        let go = back.go
        return (back.label, { go() })
    }

    /// The page of an ordinary iPhone in its own bar, with what the app has to say above it.
    private var phoneHost: some View {
        NavigationStack {
            GeometryReader { room in
                ScrollView {
                    VStack(spacing: 0) {
                        if let notice { notice.padding(.horizontal, 20).padding(.top, 8) }
                        phonePage
                    }.frame(minHeight: room.size.height)
                }.scrollBounceBehavior(.basedOnSize)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(Color(.systemGroupedBackground).ignoresSafeArea())
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if let back {
                    ToolbarItem(placement: .topBarLeading) {
                        Button(action: back.go) { Label(back.label, systemImage: "chevron.left") }.accessibilityIdentifier("signin-back")
                    }
                }
            }
        }
    }
    #endif

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            brandRow
            heading
            offline
            if let continueAs, let onContinue {
                phoneContinueCard(continueAs, onContinue)
                otherDeviceButton
                orDivider("or use email and password")
            }
            emailField
            passwordField
            links
            Spacer(minLength: 0)
            signInButton
            if continueAs == nil {
                if onOtherDevice != nil { orDivider("or") }
                otherDeviceButton
            }
            newHere
        }
        .padding(.horizontal, 20).padding(.top, Space.xl).padding(.bottom, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(t.bg)
    }

    private var heading: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Sign in to \(appName)").font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
            Text("One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
                .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private var offline: some View {
        if issue == .offline { AccBanner(icon: "icloud.slash", title: "You're offline", text: "Connect to sign in. Nothing was sent.", deeper: true) }
    }

    private var flagged: Bool { issue != nil && issue != .offline && issue != .other }

    private var emailField: some View {
        AccField(label: "Email", icon: "envelope", text: $email, id: "email", keyboard: .emailAddress, contentType: .username)
    }

    private var passwordField: some View {
        VStack(alignment: .leading, spacing: 6) {
            AccField(label: "Password", icon: "lock", text: $password, secure: true, flagged: flagged,
                     id: "password", contentType: .password, onSubmit: submit)
            trouble
        }
    }

    /// Directly under the password field, before the links.
    @ViewBuilder private var trouble: some View {
        if let line = issue?.line {
            // PI-A19: directly under the password field, before the links.
            Text(line).font(.footnote).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true)
                .padding(.leading, 4).accessibilityIdentifier("error")
        }
        if issue == .locked {
            HStack(alignment: .top, spacing: Space.sm) {
                Image(systemName: "info.circle").foregroundStyle(t.textSecondary)
                Text("Five wrong tries lock an account for 30 s to 15 min. We email its owner an unlock link.")
                    .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            }
            .padding(Space.md).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).padding(.top, Space.xs)
        }
    }

    private var links: some View {
        HStack {
            Button("Forgot password?", action: onTrouble).underline().accessibilityIdentifier("forgot-password")
            Spacer(minLength: 0)
            if let onPasskey {
                Button(action: onPasskey) { Label("Use a passkey", systemImage: "person.badge.key") }
                    .labelStyle(PasskeyLabel()).underline().accessibilityIdentifier("use-passkey")
            }
        }.font(.subheadline).fixedSize(horizontal: false, vertical: true).foregroundStyle(t.textSecondary)
    }

    private var signInButton: some View {
        AccPrimaryButton(title: working ? "Unlocking vault..." : "Sign in", busy: working, outlined: continueAs != nil, id: "sign-in", action: submit).disabled(!canSubmit)
    }

    @ViewBuilder private var newHere: some View {
        if let onCreateAccount {
            HStack(spacing: 4) {
                Text("New to Beebeeb?").foregroundStyle(t.textTertiary)
                Button("Create an account", action: onCreateAccount).underline().foregroundStyle(t.text)
                    .accessibilityIdentifier("create-account")
            }.font(.subheadline).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity)
        }
    }

    /// The frames' brand row: the app's logo, "beebeeb.io", and the app's name small under it (PI-A02, A03).
    private var brandRow: some View {
        HStack(spacing: 8) {
            if let mark { mark.resizable().interpolation(.high).frame(width: 30, height: 30) }
            VStack(alignment: .leading, spacing: 0) {
                (Text("beebeeb").foregroundStyle(t.text) + Text(".io").foregroundStyle(t.accent)).font(.system(size: 19, weight: .heavy)).tracking(-0.5)
                Text(appName.uppercased()).font(.system(size: 9, weight: .medium, design: .monospaced)).tracking(1.2).foregroundStyle(t.textTertiary)
            }
        }
        .accessibilityElement(children: .ignore).accessibilityLabel(Text("Beebeeb \(appName)"))
    }

    /// PI-A02: "Continue as <name>", the email, where it is signed in, and the button (Face ID, or "Continue" for the passcode).
    private func phoneContinueCard(_ who: ContinueAs, _ action: @escaping () -> Void) -> some View {
        let initials = who.name.split(whereSeparator: { " ._-+".contains($0) }).prefix(2).compactMap { $0.first.map(String.init) }.joined().uppercased()
        return VStack(alignment: .leading, spacing: Space.md) {
            HStack(spacing: Space.md) {
                Text(initials).font(.subheadline.weight(.bold)).foregroundStyle(Color(hex: t.dark ? 0x0f1a2b : 0x1c2a40))
                    .lineLimit(1).minimumScaleFactor(0.4)
                    .frame(width: 40, height: 40).background(Color(hex: t.dark ? 0x8fb0d8 : 0xc5dcf5), in: Circle())
                VStack(alignment: .leading, spacing: 1) {
                    Text("Continue as \(who.name)").font(.headline)
                    Text(who.email).font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                    Text("Signed in to \(who.signedInTo) on this \(BBDevice.word)").font(.caption).foregroundStyle(t.textSecondary)
                }
                .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
            .accessibilityElement(children: .combine)
            AccPrimaryButton(title: who.faceID ? "Continue with \(Biometry.word)" : "Continue", systemImage: who.faceID ? Biometry.symbol : nil, id: "continue-faceid", action: action)
        }
        .padding(14)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    @ViewBuilder private var otherDeviceButton: some View {
        if let onOtherDevice {
            AccPrimaryButton(title: "Sign in with another device", systemImage: "laptopcomputer", outlined: true, id: "sign-in-other-device", action: onOtherDevice)
        }
    }

    /// A hairline, a small word, a hairline (PI-A02, A03).
    private func orDivider(_ word: LocalizedStringKey) -> some View {
        HStack(spacing: Space.md) {
            Rectangle().fill(t.separator).frame(height: 0.5)
            Text(word).font(.caption).foregroundStyle(t.textTertiary).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true).layoutPriority(1)
            Rectangle().fill(t.separator).frame(height: 0.5)
        }.accessibilityElement(children: .combine)
    }
}

/// Icon first, small gap: the passkey link's label.
private struct PasskeyLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 6) { configuration.icon.font(.footnote); configuration.title }
    }
}

// MARK: - Continue as, after the tap

/// PI-A04 (Face ID prompt up), PI-A05 (not recognised) and PI-A06 (cancelled). The system sheet itself is drawn by iOS; the
/// preview draws a stand-in for it so the frames can be compared. Nothing is signed in until the prompt succeeds.
public struct ContinueAsFaceIDView: View {
    public enum Stage: Equatable { case prompt, failed, cancelled }
    let who: SignInView.ContinueAs
    var appName = "Pass"
    var stage: Stage
    let onRetry: () -> Void
    let onOther: () -> Void
    let onBack: () -> Void
    var standIn = false
    @Environment(\.theme) private var t

    public init(who: SignInView.ContinueAs, appName: String = "Pass", stage: Stage, onRetry: @escaping () -> Void,
                onOther: @escaping () -> Void, onBack: @escaping () -> Void) {
        self.who = who; self.appName = appName; self.stage = stage; self.onRetry = onRetry; self.onOther = onOther; self.onBack = onBack
    }

    init(who: SignInView.ContinueAs, stage: Stage, standIn: Bool) {
        self.init(who: who, stage: stage, onRetry: {}, onOther: {}, onBack: {}); self.standIn = standIn
    }

    private var initials: String { who.name.split(separator: " ").prefix(2).compactMap { $0.first.map(String.init) }.joined().uppercased() }
    private var dimmed: Bool { standIn && stage != .cancelled }

    public var body: some View {
        ZStack {
            VStack(spacing: Space.lg) {
                HStack { AccBack(label: "Sign in", id: "continue-back", action: onBack); Spacer(minLength: 0) }
                ZStack {
                    Circle().stroke(t.separatorStrong, lineWidth: 2)
                    Circle().trim(from: 0, to: stage == .failed ? 0.01 : (stage == .prompt ? 0.72 : 0.75))
                        .stroke(stage == .failed ? t.red : t.text, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(stage == .prompt ? 110 : 90))
                    Image(systemName: Biometry.symbol).font(.system(size: 40, weight: .light)).foregroundStyle(t.text)
                }.frame(width: 104, height: 104).padding(.top, Space.sm + 40).accessibilityHidden(true)
                Text("Continue as \(who.name)").font(.system(size: 32, weight: .bold)).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Text("\(appName) joins your Beebeeb account on this \(BBDevice.word). Confirm with \(Biometry.word) first: it never happens silently.")
                    .font(.system(size: 16)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                if stage == .cancelled {
                    HStack(spacing: Space.sm) {
                        Text(initials).font(.system(size: 11, weight: .bold)).foregroundStyle(Color(hex: t.dark ? 0x0f1a2b : 0x1c2a40))
                            .frame(width: 28, height: 28).background(Color(hex: t.dark ? 0x8fb0d8 : 0xc5dcf5), in: Circle())
                        Text(who.email).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textSecondary)
                    }
                    AccBanner(icon: "info.circle", title: "You cancelled \(Biometry.word)", text: "Nothing was signed in. You can try again or choose another way.")
                }
                if stage == .failed {
                    AccBanner(icon: "exclamationmark.circle", title: "\(Biometry.word) did not recognize you",
                              text: "Nothing was signed in. Try again, or choose another way.", red: true)
                }
                Spacer(minLength: 0)
                AccPrimaryButton(title: stage == .prompt ? "Continue with \(Biometry.word)" : "Try \(Biometry.word) again", systemImage: Biometry.symbol,
                                 id: "continue-faceid", action: onRetry).disabled(stage == .prompt)
                Button(action: onOther) { Text("Use another way to sign in").font(.headline).foregroundStyle(t.textSecondary).frame(minHeight: 44) }
                    .accessibilityIdentifier("continue-other-way")
            }
            .padding(.horizontal, 20).padding(.top, Space.sm).padding(.bottom, 12)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(t.bg)
            if dimmed { Color.black.opacity(t.dark ? 0.55 : 0.30).ignoresSafeArea() }
            if standIn && stage != .cancelled { VStack { systemSheetStandIn.padding(.top, 410); Spacer(minLength: 0) } }
        }
    }

    /// What iOS draws over the screen; only the previews show this.
    private var systemSheetStandIn: some View {
        VStack(spacing: Space.sm) {
            Image(systemName: Biometry.symbol).font(.system(size: 34, weight: .light)).foregroundStyle(stage == .failed ? t.red : t.text)
            Text(stage == .failed ? "\(Biometry.word) did not recognize you" : "\(Biometry.word)").font(.headline).multilineTextAlignment(.center)
            Text("Continue to \(appName) as \(who.name)").font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            if stage == .failed {
                HStack(spacing: Space.md) {
                    Text("Cancel").font(.headline).foregroundStyle(t.dark ? Color.white : Color.black).frame(maxWidth: .infinity, minHeight: 44)
                        .background(t.dark ? Color.white.opacity(0.14) : Color.white, in: Capsule())
                    Text("Try again").font(.headline).foregroundStyle(t.dark ? Color.black : Color.white).frame(maxWidth: .infinity, minHeight: 44)
                        .background(t.dark ? Color.white : Color.black, in: Capsule())
                }.padding(.top, Space.sm)
            }
        }
        .padding(Space.lg).frame(width: 236)
        .background((t.dark ? Color(hex: 0x262524) : Color(hex: 0xe9e7e3)).opacity(0.82), in: RoundedRectangle(cornerRadius: 28))
        .overlay(RoundedRectangle(cornerRadius: 28).stroke(t.cardBorder, lineWidth: 0.5))
    }
}
