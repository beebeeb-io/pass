import AuthenticationServices
import SwiftUI

/// Whether Beebeeb Pass is the on AutoFill provider (wave 7). App target only.
@MainActor
final class AutoFillStatus: ObservableObject {
    static let shared = AutoFillStatus()
    @Published private(set) var isOn = false
    private var lastTurnOn: Date?

    func refresh() async {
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
        if let t = lastTurnOn, Date().timeIntervalSince(t) < 10 {
            await openSettings()
        } else {
            lastTurnOn = Date()
            _ = await ASSettingsHelper.requestToTurnOnCredentialProviderExtension()
        }
        await refresh()
    }

    func openSettings() async {
        try? await ASSettingsHelper.openCredentialProviderAppSettings()
    }
}
