import SwiftUI

/// The account sign-up steps the "Turn on sync" sheet reuses (PI-A31, A32, A33, A35, A36, A37 content), inside the
/// sheet's navigation stack. The old 6-step sign-up (phrase shown again, confirm 3 words, device name: A39-A44) is gone:
/// the master key is the one already on this iPhone, so an account made here has no master-key step.
/// `stage == .signUp` (Welcome's or the sign-in screen's "Create a Beebeeb account", Guus 12-18) runs the same steps with
/// no vault yet: the password step makes the account at once, then the words, Face ID, the paywall and the vault.
struct SignUpView: View {
    var body: some View { TurnOnSyncSheet(fresh: true) }
}

// MARK: create an account (PI-A31, A32, A33, A35, A36, A37 content; no master-key step, the key is this iPhone's)

struct CreateEmailStep: View {
    @ObservedObject var m: UpgradeModel
    @Environment(\.theme) private var t
    @State private var email = ""
    private func send() { guard !email.isEmpty, !m.busy else { return }; Task { await m.createSendCode(email: email) } }
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            StepProgress(step: 1, total: m.stepTotal, name: String(localized: "Email")).padding(.top, Space.md)
            SUTitle("Create a Beebeeb account", "Start with your email. Everything you store is encrypted on this iPhone before it leaves it, so we can't read any of it.")
            BBField(label: String(localized: "Email"), icon: "envelope", text: $email, id: "signup-email", onSubmit: send) { EmptyView() }
                .keyboardType(.emailAddress).textContentType(.emailAddress)
            Text("We'll send a code to this address.").font(.footnote).foregroundStyle(t.textTertiary)
            ErrorLine(text: m.error)
            Spacer()
            PrimaryButton(title: "Send the code", busy: m.busy, id: "signup-continue", action: send).disabled(email.isEmpty)
        }
        .toolbar { SUBack(title: String(localized: "Back")) { m.backFromEmail() } }
        .navigationBarBackButtonHidden(true)
    }
}

struct CreateVerifyStep: View {
    @ObservedObject var m: UpgradeModel
    @Environment(\.theme) private var t
    @State private var code = ""
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            StepProgress(step: 2, total: m.stepTotal, name: String(localized: "Verify")).padding(.top, Space.md)
            SUTitle("Check your email", "If this address can be used, we sent an email. Open it to continue.")
            BBField(label: String(localized: "Code"), icon: "", text: $code, id: "signup-code", onSubmit: next) { EmptyView() }
                .keyboardType(.numberPad).textContentType(.oneTimeCode)
                // pass-ios-launch 125: a pasted "1234 5678" or "1234-5678" is cleaned to digits; a full code goes on by itself.
                .onChange(of: code) { _, v in
                    let d = CodeEntry.clean(v, length: m.codeLength)
                    if d != v { code = d; return }
                    if d.count == m.codeLength, !m.busy { next() }
                }
            if let e = m.error {
                Text(e).font(.footnote).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("error")
            } else if m.resent {
                Text("If this address can be used, a new email is on its way.").font(.footnote).foregroundStyle(t.textTertiary)
            }
            VStack(spacing: Space.sm) {
                Button("Send a new code") { Task { await m.createResend() } }.foregroundStyle(t.textTertiary).accessibilityIdentifier("signup-resend")
                Button("Use a different email") { m.error = nil; m.step = .createEmail }.underline().foregroundStyle(t.text)
                    .accessibilityIdentifier("signup-different-email")
            }.font(.subheadline).frame(maxWidth: .infinity)
            Spacer()
            PrimaryButton(title: "Continue", id: "signup-verify", action: next).disabled(code.count < m.codeLength)
        }
        .toolbar { SUBack(title: String(localized: "Back")) { m.error = nil; m.step = .createEmail } }
        .navigationBarBackButtonHidden(true)
    }
    private func next() { guard code.count >= m.codeLength else { return }; m.createCodeEntered(code) }
}

struct CreateTermsStep: View {
    @ObservedObject var m: UpgradeModel
    @Environment(\.theme) private var t
    @State private var agreed = false
    @State private var understood = false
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
    private func card<C: View>(@ViewBuilder _ c: () -> C) -> some View {
        c().frame(maxWidth: .infinity, alignment: .leading)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                StepProgress(step: 3, total: m.stepTotal, name: String(localized: "Terms")).padding(.top, Space.md)
                SUTitle("Terms and privacy", "Two things to read, and one to understand.")
                card {
                    VStack(spacing: 0) {
                        link("doc.text", String(localized: "Terms of Service"), String(localized: "Opens beebeeb.io/terms"), "https://beebeeb.io/terms", id: "signup-terms-link")
                        Divider().padding(.leading, 52)
                        link("shield", String(localized: "Privacy Policy"), String(localized: "Opens beebeeb.io/privacy"), "https://beebeeb.io/privacy", id: "signup-privacy-link")
                    }
                }
                card {
                    VStack(alignment: .leading, spacing: Space.md) {
                        Toggle(isOn: $agreed) { Text("I accept the Terms of Service and the Privacy Policy.").font(.footnote) }
                            .toggleStyle(CheckToggle(small: true)).accessibilityIdentifier("signup-agree")
                        Toggle(isOn: $understood) { Text("I understand that Beebeeb cannot recover my account if I lose both my password and my master key.").font(.footnote) }
                            .toggleStyle(CheckToggle(small: true)).accessibilityIdentifier("signup-understand")
                    }.padding(14)
                }
            }
        }
        .safeAreaInset(edge: .bottom) {
            PrimaryButton(title: "Continue", id: "signup-terms") { m.createTermsAccepted() }.disabled(!agreed || !understood).padding(.vertical, 8)
        }
        .toolbar { SUBack(title: String(localized: "Back")) { m.step = .createVerify } }
        .navigationBarBackButtonHidden(true)
    }
}

struct CreatePasswordStep: View {
    @ObservedObject var m: UpgradeModel
    @Environment(\.theme) private var t
    @State private var password = ""
    @State private var again = ""
    @State private var reveal = false
    @State private var suggestion: String?
    private var generated: Bool { suggestion != nil && suggestion == password }
    private var ready: Bool { password.count >= m.minPassword && again == password }
    private func suggest() {
        guard let p = try? generatePassword(spec: GeneratorSpec(length: 24, lowercase: true, uppercase: true, digits: true, symbols: false)) else { return }
        suggestion = p; password = p; again = p; reveal = true
    }
    private func next() { guard ready, !m.busy else { return }; Task { await m.createPasswordSet(password, generated: generated) } }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                StepProgress(step: 4, total: m.stepTotal, name: String(localized: "Password")).padding(.top, Space.md)
                if m.fresh {
                    SUTitle("Set your password", String(localized: "One password for both: it signs you in to your Beebeeb account and unlocks Pass on this iPhone. Your account is made when you continue; your master key comes next."))
                } else {
                    // Turn on sync from an offline vault: after it, this one password unlocks Pass instead of the vault password.
                    SUTitle("Set a password", String(localized: "It signs you in to your Beebeeb account and, once sync is on, unlocks Pass instead of your vault password. To keep one password, type your vault password here. An account password needs at least \(m.minPassword) characters: if your vault password is shorter, choose a new one."))
                }
                BBField(label: String(localized: "Password"), icon: "lock", text: $password, secure: true, reveal: reveal, id: "signup-password") {
                    Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }.accessibilityLabel(reveal ? "Hide" : "Show")
                        .accessibilityLabel(reveal ? Text("Hide password") : Text("Show password"))
                }.textContentType(.newPassword)
                if !password.isEmpty && password.count < m.minPassword {
                    Text("Needs at least \(m.minPassword) characters, \(m.minPassword - password.count) more.").font(.footnote)
                        .foregroundStyle(t.textTertiary).accessibilityIdentifier("password-short")
                }
                BBField(label: String(localized: "Confirm password"), icon: "lock", text: $again, secure: true, reveal: reveal, id: "signup-password-again", onSubmit: next) { EmptyView() }
                    .textContentType(.newPassword)
                if !again.isEmpty && again != password {
                    Text("The two passwords differ.").font(.footnote).foregroundStyle(t.redText).accessibilityIdentifier("password-differ")
                }
                // Not on the fresh path: its password is also the vault's own, so it must be one the person knows.
                if !m.fresh {
                    Button { suggest() } label: { Label("Use a strong password Pass made", systemImage: "wand.and.stars").font(.subheadline) }
                        .tint(t.text).accessibilityIdentifier("signup-suggest")
                }
                if generated {
                    Text("Pass keeps this password in your account entry, so you can find it later.").font(.footnote).foregroundStyle(t.textTertiary)
                        .accessibilityIdentifier("signup-suggest-note")
                }
                ErrorLine(text: m.error)
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom) {
            PrimaryButton(title: "Continue", busy: m.busy, id: "signup-set-password", action: next).disabled(!ready).padding(.vertical, 8)
        }
        .toolbar { SUBack(title: String(localized: "Back")) { m.error = nil; m.step = .createTerms } }
        .navigationBarBackButtonHidden(true)
    }
}

private struct SUBack: ToolbarContent {
    let title: String
    let action: () -> Void
    var body: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            Button(action: action) { Label(title, systemImage: "chevron.left").labelStyle(.titleAndIcon) }
                .accessibilityIdentifier("upgrade-back")
        }
    }
}

private struct SUTitle: View {
    let text: String, sub: String
    @Environment(\.theme) private var t
    init(_ text: String, _ sub: String) { self.text = text; self.sub = sub }
    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text(text).font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("upgrade-title").accessibilityAddTraits(.isHeader)
            Text(sub).font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}
