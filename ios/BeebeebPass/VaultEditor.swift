import SwiftUI

/// New vault (`vault` nil) or edit vault: name, icon and colour (06). A stub until its task fills it.
struct VaultEditor: View {
    @Environment(\.theme) private var t
    let vault: VaultInfo?
    init(vault: VaultInfo?) { self.vault = vault }
    var body: some View {
        Group { if vault == nil { Text("New vault") } else { Text("Edit vault") } }
            .font(.largeTitle.bold()).foregroundStyle(t.text)
            .frame(maxWidth: .infinity, maxHeight: .infinity).background(t.bg)
    }
}
