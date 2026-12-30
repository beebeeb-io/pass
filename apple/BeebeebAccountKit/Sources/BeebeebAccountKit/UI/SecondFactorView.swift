import SwiftUI
import UIKit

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
    private var ready: Bool { backup ? !code.trimmingCharacters(in: .whitespaces).isEmpty : code.count == length }

    private func submit(_ typed: String) {
        // A backup code pasted with a space or a dash in it: its digits.
        let c = CodeEntry.compact(typed) ?? typed.trimmingCharacters(in: .whitespaces)
        guard !busy, !c.isEmpty else { return }
        busy = true; issue = nil
        Task { @MainActor in
            do { try await backend.verifySecondFactor(code: c); code = ""; busy = false; onDone() }
            catch { busy = false; issue = AuthIssue(error) }
        }
    }

    private var errorText: String? {
        switch issue {
        case nil: nil
        case .offline: String(localized: "You're offline. Connect and try again. Nothing was sent.")
        case .expired: String(localized: "That took too long. Go back and sign in with your password again.")
        case .rateLimited: String(localized: "Too many tries. Wait a moment and try again.")
        default: String(localized: "That code didn't work. Check it and try again.")
        }
    }

    public var body: some View {
        #if os(iOS)
        ByWindow { blockPage } phone: { phonePage }
        #else
        phonePage
        #endif
    }

    #if os(iOS)
    /// The same parts in a large window, as one block.
    private var blockPage: some View {
        NavigationStack {
            ScrollViewReader { scroll in
                BlockPage(ground: t.bg, back: onBack, backLabel: String(localized: "Sign in")) {
                    title.blockPart(.head)
                    lead.blockPart(.head)
                    entry
                    line
                    toggle
                    verify
                }
                // The keyboard is up, or a code failed: bring the boxes or the error into sight, a turn later so the new layout is there.
                .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.bottom } action: { _ in
                    Task { @MainActor in scroll.scrollTo("entry") }
                }
                .onChange(of: errorText) { _, e in
                    guard let e else { return }
                    UIAccessibility.post(notification: .announcement, argument: e)
                    Task { @MainActor in scroll.scrollTo("line") }
                }
            }
        }
    }
    #endif

    private var title: some View {
        Text(backup ? "Use a backup code" : "Two-factor authentication").font(.largeTitle.bold())
            .fixedSize(horizontal: false, vertical: true)
    }

    private var lead: some View {
        Text(backup ? "Enter one of the 8-digit backup codes you saved when you turned on two-factor."
                    : "Your account is protected with two-factor. Enter the \(length)-digit code from your authenticator app.")
            .font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var entry: some View {
        Group {
            if backup {
                AccField(label: "Backup code", icon: "key", text: $code, flagged: issue != nil, id: "code", onSubmit: { submit(code) })
            } else {
                CodeBoxes(code: $code, length: length, failed: issue != nil, autoFocus: autoFocus, onComplete: submit)
            }
        }.id("entry")
    }

    /// The error takes the place of the line.
    @ViewBuilder private var line: some View {
        Group {
            if let errorText {
                Text(verbatim: errorText).font(.footnote).foregroundStyle(t.redText).accessibilityIdentifier("error")
            } else {
                Text(backup ? "Each backup code works once." : "The code is checked as soon as you type the sixth digit.")
                    .font(.caption.weight(.medium)).foregroundStyle(t.textTertiary)
            }
        }.fixedSize(horizontal: false, vertical: true).id("line")
    }

    private var toggle: some View {
        Button(backup ? "Use the authenticator code" : "Use a backup code") { code = ""; backup.toggle(); issue = nil }
            .underline().font(.subheadline).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity)
            .accessibilityIdentifier("toggle-backup")
    }

    private var verify: some View {
        AccPrimaryButton(title: backup ? "Verify backup code" : "Verify", busy: busy, id: "verify") { submit(code) }.disabled(!ready || busy)
    }

    private var phonePage: some View {
        // The button stays above the keyboard; what is over it scrolls once it does not fit (large text, a small iPhone).
        VStack(spacing: 0) {
            ScrollViewReader { scroll in
                ScrollView {
                    content.padding(.horizontal, 20).padding(.top, Space.sm).padding(.bottom, Space.lg)
                        .frame(maxWidth: .infinity, alignment: .topLeading)
                }
                .scrollBounceBehavior(.basedOnSize)
                // The keyboard is up, or a code failed: bring the boxes or the error into sight, a turn later so the new layout is there.
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { _ in
                    Task { @MainActor in scroll.scrollTo("entry") }
                }
                .onChange(of: errorText) { _, e in
                    guard let e else { return }
                    UIAccessibility.post(notification: .announcement, argument: e)
                    Task { @MainActor in scroll.scrollTo("line") }
                }
            }
            verify
                .padding(.horizontal, 20).padding(.bottom, 12)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(t.bg)
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            if let onBack { AccBack(label: "Sign in", id: "second-factor-back", action: onBack) }
            title
            lead
            VStack(alignment: .leading, spacing: Space.md) {
                entry
                line
            }
            toggle
        }
    }
}
