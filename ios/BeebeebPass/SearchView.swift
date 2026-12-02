import SwiftUI

/// Search (pass-ios-design-1pw). Search over every vault (07). A stub until its task fills it.
struct SearchView: View {
    @Environment(\.theme) private var t
    var body: some View {
        Text("Search").font(.largeTitle.bold()).foregroundStyle(t.text)
            .frame(maxWidth: .infinity, maxHeight: .infinity).background(t.bg)
            .navigationTitle("Search")
    }
}
