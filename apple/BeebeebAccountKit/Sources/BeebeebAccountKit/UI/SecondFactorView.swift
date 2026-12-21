import SwiftUI

/// PI-A26: six boxes (`CodeBoxes`: paste and the sixth digit submit; Pass 125's paste fix), or a backup code field.
/// The code is cleared once the step is over and is never logged.
public struct SecondFactorView: View {
    let backend: any AuthBackend
    let onDone: () -> Void
    var onBack: (() -> Void)?

    @Environment(\.theme) private var t
    @State private var code: String
    @State private var backup: Bool
    @State private var busy = false
    @State private var issue: AuthIssue?
    var autoFocus = true

    public init(backend: any AuthBackend, onDone: @escaping () -> Void, onBack: (() -> Void)? = nil) {
        self.init(backend: backend, onDone: onDone, onBack: onBack, code: "", backup: false, issue: nil, autoFocus: true)
    }

    init(backend: any AuthBackend, onDone: @escaping () -> Void, onBack: (() -> Void)?, code: String, backup: Bool, issue: AuthIssue?, autoFocus: Bool) {
        self.backend = backend; self.onDone = onDone; self.onBack = onBack; self.autoFocus = autoFocus
        _code = State(initialValue: code); _backup = State(initialValue: backup); _issue = State(initialValue: issue)
    }

    private var length: Int { backend.codeLength }
    private var ready: Bool { backup ? !code.isEmpty : code.count == length }

    private func submit(_ c: String) {
        guard !busy, !c.isEmpty else { return }
        busy = true; issue = nil
        Task { @MainActor in
            do { try await backend.verifySecondFactor(code: c); code = ""; busy = false; onDone() }
            catch { busy = false; issue = AuthIssue(error) }
        }
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            if let onBack { AccBack(label: "Sign in", id: "second-factor-back", action: onBack) }
            Text(backup ? "Use a backup code" : "Two-factor authentication").font(.largeTitle.bold())
            Text(backup ? "Enter one of the backup codes you saved when you turned on two-factor."
                        : "Your account is protected with two-factor. Enter the \(length)-digit code from your authenticator app.")
                .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            if backup {
                AccField(label: "Backup code", icon: "key", text: $code, flagged: issue != nil, id: "code", onSubmit: { submit(code) })
            } else {
                CodeBoxes(code: $code, length: length, failed: issue != nil, autoFocus: autoFocus, onComplete: submit)
                Text("The code is checked as soon as you type the sixth digit.").font(.footnote).foregroundStyle(t.textTertiary)
            }
            Button(backup ? "Use the 6-digit code" : "Use a backup code") { code = ""; backup.toggle(); issue = nil }
                .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
                .accessibilityIdentifier("toggle-backup")
            if issue != nil {
                Text(issue == .offline ? "You're offline. Connect and try again. Nothing was sent." : "That code didn't work. Check it and try again.")
                    .font(.footnote).foregroundStyle(t.redText).accessibilityIdentifier("error")
            }
            Spacer(minLength: 0)
            AccPrimaryButton(title: "Verify", busy: busy, id: "verify") { submit(code) }.disabled(!ready || busy)
        }
        .padding(.horizontal, 20).padding(.top, Space.sm).padding(.bottom, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(t.bg)
    }
}
