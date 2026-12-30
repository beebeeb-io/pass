import SwiftUI

public extension View {
    /// A page with one job, or rows of settings: in the middle and at most this wide. Its ground and its scrolling keep the full width.
    /// A page that would lie across a fold gets the half at the right of it, unless that half is too small, as in a sheet. Narrow: untouched.
    func bbColumn(_ max: CGFloat = 560) -> some View {
        #if os(iOS)
        modifier(Column(max: max))
        #else
        self
        #endif
    }

    /// A page of text to read: `bbColumn(680)`.
    func bbReading() -> some View { bbColumn(680) }
}

#if os(iOS)
private struct Column: ViewModifier {
    let max: CGFloat
    @Environment(\.bbWidth) private var width
    @Environment(\.bbWindow) private var window
    @State private var span = Span()

    func body(content: Content) -> some View {
        // Room at the sides as a safe area: a list or scroll view then runs on under it, and a page without scrolling gets narrower.
        content
            .safeAreaPadding(sides)
            .frame(maxWidth: width == .narrow ? nil : .infinity)
            .onGeometryChange(for: Span.self) { Span($0.frame(in: .global)) } action: { span = $0 }
    }

    private var sides: EdgeInsets {
        guard width != .narrow else { return EdgeInsets() }
        let half = span.crossed(by: window.fold).map { $0.maxX - span.minX } ?? 0
        let start = span.width - half >= 340 ? half : 0
        let side = Swift.max(0, (span.width - start - max) / 2)
        return EdgeInsets(top: 0, leading: start + side, bottom: 0, trailing: side)
    }
}
#endif
