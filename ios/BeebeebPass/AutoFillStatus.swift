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
        isOn = await ASCredentialIdentityStore.shared.state().isEnabled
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
