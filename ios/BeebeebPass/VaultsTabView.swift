import SwiftUI

/// Vaults (pass-ios-design-1pw). Vaults tab (05). A stub until its task fills it.
struct VaultsTabView: View {
    @Environment(\.theme) private var t
    var body: some View {
        Text("Vaults").font(.largeTitle.bold()).foregroundStyle(t.text)
            .frame(maxWidth: .infinity, maxHeight: .infinity).background(t.bg)
            .navigationTitle("Vaults")
    }
}
