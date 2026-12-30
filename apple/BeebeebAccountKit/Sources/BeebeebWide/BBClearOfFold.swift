import SwiftUI

public extension View {
    /// Moves a button or field that does not scroll off the fold, to the nearest side where it fits. Something wider than half the
    /// window needs `bbColumn`. Without a fold: untouched.
    func bbClearOfFold() -> some View {
        #if os(iOS)
        modifier(ClearOfFold())
        #else
        self
        #endif
    }
}

#if os(iOS)
private struct ClearOfFold: ViewModifier {
    @Environment(\.bbWindow) private var window
    @State private var frame = CGRect.zero

    func body(content: Content) -> some View {
        // Measured outside the offset: there the frame stays where the layout put it, so a move never leads to the next one.
        content
            .offset(move)
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
    }

    private var move: CGSize {
        guard let fold = window.fold, frame.intersects(fold) else { return .zero }
        if fold.height > fold.width {
            return CGSize(width: Self.shift(frame.minX, frame.maxX, off: fold.minX, fold.maxX, within: window.size.width), height: 0)
        }
        return CGSize(width: 0, height: Self.shift(frame.minY, frame.maxY, off: fold.minY, fold.maxY, within: window.size.height))
    }

    /// The smallest move along one axis that stays in the window; 0 when it fits at neither side.
    private static func shift(_ start: CGFloat, _ end: CGFloat, off foldStart: CGFloat, _ foldEnd: CGFloat, within length: CGFloat) -> CGFloat {
        let back = foldStart - end, on = foldEnd - start
        return [back, on]
            .filter { start + $0 >= 0 && end + $0 <= length }
            .min { abs($0) < abs($1) } ?? 0
    }
}
#endif
