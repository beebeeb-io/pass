import SwiftUI

/// The Beebeeb account entry in the vault (item type "account"). Stub from pass-ios-launch 02; task 16 fills it.
struct AccountEntryView: View {
    let itemId: String
    var body: some View {
        List {
            Text("Coming soon").foregroundStyle(.secondary).accessibilityIdentifier("accountEntryView-coming-soon")
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Beebeeb account").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("beebeeb-account-screen")
    }
}
