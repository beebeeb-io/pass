import SwiftUI
import UIKit

/// The card on Home that offers to turn on AutoFill once, when it is off and there is a login to fill.
/// Put away on this device for good; Settings keeps its row.
struct AutoFillCard: View {
    @EnvironmentObject private var autofill: AutoFillStatus
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    /// Logins in the vaults Home shows.
    let logins: Int
    /// The plan's line stands above it: that one goes first, never the card beside it.
    let planLine: Bool
    /// Put away on this device, for good (`AppStorage` keeps it across launches).
    @AppStorage("autofill-card-put-away") private var putAway = false
    @State private var showSetup = false

    /// Whether the card stands: AutoFill is off, there is a login to fill, and it was not put away on this device.
    /// The plan's line goes first.
    static func show(isOn: Bool, logins: Int, putAway: Bool, planLine: Bool) -> Bool {
        !planLine && !isOn && logins > 0 && !putAway
    }

    var body: some View {
        Group {
            if autofill.answered && (showSetup || Self.show(isOn: autofill.isOn, logins: logins, putAway: putAway, planLine: planLine)) {
                Section {
                    card
                        .listRowInsets(EdgeInsets(top: 16, leading: 16, bottom: 16, trailing: 16))
                }
            }
        }
        .bbSheet(isPresented: $showSetup, onDismiss: { Task { await autofill.refresh() } }) {
            AutoFillSetupView().environmentObject(autofill).bbList(t)
                .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.fraction(0.62), .large])
                .bbSheet(t).bbSheetSize()
        }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: Space.xs) {
                Text("Let Pass fill your passwords")
                    .font(.headline).foregroundStyle(t.text)
                    .padding(.trailing, 36)   // the cross
                Text("Turn on AutoFill once, and Pass fills your logins in Safari and in apps.")
                    .font(.subheadline).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Button { showSetup = true } label: {
                Text("Turn on AutoFill")
                    .font(.body.weight(.semibold))
                    .foregroundStyle(t.accentTextOn)
                    .frame(maxWidth: .infinity, minHeight: 50)
                    .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.main))
            }
            .buttonStyle(.plain)
            .hoverEffect(.highlight)
            .accessibilityIdentifier("autofill-card-button")
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .topTrailing) {
            Button { putAway = true } label: {
                Image(systemName: "xmark")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(t.textTertiary)
                    .frame(width: 30, height: 30)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .hoverEffect(.highlight)
            .padding(.top, -4).padding(.trailing, -4)
            .accessibilityLabel(Text("Put away"))
            .accessibilityIdentifier("autofill-card-close")
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("autofill-card")
    }
}
