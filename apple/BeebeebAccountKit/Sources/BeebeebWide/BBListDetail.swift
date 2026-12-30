import SwiftUI
#if os(iOS)
import UIKit
#endif

/// A list and what is open from it. Narrow: the list, with the page pushed on it. Upright: one of the two over the full width, and a button
/// beside Back that slides the list over the page. On its side: both, with the border on the fold when there is one.
///
/// - `open` lives in the router or model of the app; nil is the list. Choosing a row sets it, Back clears it.
/// - Both columns have a `NavigationStack` here already: `list` and `detail` bring none. The list pushes with `navigationDestination`, a page
///   with `BBLink` and `bbDestination`. Both open their sheets with `bbSheet`.
/// - A row for what is open already changes nothing in `open`: it calls `bbCloseList` from the environment, so that the list over the page goes.
/// - The ground of the pages goes behind this view too, `.background(ground.ignoresSafeArea())`: an upright iPad leaves the strip of the clock free.
/// - `list` is there twice while it lies over the page. What it remembers, and its sheets, belong in the model and around this view.
public struct BBListDetail<ID: Hashable, List: View, Detail: View, Empty: View>: View {
    @Binding private var open: ID?
    private let listButton: LocalizedStringKey
    private let list: () -> List
    private let detail: (ID) -> Detail
    private let empty: () -> Empty

    #if os(iOS)
    @Environment(\.bbWidth) private var width
    @Environment(\.bbWindow) private var window
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// What was pushed on the page that is open.
    @State private var path = NavigationPath()
    /// The page that is on its way out: it stays on it until it is gone.
    @State private var leaving: ID?
    @State private var isListOver = false
    @State private var hasAppeared = false
    @State private var probe = PageInStack.Probe()
    @State private var span = Span()
    @AccessibilityFocusState private var isButtonFocused: Bool
    #endif

    /// `listButton`: the spoken name of the button that brings the list. `empty` only shows on its side, with nothing open.
    public init(open: Binding<ID?>, listButton: LocalizedStringKey,
                @ViewBuilder list: @escaping () -> List,
                @ViewBuilder detail: @escaping (ID) -> Detail,
                @ViewBuilder empty: @escaping () -> Empty) {
        _open = open
        self.listButton = listButton
        self.list = list
        self.detail = detail
        self.empty = empty
    }

    #if os(iOS)
    public var body: some View {
        NavigationSplitView(columnVisibility: .constant(.all), preferredCompactColumn: column) {
            NavigationStack { list().toolbar(removing: .sidebarToggle).background { PlainColumn() } }
                .toolbar(removing: .sidebarToggle)
                .navigationSplitViewColumnWidth(min: listWidth.lowerBound, ideal: listWidth.lowerBound, max: listWidth.upperBound)
        } detail: {
            page
                // Said, because iOS's own measure is wider than the half beside a fold: it then puts the list away, or over the page.
                .navigationSplitViewColumnWidth(min: 320, ideal: 480)
        }
        .navigationSplitViewStyle(.balanced)
        // The split view listens to this one: compact makes it one stack. An override of the traits of its controller leaves it empty (iOS 27.3).
        .transformEnvironment(\.horizontalSizeClass) { $0 = width == .side ? .regular : .compact }
        // Started upright, the bar of the tabs takes no notice of a split view that is one stack, and leaves a strip above it. It looks again when
        // it comes back (iOS 27.3). From behind: said on the split view itself, it goes over what a page says about that bar.
        .background { if width == .upright, !hasAppeared { Color.clear.toolbar(.hidden, for: .tabBar) } }
        .onAppear { hasAppeared = true }
        // Under the list the page hears no keys: Command-Delete meant for the list may not reach the open page.
        .disabled(isListOver)
        .accessibilityHidden(isListOver)
        .onGeometryChange(for: Span.self) { Span($0.frame(in: .global)) } action: { span = $0 }
        .overlay { BBListDrawer(isShown: isListOver, close: { showList(false) }) { list().environment(\.bbCloseList) { showList(false) } } }
        .onChange(of: open) { _, new in
            // On its side nothing slides away: what was closed there may not come back behind the list when the window turns.
            leaving = new ?? (width == .side ? nil : leaving)
            path = NavigationPath()
            showList(false)
        }
        .onChange(of: width) { isListOver = false }
        .modifier(SheetsOfPages())
    }

    private var page: some View {
        NavigationStack(path: $path) {
            // One place for what is open, so that it is the same page in every width.
            if let id = open ?? (width == .side ? nil : leaving) {
                detail(id)
                    .environment(\.bbKnowsPushes, true).environment(\.bbPath, $path)
                    .navigationDestination(for: PushedPage.self) { $0.make().environment(\.bbKnowsPushes, true).environment(\.bbPath, $path) }
                    .id(id)
                    .toolbar { listItem }
                    .background { PageInStack(probe: probe) }
                    .background {
                        // From behind, so that narrow keeps what the page itself says about the tab bar.
                        if width == .upright { Color.clear.toolbar(.hidden, for: .tabBar) }
                    }
            } else if width == .side {
                empty()
            } else {
                Color.clear
            }
        }
        .onAppear { leaving = open }
        .onDisappear { leaving = nil }
    }

    @ToolbarContentBuilder private var listItem: some ToolbarContent {
        if width == .upright {
            ToolbarItem(placement: .topBarLeading) {
                Button { showList(true) } label: { Label(listButton, systemImage: "sidebar.leading") }
                    .accessibilityFocused($isButtonFocused)
            }
        }
    }

    /// As one stack: which of the two is on top. Going back to the list closes what is open; going back to the page itself does not.
    private var column: Binding<NavigationSplitViewColumn> {
        Binding(
            get: { open == nil ? .sidebar : .detail },
            set: { new in if new == .sidebar, width != .side, !probe.isInStack { open = nil } }
        )
    }

    /// On its side: up to the fold, else 340 to 400.
    private var listWidth: ClosedRange<CGFloat> {
        guard let fold = span.crossed(by: window.fold) else { return 340...400 }
        let half = fold.midX - span.minX
        return half...half
    }

    private func showList(_ show: Bool) {
        guard show != isListOver else { return }
        withAnimation(reduceMotion ? nil : .snappy) { isListOver = show }
        // After this turn: the button may belong to a page that is only being made now.
        if !show { Task { @MainActor in isButtonFocused = true } }
    }
    #else
    public var body: some View {
        NavigationSplitView {
            list()
        } detail: {
            if let id = open { detail(id).id(id) } else { empty() }
        }
    }
    #endif
}

#if os(iOS)
/// The list is a page, not a sidebar: its ground, rows and fields keep the colours they have on an iPhone. The system greys the first column.
private struct PlainColumn: UIViewRepresentable {
    final class Probe: UIView {
        override func didMoveToWindow() { super.didMoveToWindow(); plain() }
        func plain() {
            var next: UIResponder? = self
            while let responder = next, !(responder is UISplitViewController) { next = responder.next }
            (next as? UISplitViewController)?.primaryBackgroundStyle = .none
        }
    }
    func makeUIView(context: Context) -> Probe {
        let probe = Probe()
        probe.isUserInteractionEnabled = false
        return probe
    }
    func updateUIView(_ probe: Probe, context: Context) { probe.plain() }
}
#endif

private struct CloseListKey: EnvironmentKey { static let defaultValue: @MainActor () -> Void = {} }

public extension EnvironmentValues {
    /// Takes the list away that lies over the page. Does nothing anywhere else.
    var bbCloseList: @MainActor () -> Void { get { self[CloseListKey.self] } set { self[CloseListKey.self] = newValue } }
}
