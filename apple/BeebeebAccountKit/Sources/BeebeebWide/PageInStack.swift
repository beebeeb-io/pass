#if os(iOS)
import SwiftUI
import UIKit

/// Knows whether the page it lies behind is still in the stack. Back from a page pushed with `navigationDestination(item:)` looks to the split
/// view just like Back to the list, and no path knows of that page; the stack of UIKit does (iOS 27.3).
struct PageInStack: UIViewControllerRepresentable {
    @MainActor final class Probe {
        fileprivate weak var controller: UIViewController?

        var isInStack: Bool {
            var page = controller
            while let here = page, let parent = here.parent {
                if let stack = parent as? UINavigationController, !stack.viewControllers.contains(here) { return false }
                page = parent
            }
            // Outside every stack there is nothing left to go back from.
            return controller?.navigationController != nil
        }
    }

    let probe: Probe

    func makeUIViewController(context: Context) -> UIViewController {
        let controller = UIViewController()
        controller.view.isUserInteractionEnabled = false
        controller.view.backgroundColor = .clear
        probe.controller = controller
        return controller
    }

    // Not here: another page that opens updates the one that goes away once more.
    func updateUIViewController(_ controller: UIViewController, context: Context) {}
}
#endif
