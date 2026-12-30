#if os(iOS)
import SwiftUI
import UIKit

/// The list over the page, from the left; upright only. A tap beside it and Escape close it, `BBListDetail` closes it when a row is chosen.
struct BBListDrawer<Content: View>: View {
    let isShown: Bool
    let close: () -> Void
    @ViewBuilder let content: () -> Content

    var body: some View {
        ZStack(alignment: .topLeading) {
            if isShown {
                Button(action: close) { Color.black.opacity(0.35).contentShape(Rectangle()) }
                    .buttonStyle(.plain)
                    .keyboardShortcut(.escape, modifiers: [])
                    .ignoresSafeArea()
                    .accessibilityHidden(true)   // VoiceOver closes with its own gesture, below
                    .transition(.opacity)
                panel.transition(.move(edge: .leading))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private var panel: some View {
        NavigationStack { content() }
            .frame(width: 360)
            .background(Color(.systemBackground))
            .clipShape(RoundedRectangle(cornerRadius: 30, style: .continuous))
            .shadow(color: .black.opacity(0.28), radius: 25, y: 12)
            .padding(10)
            .ignoresSafeArea(.container, edges: .bottom)
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
            .accessibilityAction(.escape, close)
            .onAppear { UIAccessibility.post(notification: .screenChanged, argument: nil) }
    }
}
#endif
