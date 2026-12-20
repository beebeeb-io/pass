import SwiftUI

/// The frames' main button: amber, 50 pt; the frames' dimmed amber with a dark label when disabled (PI-K50); a spinner
/// next to the title while `busy`.
struct AccPrimaryButton: View {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    let title: LocalizedStringKey
    var systemImage: String?
    var busy = false
    /// White, outlined: the secondary look PI-A02 gives "Sign in" while the Face ID card is the main action.
    var outlined = false
    var id: String
    let action: () -> Void
    private var live: Bool { enabled || busy }
    var body: some View {
        Button(action: action) {
            Group {
                if busy {
                    HStack(spacing: Space.sm) {
                        ProgressView().tint(outlined ? t.text : t.accentTextOn)
                        Text(title)
                    }
                } else if let systemImage { Label(title, systemImage: systemImage) } else { Text(title) }
            }
            .font(.headline)
            .foregroundStyle(outlined ? t.text.opacity(live ? 1 : 0.55) : t.accentTextOn)
            .frame(maxWidth: .infinity, minHeight: outlined ? 44 : 50)
            .background(outlined ? t.card : (live ? t.accent : t.accentDim), in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay { if outlined { RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5) } }
            .contentShape(RoundedRectangle(cornerRadius: Radius.xl))
        }
        .buttonStyle(.plain).accessibilityIdentifier(id)
    }
}
