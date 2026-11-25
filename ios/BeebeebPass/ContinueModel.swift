import Foundation

/// "Continue as <email>" card (PI-A02). `faceID` false = the button reads "Continue" and the system shows the passcode sheet.
struct DriveCard: Equatable { let email: String; let initial: String; let faceID: Bool }

enum ContinueState: Equatable { case idle, prompting, working, failed, cancelled, offline, notEnabled }

/// Wave-0 stubs: task 05 fills these. Views (06) call only these names.
extension AppModel {
    func detectDrive() async {}
    func continueAsDrive() async {}
    func cancelContinue() {}
    var isLinked: Bool {
        #if DEBUG
        return debugStageName?.hasPrefix("linked-") ?? false
        #else
        return false
        #endif
    }
    func unlockLinked() async {}
}
