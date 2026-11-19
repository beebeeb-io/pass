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

    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Wordmark().padding(.top, Space.xl)
            Text("Sign in to Pass").font(.system(size: 34, weight: .bold)).tracking(-0.8)
            Text("One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary)
            BBField(label: "Email", icon: "envelope", text: $email, id: "email") { EmptyView() }
                .keyboardType(.emailAddress).textContentType(.username)
            BBField(label: "Password", icon: "lock", text: $password, secure: true, reveal: reveal, id: "password", onSubmit: submit) {
                Button { reveal.toggle() } label: { Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary) }
            }.textContentType(.password)
            ErrorLine(text: app.error)
            Spacer()
            PrimaryButton(title: "Sign in", busy: app.busy, id: "sign-in", action: submit)
            .disabled(email.isEmpty || password.isEmpty)
            HStack(spacing: 4) {
                Text("New to Beebeeb?").foregroundStyle(t.textTertiary)
                Text("Create an account").underline()
            }.font(.system(size: 15)).frame(maxWidth: .infinity)
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
    }
}

struct SecondFactorView: View {
    @EnvironmentObject var app: AppModel
    @State private var code = ""
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Wordmark().padding(.top, Space.xl)
            Text("Two-step check").font(.system(size: 30, weight: .bold))
            Text("Enter the 6-digit code from your authenticator, or a backup code.").foregroundStyle(.secondary)
            BBField(label: "Code", icon: "number", text: $code, id: "code") { EmptyView() }.keyboardType(.numberPad)
            ErrorLine(text: app.error)
            Spacer()
            PrimaryButton(title: "Continue", busy: app.busy, id: "verify") { Task { await app.verifySecondFactor(code) } }
                .disabled(code.isEmpty)
        }.padding(.horizontal, 20).padding(.bottom, 12)
    }
}

/// First sign-in on this device: the master key is not here yet, the recovery phrase brings it.
struct RecoveryView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var phrase = ""
    var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            Wordmark().padding(.top, Space.xl)
            Text("Unlock this device").font(.system(size: 30, weight: .bold))
            Text("Enter your 12-word recovery phrase. It opens your vault here; Beebeeb never sees it.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary)
            TextField("word1 word2 word3 …", text: $phrase, axis: .vertical)
                .lineLimit(3...5).font(.bbMono).textInputAutocapitalization(.never).autocorrectionDisabled()
                .padding(14).background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                .accessibilityIdentifier("phrase")
            ErrorLine(text: app.error)
            Spacer()
            PrimaryButton(title: "Unlock", busy: app.busy, id: "recover") { Task { await app.finishWithPhrase(phrase) } }
                .disabled(phrase.split(separator: " ").count < 12)
            Button("Sign out") { Task { await app.signOut() } }.frame(maxWidth: .infinity).foregroundStyle(t.textTertiary)
        }.padding(.horizontal, 20).padding(.bottom, 12)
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
        .task { if app.faceIdEnabled { await app.unlockWithFaceID() } }
    }
}
