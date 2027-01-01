import AuthenticationServices
import SwiftUI

/// Whether Beebeeb Pass is the on AutoFill provider (wave 7). App target only.
@MainActor
final class AutoFillStatus: ObservableObject {
    static let shared = AutoFillStatus()
    @Published private(set) var isOn = false
    /// The system answered at least once since the app started.
    @Published private(set) var answered = false
    private var lastTurnOn: Date?
    /// Set by AppModel: runs when `turnOn()` found AutoFill off before and on after, so the identities are written now,
    /// not only at the next return to the foreground (the system prompt does not always change the scene phase).
    var onTurnedOn: (() async -> Void)?

    func refresh() async {
        defer { if !answered { answered = true } }
        #if DEBUG
        if let v = ProcessInfo.processInfo.environment["BB_AUTOFILL_STATE"] {
            if v == "on" { isOn = true; return }
            if v == "off" { isOn = false; return }
        }
        #endif
        let was = isOn
        isOn = await ASCredentialIdentityStore.shared.state().isEnabled
        // Switched off in Settings: iOS drops the store's identities itself; void any write still in flight so none
        // (password, one-time code or passkey) is put back. Switched on again: App.swift writes them on this foreground.
        if was && !isOn { PasskeyIdentities.startClear() }
    }

    /// At most one system prompt per 10 s; inside that window it opens Settings instead.
    func turnOn() async {
        let wasOn = isOn
        if let t = lastTurnOn, Date().timeIntervalSince(t) < 10 {
            await openSettings()
        } else {
            lastTurnOn = Date()
            _ = await ASSettingsHelper.requestToTurnOnCredentialProviderExtension()
        }
        await refresh()
        if !wasOn && isOn { await onTurnedOn?() }
    }

    func openSettings() async {
        try? await ASSettingsHelper.openCredentialProviderAppSettings()
    }
}
