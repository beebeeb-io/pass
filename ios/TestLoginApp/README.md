# Test Login
Tiny SwiftUI app with no associated domains, used to try Pass AutoFill in an app that has none.
Screens: Sign in, Signed in, Change password. Accepts any non-empty pair; nothing is stored.
Build: `cd ios/TestLoginApp && xcodegen && xcodebuild -scheme TestLoginApp -destination 'generic/platform=iOS Simulator' -derivedDataPath build build`
Install: `xcrun simctl install booted build/Build/Products/Debug-iphonesimulator/TestLoginApp.app`
Maestro ids: tl-user, tl-password, tl-signin, tl-change, tl-current, tl-new, tl-save, tl-signout.
