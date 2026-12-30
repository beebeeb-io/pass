import BeebeebWide
import SwiftUI
import UIKit
import BeebeebAccountKit

/// "Turn on sync" (po-i6). Sign-in steps follow PI-A03/A18/A19/A26/A27; the other steps are not drawn yet and
/// borrow the nearest frames' layout (PI-A23 phrase, PI-A58 list card, PI-A43/A44 progress and done).
/// Used as a sheet from Settings (replaces `TurnOnSyncStub`) and as the Resume cover at launch (`upgradeResumeHost`).
struct TurnOnSyncSheet: View {
    @EnvironmentObject var app: AppModel
    var resuming = false
    /// "Create an account" from the local setup: opens on the create-account email step instead of the intro.
    var createFirst = false
    /// First-run "Create a Beebeeb account" (stage `.signUp`): the same steps, no vault yet (`UpgradeModel.startFresh`).
    var fresh = false
    /// Finish setup for an existing account (pass-ios-launch 127): opens on the sign-in step with this email.
    var signInEmail: String? = nil
    var body: some View { UpgradeFlow(app: app, resuming: resuming, createFirst: createFirst, fresh: fresh, signInEmail: signInEmail) }
}

extension View {
    /// Attach once at the app root: offers Resume when an unfinished upgrade is found in the offline vault.
    func upgradeResumeHost() -> some View { modifier(UpgradeResumeHost()) }

    /// Attach to the content of a sheet that writes to the vault: a refused write (the plan ended) shows the paywall on top of
    /// the sheet, which stays as it was. `up` is true until the paywall is gone from the screen. `unsaved`: the sheet holds what the
    /// person typed or scanned, so the paywall asks before a sign-out.
    func paywallAboveSheet(up: Binding<Bool> = .constant(false), unsaved: Bool = true) -> some View { modifier(PaywallAboveSheet(up: up, unsaved: unsaved)) }
}

private struct PaywallAboveSheet: ViewModifier {
    @EnvironmentObject var app: AppModel
    @Binding var up: Bool
    let unsaved: Bool
    @State private var id = UUID()
    func body(content: Content) -> some View {
        content
            .onAppear { if !app.paywallSheets.contains(id) { app.paywallSheets.append(id) } }
            .onDisappear {
                app.paywallSheets.removeAll { $0 == id }
                // The sheet itself went, not only covered by the paywall: its refused write is over. Kept while there is no vault, as below.
                if app.paywallSheet != id, app.error == AppModel.planExpiredCopy, !app.vaults.isEmpty { app.error = nil }
            }
            .onChange(of: app.paywallSheet) { _, s in if s == id { up = true } }
            .fullScreenCover(isPresented: Binding(get: { app.paywallSheet == id }, set: { if !$0 { close() } }), onDismiss: { up = false }) {
                Themed { AccountPaywall(app: app, unsaved: unsaved, close: close) }.environmentObject(app)
            }
    }
    private func close() { if app.paywallSheet == id { app.paywallSheet = nil } }
}

private struct UpgradeResumeHost: ViewModifier {
    @EnvironmentObject var app: AppModel
    func body(content: Content) -> some View {
        content
        #if DEBUG
        .task { await UpgradeDebugSeed.runIfRequested() }
        .fullScreenCover(isPresented: .constant(UpgradeModel.debugFrame != nil)) { Themed { UpgradeFlow(app: app, resuming: false) }.environmentObject(app) }
        #endif
        // Only the editor and Add verification code show the text of a refused write: behind this paywall it would stay set and stop the
        // refresh. Kept while there is no vault: the refused write was then Pass making one, and a refresh would try that again.
        .fullScreenCover(isPresented: $app.planRefused, onDismiss: { if app.error == AppModel.planExpiredCopy, !app.vaults.isEmpty { app.error = nil } }) { Themed { AccountPaywall(app: app, close: { app.planRefused = false }) }.environmentObject(app) }
        // A plan was bought (PI-09q): logins kept for an own vault go in now, not at the next flush.
        .onChange(of: app.plans.delivered) { _, _ in app.saveWaitingAfterNewVault() }
        // One cover per session: after a lock and an unlock it is a new flow on the new session, never the old one again.
        .fullScreenCover(item: Binding(get: { app.upgradeResume ? ResumeCover(session: app.session) : nil }, set: { if $0 == nil { app.upgradeResume = false } })) { _ in
            Themed { TurnOnSyncSheet(resuming: resuming) }.environmentObject(app)
        }
    }

    private struct ResumeCover: Identifiable {
        let session: PassSession
        var id: ObjectIdentifier { ObjectIdentifier(session) }
    }

    /// The cover opens only for an unfinished upgrade. The session is not asked here: this is read again while the copy runs, and
    /// the answer would wait for its end.
    private var resuming: Bool {
        #if DEBUG
        if UserDefaults.standard.bool(forKey: "BBDebugUpgrade") { return app.session.upgradePending() }
        #endif
        return true
    }
}

/// The paywall of a signed-in account, no Turn-on-sync flow: a write or sync was refused with pass_not_enabled, or
/// "Choose a plan" in Settings > Account.
struct AccountPaywall: View {
    @EnvironmentObject var app: AppModel
    @StateObject private var m: UpgradeModel
    @State private var confirmDiscard = false
    @State private var confirmSignOut = false
    @Environment(\.bbWindow) private var window
    /// The paywall is above a sheet with something that is not saved.
    let unsaved: Bool
    let close: () -> Void
    init(app: AppModel, unsaved: Bool = false, close: @escaping () -> Void) {
        let model = UpgradeModel(app: app)
        model.refusedWrite = true
        _m = StateObject(wrappedValue: model)
        self.unsaved = unsaved
        self.close = close
    }
    var body: some View {
        let block = BlockWindow.fits(window.size)
        // One PaywallStep for both forms: the chosen plan and period stand in it, and a window can be made smaller.
        PaywallStep(m: m, store: app.plans, close: close, onContinue: { app.error = nil; close() },
                    onSignInElsewhere: { if unsaved { confirmDiscard = true } else { confirmSignOut = true } })
        .padding(.horizontal, block ? 0 : 20).padding(.bottom, block ? 0 : 12)
        .confirmationDialog("Discard your changes?", isPresented: $confirmDiscard, titleVisibility: .visible) {   // the editor's own question
            Button("Discard changes", role: .destructive) { signOut() }.accessibilityIdentifier("paywall-discard-changes")
            Button("Keep editing", role: .cancel) { close() }.accessibilityIdentifier("paywall-keep-editing")
        } message: { Text(verbatim: String(localized: "You will be signed out of Pass.") + " " + signOutText) }
        .alert("Sign out of Pass?", isPresented: $confirmSignOut) {
            Button("Sign out", role: .destructive) { signOut() }.accessibilityIdentifier("paywall-sign-out-confirm")
            Button("Cancel", role: .cancel) {}.accessibilityIdentifier("paywall-sign-out-cancel")
        } message: { Text(verbatim: signOutText) }
    }
    private var signOutText: String {
        [app.signOutText(String(localized: "To sign in again on this \(BBDevice.word) you need your password and either your 12 words or another signed-in device.")),
         UnsavedLogins.signOutNote].compactMap { $0 }.joined(separator: "\n\n")
    }
    private func signOut() { close(); Task { await app.signOut() } }
}

private struct UpgradeFlow: View {
    @StateObject private var m: UpgradeModel
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.bbWindow) private var window
    @Environment(\.dismiss) private var dismiss

    init(app: AppModel, resuming: Bool, createFirst: Bool = false, fresh: Bool = false, signInEmail: String? = nil) {
        let model = UpgradeModel(app: app, resuming: resuming)
        if let e = signInEmail, !e.isEmpty { model.prefillEmail = e; model.start() } else if fresh { model.startFresh() } else if createFirst { model.startCreate() }
        #if DEBUG
        if let frame = UpgradeModel.debugFrame { model.showDebugFrame(frame) }
        #endif
        _m = StateObject(wrappedValue: model)
    }

    var body: some View {
        Group {
            switch m.step {
            // Fresh path: PI-K10's own words screen and the Face ID offer, each with its own bar (no way back: the account exists).
            case .words:
                LocalMasterKeyView(words: app.localWords, step: 5, total: m.stepTotal,
                                   sub: String(localized: "Your Beebeeb account is made. Its master key: 12 words. Your password unlocks it; these words are the way back in if you forget that password. Anyone with these words can open your vault. Beebeeb can't recover them."),
                                   back: nil, onSaved: { m.wordsSaved() }, accountError: m.error)
            case .faceId:
                FaceIdOfferView(step: (5, m.stepTotal), onChoice: { on in Task { await m.faceChosen(on) } }, choiceError: m.error)
            // PI-L02..L05: one branch for the four steps, so the package's screen keeps its state while the model follows it.
            case .createEmail, .createVerify, .createTerms, .createPassword: createFlow
            default: flow
            }
        }
        // The step id sits on a background anchor so children keep their own ids (an id on the root hid every child's).
        .background(Color.clear.accessibilityElement().accessibilityIdentifier("upgrade-\(String(describing: m.step))"))
        .interactiveDismissDisabled(!m.swipeCloses)
        // Pass locked (`lock` closes the Resume cover): what was typed goes. A copy that runs ends behind it and erases nothing; the next
        // unlock offers Resume on its own session.
        .onChange(of: app.stage) { _, _ in if m.lockedOut { m.wipe() } }
    }

    private var flow: some View {
        stepView   // what is typed stands in the steps, and a window can be made smaller
        // Not drawn: the system alert, on the choice and on a resume, before anything is copied into a vault others can read.
        .alert("'\(m.askShared ?? "")' is shared", isPresented: Binding(get: { m.askShared != nil }, set: { if !$0 { m.askShared = nil } })) {
            Button("Cancel", role: .cancel) { Task { await m.sharedDeclined() } }
            Button("Continue") { Task { await m.afterShared() } }
        } message: {
            Text("Everyone in this vault, and anyone you invited to it, can see the items you add.")
        }
    }

    @ViewBuilder private var stepView: some View {
            switch m.step {
            case .intro: IntroStep(m: m, close: close)
            case .signIn: SignInStep(m: m, close: close)
            case .secondFactor: SecondStep(m: m, close: close)
            case .prove: ProveStep(m: m, close: close)
            case .preview: PreviewStep(m: m, close: close)
            case .choose: ChooseStep(m: m, close: close)
            case .duplicates: DuplicatesStep(m: m, close: close)
            case .progress: ProgressStep(m: m)
            case .done: DoneStep(m: m, dismiss: { dismiss() })
            case .failed:
                if m.needsPlan {
                    let block = BlockWindow.fits(window.size)
                    // One view for both forms: the chosen plan stands in it. An ordinary iPhone has the edges of a step around it, and no bar.
                    PaywallStep(m: m, store: app.plans, close: close)
                        .padding(.horizontal, block ? 0 : 20).padding(.bottom, block ? 0 : 12)
                        .background { if !block { t.surface.ignoresSafeArea() } }
                } else { FailedStep(m: m, close: close) }
            case .words, .faceId, .createEmail, .createVerify, .createTerms, .createPassword: EmptyView()   // drawn outside the stack (body)
            }
    }

    /// The package's create-account steps (`SignUpFlowView` over `PassAuthBackend`): its own bar ("n of 5") and the one Back
    /// in the toolbar: a step back, and on the email step out of the flow (Turn on sync's intro, or the first screen on the fresh path).
    private var createFlow: some View {
        AccountKitThemed { signUpFlow }   // one for both forms: its steps and what is typed stand in it, and it brings its own bar
    }

    private var signUpFlow: some View {
        var v = SignUpFlowView(backend: PassAuthBackend(upgrade: m), onCreated: { m.kitCreated() }, passwordFor: m.step == .createPassword ? m.email : nil,
                               passwordError: m.error, codeRefusedFor: m.codeRefused, keepsMasterKey: !m.fresh)
        v.leaveTitle = m.fresh ? String(localized: "Welcome") : String(localized: "Turn on sync")
        v.onLeave = { m.backFromEmail() }
        return v
    }

    /// Fresh path: no sheet to dismiss; "Not now" opens the vault offline (the account exists) or goes back to the first screen.
    private func close() {
        if m.fresh { Task { await m.leaveFresh() }; return }
        m.cancel(); app.upgradeResume = false; dismiss()
    }
}

/// Around one step on an ordinary iPhone; a block page brings its own bar.
private struct PhoneStep<Content: View>: View {
    @Environment(\.theme) private var t
    @ViewBuilder let content: () -> Content
    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 0) { content() }
                .padding(.horizontal, 20).padding(.bottom, 12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(t.surface.ignoresSafeArea())
                .navigationBarTitleDisplayMode(.inline)
        }
    }
}

// MARK: shared bits

/// System toolbar items. `Back` steps back inside the flow; `Cancel` leaves it.
private struct BackItem: ToolbarContent {
    let title: String
    var disabled = false
    let action: () -> Void
    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            Button(action: action) { Label(title, systemImage: "chevron.left").labelStyle(.titleAndIcon) }
                .disabled(disabled).accessibilityIdentifier("upgrade-back")
        }
    }
}

private struct CancelItem: ToolbarContent {
    let action: () -> Void
    var body: some ToolbarContent {
        ToolbarItem(placement: .cancellationAction) {
            Button("Cancel", action: action).accessibilityIdentifier("upgrade-back")
        }
    }
}

private struct Title: View {
    let text: String, sub: String?, centered: Bool, spacing: CGFloat, subPrimary: Bool
    @Environment(\.theme) private var t
    init(_ text: String, _ sub: String? = nil, centered: Bool = false, spacing: CGFloat = Space.md, subPrimary: Bool = false) { self.text = text; self.sub = sub; self.centered = centered; self.spacing = spacing; self.subPrimary = subPrimary }
    var body: some View {
        VStack(alignment: centered ? .center : .leading, spacing: spacing) {
            Text(text).font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("upgrade-title").accessibilityAddTraits(.isHeader)
            if let sub { Text(sub).font(.body).foregroundStyle(subPrimary ? t.text : t.textSecondary).fixedSize(horizontal: false, vertical: true) }
        }
        .multilineTextAlignment(centered ? .center : .leading).frame(maxWidth: .infinity, alignment: centered ? .center : .leading)
    }
}

private struct Foot<C: View>: View {
    @ViewBuilder var content: () -> C
    var body: some View { VStack(spacing: Space.md, content: content).padding(.top, Space.md) }
}

/// A selectable row in an inset-grouped list; none is preselected.
private struct ChoiceRow: View {
    let title: String, detail: String, selected: Bool, id: String
    /// Above and under the words; a List has its own.
    var inset: CGFloat = 0
    let action: () -> Void
    @Environment(\.theme) private var t
    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.md) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body.weight(.medium))
                    Text(detail).font(.footnote).foregroundStyle(t.textSecondary).multilineTextAlignment(.leading)
                }
                Spacer()
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? t.accentDeep : t.textTertiary).imageScale(.large)
            }
            .padding(.vertical, inset).contentShape(Rectangle())
        }
        .foregroundStyle(t.text).buttonStyle(.plain).accessibilityIdentifier(id)
        .accessibilityValue(selected ? "selected" : "not selected")
        .listRowBackground(t.card)
    }
}

private struct ChoiceList<C: View>: View {
    @ViewBuilder var content: () -> C
    var body: some View {
        // The flow pads its content by 20; the grouped list brings its own inset.
        List { Section(content: content) }
            .listStyle(.insetGrouped).scrollContentBackground(.hidden).padding(.horizontal, -20)
    }
}

// MARK: steps

private struct IntroStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t

    private static let phoneBenefits: [(icon: String, title: String, detail: String)] = [
        ("lock", "Still encrypted on this \(BBDevice.word)", "Beebeeb can't read it."),
        ("key", "Your items go up as they are", "Logins, notes, passkeys and codes."),
        ("person.2", "Sharing and Send come with it", "Part of every Beebeeb plan."),
    ]

    /// PI-O17 draws no bar button: "Not now" leaves.
    private var cross: (@MainActor () -> Void)? {
        if m.resuming { return nil }
        return close
    }

    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, close: cross, closeLabel: String(localized: "Cancel")) {
            if m.resuming {
                lockup.blockPart(.head).blockCentred()
                resumeHeading.blockPart(.head).blockCentred()
                finishButton
                notNowButton
            } else {
                introHeading.blockPart(.head)
                benefitsCard.blockPart(.aside)
                masterkeyNote
                signInButton
                createButton.tint(t.text)
            }
        }
    }

    private var introHeading: some View {
        Title("Turn on sync", "Use this vault on all your devices. Sync needs a Beebeeb account.")
    }

    private var resumeHeading: some View {
        Title("Finish turning on sync", resumeCopy, centered: true, spacing: 4)
    }

    /// The frame's lockup at the lock screen's size (LocalSetupViews `lock`); `Wordmark` keeps its text at headline.
    private var lockup: some View {
        HStack(spacing: 10) {
            Image("PassLogo").resizable().interpolation(.high).frame(width: 44, height: 44)
                .clipShape(RoundedRectangle(cornerRadius: 9)).accessibilityHidden(true)
            VStack(alignment: .center, spacing: 0) {
                (Text("beebeeb").foregroundStyle(t.text) + Text(".io").foregroundStyle(t.accent)).font(.title.weight(.bold))
                Text("PASS").font(.system(.caption2, design: .monospaced).weight(.medium)).tracking(2).foregroundStyle(t.text.opacity(0.75))
            }
        }
        .frame(maxWidth: .infinity).accessibilityElement(children: .combine).accessibilityIdentifier("upgrade-wordmark")
    }

    private var benefitsCard: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(Self.phoneBenefits.enumerated()), id: \.offset) { i, b in
                HStack(spacing: Space.md) {
                    Image(systemName: b.icon).font(.body).foregroundStyle(t.textSecondary)
                        .rotationEffect(.degrees(b.icon == "key" ? -135 : 0)).frame(width: 28)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(b.title).font(.body)
                        Text(b.detail).font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, Space.md).padding(.horizontal, Space.lg)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("upgrade-benefit-\(i + 1)")
                if i < Self.phoneBenefits.count - 1 { Divider().padding(.leading, 56) }
            }
        }
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    private var masterkeyNote: some View {
        Text("Before you start, have your master key at hand.").font(.body).foregroundStyle(t.textSecondary)
            .accessibilityIdentifier("upgrade-masterkey-note")
    }

    private var signInButton: some View {
        PrimaryButton(title: "Sign in", id: "upgrade-start") { m.start() }
    }

    private var createButton: some View {
        GlassButton(title: "Create a Beebeeb account", id: "upgrade-create") { m.startCreate() }
    }

    private var finishButton: some View {
        PrimaryButton(title: "Finish turning on sync", id: "upgrade-start") { m.start() }
    }

    private var notNowButton: some View {
        Button("Not now", action: close).font(.body.weight(.semibold)).foregroundStyle(t.text.opacity(0.75))
            .frame(maxWidth: .infinity, minHeight: 44).accessibilityIdentifier("upgrade-not-now")
    }

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: 0) {
            if m.resuming { resumeBody } else { introBody }
        }
        .toolbar { if !m.resuming { CancelItem(action: close) } }   // PI-O17 draws no bar button: "Not now" leaves
        .navigationBarBackButtonHidden(true)
    }

    /// PI-O17.
    @ViewBuilder private var resumeBody: some View {
        Spacer().frame(height: 88)   // the frame sets the lockup in the top third, not the middle
        lockup.padding(.bottom, 4)
        resumeHeading
        Spacer()
        finishButton
        notNowButton.padding(.top, Space.sm)
    }

    /// PI-O11. NEEDS DATA PI-O11: "Show my master key" (no reveal flow in this sheet).
    @ViewBuilder private var introBody: some View {
        introHeading
        benefitsCard.padding(.top, Space.lg)
        masterkeyNote.padding(.top, Space.lg)
        Spacer()
        Foot {
            signInButton
            createButton.tint(t.text)
        }
    }

    /// PI-O17's copy with the account and the count from the resume note the upload left; a run
    /// from before the note keeps the short line.
    private var resumeCopy: String {
        guard let n = UpgradeModel.resumeNote() else { return "Pass stopped while uploading. Your vault is still on this \(BBDevice.word)." }
        let up = n.total == 1 ? "item is" : "items are"
        return "Pass stopped while uploading to \(n.email). \(n.done) of \(n.total) \(up) up. Your vault is still on this \(BBDevice.word)."
    }
}

private struct SignInStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @State private var email: String
    @State private var password = ""
    @State private var reveal = false
    init(m: UpgradeModel, close: @escaping () -> Void) { _m = ObservedObject(wrappedValue: m); self.close = close; _email = State(initialValue: m.prefillEmail) }

    private func submit() {
        guard !email.isEmpty, !password.isEmpty, !m.busy else { return }
        Task { await m.signIn(email: email.trimmingCharacters(in: .whitespaces), password: password) }
    }

    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var heading: some View {
        Title("Sign in to Pass", "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
    }

    private var emailField: some View {
        BBField(label: "Email", icon: "envelope", text: $email, id: "email", onSubmit: submit) { EmptyView() }
            .keyboardType(.emailAddress).textContentType(.username)
    }

    private var passwordField: some View {
        BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "password", onSubmit: submit) {
            Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }.accessibilityLabel(reveal ? "Hide" : "Show")
        }.textContentType(.password)
    }

    private var signInButton: some View {
        PrimaryButton(title: "Sign in", busy: m.busy, id: "sign-in", action: submit).disabled(email.isEmpty || password.isEmpty)
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: String(localized: "Back"), go: { m.error = nil; m.step = .intro })) {
            heading.blockPart(.head)
            emailField
            passwordField
            ErrorLine(text: m.error)
            signInButton
        }
    }

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: 0) {
            heading
            Spacer().frame(height: Space.lg)
            VStack(alignment: .leading, spacing: Space.lg) {
                emailField
                passwordField
                ErrorLine(text: m.error)
            }
            Spacer()
            signInButton
        }
        .toolbar { BackItem(title: "Back") { m.error = nil; m.step = .intro } }
        .navigationBarBackButtonHidden(true)
    }
}

private struct SecondStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @State private var code = ""
    @State private var backup = false

    private func submit(_ typed: String) {
        // A backup code pasted with a space or a dash in it: its digits.
        let c = CodeEntry.compact(typed) ?? typed.trimmingCharacters(in: .whitespaces)
        guard !m.busy, !c.isEmpty else { return }
        Task { await m.verifySecondFactor(c) }
    }

    var body: some View {
      ScrollViewReader { scroll in
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
        // The keyboard is up, or a code failed: the boxes or the error come into sight, a turn later so the new layout is there.
        .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.bottom } action: { _ in Task { @MainActor in scroll.scrollTo("entry") } }
        .onChange(of: m.error) { _, e in
            guard let e else { return }
            UIAccessibility.post(notification: .announcement, argument: e)
            Task { @MainActor in scroll.scrollTo("line") }
        }
      }
    }

    private var heading: some View {
        Title(backup ? "Use a backup code" : "Two-factor authentication",
              backup ? "Enter one of the 8-digit backup codes you saved when you turned on two-factor."
                     : "Your account is protected with two-factor. Enter the 6-digit code from your authenticator app.")
    }

    private var entry: some View {
        Group {
            if backup {
                BBField(label: "Backup code", icon: "key", text: $code, id: "code", onSubmit: { submit(code) }) { EmptyView() }
            } else {
                // pass-ios-launch 125: the shared boxes take a pasted or filled-in code; the sixth digit submits.
                AccountKitThemed { CodeBoxes(code: $code, failed: m.error != nil, onComplete: submit) }
            }
        }.id("entry")
    }

    /// The error takes the place of the line.
    private var lineContent: some View {
        Group {
            if m.error != nil {
                ErrorLine(text: m.error)
            } else {
                Text(backup ? "Each backup code works once." : "The code is checked as soon as you type the sixth digit.")
                    .font(.caption.weight(.medium)).foregroundStyle(t.textTertiary)
            }
        }
    }

    private var toggleButton: some View {
        Button(backup ? "Use the authenticator code" : "Use a backup code") { code = ""; backup.toggle(); m.error = nil }
            .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
            .accessibilityIdentifier("toggle-backup")
    }

    private var verifyButton: some View {
        PrimaryButton(title: backup ? "Verify backup code" : "Verify", busy: m.busy, id: "verify") { submit(code) }
            .disabled(backup ? code.trimmingCharacters(in: .whitespaces).isEmpty : code.count < 6)
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: String(localized: "Sign in"), go: { m.error = nil; m.step = .signIn })) {
            heading.blockPart(.head)
            entry
            lineContent.fixedSize(horizontal: false, vertical: true).id("line")
            toggleButton
            verifyButton
        }
    }

    private var phonePage: some View {
        // The button stays above the keyboard; what is over it scrolls once it does not fit (large text, a small iPhone).
        VStack(alignment: .leading, spacing: 0) {
            ScrollViewReader { scroll in
                ScrollView {
                    content.padding(.horizontal, Space.xs).padding(.bottom, Space.xs)   // room for the focus ring inside the scroll clip
                }
                .scrollBounceBehavior(.basedOnSize).padding(.horizontal, -Space.xs)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { _ in Task { @MainActor in scroll.scrollTo("entry") } }
                .onChange(of: m.error) { _, e in if e != nil { Task { @MainActor in scroll.scrollTo("line") } } }
            }
            verifyButton.padding(.top, Space.sm)
        }
        .toolbar { BackItem(title: "Sign in") { m.error = nil; m.step = .signIn } }
        .navigationBarBackButtonHidden(true)
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 0) {
            heading
            Spacer().frame(height: Space.lg)
            entry
            // The error takes the place of the line.
            lineContent.fixedSize(horizontal: false, vertical: true).padding(.top, Space.md).id("line")
            toggleButton.padding(.top, Space.lg)
        }
    }
}

/// PI-O12. NEEDS DATA PI-O12: typed words on "This vault" (the app proves with the vault's own key and never asks for the
/// vault's words again).
private struct ProveStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var typing = false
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

    private func phoneBox(_ i: Int) -> some View {
        HStack(spacing: 6) {
            Text("\(i + 1)").font(.system(.caption2, design: .monospaced)).foregroundStyle(t.textTertiary).fixedSize().frame(minWidth: 16, alignment: .leading)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.system(.footnote, design: .monospaced)).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(i == 11 ? .go : .next)
                .focused($focus, equals: i).onSubmit { focus = i < 11 ? i + 1 : nil }
                .accessibilityIdentifier(i == 0 ? "phrase" : "word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(minHeight: 34)
        .background(focus == i ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(m.wrongPhrase ? t.red : (focus == i ? t.accentDeep : t.cardBorder),
                                                                  lineWidth: m.wrongPhrase || focus == i ? 2 : 0.5))
    }

    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var heading: some View {
        Title("Enter a master key", "This vault's 12 words, or your account's. Nothing is uploaded until one matches.", spacing: Space.sm, subPrimary: true)
    }

    private var typingPicker: some View {
        Picker("Master key", selection: Binding(get: { typing }, set: { typing = $0; m.wrongPhrase = false; m.error = nil })) {
            Text("This vault").tag(false)
            Text("My account").tag(true)
        }
        .pickerStyle(.segmented).accessibilityIdentifier("upgrade-prove-type")
    }

    private var wordGrid: some View {
        // Tight on purpose: all 12 boxes stay above the iOS 26 keyboard at the default text size.
        let cols = typeSize.isAccessibilitySize ? 1 : 3   // one a row at the largest text sizes: a word fits its box
        return VStack(spacing: 6) {
            ForEach(0..<12 / cols, id: \.self) { r in HStack(spacing: 6) { ForEach(0..<cols, id: \.self) { c in phoneBox(r * cols + c) } } }
        }
    }

    private var wrongPhrase: some View {
        Label(typing ? String(localized: "That master key doesn't belong to this account. Check each word and try again.")
                     : String(localized: "This vault's master key isn't your account's. Choose My account and type your account's 12 words."),
              systemImage: "exclamationmark.circle")
            .fixedSize(horizontal: false, vertical: true)
            .font(.subheadline).foregroundStyle(t.redText).accessibilityIdentifier("upgrade-wrong-phrase")
    }

    @ViewBuilder private var proveButton: some View {
        if typing {
            PrimaryButton(title: "Check master key", systemImage: "key", imageRotation: -135, busy: m.busy, id: "upgrade-prove-typed") { Task { await m.prove(phrase: phrase) } }.disabled(!complete)
        } else {
            PrimaryButton(title: "Check master key", systemImage: "key", imageRotation: -135, busy: m.busy, id: "upgrade-prove-own") { Task { await m.prove(phrase: nil) } }
        }
    }

    private var waitsNote: some View {
        Text("The earlier upload is still stopping. This can take a few minutes. Keep Pass open.")
            .font(.footnote).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            .frame(maxWidth: .infinity).accessibilityIdentifier("upgrade-prove-waits")
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: String(localized: "Back"), go: { m.error = nil; m.wrongPhrase = false; m.step = .signIn })) {
            StepProgress(step: 1, total: 3, name: "Master key").blockPart(.head)
            heading.blockPart(.head)
            typingPicker
            if typing { wordGrid }
            if m.wrongPhrase { wrongPhrase }
            ErrorLine(text: m.error)
            proveButton
            if m.waitsForEarlier { waitsNote }
        }
    }

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: 0) {
            // The text and the word boxes scroll above the keyboard; the button stays in view and nothing is cut.
            ScrollView {
            VStack(alignment: .leading, spacing: 0) {
            StepProgress(step: 1, total: 3, name: "Master key").padding(.bottom, Space.md)
            heading
            typingPicker.padding(.top, Space.sm)
            if typing { wordGrid.padding(.top, Space.sm) }
            if m.wrongPhrase { wrongPhrase.padding(.top, Space.md) }
            ErrorLine(text: m.error).padding(.top, Space.md)
            }
            .padding(.horizontal, 2).padding(.bottom, 2)   // room for the 2 pt focus ring inside the scroll clip
            }
            .scrollBounceBehavior(.basedOnSize).padding(.horizontal, -2)
            proveButton.padding(.top, Space.sm)
            if m.waitsForEarlier { waitsNote.padding(.top, Space.sm) }
        }
        .toolbar { BackItem(title: "Back") { m.error = nil; m.wrongPhrase = false; m.step = .signIn } }
        .navigationBarBackButtonHidden(true)
    }
}

private func countLine(_ n: Int, _ one: String, _ many: String) -> String { "\(n) \(n == 1 ? one : many)" }

/// PI-O13. NEEDS DATA PI-O13: the Logins / Notes split (the plan counts items, not their types), so one "Items" row.
private struct PreviewStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t

    private func sum(_ f: (PlanVaultFfi) -> UInt64) -> Int { Int(m.plan?.vaults.reduce(0) { $0 + f($1) } ?? 0) }

    private var planSums: (vaults: [PlanVaultFfi], dropped: Int, bytes: Int64) {
        let vaults = m.plan?.vaults ?? []
        return (vaults, sum { $0.historyDropped }, Int64(m.plan?.vaults.reduce(0) { $0 + $1.attachmentBytes } ?? 0))
    }

    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var heading: some View {
        Title("Ready to turn on sync", "This is what goes to \(m.email).")
    }

    private var fromHeader: some View {
        Text("FROM THIS \(BBDevice.word.uppercased())").font(.caption).tracking(0.6).foregroundStyle(t.textTertiary).padding(.leading, 16)
    }

    private var summaryCard: some View {
        let s = planSums
        return VStack(spacing: 0) {
            if s.vaults.count > 1 { phoneRow("square.stack", "Vaults", "\(s.vaults.count)", id: "upgrade-count-vaults"); Divider().padding(.leading, 56) }
            phoneRow("key", "Items", "\(sum { $0.items })", id: "upgrade-count-items", turn: true)
            Divider().padding(.leading, 56)
            phoneRow("person.badge.key", "Passkeys", "\(sum { $0.passkeys })", id: "upgrade-count-passkeys")
            Divider().padding(.leading, 56)
            phoneRow("clock", "One-time codes", "\(sum { $0.totp })", id: "upgrade-count-totp")
            Divider().padding(.leading, 56)
            phoneRow("doc", "Attachments", sum { $0.attachments } > 0
                ? "\(sum { $0.attachments}) · " + ByteCountFormatter.string(fromByteCount: s.bytes, countStyle: .file)
                : "0", id: "upgrade-count-attachments")
        }
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    private var historyNote: some View {
        let dropped = sum { $0.historyDropped }
        return HStack(alignment: .top, spacing: Space.md) {
            Image(systemName: "clock").foregroundStyle(t.textSecondary).frame(width: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text("Older versions aren't uploaded").font(.body.weight(.semibold))
                Text("The current version of every item goes up. Its \(dropped) older \(dropped == 1 ? "version doesn't" : "versions don't").")
                    .font(.subheadline).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(Space.lg).background(t.cardBorder.opacity(0.5), in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier("upgrade-history-note")
    }

    private var continueButton: some View {
        PrimaryButton(title: "Continue", id: "upgrade-preview-continue") { m.afterPreview() }
    }

    private var cancelButton: some View {
        Button("Cancel", action: close).font(.body.weight(.semibold)).foregroundStyle(t.textSecondary)
            .frame(maxWidth: .infinity, minHeight: 44).accessibilityIdentifier("upgrade-cancel")
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: String(localized: "Back"), go: { m.step = m.creating ? .createPassword : .prove })) {
            StepProgress(step: 2, total: 3, name: "Check").blockPart(.head)
            heading.blockPart(.head)
            VStack(alignment: .leading, spacing: 6) {
                fromHeader
                summaryCard
            }
            .blockPart(.aside)
            if sum({ $0.historyDropped }) > 0 { historyNote.blockPart(.aside) }
            ErrorLine(text: m.error)
            continueButton
            cancelButton
        }
    }

    private var phonePage: some View {
        let s = planSums
        return VStack(alignment: .leading, spacing: 0) {
            StepProgress(step: 2, total: 3, name: "Check").padding(.top, Space.md).padding(.bottom, Space.lg)
            heading
            Spacer().frame(height: Space.md)
            fromHeader.padding(.bottom, 6)
            summaryCard
            if s.dropped > 0 { historyNote.padding(.top, Space.lg) }
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            Foot {
                continueButton
                cancelButton
            }
        }
        .toolbar { BackItem(title: "Back") { m.step = m.creating ? .createPassword : .prove } }
        .navigationBarBackButtonHidden(true)
    }

    private func phoneRow(_ icon: String, _ label: String, _ value: String, id: String, turn: Bool = false) -> some View {
        HStack(spacing: Space.md) {
            Image(systemName: icon).font(.body).foregroundStyle(t.textSecondary).rotationEffect(.degrees(turn ? -135 : 0)).frame(width: 28)
            Text(label).font(.body)
            Spacer()
            Text(value).font(.system(.subheadline, design: .monospaced)).foregroundStyle(t.textSecondary).accessibilityIdentifier(id)
        }
        .padding(.horizontal, 16).frame(minHeight: 48)
    }
}

/// PI-O14, PI-O14b. Two rows; Merge opens the account's own vaults to pick one. Neither is preselected.
private struct ChooseStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    @State private var mergeOpen = false

    private var merging: Bool { if case .merge = m.choice { return true } else { return false } }
    private var targets: [AccountVaultFfi] { UpgradeModel.mergeTargets(m.plan) }

    private func card<Rows: View>(_ icon: String, _ title: String, _ detail: String, selected: Bool, id: String, action: @escaping () -> Void,
                                  @ViewBuilder rows: () -> Rows = { EmptyView() }) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Button(action: action) {
                VStack(alignment: .leading, spacing: Space.sm) {
                    HStack(spacing: Space.md) {
                        Image(systemName: icon).font(.body)
                        Text(title).font(.headline)
                        Spacer()
                        Image(systemName: selected ? "checkmark.square.fill" : "square").symbolRenderingMode(.palette)
                            .foregroundStyle(selected ? .white : t.textTertiary, t.accent)
                            .overlay { if selected { Image(systemName: "square").foregroundStyle(t.accentDeep) } }
                            .imageScale(.large)
                    }
                    Text(detail).font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.leading)
                }
                .padding(Space.lg).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .foregroundStyle(t.text).buttonStyle(.plain)
            .accessibilityIdentifier(id).accessibilityValue(selected ? "selected" : "not selected")
            rows()
        }
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(selected ? t.accentDeep : t.cardBorder, lineWidth: selected ? 2 : 0.5))
    }

    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var heading: some View {
        Title("Your account has vaults", "Choose where this vault goes.")
    }

    private var mergeTargets: some View {
        VStack(spacing: 0) {
            ForEach(targets, id: \.id) { v in
                if v.id != targets.first?.id { Divider().padding(.leading, 36) }
                MergeTargetRow(vault: v, selected: m.choice == .merge(v.id)) { m.choice = .merge(v.id) }
            }
        }
        .padding(.leading, 36).padding(.trailing, Space.lg).padding(.bottom, Space.md)
    }

    private var choices: some View {
        VStack(spacing: Space.md) {
            card("lock", "Keep separate", UpgradeModel.separateDetail(m.plan),
                 selected: m.choice == .separate, id: "upgrade-choice-separate") { mergeOpen = false; m.choice = .separate }
            card("building.2", "Merge into a vault", UpgradeModel.mergeDetail(m.plan, m.choice),
                 selected: merging, id: "upgrade-choice-merge") { mergeOpen = true; if m.choice == .separate { m.choice = nil } } rows: {
                if mergeOpen || merging { mergeTargets }
            }
        }
    }

    private var continueButton: some View {
        PrimaryButton(title: "Continue", busy: m.busy, id: "upgrade-choice-continue") { Task { await m.afterChoice() } }.disabled(m.choice == nil)
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: String(localized: "Back"), go: { m.choice = nil; m.step = .preview })) {
            StepProgress(step: 3, total: 3, name: "Where").blockPart(.head)
            heading.blockPart(.head)
            choices
            ErrorLine(text: m.error)
            continueButton
        }
    }

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: 0) {
            StepProgress(step: 3, total: 3, name: "Where").padding(.top, Space.md).padding(.bottom, Space.lg)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    heading
                    Spacer().frame(height: Space.lg)
                    choices
                    ErrorLine(text: m.error).padding(.top, Space.md)
                }
                .padding(.horizontal, 2).padding(.bottom, Space.md)   // room for the 2 pt selected border inside the scroll clip
            }
            .scrollBounceBehavior(.basedOnSize).padding(.horizontal, -2)
            continueButton
        }
        .toolbar { BackItem(title: "Back") { m.choice = nil; m.step = .preview } }
        .navigationBarBackButtonHidden(true)
    }
}

/// One of the account's own vaults under Merge (PI-O14b): people instead of a lock when others are in it.
private struct MergeTargetRow: View {
    let vault: AccountVaultFfi, selected: Bool
    let action: () -> Void
    @Environment(\.theme) private var t
    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.md) {
                Image(systemName: vault.shared ? "person.2" : "lock").foregroundStyle(t.textSecondary).frame(width: 24)
                VStack(alignment: .leading, spacing: 2) {
                    Text(vault.name).font(.body)
                    Text(countLine(Int(vault.items), "item", "items")).font(.subheadline).foregroundStyle(t.textSecondary)
                }
                Spacer()
                if selected { Image(systemName: "checkmark") }
            }
            .frame(minHeight: 60).contentShape(Rectangle())
        }
        .foregroundStyle(t.text).buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(vault.name), \(countLine(Int(vault.items), "item", "items"))\(vault.shared ? ", shared with others" : "")")
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier("upgrade-choice-merge-\(vault.name)").accessibilityValue(selected ? "selected" : "not selected")
    }
}

/// Not drawn: items that exist on both sides. Keep both, or keep the newer one. Neither is preselected.
private struct DuplicatesStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t

    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var heading: some View {
        let dups = m.plan?.duplicates ?? []
        return Title(countLine(dups.count, "item is", "items are") + " in both places",
                     "Matching titles: " + dups.prefix(3).map(\.title).joined(separator: ", ") + (dups.count > 3 ? " and more." : "."))
    }

    /// The rows of the grouped list, in a card for the block.
    private var choiceCard: some View {
        VStack(spacing: 0) {
            ChoiceRow(title: "Keep both", detail: "Both copies end up in the vault.", selected: m.rule == .keepBoth, id: "upgrade-rule-both", inset: Space.md) { m.rule = .keepBoth }
            Divider()
            ChoiceRow(title: "Keep the newer one", detail: "The most recently changed copy wins. An older copy that holds something else is kept too.", selected: m.rule == .keepNewer, id: "upgrade-rule-newer", inset: Space.md) { m.rule = .keepNewer }
        }
        .padding(.horizontal, 16)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    private var continueButton: some View {
        PrimaryButton(title: "Copy to account", busy: m.busy, id: "upgrade-dup-continue") { Task { await m.run() } }.disabled(m.rule == nil)
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface, back: (label: String(localized: "Back"), go: { m.rule = nil; m.step = .choose })) {
            StepProgress(step: 3, total: 3, name: "Where").blockPart(.head)
            heading.blockPart(.head)
            choiceCard
            ErrorLine(text: m.error)
            continueButton
        }
    }

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: 0) {
            StepProgress(step: 3, total: 3, name: "Where").padding(.top, Space.md).padding(.bottom, Space.lg)
            heading
            Spacer().frame(height: Space.sm)
            ChoiceList {
                ChoiceRow(title: "Keep both", detail: "Both copies end up in the vault.", selected: m.rule == .keepBoth, id: "upgrade-rule-both") { m.rule = .keepBoth }
                ChoiceRow(title: "Keep the newer one", detail: "The most recently changed copy wins. An older copy that holds something else is kept too.", selected: m.rule == .keepNewer, id: "upgrade-rule-newer") { m.rule = .keepNewer }
            }
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            continueButton
        }
        .toolbar { BackItem(title: "Back") { m.rule = nil; m.step = .choose } }
        .navigationBarBackButtonHidden(true)
    }
}

/// PI-O16.
private struct ProgressStep: View {
    @ObservedObject var m: UpgradeModel
    @Environment(\.theme) private var t
    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var ring: some View {
        ZStack {
            Circle().stroke(t.cardBorder, lineWidth: 6)
            if m.total > 0 {
                Circle().trim(from: 0, to: min(1, max(0.04, Double(m.done) / Double(m.total)))).stroke(t.text, style: StrokeStyle(lineWidth: 6, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            } else { ProgressView().tint(t.text) }
        }
        .frame(width: 64, height: 64)
    }

    @ViewBuilder private var heading: some View {
        if m.fresh {
            Title("Creating your Beebeeb account", "Keep Pass open.", centered: true)
        } else {
            Title("Turning on sync", m.total > 0 ? "Uploading \(m.itemsDone) of \(m.itemsTotal) items. Keep Pass open." : "Getting ready. Keep Pass open.", centered: true)
        }
    }

    private var vaultNote: some View {
        Text("Your vault stays on this \(BBDevice.word) until the upload is checked.").font(.footnote).foregroundStyle(t.textTertiary)
            .multilineTextAlignment(.center)
    }

    /// Not drawn: the server asked to slow down. How long that takes, and a way out.
    private var waiting: some View {
        VStack(spacing: Space.lg) {
            Text("The server asked Pass to slow down. The rest follows in about \(m.waitingSecs) seconds.")
                .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .accessibilityIdentifier("upgrade-waiting")
            GlassButton(title: "Stop", id: "upgrade-stop-waiting") { m.stopWaiting() }
        }
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface) {
            ring.accessibilityElement().accessibilityIdentifier("upgrade-progress").blockPart(.head).blockCentred()
            heading.blockPart(.head).blockCentred()
            if !m.fresh { vaultNote.blockPart(.head).blockCentred() }
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                let secs = m.waitingSecs
                if secs > 0 { waiting }
            }.blockPart(.head).blockCentred()
        }
    }

    private var phonePage: some View {
        VStack(spacing: 0) {
            Spacer()
            ring.padding(.bottom, Space.xl).accessibilityElement().accessibilityIdentifier("upgrade-progress")
            heading
            if !m.fresh { vaultNote.padding(.top, Space.md) }
            // Not drawn: the server asked to slow down. How long that takes, and a way out.
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                let secs = m.waitingSecs
                if secs > 0 { waiting.padding(.top, Space.lg) }
            }
            Spacer(); Spacer()
        }
        .frame(maxWidth: .infinity)
        .navigationBarBackButtonHidden(true)
    }
}

/// PI-O16b.
private struct DoneStep: View {
    @ObservedObject var m: UpgradeModel
    let dismiss: () -> Void
    @Environment(\.theme) private var t
    private var vaultName: String { UpgradeModel.doneVault(m.choice, m.plan) }
    @State private var askCopies = false
    @State private var deleting = false
    @State private var deleteFailed = false

    private func open() { Task { await m.openVault(); dismiss() } }

    /// Deletes this vault's backup, then opens Pass. A backup that stays is said first.
    private func deleteBackup() {
        deleting = true
        Task {
            await BackupEngine.shared.vaultGone(deleteCopies: true)
            deleting = false
            if BackupEngine.shared.hasCopies { deleteFailed = true } else { open() }
        }
    }

    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
        // Only here: the account holds the vault now, so the backup stops. A failed or unfinished sync changes nothing.
        .task { await BackupEngine.shared.vaultGone(deleteCopies: false) }
        .deleteCopiesAsk(isPresented: $askCopies) { delete in
            BackupEngine.shared.oldBackupAnswered()   // Home has nothing left to ask
            if delete { deleteBackup() } else { open() }
        }
        .alert("Couldn't delete the backup", isPresented: $deleteFailed) {
            Button("OK", action: open)
        } message: {
            Text("It is still in iCloud. You can delete it in the Files app, in iCloud Drive, folder Pass.")
        }
    }

    private var checkmark: some View {
        Image(systemName: "checkmark").font(.largeTitle.weight(.semibold)).foregroundStyle(t.green)
            .frame(width: 72, height: 72).background(t.green.opacity(0.18), in: RoundedRectangle(cornerRadius: 22))
            .frame(maxWidth: .infinity)
    }

    private var heading: some View {
        let n = m.itemsUploaded
        return Title("Sync is on", "\(n) \(n == 1 ? "item is" : "items are") in \(vaultName) on \(m.email). Sign in on your other devices to see \(n == 1 ? "it" : "them").", centered: true)
    }

    private var callout: some View {
        HStack(alignment: .top, spacing: Space.md) {
            Image(systemName: "lock").foregroundStyle(t.accentDeep).frame(width: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text("Your account's master key").font(.body.weight(.semibold))
                Text(m.creating ? "This vault's 12 words are now your account's 12 words." : "From now on, your account's 12 words open this vault.")
                    .font(.subheadline).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(Space.lg).background(t.accent.opacity(0.2), in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier("upgrade-masterkey-callout")
    }

    private var openButton: some View {
        PrimaryButton(title: "Open Pass", busy: deleting, id: "upgrade-open") { askCopies = true }.disabled(deleting)
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface) {
            checkmark.blockPart(.head).blockCentred()
            heading.blockPart(.head).blockCentred()
            callout.blockPart(.aside)
            openButton
        }
    }

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: 0) {
            Spacer().frame(height: 64)
            checkmark.padding(.bottom, Space.xl)
            heading
            callout.padding(.top, Space.lg)
            Spacer()
            openButton
        }
        .navigationBarBackButtonHidden(true)
    }
}

private struct FailedStep: View {
    @ObservedObject var m: UpgradeModel
    let close: () -> Void
    @Environment(\.theme) private var t
    var body: some View {
        ByWindow { blockPage } phone: { PhoneStep { phonePage } }
    }

    private var warning: some View {
        Image(systemName: "exclamationmark.triangle").font(.largeTitle).foregroundStyle(t.redText)
    }

    private var heading: some View {
        Title("That didn't finish", m.finalized ? "Your vault is in your account. Try again to finish on this \(BBDevice.word)."
              : "Nothing on this \(BBDevice.word) was removed. Try again: the copy carries on where it stopped.")
    }

    private var blockPage: some View {
        PassBlock(ground: t.surface) {
            warning.blockPart(.head)
            heading.blockPart(.head)
            ErrorLine(text: m.error)
            PrimaryButton(title: "Try again", busy: m.busy, id: "upgrade-retry") { Task { await m.retry() } }
            GlassButton(title: "Not now", id: "upgrade-failed-close", action: close)
        }
    }

    private var phonePage: some View {
        VStack(alignment: .leading, spacing: 0) {
            Spacer(minLength: 64)
            warning
            Spacer().frame(height: Space.lg)
            heading
            ErrorLine(text: m.error).padding(.top, Space.md)
            Spacer()
            Foot {
                PrimaryButton(title: "Try again", busy: m.busy, id: "upgrade-retry") { Task { await m.retry() } }
                GlassButton(title: "Not now", id: "upgrade-failed-close", action: close)
            }
        }
        .navigationBarBackButtonHidden(true)
    }
}
