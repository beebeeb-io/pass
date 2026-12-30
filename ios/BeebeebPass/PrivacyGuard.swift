import BeebeebWide
import LocalAuthentication
import SwiftUI
import UIKit

// MARK: privacy cover (security sweep F1)

/// An opaque brand screen in its own window above every other one (sheets and full-screen covers included), shown as
/// soon as the scene leaves `.active` so the app-switcher snapshot never holds a revealed secret.
@MainActor
enum PrivacyCover {
    private static var windows: [UIWindow] = []
    /// A lock on return is being waited for: becoming active (also after the Face ID prompt) does not lift the cover meanwhile.
    private static var holding = false

    static func set(_ on: Bool) {
        guard on || !holding else { return }
        guard on else { windows.forEach { $0.isHidden = true }; windows.removeAll(); return }
        guard windows.isEmpty else { return }
        for scene in UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }) {
            let w = UIWindow(windowScene: scene)
            w.windowLevel = .alert + 1
            w.rootViewController = UIHostingController(rootView: Themed { PrivacyCoverView() })
            w.isHidden = false   // visible without becoming key: the keyboard and first responder stay where they are
            windows.append(w)
        }
    }

    /// Keeps the cover until the auto-lock screen stands (at most 2 s) and the sheets and full-screen pages that were open before the
    /// lock are gone from the screen: they slide away some time after it (at most 3 s). Lifts only while the app is active;
    /// otherwise the next time it becomes active does.
    static func releaseAfterLock(_ app: AppModel) {
        app.clearLockOnReturn()   // once: a Face ID prompt right after the lock makes the app active again
        guard !holding else { return }
        holding = true
        let open = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
            .filter { w in !windows.contains { $0 === w } }.compactMap { $0.rootViewController?.presentedViewController }
        // Their keyboard would stay under the cover for some seconds. Only these pages: the lock screen may have its own cursor.
        for top in open {
            var c: UIViewController? = top
            while let v = c { v.view.endEditing(true); c = v.presentedViewController }
        }
        Task { @MainActor in
            for _ in 0..<40 where app.stage == .unlocked { try? await Task.sleep(nanoseconds: 50_000_000) }
            if app.stage != .unlocked {
                try? await Task.sleep(nanoseconds: 300_000_000)
                for _ in 0..<60 where open.contains(where: { $0.presentingViewController != nil }) { try? await Task.sleep(nanoseconds: 50_000_000) }
                try? await Task.sleep(nanoseconds: 200_000_000)   // the lock screen is drawn
            }
            holding = false
            if UIApplication.shared.applicationState == .active { set(false) }
        }
    }
}

private struct PrivacyCoverView: View {
    @Environment(\.theme) private var t
    var body: some View {
        ZStack {
            t.bg.ignoresSafeArea()
            Wordmark(size: 52)
        }
        .accessibilityElement(children: .ignore).accessibilityIdentifier("privacy-cover")
    }
}

extension View {
    /// Masks a revealed secret again when the app goes to the background.
    func remaskOnBackground(_ hide: @escaping () -> Void) -> some View {
        onReceive(NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)) { _ in hide() }
    }
}

// MARK: password and biometric re-authentication (F3, F5, F6, F7)

/// Proves the person holding the phone knows the password: the account password through core `stepUp` (returns its
/// confirm token), or for the offline vault its own password, which must open the local store ("offline" token).
enum PasswordCheck {
    struct Wrong: Error {}

    /// `here`: only for what is on this iPhone already. When the server gives no answer, the password has to open the key kept here.
    nonisolated static func token(session: PassSession, local: Bool, password: String, here: Bool = false) throws -> String {
        guard !local else {
            let f = URLSessionFetch(base: "http://localhost:0")
            guard (try? PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: password)) != nil else { throw Wrong() }
            return "offline"
        }
        do { return try session.stepUp(password: password) } catch let unanswered {
            let st = KeyStore()
            guard here, ItemCache.isOffline(unanswered) || "\(unanswered)".contains("auth: server"),
                  let sealed = st.sealed, let sealedSession = st.sealedSession else { throw unanswered }
            do { try PassSession.signedOut(fetch: EndedSessionFetch()).unlockPassword(sealed: sealed, password: password, sealedSession: sealedSession, deviceId: st.deviceId) }
            catch PassFfiError.Failed(let m) where m == "local_check_off" { throw unanswered }
            return "offline"
        }
    }

    static func isWrongPassword(_ error: Error) -> Bool {
        let raw = AppModel.message(error)
        return error is Wrong || raw.contains("password") || raw.contains("credential")
    }
}

/// One re-authentication: the password sheet, optionally preceded by biometrics with no passcode fallback.
struct IdentityRequest: Identifiable {
    let id = UUID()
    /// Accessibility identifier of the password sheet, e.g. "reauth-cxf".
    var sheetId: String
    var title: String
    var message: String
    var button: String
    /// Try Face ID / Touch ID first (biometrics only, never the device passcode); the password when it is unavailable or fails.
    var biometryFirst = false
    var reason = ""
    /// It only shows what is on this iPhone already, so it works without a network too (`PasswordCheck.token`).
    var here = false
    /// Runs once the person is confirmed, after the sheet has fully closed. The token is set when a password was checked.
    var action: @MainActor (_ token: String?) async -> Void
}

extension IdentityRequest {
    /// A destructive or vault-releasing action (erase, vault delete, emergency approve): Face ID / Touch ID without
    /// the passcode fallback, else the account (or vault) password.
    static func destructive(_ sheetId: String, title: String, reason: String, here: Bool = false, action: @escaping @MainActor (_ token: String?) async -> Void) -> IdentityRequest {
        IdentityRequest(sheetId: sheetId, title: title,
                        message: String(localized: "Confirm it's you with your password."),
                        button: String(localized: "Confirm"), biometryFirst: true, reason: reason, here: here, action: action)
    }
}

struct IdentityGate: ViewModifier {
    @Binding var request: IdentityRequest?
    @State private var asking: IdentityRequest?
    @State private var confirmed: (IdentityRequest, String)?

    func body(content: Content) -> some View {
        content
            .onChange(of: request?.id) { _, id in
                guard id != nil, let r = request else { return }
                request = nil
                Task { await start(r) }
            }
            .bbSheet(item: $asking, onDismiss: {
                guard let c = confirmed else { return }
                confirmed = nil
                Task { await c.0.action(c.1) }
            }) { r in PasswordConfirmSheet(request: r) { token in confirmed = (r, token) }.bbSheetSize() }
    }

    @MainActor private func start(_ r: IdentityRequest) async {
        if r.biometryFirst, await Self.biometrics(reason: r.reason) { await r.action(nil); return }
        asking = r
    }

    /// Biometrics only: `.deviceOwnerAuthenticationWithBiometrics`, so the iPhone passcode is never accepted here.
    static func biometrics(reason: String) async -> Bool {
        let c = LAContext()
        c.localizedFallbackTitle = String(localized: "Use Password")
        var e: NSError?
        guard c.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &e) else { return false }
        return (try? await c.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)) ?? false
    }
}

extension View {
    /// Presents the re-authentication put in `request` and runs its action once it passes.
    func identityGate(_ request: Binding<IdentityRequest?>) -> some View { modifier(IdentityGate(request: request)) }
}

private struct PasswordConfirmSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let request: IdentityRequest
    let onConfirmed: (String) -> Void
    @State private var password = ""
    @State private var err: String?
    @State private var working = false

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 14) {
                Text(request.message).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                SecureField(app.localUnlocked ? String(localized: "Your vault password") : String(localized: "Your account password"), text: $password)
                    .textContentType(.password).padding(.horizontal, 12).padding(.vertical, 12)
                    .background(t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .onSubmit { Task { await go() } }
                    .accessibilityIdentifier("reauth-password")
                ErrorLine(text: err)
                PrimaryButton(title: request.button, busy: working, id: "reauth-confirm") { Task { await go() } }
                    .disabled(working).padding(.top, 8)
                Spacer(minLength: 0)
            }.padding(24)
            .accessibilityElement(children: .contain).accessibilityIdentifier(request.sheetId)
            .navigationTitle(request.title).navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { password = ""; dismiss() }.disabled(working).accessibilityIdentifier("reauth-cancel") } }
        }
        .presentationDetents([.medium, .large]).bbSheet(t)
        .interactiveDismissDisabled(working)
    }

    private func go() async {
        let pw = password
        guard !pw.isEmpty else { err = String(localized: "Enter your password."); return }
        guard !working else { return }
        working = true
        let s = app.session, local = app.localUnlocked, here = request.here
        do {
            let token = try await Task.detached(priority: .userInitiated) { try PasswordCheck.token(session: s, local: local, password: pw, here: here) }.value
            password = ""; working = false
            onConfirmed(token)
            dismiss()
        } catch {
            password = ""; working = false
            err = PasswordCheck.isWrongPassword(error) ? String(localized: "Incorrect password.") : AppModel.message(error)
        }
    }
}
