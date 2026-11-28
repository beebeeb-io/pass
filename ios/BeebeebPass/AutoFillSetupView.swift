import SwiftUI
import UIKit

/// PI-15c: the AutoFill how-to. iOS does not let an app switch AutoFill on, so this walks the three taps.
struct AutoFillSetupView: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @ScaledMetric(relativeTo: .body) private var badge: CGFloat = 28

    var body: some View {
        NavigationStack {
            List {
                Section {
                    step("1", "Open the iOS Settings app.", sub: "Settings › General › AutoFill & Passwords")
                    step("2", "Turn on AutoFill Passwords and Passkeys.")
                    step("3", "Under AutoFill From, choose Pass.")
                } footer: {
                    Text("Pass is asked for logins only when you tap a login field. It never sees the other apps you use.")
                }
                Section {
                    PrimaryButton(title: "Open iOS Settings", id: "autofill-open-settings") {
                        if let u = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(u) }
                    }
                    .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                }
            }
            .listStyle(.insetGrouped)
            .navigationTitle("Turn on AutoFill")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.accessibilityIdentifier("autofill-done")
                }
            }
        }
    }

    private func step(_ n: String, _ text: String, sub: String? = nil) -> some View {
        HStack(spacing: 12) {
            Text(n).font(.subheadline.weight(.semibold)).frame(width: badge, height: badge)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            VStack(alignment: .leading, spacing: 2) {
                Text(text).font(.body).lineLimit(1)
                if let sub { Text(sub).font(.caption.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1).minimumScaleFactor(0.7) }
            }
        }
    }
}
