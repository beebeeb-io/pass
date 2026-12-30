import SwiftUI

/// How much room the window has. The window decides, never the name of the device.
public enum BBWidth: Sendable {
    /// The iPhone app as it is; also a closed Duo on its side and half an iPad.
    case narrow
    /// 640 or wider and higher than wide: one thing over the full width.
    case upright
    /// 900 or wider and not higher than wide: the list at the left, what is open at the right.
    case side

    init(window: CGSize) {
        if window.width < 640 { self = .narrow }
        else if window.height > window.width { self = .upright }
        else { self = window.width >= 900 ? .side : .narrow }
    }
}

/// The window as the parts of this folder need it: its size, and the strip of the fold in it.
public struct WideWindow: Equatable {
    public var size = CGSize.zero
    public var fold: CGRect?
}

private struct WidthKey: EnvironmentKey { static let defaultValue = BBWidth.narrow }
private struct WindowKey: EnvironmentKey { static let defaultValue = WideWindow() }

public extension EnvironmentValues {
    /// The room of the window, set by `bbWideRoot()`; without that, and on the Mac, always `.narrow`.
    var bbWidth: BBWidth { get { self[WidthKey.self] } set { self[WidthKey.self] = newValue } }
}

public extension EnvironmentValues {
    /// Also for the account pages, which lie in two halves over a fold, and for an app that keeps its own copy of them.
    var bbWindow: WideWindow { get { self[WindowKey.self] } set { self[WindowKey.self] = newValue } }
}

public extension View {
    /// Once around the root of the app: measures the window and sets `bbWidth` for everything in it, sheets too.
    /// The views in it stay the same ones when the width changes. On the Mac it does nothing.
    func bbWideRoot() -> some View {
        #if os(iOS)
        modifier(WideRoot())
        #else
        self
        #endif
    }
}

#if os(iOS)
private struct WideRoot: ViewModifier {
    @State private var size = CGSize.zero
    @State private var reading: FoldReading?

    func body(content: Content) -> some View {
        content
            .environment(\.bbWidth, BBWidth(window: size))
            .environment(\.bbWindow, WideWindow(size: size, fold: fold))
            .background {
                // Behind everything and under every bar and the keyboard: this one is as large as the window.
                FoldProbe { reading = $0 }
                    // In whole points: SwiftUI gives 951 and 951.08 by turns, and a page that follows the fold would never come to rest.
                    .onGeometryChange(for: CGSize.self) { $0.size.whole } action: { size = $0 }
                    .ignoresSafeArea()
                    .accessibilityHidden(true)
            }
    }

    /// A strip that was read in the pose before this one does not count.
    private var fold: CGRect? {
        if let reading, reading.size == size { return reading.strip }
        return Fold.measured(in: size)
    }
}
#endif
