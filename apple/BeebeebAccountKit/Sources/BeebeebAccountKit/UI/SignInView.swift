import SwiftUI

/// What went wrong on an account screen, from core's error code. Screens show copy for the issue; the code itself is never shown or logged.
enum AuthIssue: Equatable {
    case offline, rateLimited, locked, deleted, wrongWords(Int?), mismatch, other

    init(_ error: Error) {
        let c = ((error as? AccountKitError)?.code ?? "").lowercased()
        if c.contains("network") || c.contains("offline") || c.contains("connect") { self = .offline }
        else if c.contains("rate") || c.contains("429") || c.contains("too_many") { self = .rateLimited }
        else if c.contains("locked") { self = .locked }
        else if c.contains("deleted") { self = .deleted }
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
        case .deleted: "This account was deleted. Create a new account to use Beebeeb again."
        case .wrongWords: nil
        case .offline: nil
        case .other: "Something went wrong. Nothing was unlocked. Try again."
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

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote).foregroundStyle(t.textSecondary).padding(.leading, 4)
            HStack(spacing: Space.md) {
                Image(systemName: icon).font(.subheadline).foregroundStyle(t.textTertiary).accessibilityHidden(true)
                Group {
                    if secure && !reveal { SecureField("", text: $text) } else { TextField("", text: $text) }
                }
                .textContentType(contentType).keyboardType(keyboard)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .submitLabel(.go).onSubmit(onSubmit)
                .accessibilityIdentifier(id).accessibilityLabel(Text(label))
                if secure {
                    Button { reveal.toggle() } label: {
                        Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                            .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                    }.accessibilityLabel(reveal ? "Hide" : "Show")
                }
            }
            .padding(.leading, 14).padding(.trailing, secure ? 0 : 14).frame(minHeight: 44)
            .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(flagged ? t.errorOutline : t.cardBorder, lineWidth: flagged ? 1.5 : 0.5))
        }
    }
}

/// The frames' main button: amber, 50 pt; dim when disabled (PI-K50); a spinner while `busy`.
struct AccPrimaryButton: View {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    let title: LocalizedStringKey
    var systemImage: String?
    var busy = false
    var id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Group {
                if busy { ProgressView().tint(t.accentTextOn) }
                else if let systemImage { Label(title, systemImage: systemImage) } else { Text(title) }
            }
            .font(.headline).foregroundStyle(enabled || busy ? t.accentTextOn : t.accentTextOn.opacity(0.55))
            .frame(maxWidth: .infinity, minHeight: 50)
            .background(enabled || busy ? t.accent : t.accentDim, in: RoundedRectangle(cornerRadius: Radius.xl))
            .contentShape(RoundedRectangle(cornerRadius: Radius.xl))
        }
        .buttonStyle(.plain).accessibilityIdentifier(id)
    }
}

/// A banner: tint, icon, bold title, a line under it (PI-A20 offline, PI-K51 wrong words).
struct AccBanner: View {
    @Environment(\.theme) private var t
    let icon: String
    let title: LocalizedStringKey
    let text: LocalizedStringKey
    var red = false
    var body: some View {
        HStack(alignment: .top, spacing: Space.md) {
            Image(systemName: icon).foregroundStyle(red ? t.redText : t.textSecondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.subheadline.weight(.semibold))
                Text(text).font(.footnote).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .padding(Space.md).frame(maxWidth: .infinity, alignment: .leading)
        .background(red ? t.errorTint : t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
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
    struct Preview { var email = ""; var password = ""; var working = false; var issue: AuthIssue? }

    let backend: any AuthBackend
    let onDone: () -> Void
    let onTrouble: () -> Void
    var appName: String = "Pass"
    var onOtherDevice: (() -> Void)?
    var onCreateAccount: (() -> Void)?
    var onSecondFactor: (() -> Void)?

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
    }

    private var canSubmit: Bool { !email.isEmpty && !password.isEmpty && !working && issue != .offline }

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
        VStack(alignment: .leading, spacing: Space.md) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Sign in to \(appName)").font(.largeTitle.bold())
                Text("One Beebeeb account for Drive, Pass, VPN, Chat and Mail.")
                    .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            }
            if issue == .offline { AccBanner(icon: "icloud.slash", title: "You're offline", text: "Connect to sign in. Nothing was sent.") }
            AccField(label: "Email", icon: "envelope", text: $email, id: "email", keyboard: .emailAddress, contentType: .username)
            VStack(alignment: .leading, spacing: 6) {
                AccField(label: "Password", icon: "lock", text: $password, secure: true, flagged: issue != nil && issue != .offline && issue != .other,
                         id: "password", contentType: .password, onSubmit: submit)
                if let line = issue?.line {
                    // PI-A19: directly under the password field, before the links.
                    Text(line).font(.footnote).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true)
                        .padding(.leading, 4).accessibilityIdentifier("error")
                }
                if issue == .locked {
                    HStack(alignment: .top, spacing: Space.sm) {
                        Image(systemName: "info.circle").foregroundStyle(t.textSecondary)
                        Text("Five wrong tries lock an account for 30 s to 15 min. We email its owner an unlock link.")
                            .font(.footnote).foregroundStyle(t.textSecondary)
                    }
                    .padding(Space.md).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).padding(.top, Space.xs)
                }
            }
            HStack {
                Button("Forgot password?", action: onTrouble).underline().accessibilityIdentifier("forgot-password")
                Spacer(minLength: 0)
            }.font(.subheadline).foregroundStyle(t.textSecondary)
            Spacer(minLength: 0)
            AccPrimaryButton(title: working ? "Signing in..." : "Sign in", busy: working, id: "sign-in", action: submit).disabled(!canSubmit)
            if let onOtherDevice {
                Button(action: onOtherDevice) {
                    Label("Sign in with another device", systemImage: "laptopcomputer").font(.headline).frame(maxWidth: .infinity)
                }.buttonStyle(OutlineButtonStyle()).tint(t.text).accessibilityIdentifier("sign-in-other-device")
            }
            if let onCreateAccount {
                HStack(spacing: 4) {
                    Text("New to Beebeeb?").foregroundStyle(t.textTertiary)
                    Button("Create an account", action: onCreateAccount).underline().foregroundStyle(t.text)
                }.font(.subheadline).frame(maxWidth: .infinity)
            }
        }
        .padding(.horizontal, 20).padding(.top, Space.xl).padding(.bottom, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(t.bg)
    }
}
