import SwiftUI

/// The frames' main button: flat amber, corners of 10, 50 pt; the frames' dimmed amber with a dark label when disabled (PI-K50); a spinner
/// next to the title while `busy`.
struct AccPrimaryButton: View {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var enabled
    let title: LocalizedStringKey
    var systemImage: String?
    var busy = false
    /// White, outlined: the secondary look PI-A02 gives "Sign in" while the Face ID card is the main action.
    var outlined = false
    /// Its lowest height when that is not the usual one: 44 pt outlined, 50 pt filled.
    var minHeight: CGFloat?
    var id: String
    let action: () -> Void
    private var live: Bool { enabled || busy }
    /// Dark disabled: white on #7c5b00, drawn here because the plain style dims the whole label (fill included) to ~0.3.
    private var label: Color { t.dark && !live && !outlined ? .white : t.accentTextOn }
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
            .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(outlined ? t.text.opacity(live ? 1 : 0.55) : label)
            .frame(maxWidth: .infinity, minHeight: minHeight ?? (outlined ? 44 : 50))
            .background(outlined ? t.card : (live ? t.accent : (t.dark ? Color(hex: 0x7c5b00) : t.accentDim)), in: RoundedRectangle(cornerRadius: Radius.main))
            .overlay { if outlined { RoundedRectangle(cornerRadius: Radius.main).stroke(t.cardBorder, lineWidth: 0.5) } }
            .contentShape(RoundedRectangle(cornerRadius: Radius.main))
        }
        .modifier(AmberButton.ButtonLook(dark: t.dark)).accessibilityIdentifier(id)
    }
}
