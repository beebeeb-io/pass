import SwiftUI

/// Export from Settings. Stub from pass-ios-launch 02; its task fills it.
struct ExportView: View {
    var body: some View {
        List {
            Text("Coming soon").foregroundStyle(.secondary).accessibilityIdentifier("exportView-coming-soon")
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Export").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("export-screen")
    }
}
