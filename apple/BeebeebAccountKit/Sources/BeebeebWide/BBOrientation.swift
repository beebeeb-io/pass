#if os(iOS)
import UIKit

/// How an app may be turned now: an iPad and a Duo every way, another iPhone only upright.
///
/// The `Info.plist` names all of them; this answers `application(_:supportedInterfaceOrientationsFor:)`.
@MainActor public enum BBOrientation {
    public static func allowed(for window: UIWindow?) -> UIInterfaceOrientationMask {
        if UIDevice.current.userInterfaceIdiom == .pad { return .all }
        return isDuo(window) ? .allButUpsideDown : .portrait
    }

    /// By the shape of the screen, closed and unfolded: a Duo is less than one and a half times as high as wide, any other iPhone more
    /// than one and three quarters.
    private static func isDuo(_ window: UIWindow?) -> Bool {
        let scene = window?.windowScene ?? UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }.first
        guard let screen = scene?.screen.bounds.size, screen.width > 0, screen.height > 0 else { return false }
        return max(screen.width, screen.height) / min(screen.width, screen.height) < 1.6
    }
}
#endif
