import LocalAuthentication

/// How this device recognises a person, as a sentence names it. An iPad with the sensor in its top button has Touch ID.
/// Only in Pass: the shared package has this in its lock.
public enum Biometry {
    private static let isTouch: Bool = {
        let context = LAContext()
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)   // the type is only known after this
        return context.biometryType == .touchID
    }()

    public static let word = isTouch ? "Touch ID" : "Face ID"
    public static let symbol = isTouch ? "touchid" : "faceid"
    /// "Unlock Pass with a glance".
    public static let move = isTouch ? "a touch" : "a glance"
    /// "Your face data stays with iOS".
    public static let data = isTouch ? "fingerprint" : "face data"
}
