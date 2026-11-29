import SwiftUI

/// Emergency access (PI-24, PI-24b). Stub from pass-ios-launch 02; task 04 fills it.
struct EmergencyAccessView: View {
    var body: some View {
        List {
            Text("Coming soon").foregroundStyle(.secondary).accessibilityIdentifier("emergencyAccessView-coming-soon")
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Emergency access").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("emergency-access-screen")
    }
}
