import SwiftUI

/// The sheet's buy button: amber capsule (or rounded rectangle, `shape`), 54 pt, a second line under the title (the trial's price). PrimaryButton
/// carries one line only.
struct AmberButton: View {
    enum Shape { case capsule, rounded }
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var isEnabled
    @ScaledMetric(relativeTo: .headline) private var size: CGFloat = 17
    @ScaledMetric(relativeTo: .caption) private var subSize: CGFloat = 12
    let title: String
    let sub: String?
    var busy = false
    var shape: Shape = .capsule
    let id: String
    let action: () -> Void
    private var live: Bool { isEnabled || busy }
    private var fill: Color { live ? t.accent : t.accentDim }
    /// Dark disabled: label #141100 on the #7c5b00 fill (frame-paywall-failed-dark); light keeps the ink and the system dim.
    private var label: Color { t.dark && !live ? Color(hex: 0x141100) : t.accentTextOn }
    var body: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    ProgressView().tint(t.accentTextOn)
                } else {
                    VStack(spacing: 1) {
                        Text(title).font(.system(size: size, weight: .bold))
                        if let sub { Text(sub).font(.system(size: subSize, weight: .semibold)).opacity(0.7) }
                    }
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                }
            }
            .foregroundStyle(label)
            .frame(maxWidth: .infinity, minHeight: 54)
            .padding(.horizontal, Space.lg)
            .background(fill, in: shapeValue)
            .contentShape(shapeValue)
        }
        .modifier(ButtonLook(dark: t.dark))
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text([title, sub].compactMap { $0 }.joined(separator: ", ")))
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(id)
    }

    /// The plain style dims a disabled label to ~0.3, which turned the dark disabled fill into #3e2e00 and its label into #2e240b.
    /// Dark draws the disabled colours itself, so it takes a style that does not dim; light keeps the plain style.
    private struct ButtonLook: ViewModifier {
        let dark: Bool
        func body(content: Content) -> some View {
            if dark { content.buttonStyle(NoDim()) } else { content.buttonStyle(.plain) }
        }
    }
    private struct NoDim: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View { configuration.label.opacity(configuration.isPressed ? 0.8 : 1) }
    }

    private var shapeValue: AnyShape {
        shape == .capsule ? AnyShape(Capsule()) : AnyShape(RoundedRectangle(cornerRadius: Radius.xl))
    }
}
