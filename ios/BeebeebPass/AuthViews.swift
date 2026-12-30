import BeebeebWide
import SwiftUI
import UniformTypeIdentifiers
import BeebeebAccountKit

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

/// The frames' secondary button, with the main button's corners and height: field-coloured with a hairline border (the system glass reads light grey in dark).
struct OutlineButtonStyle: ButtonStyle {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, 14).padding(.vertical, 11).frame(minHeight: 50)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.main))
            .overlay(RoundedRectangle(cornerRadius: Radius.main).stroke(t.cardBorder, lineWidth: 0.75))
            .opacity(configuration.isPressed ? 0.6 : enabled ? 1 : 0.5)
            .contentShape(RoundedRectangle(cornerRadius: Radius.main))
    }
}

extension View {
    func authBack(_ label: String, id: String, action: @escaping () -> Void) -> some View {
        modifier(AuthBack(label: label, id: id, action: action))
    }
}

/// PI-A03 sign in and its states (A18 working, A19 wrong password, A20 offline, A21/A22): the package's `SignInView` over
/// `PassAuthBackend`. A sign-in moves the app on by its stage (the two-step code, or the keys); "Forgot password?" opens the
/// package's Trouble signing in (PI-K53, the 12 words PI-K50, a new password). The Drive card (PI-A02) is its Continue card.
struct SignInView: View {
    @EnvironmentObject var app: AppModel
    @State private var trouble = false
    /// The address last submitted on this screen: Trouble signing in starts with it (the app has none while signed out).
    @State private var typed = TypedEmail()
    /// ContinueModel's text, compared as the same localized value so the check holds in every language.
    private static let endedNotice = String(localized: "Sign in again to open Pass", comment: "Notice on the sign-in screen: the Drive link is gone")

    /// Why "Sign in with another device" could not start.
    @State private var deviceFailed: String?
    private func viaDevice() {
        guard !app.busy else { return }
        Task {
            await app.signInWithoutPassword()
            guard app.link == nil, let why = app.error else { return }
            try? await Task.sleep(for: .milliseconds(600))   // a page this was pressed on may still be closing
            deviceFailed = why
        }
    }

    var body: some View {
        if app.link != nil { DeviceLinkView() } else {
            form.fullScreenCover(isPresented: Binding(get: { app.continueState != .idle }, set: { if !$0 { app.cancelContinue() } })) {
                ContinueAsView()
            }
            .alert("That didn't work", isPresented: Binding(get: { deviceFailed != nil }, set: { if !$0 { deviceFailed = nil } })) {
                Button("OK", role: .cancel) {}
            } message: { Text(verbatim: deviceFailed ?? "") }
            .fullScreenCover(isPresented: $trouble) {
                AccountKitThemed {
                    BeebeebAccountKit.RecoverWordsView(backend: PassAuthBackend(app: app), onDone: { trouble = false },
                                                       email: app.email.isEmpty ? typed.value : app.email,
                                                       onBack: { trouble = false }, onOtherDevice: { trouble = false; viaDevice() })
                }
            }
        }
    }

    /// The account of another app of ours on this iPhone, as the package's Continue card: the person's name, or the address's local part.
    private var continueAs: BeebeebAccountKit.SignInView.ContinueAs? {
        app.driveCard.map { c in
            .init(name: c.person ?? String(c.email.split(separator: "@").first ?? Substring(c.email)), email: c.email, signedInTo: c.app, faceID: c.faceID)
        }
    }

    private var form: some View {
        AccountKitThemed {
            BeebeebAccountKit.SignInView(backend: NotingBackend(PassAuthBackend(app: app), typed), onDone: {}, onTrouble: { app.error = nil; trouble = true },
                                         appName: "Pass", onOtherDevice: viaDevice, onCreateAccount: app.store.hasAccount ? nil : { app.startSignUp() },
                                         onSecondFactor: {})
                .logo(Image("PassLogo"))
                .startingEmail(app.store.hasAccount ? app.store.email ?? "" : "")
                .onEmail { typed.value = $0 }
                .continueAs(continueAs) { Task { await app.continueAccount() } }
                .notice(why)
                // Signing in again after an ended session goes back to that account's lock screen.
                .back(app.store.hasAccount ? String(localized: "Back") : String(localized: "Welcome")) { app.leaveSignIn() }
        }
    }

    /// Why the person has to sign in again.
    private var why: AnyView? {
        guard let notice = app.error else { return nil }
        if notice == Self.endedNotice {
            return note(notice, "Your \(BBDevice.word) passcode was turned off. Nothing in your vault was lost.", id: "session-ended")
        }
        if notice == AppModel.signInForPasswordsCopy {
            return note(notice, String(localized: "Your session on this \(BBDevice.word) ended, so your passwords can't be opened here. Signing in brings them back."),
                        icon: "clock", id: "session-ended-sign-in")
        }
        if notice == AppModel.signedOutElsewhereCopy {
            return note(notice, String(localized: "This \(BBDevice.word) was signed out from another device, for example because your password was changed there. Sign in with your current password. You may need your 12 words."),
                        icon: "clock", id: "signed-out-elsewhere")
        }
        return nil
    }

    private func note(_ title: String, _ text: String, icon: String = "info.circle", id: String) -> AnyView {
        AnyView(ContinueNotice(title: title, text: text, icon: icon, id: id))
    }
}

final class TypedEmail: @unchecked Sendable {
    private let lock = NSLock()
    private var v = ""
    var value: String { get { lock.withLock { v } } set { lock.withLock { v = newValue } } }
}

/// Passes every call to the Pass backend and remembers the address of the last sign-in attempt.
struct NotingBackend: AuthBackend {
    let inner: PassAuthBackend
    let typed: TypedEmail
    init(_ inner: PassAuthBackend, _ typed: TypedEmail) { self.inner = inner; self.typed = typed }
    var codeLength: Int { inner.codeLength }
    var minLength: Int { inner.minLength }
    func signIn(email: String, password: String) async throws -> BeebeebAccountKit.SignInStep {
        typed.value = email
        return try await inner.signIn(email: email, password: password)
    }
    func verifySecondFactor(code: String) async throws { try await inner.verifySecondFactor(code: code) }
    func signUpStart(email: String) async throws { try await inner.signUpStart(email: email) }
    func verifyEmail(code: String) async throws { try await inner.verifyEmail(code: code) }
    func resendCode() async throws { try await inner.resendCode() }
    func acceptTerms() async throws { try await inner.acceptTerms() }
    func setPassword(_ password: String) async throws { try await inner.setPassword(password) }
    func recoverStart(email: String, words: [String]) async throws { try await inner.recoverStart(email: email, words: words) }
    func recoverFinish(newPassword: String) async throws { try await inner.recoverFinish(newPassword: newPassword) }
}

/// PI-A26: the package's six code boxes (a backup code behind "Use a backup code"). Back signs out of the half-done sign-in.
struct SecondFactorView: View {
    @EnvironmentObject var app: AppModel
    var body: some View {
        AccountKitThemed {
            BeebeebAccountKit.SecondFactorView(backend: PassAuthBackend(app: app), onDone: {}, onBack: { Task { await app.signOut() } })
        }
    }
}

/// PI-K50/K51: no device is left, so the 12 words bring the master key. One box per word; pasting all 12
/// into any box spreads it. The words are proved against the account before anything is stored.
struct RecoveryView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var words = Array(repeating: "", count: 12)
    @State private var lost = false
    @FocusState private var focus: Int?

    private var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " ") }
    private var complete: Bool { !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } }
    private var wrong: Bool { app.wrongWords && app.error == AppModel.wrongWordsCopy }

    private func go() { guard complete, !app.busy else { return }; Task { await app.finishWithPhrase(phrase) } }

    var body: some View {
        if app.link != nil { DeviceLinkView() } else {
            ByWindow { blockPage } phone: { phonePage }
                .fullScreenCover(isPresented: $lost) { LostKeyView().environmentObject(app).environment(\.theme, t) }
                .onAppear { app.wrongWords = false; app.error = nil }
                // First box focused on appear (a hardware keyboard needs no tap; the app moves on at each space).
                .task { try? await Task.sleep(for: .milliseconds(350)); if focus == nil { focus = 0 } }
        }
    }

    private func leave() { app.wrongWords = false; Task { await app.signOut() } }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: String(localized: "Sign in"), go: leave)) {
            Text(String(localized: "Set up this device")).font(.largeTitle.bold()).blockPart(.head)
            Text(String(localized: "This \(BBDevice.word) doesn't have your encryption keys yet. Restore them to continue."))
                .font(.body).foregroundStyle(t.textSecondary).blockPart(.head)
            if wrong {
                LinkBanner(tone: .red, icon: "exclamationmark.circle", title: AppModel.wrongWordsCopy, text: String(localized: "Check them against what you saved. Nothing was restored."))
                    .accessibilityIdentifier("words-wrong")
            }
            approveLine.font(.footnote).foregroundStyle(t.textTertiary)
            PhraseGrid(words: $words, focus: $focus, flagged: wrong, onDone: go)
            if !wrong { ErrorLine(text: app.error) }
            PrimaryButton(title: "Restore keys", systemImage: "key", busy: app.busy, id: "recover", action: go).disabled(!complete)
            Button("I've lost my master key") { lost = true }
                .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("lost-phrase")
        }
    }

    private var approveLine: some View {
        (Text("Your password is right. Enter your master key (12 words; paste all 12 into any box), or ")
         + Text("[approve from another device](beebeeb://approve)").underline() + Text("."))
            .environment(\.openURL, OpenURLAction { _ in Task { await app.beginLink() }; return .handled })
            .accessibilityIdentifier("approve-instead")
    }

    private var phonePage: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Set up this device").font(.largeTitle.bold())
                Text("This \(BBDevice.word) doesn't have your encryption keys yet. Restore them to continue.")
                    .font(.body).foregroundStyle(t.textSecondary)
                if wrong {
                    LinkBanner(tone: .red, icon: "exclamationmark.circle", title: AppModel.wrongWordsCopy, text: String(localized: "Check them against what you saved. Nothing was restored."))
                        .accessibilityIdentifier("words-wrong")
                }
                approveLine
                    .font(.footnote).foregroundStyle(t.textTertiary)
                PhraseGrid(words: $words, focus: $focus, flagged: wrong, onDone: go)
            }.padding(.horizontal, 20).padding(.bottom, 12)
        }.scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            VStack(alignment: .leading, spacing: Space.md) {
                if !wrong { ErrorLine(text: app.error) }
                PrimaryButton(title: "Restore keys", systemImage: "key", busy: app.busy, id: "recover", action: go).disabled(!complete)
                Button("I've lost my master key") { lost = true }
                    .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                    .accessibilityIdentifier("lost-phrase")
            }.padding(.horizontal, 20).padding(.vertical, 10).background(t.bg)
        }
        .authBack("Sign in", id: "recover-back", action: leave)
    }
}

/// Right after a vault opened on an ended session (read-only, from the copies on this iPhone): asks to sign in again.
struct SessionEndedHost: ViewModifier {
    @ObservedObject var model: AppModel
    func body(content: Content) -> some View {
        content.alert("You were signed out", isPresented: $model.askSignIn) {
            Button("Sign in") { model.signInAgain() }.keyboardShortcut(.defaultAction)
            Button("Not now", role: .cancel) {}
        } message: {
            Text("Your session on this \(BBDevice.word) ended. You can still open and copy your passwords. Sign in to sync and make changes.")
        }
    }
}

/// PI-02 locked, with the password (Face ID comes with the Keychain task).
struct UnlockView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var password = ""
    @State private var usePassword = false
    @State private var confirmSignOut = false
    /// PI-02d: "Open without syncing" was chosen; the usual unlock controls take the place of "Sign in".
    @State private var openHere = false
    private var ended: Bool { app.sessionEnded && !openHere }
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
        ByWindow { blockPage } phone: { phonePage }
            .task {
                // PI-02d: the person chooses "Sign in" or "Open without syncing"; only the second one starts Face ID.
                guard !app.sessionEnded else { return }
                if app.isLinked { if app.debugStageName == nil { await warmedAwait { await app.unlockLinked() } } }
                else if app.faceIdEnabled { await warmedAwait { await app.unlockWithFaceID() } }
            }
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface) {
            VStack(spacing: 0) {
                Wordmark()
                Text("Pass is locked").font(.largeTitle.bold())
                    .multilineTextAlignment(.center).padding(.top, Self.logoToTitle)
                Text("Your vault is encrypted on this \(BBDevice.word).").font(.subheadline).foregroundStyle(t.textSecondary)
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    .padding(.top, Self.titleToSub)
            }
            .frame(maxWidth: .infinity).blockPart(.head).blockCentred()
            if ended {
                ContinueNotice(title: String(localized: "You were signed out"),
                               text: String(localized: "Your session on this \(BBDevice.word) ended. The vault is still encrypted here. Sign in to open it."),
                               icon: "clock", id: "session-ended")
            } else if app.isLinked && app.faceIdFailed {
                ContinueNotice(title: "\(Biometry.word) didn't recognize you",
                               text: "Nothing was unlocked. Try again; your \(BBDevice.word) then asks for its passcode.",
                               red: true, id: "faceid-failed")
            }
            if !ended, !app.isLinked, app.faceIdFailed {
                ContinueNotice(title: "\(Biometry.word) didn't recognize you",
                               text: "Nothing was unlocked. Try again, or use your password.",
                               red: true, id: "faceid-failed")
            }
            ErrorLine(text: app.error)
            if ended {
                PrimaryButton(title: String(localized: "Sign in"), busy: app.busy, id: "sign-in-again") { app.signInAgain() }
                openWithoutSyncing
                    .foregroundStyle(t.textTertiary).disabled(app.busy).accessibilityIdentifier("open-without-syncing")
                    .blockCentred()
            } else if app.isLinked {
                ContinueButton(title: app.faceIdFailed ? "Try \(Biometry.word) again" : "Unlock with \(Biometry.word)", icon: Biometry.symbol, busy: app.busy, id: "unlock-linked") {
                    warmed { await app.unlockLinked() }
                }
            } else if app.faceIdEnabled && !usePassword {
                PrimaryButton(title: app.faceIdFailed ? "Try \(Biometry.word) again" : "Unlock with \(Biometry.word)", busy: app.busy, id: "faceid-unlock") {
                    warmed { await app.unlockWithFaceID() }
                }
                Button("Use password") { usePassword = true }.foregroundStyle(t.textTertiary).accessibilityIdentifier("use-password").blockCentred()
            } else {
                BBField(label: "Password", icon: "lock", text: $password, secure: true, id: "unlock-password", onSubmit: submit) { EmptyView() }
                PrimaryButton(title: "Unlock", busy: app.busy, id: "unlock", action: submit)
                    .disabled(password.isEmpty)
            }
            if !app.isLinked, !ended {
                Button("Sign out") { confirmSignOut = true }.foregroundStyle(t.textTertiary).accessibilityIdentifier("unlock-sign-out")
                    .confirmationDialog("Sign out of Pass?", isPresented: $confirmSignOut, titleVisibility: .visible) {
                        Button("Sign out", role: .destructive) { Task { await app.signOut() } }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text(verbatim: [app.signOutText(String(localized: "Your items stay in your account. To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device.")),
                                        UnsavedLogins.signOutNote].compactMap { $0 }.joined(separator: "\n\n"))
                    }
                    .blockCentred()
            }
        }
    }

    private var openWithoutSyncing: some View {
        Button("Open without syncing") {
            openHere = true
            if app.isLinked { warmed { await app.unlockLinked() } } else if app.faceIdEnabled { warmed { await app.unlockWithFaceID() } }
        }
    }

    private var phonePage: some View {
        FillOrScroll { VStack(spacing: Space.lg) {
            VStack(spacing: 0) {
                Wordmark()
                Text("Pass is locked").font(.largeTitle.bold())
                    .multilineTextAlignment(.center).padding(.top, Self.logoToTitle)
                Text("Your vault is encrypted on this \(BBDevice.word).").font(.subheadline).foregroundStyle(t.textSecondary)
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    .padding(.top, Self.titleToSub)
                if ended {
                    ContinueNotice(title: String(localized: "You were signed out"),
                                   text: String(localized: "Your session on this \(BBDevice.word) ended. The vault is still encrypted here. Sign in to open it."),
                                   icon: "clock", id: "session-ended").padding(.top, 28)
                } else if app.isLinked && app.faceIdFailed {
                    ContinueNotice(title: "\(Biometry.word) didn't recognize you",
                                   text: "Nothing was unlocked. Try again; your \(BBDevice.word) then asks for its passcode.",
                                   red: true, id: "faceid-failed").padding(.top, 28)
                }
            }.padding(.top, typeSize.isAccessibilitySize ? 24 : Self.headerTop)
            Spacer(minLength: Space.lg)
            if !ended, !app.isLinked, app.faceIdFailed {
                ContinueNotice(title: "\(Biometry.word) didn't recognize you",
                               text: "Nothing was unlocked. Try again, or use your password.",
                               red: true, id: "faceid-failed")
            }
            ErrorLine(text: app.error)
            if ended {
                PrimaryButton(title: String(localized: "Sign in"), busy: app.busy, id: "sign-in-again") { app.signInAgain() }
                openWithoutSyncing.foregroundStyle(t.textTertiary).disabled(app.busy).accessibilityIdentifier("open-without-syncing")
            } else if app.isLinked {
                ContinueButton(title: app.faceIdFailed ? "Try \(Biometry.word) again" : "Unlock with \(Biometry.word)", icon: Biometry.symbol, busy: app.busy, id: "unlock-linked") {
                    warmed { await app.unlockLinked() }
                }
            } else if app.faceIdEnabled && !usePassword {
                PrimaryButton(title: app.faceIdFailed ? "Try \(Biometry.word) again" : "Unlock with \(Biometry.word)", busy: app.busy, id: "faceid-unlock") {
                    warmed { await app.unlockWithFaceID() }
                }
                Button("Use password") { usePassword = true }.foregroundStyle(t.textTertiary).accessibilityIdentifier("use-password")
            } else {
                BBField(label: "Password", icon: "lock", text: $password, secure: true, id: "unlock-password", onSubmit: submit) { EmptyView() }
                PrimaryButton(title: "Unlock", busy: app.busy, id: "unlock", action: submit)
                    .disabled(password.isEmpty)
            }
            if !app.isLinked, !ended {
                Button("Sign out") { confirmSignOut = true }.foregroundStyle(t.textTertiary).accessibilityIdentifier("unlock-sign-out")
                    .confirmationDialog("Sign out of Pass?", isPresented: $confirmSignOut, titleVisibility: .visible) {
                        Button("Sign out", role: .destructive) { Task { await app.signOut() } }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text(verbatim: [app.signOutText(String(localized: "Your items stay in your account. To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device.")),
                                        UnsavedLogins.signOutNote].compactMap { $0 }.joined(separator: "\n\n"))
                    }
            }
        }.padding(.horizontal, 20).padding(.bottom, 12) }
        .scrollDismissesKeyboard(.interactively)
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
            }.contentShape(Rectangle())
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
