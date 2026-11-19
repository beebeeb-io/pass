import SwiftUI
import UIKit

/// PI-15c: the AutoFill how-to. iOS does not let an app switch AutoFill on, so this walks the three taps.
struct AutoFillSetupView: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Turn on AutoFill").font(.system(size: 22, weight: .semibold)).padding(.top, 24)
                .accessibilityIdentifier("autofill-title")
            VStack(alignment: .leading, spacing: 0) {
                step("1", "Open Settings, then Passwords")
                Divider()
                step("2", "Tap Password Options, then switch on AutoFill Passwords and Passkeys")
                Divider()
                step("3", "Under Use passwords and passkeys from, tick Beebeeb Pass")
            }
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            Text("Pass is asked only for the site you are on, and nothing is filled until you pick a login. It never sees other sites.")
                .font(.system(size: 13)).foregroundStyle(t.textSecondary)
            PrimaryButton(title: "Open Settings", id: "autofill-open-settings") {
                if let u = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(u) }
            }
            Button("Done") { dismiss() }.frame(maxWidth: .infinity).padding(.vertical, 8).accessibilityIdentifier("autofill-done")
            Spacer()
        }
        .padding(.horizontal, 20)
        .background(t.surface.ignoresSafeArea())
    }
    private func step(_ n: String, _ text: String) -> some View {
        HStack(spacing: 12) {
            Text(n).font(.system(size: 15, weight: .semibold)).frame(width: 28, height: 28)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            Text(text).font(.system(size: 16)).fixedSize(horizontal: false, vertical: true)
            Spacer()
        }.padding(14)
    }
}
