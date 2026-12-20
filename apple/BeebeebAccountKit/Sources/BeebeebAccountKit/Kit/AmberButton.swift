import SwiftUI

/// The sheet's buy button: amber capsule, 54 pt, a second line under the title (the trial's price). PrimaryButton
/// carries one line only.
struct AmberButton: View {
    @Environment(\.theme) private var t
    @Environment(\.isEnabled) private var isEnabled
    @ScaledMetric(relativeTo: .headline) private var size: CGFloat = 17
    @ScaledMetric(relativeTo: .caption) private var subSize: CGFloat = 12
    let title: String
    let sub: String?
    var busy = false
    let id: String
    let action: () -> Void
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
            .background(t.accent.opacity(isEnabled || busy ? 1 : 0.5), in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text([title, sub].compactMap { $0 }.joined(separator: ", ")))
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(id)
    }
}
