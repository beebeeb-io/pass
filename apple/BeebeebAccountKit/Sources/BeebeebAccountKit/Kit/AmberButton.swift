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
            .foregroundStyle(t.accentTextOn)
            .frame(maxWidth: .infinity, minHeight: 54)
            .padding(.horizontal, Space.lg)
            .background(fill, in: shapeValue)
            .contentShape(shapeValue)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text([title, sub].compactMap { $0 }.joined(separator: ", ")))
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(id)
    }

    private var shapeValue: AnyShape {
        shape == .capsule ? AnyShape(Capsule()) : AnyShape(RoundedRectangle(cornerRadius: Radius.xl))
    }
}
