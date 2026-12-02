import SwiftUI

/// Home (pass-ios-design-1pw). Home tab (04). A stub until its task fills it.
struct HomeView: View {
    @Environment(\.theme) private var t
    var body: some View {
        Text("Home").font(.largeTitle.bold()).foregroundStyle(t.text)
            .frame(maxWidth: .infinity, maxHeight: .infinity).background(t.bg)
            .navigationTitle("Home")
    }
}
