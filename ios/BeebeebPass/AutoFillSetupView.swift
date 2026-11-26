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
                    step("1", "Open Settings, then Passwords")
                    step("2", "Tap Password Options, then switch on AutoFill Passwords and Passkeys")
                    step("3", "Under Use passwords and passkeys from, tick Beebeeb Pass")
                } footer: {
                    Text("Pass is asked only for the site you are on, and nothing is filled until you pick a login. It never sees other sites.")
                }
                Section {
                    PrimaryButton(title: "Open Settings", id: "autofill-open-settings") {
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

    private func step(_ n: String, _ text: String) -> some View {
        HStack(spacing: 12) {
            Text(n).font(.subheadline.weight(.semibold)).frame(width: badge, height: badge)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            Text(text).font(.body).fixedSize(horizontal: false, vertical: true)
        }
    }
}
