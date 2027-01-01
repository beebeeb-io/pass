import Foundation

/// The question for a rating in the App Store, as marketing P29 asks it: SwiftUI's `requestReview`, once back in the
/// vault after an import in which nothing was skipped and nothing failed, at most once per version, never in the first
/// three days after Pass was installed, and never when an error stood on the screen. What is remembered is the day Pass
/// was first started and the last version asked, in the app's own `UserDefaults` and nowhere else.
enum RatingAsk {
    static let installedKey = "io.beebeeb.pass.installedAt"
    static let askedKey = "io.beebeeb.pass.ratingAsked"
    static let threeDays: TimeInterval = 3 * 86_400

    /// The rule, pure, for the tests and the screens.
    static func due(now: Date, installed: Date, last: String?, version: String, clean: Bool) -> Bool {
        guard clean, last != version else { return false }
        return now.timeIntervalSince(installed) >= threeDays
    }

    /// The same rule with the date and the version read from the app's own `UserDefaults`.
    static func due(now: Date = Date(), defaults: UserDefaults = .standard, version: String, clean: Bool) -> Bool {
        due(now: now, installed: installedDate(defaults: defaults, now: now),
            last: defaults.string(forKey: askedKey), version: version, clean: clean)
    }

    /// The day Pass was first seen; stored once in `UserDefaults` and kept there.
    static func installedDate(defaults: UserDefaults = .standard, now: Date = Date()) -> Date {
        if let t = defaults.object(forKey: installedKey) as? Double { return Date(timeIntervalSince1970: t) }
        defaults.set(now.timeIntervalSince1970, forKey: installedKey)
        return now
    }

    /// Remembers the version the system was asked for, so it is asked at most once per version.
    static func markAsked(version: String, defaults: UserDefaults = .standard) {
        defaults.set(version, forKey: askedKey)
    }

    /// The app's own version (`CFBundleShortVersionString`).
    static var version: String? { Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String }
}
