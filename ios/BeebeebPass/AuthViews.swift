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
            HStack {
                if let u = URL(string: Self.web + "/forgot-password") {
                    Link("Forgot password?", destination: u).underline().accessibilityIdentifier("forgot-password")
                }
                Spacer()
            }.font(.system(size: 15)).foregroundStyle(t.textSecondary)
            ErrorLine(text: app.error)
            Spacer()
            PrimaryButton(title: "Sign in", busy: app.busy, id: "sign-in", action: submit)
            .disabled(email.isEmpty || password.isEmpty)
            HStack(spacing: 4) {
                Text("New to Beebeeb?").foregroundStyle(t.textTertiary)
                if let u = URL(string: Self.web + "/signup") {
                    Link("Create an account", destination: u).underline().foregroundStyle(t.text).accessibilityIdentifier("create-account")
                }
            }.font(.system(size: 15)).frame(maxWidth: .infinity)
        }
        .padding(.horizontal, 20).padding(.bottom, 12)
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
        .onChange(of: code) { _, v in change(v) }
        .onAppear { focused = true }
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
            Text("\(i + 1)").font(.system(size: 11, design: .monospaced)).foregroundStyle(t.textQuaternary).frame(width: 16, alignment: .trailing)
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
                Button { Task { await app.signOut() } } label: {
                    Label("Sign in", systemImage: "chevron.left").font(.system(size: 17))
                }.foregroundStyle(t.text).padding(.top, Space.lg).accessibilityIdentifier("recover-back")
                Text("Set up this device").font(.system(size: 34, weight: .bold)).tracking(-0.8)
                Text("This iPhone doesn't have your vault key yet. Enter your 12-word recovery phrase. Beebeeb never sees it.")
                    .font(.system(size: 17)).foregroundStyle(t.textSecondary)
                Text("Your phrase, one word per box. Paste all 12 words into any box to fill them.")
                    .font(.system(size: 13)).foregroundStyle(t.textTertiary)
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
                .underline().font(.system(size: 15)).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("lost-phrase")
            }.padding(.horizontal, 20).padding(.vertical, 10).background(t.bg)
        }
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
