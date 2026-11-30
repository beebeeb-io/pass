import SwiftUI
import UniformTypeIdentifiers

/// Auth screens that go back: the system toolbar back button inside the screen's own NavigationStack.
struct AuthBack: ViewModifier {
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
struct OutlineButtonStyle: ButtonStyle {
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

extension View {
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
    @EnvironmentObject private var prebuilt: PrebuiltTabs
    /// Runs an unlock with the tabs built behind this screen; a failed unlock drops them again.
    private func warmed(_ work: @escaping () async -> Void) {
        LaunchTiming.reset(); LaunchTiming.mark("tap")
        prebuilt.building = true
        Task { await work(); if app.stage != .unlocked { prebuilt.building = false } }
    }
    private func warmedAwait(_ work: () async -> Void) async {
        LaunchTiming.reset(); LaunchTiming.mark("tap")
        prebuilt.building = true
        await work()
        if app.stage != .unlocked { prebuilt.building = false }
    }
    private func submit() {
        guard !password.isEmpty, !app.busy else { return }
        let pw = password; password = ""
        // The keyboard goes away now, under the derivation: its first removal in the process is not paid after it.
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        warmed { await app.unlock(password: pw) }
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
                    warmed { await app.unlockLinked() }
                }
            } else if app.faceIdEnabled && !usePassword {
                PrimaryButton(title: app.faceIdFailed ? "Try Face ID again" : "Unlock with Face ID", busy: app.busy, id: "faceid-unlock") {
                    warmed { await app.unlockWithFaceID() }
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
            if app.isLinked { if app.debugStageName == nil { await warmedAwait { await app.unlockLinked() } } }
            else if app.faceIdEnabled { await warmedAwait { await app.unlockWithFaceID() } }
        }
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
