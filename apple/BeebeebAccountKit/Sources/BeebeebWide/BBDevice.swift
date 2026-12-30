import Foundation

/// The device the app runs on, as a sentence names it: "Encrypted on this \(BBDevice.word)".
public enum BBDevice {
    /// "iPad", "Mac" or "iPhone". Also for an app of the iPhone or iPad that runs on a Mac.
    #if os(macOS)
    public static let word = "Mac"
    #else
    public static let word = ProcessInfo.processInfo.isiOSAppOnMac ? "Mac" : model.hasPrefix("iPad") ? "iPad" : "iPhone"

    /// "iPad16,3". By this name, because `UIDevice` may only be asked on the main actor and these words are made anywhere.
    private static let model: String = {
        if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] { return simulated }
        var system = utsname()
        uname(&system)
        return withUnsafeBytes(of: system.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
    }()
    #endif
}
