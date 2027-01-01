import Foundation
import LocalAuthentication

/// How this device recognises a person, as a sentence names it. An iPad with the sensor in its top button has Touch ID.
/// Only in Pass: the shared package has this in its lock.
public enum Biometry {
    private static let isTouch: Bool = {
        let context = LAContext()
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)   // the type is only known after this
        if context.biometryType == .touchID { return true }
        if context.biometryType == .faceID { return false }
        #if os(macOS)
        return false
        #else
        // No finger enrolled (or the simulator): LocalAuthentication says only `.none`. An iPhone with a Home button has Touch ID.
        return touchModels.contains(model)
        #endif
    }()

    #if !os(macOS)
    private static let model: String = {
        if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] { return simulated }
        var system = utsname()
        uname(&system)
        return withUnsafeBytes(of: system.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
    }()

    /// iPhones with a Home button: iPhone 6s, SE (1st), 7, 8, SE (2nd), SE (3rd).
    private static let touchModels: Set<String> = [
        "iPhone8,1", "iPhone8,2", "iPhone8,4",
        "iPhone9,1", "iPhone9,3",
        "iPhone10,1", "iPhone10,4",
        "iPhone12,8", "iPhone14,6",
    ]
    #endif

    public static let word = isTouch ? "Touch ID" : "Face ID"
    public static let symbol = isTouch ? "touchid" : "faceid"
    /// "Unlock Pass with a glance".
    public static let move = isTouch ? "a touch" : "a glance"
    /// "Your face data stays with iOS".
    public static let data = isTouch ? "fingerprint" : "face data"
}
