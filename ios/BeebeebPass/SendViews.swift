import SwiftUI

/// Send links (PI-23..23c). Stub from pass-ios-launch 02; task 03 fills it.
struct SendLinksView: View {
    var body: some View {
        List {
            Text("Coming soon").foregroundStyle(.secondary).accessibilityIdentifier("sendLinksView-coming-soon")
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Send links").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("send-links-screen")
    }
}
