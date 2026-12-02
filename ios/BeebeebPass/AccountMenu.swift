import SwiftUI

/// The avatar that opens the account and vault switcher menu (03). A stub until its task fills it.
struct AccountMenuButton: View {
    @Environment(\.theme) private var t
    var body: some View {
        Image(systemName: "person.crop.circle").font(.title2).foregroundStyle(t.accent)
            .accessibilityLabel(Text("Account"))
    }
}
