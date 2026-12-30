import UIKit

/// Around a job the person waits for on its page: the screen stays on, and iOS gives the app time to finish when it is left half way.
@MainActor enum LongJob {
    private static var running = 0
    static func begin(_ name: String) -> UIBackgroundTaskIdentifier {
        running += 1
        UIApplication.shared.isIdleTimerDisabled = true
        return BackgroundWork.begin(name)
    }
    static func end(_ id: UIBackgroundTaskIdentifier) {
        running = max(0, running - 1)
        if running == 0 { UIApplication.shared.isIdleTimerDisabled = false }
        BackgroundWork.end(id)
    }
}
