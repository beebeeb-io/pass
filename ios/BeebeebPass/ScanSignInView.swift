import BeebeebWide
import SwiftUI

/// "Sign in a new device": the entry at the top of Settings and in Devices and sessions. It opens the approve flow
/// (PI-A12..A17, `ApproveFlowView`): camera scan of the QR the other device shows, or its short code typed; who is
/// asking (name, country the server measured); Face ID (the account password when Face ID is unavailable) to approve.
/// The key hand-over is core's device_link approve (`linkApproveTyped`, POST /api/v1/device-link/{id}/approve); no crypto here.
struct SignInNewDeviceButton: View {
    @Environment(\.theme) private var t
    @State private var open = false

    var body: some View {
        Button { open = true } label: {
            HStack(spacing: 12) {
                Image(systemName: "qrcode.viewfinder").frame(width: 22).foregroundStyle(t.text).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Sign in a new device", comment: "Settings and Devices: opens the camera to approve another device's sign-in").foregroundStyle(t.text)
                    Text("Scan the QR code it shows", comment: "Sub line of the Sign in a new device button").font(.footnote).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
            }.frame(minHeight: 48).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("signin-new-device")
        .sheet(isPresented: $open) { ScanSignInView().bbSheetSize() }
        #if DEBUG
        // Drivable without a tap: launch with -bb-open-scan-signin YES (and -bb-scan-signin-code XXXXX-XXXXX to look it up).
        .task { if UserDefaults.standard.bool(forKey: "bb-open-scan-signin") { open = true } }
        #endif
    }
}

/// The sheet: the approve flow in its own navigation stack, with a Close button on the first step.
struct ScanSignInView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t

    var body: some View {
        NavigationStack {
            ApproveFlowView(app: app)
                .toolbar { ToolbarItem(placement: .topBarTrailing) {
                    Button("Close") { dismiss() }.foregroundStyle(t.text).accessibilityIdentifier("signin-new-device-close")
                } }
        }
    }
}
