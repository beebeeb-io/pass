import SwiftUI
import UIKit

/// PI-S03 / PI-S03b: the AutoFill how-to. Off: the three taps and "Open AutoFill settings"; on: a green "AutoFill is on" card, no button.
/// Re-reads the state when it appears; the app-level refresh covers the return from iOS Settings.
struct AutoFillSetupView: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @EnvironmentObject private var autofill: AutoFillStatus
    @ScaledMetric(relativeTo: .body) private var badge: CGFloat = 28

    var body: some View {
        NavigationStack {
            List {
                if autofill.isOn {
                    Section {
                        HStack(alignment: .firstTextBaseline, spacing: 12) {
                            Image(systemName: "checkmark").foregroundStyle(t.green).accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 3) {
                                Text("AutoFill is on").font(.subheadline.weight(.semibold))
                                Text("Pass is chosen under AutoFill From. Nothing else to do.").font(.subheadline)
                                    .foregroundStyle(t.textSecondary)
                            }
                        }.padding(.vertical, 2).listRowBackground(t.green.opacity(0.15))
                            .accessibilityElement(children: .combine).accessibilityIdentifier("autofill-on-card")
                    }
                }
                Section {
                    step(1, "Open the iOS Settings app.", sub: "Settings › General › AutoFill & Passwords")
                    step(2, "Turn on AutoFill Passwords and Passkeys.")
                    step(3, "Under AutoFill From, choose Pass.")
                } footer: {
                    Text("Pass is asked for logins only when you tap a login field. It never sees the other apps you use.").sectionText()
                }
                if !autofill.isOn {
                    Section {
                        PrimaryButton(title: String(localized: "Open AutoFill settings"), id: "autofill-open-settings") {
                            Task { await autofill.openSettings() }
                        }
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                    }
                }
            }
            .listStyle(.insetGrouped)
            .task { await autofill.refresh() }
            .navigationTitle("Turn on AutoFill")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.accessibilityIdentifier("autofill-done")
                }
            }
        }
    }

    private func step(_ n: Int, _ text: LocalizedStringKey, sub: LocalizedStringKey? = nil) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(n, format: .number).font(.subheadline.weight(.semibold))
                .frame(minWidth: badge, minHeight: badge)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(text).font(.body).frame(maxWidth: .infinity, alignment: .leading)
                if let sub {
                    // The path wraps rather than shrinking or clipping, at any size.
                    Text(sub).font(.caption.monospaced()).foregroundStyle(t.textSecondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }.fixedSize(horizontal: false, vertical: true).accessibilityElement(children: .combine)
        }.padding(.vertical, 4)
    }
}
